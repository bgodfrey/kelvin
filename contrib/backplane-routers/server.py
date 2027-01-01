#!/usr/bin/env python3
"""Two routers for Backplane's agents, as an MCP server on stdin and stdout: SketchRoute (Kelvin) and KiCadRoutingTools. Kelvin matches lengths.

A job never writes to the board it is asked about. It copies the board, routes the copy, brings the result onto a second clean copy the
way it would come onto the open board, and runs the design rule check on that. Only a result without new errors comes with the
kicad_edit call that applies it.

  ROUTERS_KICAD_CLI   kicad-cli of a Kelvin runtime with the capabilities kelvin-apply-routing and kelvin-match-lengths
  ROUTERS_FORK_CLI    kicad-cli of Backplane's own KiCad: writes the KiCad 10 copy KiCadRoutingTools reads
  ROUTERS_KRT         folder of KiCadRoutingTools (with src/plugins/py_router and venv)
  ROUTERS_STATE       folder for the jobs (default ~/.local/state/backplane-routers)
  ROUTERS_MEMORY      memory limit of a job (default 6G)
"""
import collections, fcntl, fnmatch, json, math, os, re, secrets, shutil, signal, subprocess, sys, threading, time
from pathlib import Path

CLI, FORK, KRT = (Path(os.environ.get(name, "")) for name in ("ROUTERS_KICAD_CLI", "ROUTERS_FORK_CLI", "ROUTERS_KRT"))
STATE = Path(os.environ.get("ROUTERS_STATE") or Path.home() / ".local/state/backplane-routers")
JOB_NAME = re.compile(r"r\d{8}-\d{6}-[0-9a-f]{6}")
KEEP_DAYS, WAIT_S = 7, 45
CC, APPLY, MATCH = "kiapi.common.commands.", "kiapi.backplane.KelvinApplyRouting", "kiapi.backplane.KelvinMatchLengths"
PS_PER_MM, OUTER_PS_PER_MM = 6.9, 5.8


class Refused(Exception):
    pass


# ---- the job, in a process of its own ----------------------------------------------------------------------------------------------


class Kicad:
    """A headless Kelvin on one copy of the board."""

    def __init__(self, board):
        import pynng
        from google.protobuf import descriptor_pb2, descriptor_pool, json_format, message_factory
        self.json, self.pool = json_format, descriptor_pool.DescriptorPool()
        for file in descriptor_pb2.FileDescriptorSet.FromString((CLI.resolve().parent.parent / "share/backplane/api.desc").read_bytes()).file:
            self.pool.Add(file)
        self.cls = lambda name: message_factory.GetMessageClass(self.pool.FindMessageTypeByName(name))
        socket = Path(os.environ.get("XDG_RUNTIME_DIR") or "/tmp") / f"routers-{os.getpid()}-{secrets.token_hex(3)}.sock"
        self.log = open(board.parent / "kicad.log", "w")
        self.process = subprocess.Popen([CLI, "api-server", board.with_suffix(".kicad_pro"), "--socket", socket, "--parent-pid", str(os.getpid())], stdin=subprocess.PIPE, stdout=self.log, stderr=self.log)
        until = time.time() + 60
        while not socket.exists():
            if self.process.poll() is not None or time.time() > until:
                raise Refused("Kelvin did not start: " + (board.parent / "kicad.log").read_text()[-400:])
            time.sleep(0.05)
        self.socket, self.token = pynng.Req0(send_timeout=900_000, recv_timeout=900_000, resend_time=900_000), ""
        self.socket.dial(f"ipc://{socket}", block=True)
        self.call(CC + "OpenDocument", type="DOCTYPE_PCB", path=str(board))
        self.document = self.call(CC + "GetOpenDocuments", type="DOCTYPE_PCB")["documents"][0]

    def call(self, name, /, **body):
        request = self.cls("kiapi.common.ApiRequest")()
        request.header.client_name, request.header.kicad_token = "backplane-routers", self.token
        request.message.Pack(self.json.ParseDict(body, self.cls(name)(), descriptor_pool=self.pool))
        self.socket.send(request.SerializeToString())
        answer = self.cls("kiapi.common.ApiResponse")()
        answer.ParseFromString(self.socket.recv())
        self.token = answer.header.kicad_token or self.token
        if answer.status.status != 1:
            raise Refused(f"{name.rsplit('.', 1)[1]}: {answer.status.error_message or answer.status.status}")
        if answer.message.type_url.rsplit("/", 1)[-1] in ("", "google.protobuf.Empty"):
            return {}
        return self.json.MessageToDict(answer.message, descriptor_pool=self.pool, preserving_proto_field_name=True, always_print_fields_with_no_presence=True)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.socket.close()
        self.process.stdin.close()
        self.process.terminate()
        self.process.wait(20)
        self.log.close()


def copy_board(board, folder):
    folder.mkdir()
    for file in [board.with_suffix(suffix) for suffix in (".kicad_pcb", ".kicad_pro", ".kicad_dru")] + [board.parent / "fp-lib-table"]:
        if file.exists():
            shutil.copyfile(file, folder / file.name)
    return folder / board.name


def run(command, log, seconds, **more):
    with open(log, "w") as out:
        try:
            return subprocess.run([str(part) for part in command], stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, timeout=seconds, **more).returncode
        except subprocess.TimeoutExpired:
            raise Refused(f"stopped at its limit of {seconds:.0f} s") from None


def tail(log):
    return "".join(open(log, errors="replace").readlines()[-6:])[-700:]


def sketch(ask, base, job, report):
    board = copy_board(base, job / "route")
    with Kicad(board) as kicad:
        nets, wanted, chosen = collections.defaultdict(list), set(), collections.defaultdict(list)
        for footprint in kicad.call(CC + "GetItems", header={"document": kicad.document}, types=["KOT_PCB_FOOTPRINT"])["items"]:
            ref = footprint["reference_field"]["text"]["text"]["text"]
            for pad in footprint["definition"]["items"]:
                if pad["@type"].endswith("Pad") and (net := pad.get("net", {}).get("name")):
                    nets[net].append(pad["id"])
                    if any(fnmatch.fnmatchcase(ref, part) for part in ask.get("parts", [])):
                        chosen[net].append(pad["id"])
        zones = [zone for zone in kicad.call(CC + "GetItems", header={"document": kicad.document}, types=["KOT_PCB_ZONE"])["items"] if "copper_settings" in zone]
        poured = {zone["copper_settings"].get("net", {}).get("name") for zone in zones}
        for pattern in ask.get("nets", []):
            found = {net for net in nets if fnmatch.fnmatchcase(net, pattern)} if pattern not in nets else {pattern}
            if not found:
                raise Refused(f"no net matches {pattern!r}")
            wanted |= {net for net in found if net == pattern or net not in poured}
            report["left_out_for_their_pours"] = sorted(found & poured - wanted)
        items = [pad for net in wanted for pad in nets[net]] or [pad for pads in chosen.values() for pad in pads]
        if not items:
            raise Refused("no pads found for these parts")
        body = {"board": kicad.document, "items": items, "time_limit_ms": int(ask["seconds"] * 1000), "disallow_vias": ask.get("no_vias", False)}
        for key, field in (("width_mm", "track_width"), ("min_width_mm", "min_track_width")):
            if ask.get(key):
                body[field] = {"value_nm": round(ask[key] * 1e6)}
        if ask.get("layer"):
            body["preferred_layer"] = "BL_" + ask["layer"].replace(".", "_")
        if ask.get("layers"):
            body["layers"] = ["BL_" + layer.replace(".", "_") for layer in ask["layers"]]
        answer = kicad.call("kiapi.backplane.SketchRoute", **body)
        kicad.call(CC + "SaveDocument", document=kicad.document)
    report["routing"] = {key: answer[key] for key in ("connections", "routed", "failed", "vias", "timed_out", "narrowed")}
    report["not_routed"] = [{"net": failure["net"], "why": failure["reason"]} for failure in answer["failures"][:20]]
    return board


COUNTED = 499
NARROWED = "below the requested size"
UNEVEN = re.compile(r"NOT matched|total copper differs by")
UNMET = re.compile(rf"{UNEVEN.pattern}|{NARROWED}")
WORSE = {"single_ended_diff_pairs": "not routed as a pair", "uncoupled_diff_pairs": "pair not coupled", "partial_diff_pairs": "pair only partly routed", "member_incomplete_pairs": "a side of the pair is incomplete"}


def krt(ask, base, job, report):
    ten, tool, python = job / "ten", KRT / "src/plugins/py_router", KRT / "venv/bin/python"
    copy_board(base, job / "native")
    command = [FORK, "project", "downgrade", "--target", "10.0", "--force", "--output", ten, (job / "native" / base.name).with_suffix(".kicad_pro")]
    if run(command, job / "downgrade.log", 180) or not (ten / base.name).exists():
        raise Refused("the KiCad 10 copy failed: " + tail(job / "downgrade.log"))
    alone = ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/", "--proc", "/proc"]
    until, board, steps, missed, failed = time.time() + ask["seconds"], ten / base.name, [], [], []
    common = ["--escalation", "board", "--no-fix-drc-settings"]
    only = ["--layers", *ask["layers"]] if ask.get("layers") else []
    order, _, planes = copper(base)
    open_layers = ["--layers", *[layer for layer in order if layer not in planes]] if planes else []
    if ask.get("pairs"):
        extra = (["--impedance", ask["pair_ohm"]] if ask.get("pair_ohm") else []) + (["--diff-pair-gap", ask["pair_gap_mm"]] if ask.get("pair_gap_mm") else [])
        steps.append(["route_diff.py", ["--nets", *ask["pairs"], "--diff-pair-intra-match", *extra, *common, *only]])
    if ask.get("nets"):
        extra = ["--impedance", ask["single_ohm"]] if ask.get("single_ohm") else []
        steps.append(["route.py", ["--nets", *ask["nets"], *extra, *common, *(only or open_layers)]])
    for number, (script, options) in enumerate(steps or [["autoroute.py", ["--board-rules", "--keep-placement"]]]):
        folder = job / f"step{number}"
        folder.mkdir()
        out, log = folder / base.name, job / f"step{number}.log"
        for suffix in (".kicad_pro", ".kicad_dru"):
            if (ten / base.name).with_suffix(suffix).exists():
                shutil.copyfile((ten / base.name).with_suffix(suffix), out.with_suffix(suffix))
        summary = [] if script == "autoroute.py" else ["--json-out", job / f"step{number}.json"]
        code = run(alone + [python, tool / script, board, out, *options, *summary], log, max(until - time.time(), 1), cwd=folder, env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})
        if code or not out.exists():
            raise Refused(f"{script} ended with {code}: {tail(log)}")
        board = out
        lines = [" ".join(line.split()) for line in log.read_text(errors="replace").splitlines()]
        missed += [line[:300] for line in dict.fromkeys(lines) if UNMET.search(line) and not line.startswith("JSON_SUMMARY")]
        found = json.loads((job / f"step{number}.json").read_text()) if summary and (job / f"step{number}.json").exists() else {}
        missed += [f"{WORSE[key]}: {', '.join(map(str, found[key]))}" for key in WORSE if found.get(key)]
        failed += [net for key in ("failed_single", "failed_multipoint", "failed_diff_pairs") for net in found.get(key) or []]
    sized = ask.get("pair_ohm") or ask.get("single_ohm")
    report["not_routed"] = [str(net) for net in failed][:20]
    report["not_met"] = [line for line in missed if sized or NARROWED not in line][:12]
    report["notes"] = [line for line in missed if not sized and NARROWED in line][:4]
    return board


def match(ask, base, routed, job, report):
    """Equal lengths, with meanders by Kelvin, on a native copy that has the routing. Gives that copy."""
    board = copy_board(base, job / "matched")
    millimetres = lambda length: round(int(length) / 1e6, 3)
    by_delay, inner = any(ask.get(key) for key in BY_DELAY), ask.get("ps_per_mm", PS_PER_MM)
    chip = ask.get("chip_mm") or {net: ps / inner for net, ps in ask.get("chip_ps", {}).items()}
    with Kicad(board) as kicad:
        if routed:
            kicad.call(APPLY, board=kicad.document, routed_path=str(routed), base_path=str(base), keep_zones=not ask.get("change_pours", False))
        names = [net["name"] for net in kicad.call("kiapi.board.commands.GetNets", board=kicad.document)["nets"] if net["name"]]
        groups, seen = [], set()
        for patterns in ask["length_groups"]:
            missing = [pattern for pattern in patterns if pattern not in names and not fnmatch.filter(names, pattern)]
            if missing:
                raise Refused(f"no net matches {', '.join(missing)}")
            nets = [net for net in names if net in patterns or any(fnmatch.fnmatchcase(net, pattern) for pattern in patterns)]
            seen |= set(nets)
            if chip and (without := [net for net in nets if net not in chip]):
                raise Refused(f"the length inside the chip is given for some nets of a group and not for {', '.join(without)}")
            group = {"name": " ".join(patterns), "nets": nets, "chip_lengths": [{"net": net, "length": {"value_nm": round(chip[net] * 1e6)}} for net in nets if chip], "outer_share": ask.get("outer_ps_per_mm", OUTER_PS_PER_MM) / inner if by_delay else 0}
            for key, field in (("length_mm", "target"), ("length_tolerance_mm", "within")):
                if ask.get(key):
                    group[field] = {"value_nm": round(ask[key] * 1e6)}
            groups.append(group)
        if unknown := sorted(set(chip) - seen):
            raise Refused(f"the length inside the chip is given for nets of no group: {', '.join(unknown)}")
        # what the router said about the lengths of pairs no longer holds once all of them are matched here
        if {net for net in names if any(fnmatch.fnmatchcase(net, pattern) for pattern in ask.get("pairs", []))} <= seen:
            report["not_met"] = [line for line in report.get("not_met", []) if not UNEVEN.search(line)]
        report["lengths"] = []
        for group in kicad.call(MATCH, board=kicad.document, groups=groups, report_only=ask.get("report_only", False))["groups"]:
            nets = [{"nets": net["nets"], "before_mm": millimetres(net["before_nm"]), "after_mm": millimetres(net["after_nm"]), "state": net["state"], **({"pair_apart_mm": millimetres(net["pair_apart_nm"])} if int(net["pair_apart_nm"]) else {}), **({"branched": True} if net["branched"] else {})} for net in group["nets"]]
            target = millimetres(group["nets"][0]["target_nm"]) if group["nets"] else None
            report["lengths"].append({"group": group["name"], "target_mm": target, "spread_before_mm": millimetres(group["spread_before_nm"]), "spread_after_mm": millimetres(group["spread_after_nm"]), "nets": nets})
            for net in group["nets"]:
                if net["state"] != "matched":
                    off = "" if net["state"] == "left_out" else f" ({millimetres(net['after_nm'])} mm, wanted {millimetres(net['target_nm'])})"
                    report.setdefault("not_met", []).append(f"{' + '.join(net['nets'])}{off}: {net['why']}")
            outer = [int(net["outer_nm"]) > 1e6 for net in group["nets"]]
            if not by_delay and any(outer) and not all(outer):
                report.setdefault("notes", []).append(f"{group['name']}: some nets run on an outer layer and some inside, where signals are slower. Equal lengths are not equal delays: give ps_per_mm to match delay.")
        kicad.call(CC + "SaveDocument", document=kicad.document)
    return board


def check(board, out):
    if run([CLI, "pcb", "drc", "--refill-zones", "--severity-error", "--format", "json", "-o", out, board], out.with_suffix(".log"), 600) and not out.exists():
        raise Refused("the design rule check failed: " + tail(out.with_suffix(".log")))
    return json.loads(out.read_text())


def connections(board, folder):
    """All open connections: the design rule check stops counting at COUNTED."""
    with Kicad(copy_board(board, folder)) as kicad:
        kicad.call("kiapi.board.commands.RefillZones", board=kicad.document)
        found = kicad.call("kiapi.board.commands.KelvinQuery", header={"document": kicad.document}, name="connectivity.unconnected_count", arguments="{}")
        return json.loads(found["result"])["count"]


def open_connections(before, after, count):
    found = [len(check["unconnected_items"]) for check in (before, after)]
    if max(found) >= COUNTED:
        found = [count("base"), count("final")]
    return dict(zip(("before", "after"), found))


def told(found):
    place = found["items"][0].get("pos", {}) if found["items"] else {}
    return {"type": found["type"], "what": [item["description"] for item in found["items"]][:2], "at_mm": [place.get("x"), place.get("y")]}


def pour(zone):
    return {"name": zone["name"], "net": zone.get("copper_settings", {}).get("net", {}).get("name", ""), "layers": [layer.removeprefix("BL_").replace("_", ".") for layer in zone["layers"]]}


def lengths(board, patterns):
    total = collections.Counter()
    for match in re.finditer(r"\n\t\(segment\n((?:\t\t.*\n)*)\t\)", board.read_text()):
        start, end = ([float(value) for value in re.search(rf"\({key} ([-\d.]+) ([-\d.]+)\)", match[1]).groups()] for key in ("start", "end"))
        if (net := re.search(r'\(net (?:\d+ )?"([^"]*)"\)', match[1])) and any(fnmatch.fnmatchcase(net[1], pattern) for pattern in patterns):
            total[net[1]] += math.dist(start, end)
    return {net: round(length, 3) for net, length in sorted(total.items())}


def copper(board):
    """The copper layers in order, the tracks on each, and the inner ones that have a pour and next to no track: SketchRoute's planes."""
    text = board.read_text()
    order = re.findall(r'\n\t\t\(\d+ "([^"]+\.Cu)"', text)
    tracks = collections.Counter(re.findall(r'\n\t\((?:segment|arc)\n(?:\t\t.*\n)*?\t\t\(layer "([^"]+)"\)', text))
    poured = set()
    for zone in re.findall(r"\n\t\(zone\n((?:\t\t.*\n)*)\t\)", text):
        if re.search(r'^\t\t\(net (?:\d+ )?"[^"]', zone, re.M) and not re.search(r"^\t\t\(keepout", zone, re.M):
            named = re.findall(r'"([^"]+)"', re.search(r"^\t\t\(layers? (.*)\)$", zone, re.M)[1])
            poured |= {layer for layer in order[1:-1] if {layer, "*.Cu"} & set(named)}
    few = sum(tracks.values())
    return order, tracks, [layer for layer in order if layer in poured and (not few or tracks[layer] * 50 < few)]


def layers_used(base, final, ask, report):
    order, old, planes = copper(base)
    new = copper(final)[1]
    report["new_tracks_by_layer"] = {layer: new[layer] - old[layer] for layer in order if new[layer] > old[layer]}
    if cut := [layer for layer in planes if new[layer] > old[layer] and layer not in [*ask.get("layers", []), ask.get("layer")]]:
        report.setdefault("notes", []).append(f"New tracks on {', '.join(cut)}: a layer with a pour and next to no other track, so probably a plane, which tracks cut up. Tell the person, or route again by net names, which keeps off planes.")
    if not ask.get("layers") and (ask["router"] == "sketch" or ask.get("nets")):
        report["kept_free"] = [layer for layer in planes if new[layer] <= old[layer]]
        if ask.get("layer") in report["kept_free"]:
            report.setdefault("notes", []).append(f"{ask['layer']} was not used: it has a pour and next to no track, so it counts as a plane. `layers` allows it.")


def work(job):
    ask, report = json.loads((job / "ask.json").read_text()), {}

    def say(state, **more):
        text = json.dumps({"job": job.name, "state": state, "router": ask["router"], "board": ask["board"], **more})
        (job / "state.new").write_text(text)
        (job / "state.new").replace(job / "state.json")

    say("waiting for another routing job", pid=os.getpid())
    with open(STATE / "one-at-a-time", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        started = time.time()
        say("routing", pid=os.getpid())
        try:
            base = copy_board(Path(ask["board"]), job / "base")
            has = copper(base)[0]
            if wrong := [layer for layer in [*ask.get("layers", []), *([ask["layer"]] if ask.get("layer") else [])] if layer not in has]:
                raise Refused(f"no copper layer of this board: {', '.join(wrong)}. It has {', '.join(has)}")
            routed = {"sketch": sketch, "krt": krt}[ask["router"]](ask, base, job, report) if ask["router"] != "lengths" else None
            report["routing_s"] = round(time.time() - started, 1)
            if ask.get("length_groups"):
                say("matching lengths", pid=os.getpid())
                routed = match(ask, base, routed, job, report)
                if ask.get("report_only"):
                    return say("done", seconds=round(time.time() - started, 1), routed="", base="", **report)
            say("checking", pid=os.getpid())
            final = copy_board(base, job / "final")
            with Kicad(final) as kicad:
                pours = lambda: {item["id"]["value"]: item for item in kicad.call(CC + "GetItems", header={"document": kicad.document}, types=["KOT_PCB_ZONE"])["items"]}
                old = pours()
                changes = kicad.call(APPLY, board=kicad.document, routed_path=str(routed), base_path=str(base), keep_zones=not ask.get("change_pours", False))
                report["changes"] = {what: count for what, count in changes.items() if what != "@type"}
                new = pours()
                report["pours"] = {"added": [pour(new[key]) for key in new.keys() - old.keys()], "removed": [pour(old[key]) for key in old.keys() - new.keys()]}
                kicad.call("kiapi.board.commands.RefillZones", board=kicad.document)
                kicad.call(CC + "SaveDocument", document=kicad.document)
            layers_used(base, final, ask, report)
            before, after = check(base, job / "before.json"), check(final, job / "after.json")
            known = collections.Counter(json.dumps(told(found)) for found in before["violations"])
            fresh = []
            for found in after["violations"]:
                key = json.dumps(told(found))
                if known[key]:
                    known[key] -= 1
                else:
                    fresh.append(told(found))
            report["open_connections"] = open_connections(before, after, lambda name: connections({"base": base, "final": final}[name], job / f"count-{name}"))
            report["still_open"] = [told(found)["what"] for found in after["unconnected_items"][:10]]
            report["new_errors"] = dict(collections.Counter(found["type"] for found in fresh))
            report["new_error_examples"] = fresh[:8]
            if ask.get("pairs"):
                report["track_mm"] = lengths(final, ask["pairs"])
            say("done", seconds=round(time.time() - started, 1), routed=str(routed), base=str(base), **report)
        except Refused as error:
            say("failed", error=str(error), **report)
        except Exception as error:
            say("failed", error=f"{type(error).__name__}: {error}", **report)


# ---- the MCP server ------------------------------------------------------------------------------------------------------------------

TEXT, NUMBER, LIST = {"type": "string"}, {"type": "number", "exclusiveMinimum": 0}, {"type": "array", "items": {"type": "string"}, "minItems": 1}
BOARD = {"type": "string", "description": "Absolute path of the .kicad_pcb file. Save it first: the copy is made from the file."}
OF_NETS = {"type": "object", "additionalProperties": {"type": "number", "minimum": 0}}
LENGTHS = {
    "length_tolerance_mm": {**NUMBER, "description": "How far a net may stay from the common length. Default 0.1."},
    "chip_ps": {**OF_NETS, "description": "Match delay. For memory and FPGA buses: the delay inside the chip packages for each net of the groups, in ps, from the makers' tables (both chips added up). Tracks then differ in length on purpose so that the whole ways match. Without it a bus that was matched with these delays would be made worse."},
    "chip_mm": {**OF_NETS, "description": "The same as lengths in mm, instead of chip_ps."},
    "ps_per_mm": {**NUMBER, "description": f"Match delay: that of a track on an inner layer. Default {PS_PER_MM} for FR-4. With this, outer_ps_per_mm, chip_ps or chip_mm every length in the answer is the length of inner track with the same delay, stacked microvias and chips included, and the board's own length rules are left aside."},
    "outer_ps_per_mm": {**NUMBER, "description": f"Match delay: that of a track on an outer layer. Default {OUTER_PS_PER_MM}."},
}
BY_DELAY = ("chip_ps", "chip_mm", "ps_per_mm", "outer_ps_per_mm")
GROUPS = {"type": "array", "minItems": 1, "items": LIST, "description": "Groups of nets, names or * patterns, to match in length after routing. Both nets of a pair belong in the group."}
SECONDS = {"type": "number", "minimum": 5, "maximum": 1800, "description": "Time limit for the routing."}
TOOLS = [
    {"name": "sketch_route", "description": "Route a few nets, or everything still open at some parts, on a copy of a board with SketchRoute. Takes seconds. Good for single nets and small groups. For differential pairs, impedance or a whole board use krt_route. The open board is not changed: the answer has the design rule check of the result and, when that found no new errors and no more open connections than before, the kicad_edit call that applies it.",
     "inputSchema": {"type": "object", "additionalProperties": False, "required": ["board"], "properties": {
         "board": BOARD, "nets": {**LIST, "description": "Net names or * patterns. A pattern leaves out nets with a copper pour; a name does not."}, "parts": {**LIST, "description": "Reference designators or * patterns, instead of nets: every open connection at these parts, power nets too."},
         "width_mm": {**NUMBER, "description": "Track width. Default: each net's class."}, "min_width_mm": {**NUMBER, "description": "A connection with no way at its width may go this narrow where the board's rules allow it."},
         "layer": {**TEXT, "description": "Copper layer to prefer, such as F.Cu or In2.Cu."},
         "layers": {**LIST, "description": "The only copper layers tracks may run on; vias may pass the others. Default: all but the planes, which are inner layers with a pour and next to no track (kept_free in the answer). Name them when an inner layer carries signals as well as a pour, or to leave a layer out."}, "no_vias": {"type": "boolean"}, "length_groups": GROUPS, **LENGTHS, "seconds": {**SECONDS, "default": 60}}}},
    {"name": "krt_route", "description": "Route on a copy of a board with KiCadRoutingTools. Without nets and pairs: the whole board, power nets included, which can take several minutes. With them: only those nets, with differential pairs, matched lengths and impedance from the stackup. It may take up and re-route unlocked tracks that are in the way, `changes` in the answer counts them. The open board is not changed: the answer has the design rule check of the result and, when that found no new errors and no more open connections than before and the pairs, lengths and widths are as asked for, the kicad_edit call that applies it.",
     "inputSchema": {"type": "object", "additionalProperties": False, "required": ["board"], "properties": {
         "board": BOARD, "nets": {**LIST, "description": "Single-ended nets: names or * patterns."}, "pairs": {**LIST, "description": "Differential pair nets, both sides: names or * patterns."},
         "pair_ohm": {**NUMBER, "description": "Differential impedance: the width of each layer comes from the stackup."}, "pair_gap_mm": NUMBER, "single_ohm": {**NUMBER, "description": "Impedance of the single-ended nets."},
         "length_groups": GROUPS, **LENGTHS, "change_pours": {"type": "boolean", "description": "Let a whole-board run add and redraw copper pours, for a board without power planes. Default: the pours stay as they are and only tracks and vias change."},
         "layers": {**LIST, "description": "Copper layers to use. Default for pairs: F.Cu and B.Cu. Default for nets: all but the planes, as for sketch_route."}, "seconds": {**SECONDS, "default": 600}}}},
    {"name": "match_lengths", "description": "Measure and match the lengths of nets that are routed already, on a copy of a board. Meanders go into the tracks that are there, long nets are shortened where they can be, and no net gets a new design rule error. Without length_mm the target is the longest net of a group, or a shorter length that brings all closer together when not all can reach it. The answer has each net's length before and after, vias included, and why a net fell short. The length of a net marked branched is that of all its branches together, so do not match it by this number. Look with report_only first. When a net has no room, re-route it with more space beside it and match again. The open board is not changed: a good result comes with the kicad_edit call that applies it.",
     "inputSchema": {"type": "object", "additionalProperties": False, "required": ["board", "length_groups"], "properties": {
         "board": BOARD, "length_groups": {**GROUPS, "description": "Groups of nets, names or * patterns. Both nets of a pair belong in the group."}, "length_mm": {**NUMBER, "description": "One length for every net, instead of the longest."}, **LENGTHS,
         "report_only": {"type": "boolean", "description": "Only say what would come out."}}}},
    {"name": "route_job", "description": "The state or result of a routing job. Waits up to 45 s for it to end; ask again while it runs.",
     "inputSchema": {"type": "object", "additionalProperties": False, "required": ["job"], "properties": {
         "job": TEXT, "cancel": {"type": "boolean"}, "accept": {"type": "boolean", "description": "Give the applying call although there are new errors, more open connections than before, requirements not met or changed copper pours. Only when the person has seen them and agrees."}}}},
]
GUIDE = ("Routers that work on a copy of the board. sketch_route: seconds, for single nets and small groups. krt_route: whole boards, differential pairs, impedance. match_lengths: equal lengths for nets that are routed; both routers do it too with length_groups. "
         "All answer with a job; route_job waits for it. One job runs at a time. Apply a result only with the kicad_edit call it comes with: it lands as one undoable change, and is refused when the board has changed since the copy. Then check the board as usual.")


def answer(job, accept=False):
    state = json.loads((job / "state.json").read_text())
    if state["state"] not in ("done", "failed") and not alive(state.get("pid")):
        return {**state, "state": "failed", "error": "the job ended without a result (its memory limit, or it was stopped)"}
    state.pop("pid", None)
    if state["state"] == "done":
        routed, base = state.pop("routed"), state.pop("base")
        count = state.get("open_connections") or {"before": 0, "after": 0}
        opened = count["after"] > count["before"]
        if not base:
            state["next"] = "Only a report: nothing was changed."
        elif not any(state["changes"].values()):
            state["next"] = "Nothing was routed: there is nothing to apply."
        elif not accept and (state["new_errors"] or opened or state.get("not_met") or any(state["pours"].values())):
            what = ["new design rule errors"] * bool(state["new_errors"]) + [f"more open connections than before ({count['after']} instead of {count['before']})"] * opened + ["pairs, lengths or widths that are not what was asked for (not_met)"] * bool(state.get("not_met")) + ["changed copper pours"] * any(state["pours"].values())
            state["next"] = f"The routed copy has {' and '.join(what)}, so there is no call to apply it yet. Show the person what changed and ask, or route again with other settings."
        else:
            message = {"board": "$doc", "routed_path": routed, "base_path": base, "keep_zones": not json.loads((job / "ask.json").read_text()).get("change_pours", False)}
            state["apply"] = {"tool": "kicad_edit", "arguments": {"path": state["board"], "ops": [{"ipc": {"type": APPLY, "message": message}}, {"refill": True}]}}
    return state


def alive(pid):
    try:
        return pid is None or f"--job" in Path(f"/proc/{pid}/cmdline").read_text()
    except OSError:
        return False


def wait(job, accept=False):
    until = time.time() + WAIT_S
    while (state := answer(job, accept))["state"] not in ("done", "failed") and time.time() < until:
        time.sleep(0.25)
    return state


def tidy():
    for old in STATE.iterdir():
        if JOB_NAME.fullmatch(old.name) and not old.is_symlink() and time.time() - old.stat().st_mtime > KEEP_DAYS * 86400:
            shutil.rmtree(old)


def start(router, ask):
    board = Path(ask["board"])
    if not board.is_absolute() or board.suffix != ".kicad_pcb" or not board.is_file() or not board.with_suffix(".kicad_pro").is_file():
        raise Refused("board is the absolute path of a .kicad_pcb file that has its .kicad_pro beside it")
    if router == "sketch" and bool(ask.get("nets")) == bool(ask.get("parts")):
        raise Refused("give nets or parts")
    if router == "krt" and ask.get("layers") and not (ask.get("nets") or ask.get("pairs")):
        raise Refused("a whole-board run chooses its own layers: give nets or pairs with layers")
    if ask.get("chip_ps") and ask.get("chip_mm"):
        raise Refused("give chip_ps or chip_mm")
    if "length_groups" not in ask and any(ask.get(key) for key in LENGTHS):
        raise Refused(f"{', '.join(key for key in LENGTHS if ask.get(key))} needs length_groups")
    STATE.mkdir(parents=True, exist_ok=True)
    tidy()
    job = STATE / f"r{time.strftime('%Y%m%d-%H%M%S')}-{secrets.token_hex(3)}"
    job.mkdir()
    (job / "ask.json").write_text(json.dumps({"seconds": 600 if router == "krt" else 60, **ask, "router": router}))
    (job / "state.json").write_text(json.dumps({"job": job.name, "state": "starting", "router": router, "board": str(board)}))
    limit = ["systemd-run", "--user", "--scope", "-q", "-p", f"MemoryMax={os.environ.get('ROUTERS_MEMORY') or '6G'}", "-p", "MemorySwapMax=0", "--", "nice", "-n", "10"]
    env = {key: value for key, value in os.environ.items() if key not in ("DISPLAY", "WAYLAND_DISPLAY")}
    env.setdefault("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
    with open(job / "job.log", "w") as log:
        process = subprocess.Popen(limit + [sys.executable, str(Path(__file__).resolve()), "--job", str(job)], stdin=subprocess.DEVNULL, stdout=log, stderr=log, env=env, start_new_session=True)
    threading.Thread(target=process.wait, daemon=True).start()
    until = time.time() + 10
    while json.loads((job / "state.json").read_text())["state"] == "starting":
        if process.poll() is not None or time.time() > until:
            raise Refused("the job did not start: " + tail(job / "job.log"))
        time.sleep(0.05)
    return wait(job)


def call(name, given):
    schema = next((tool["inputSchema"] for tool in TOOLS if tool["name"] == name), None)
    if schema is None:
        raise Refused(f"no tool {name}")
    unknown, missing = set(given) - set(schema["properties"]), set(schema["required"]) - set(given)
    if unknown or missing:
        raise Refused(f"{name}: " + "; ".join(f"{what} {', '.join(sorted(keys))}" for what, keys in (("does not know", unknown), ("needs", missing)) if keys))
    for key, value in given.items():
        if not fits(value, schema["properties"][key]):
            raise Refused(f"{name}: {key} does not fit {json.dumps({k: v for k, v in schema['properties'][key].items() if k != 'description'})}")
    if name != "route_job":
        return start({"sketch_route": "sketch", "krt_route": "krt", "match_lengths": "lengths"}[name], given)
    job = STATE / given["job"]
    if not JOB_NAME.fullmatch(given["job"]) or not (job / "state.json").is_file():
        raise Refused("no such job")
    if given.get("cancel"):
        state = answer(job)
        if state["state"] in ("done", "failed"):
            return state
        pid = json.loads((job / "state.json").read_text()).get("pid")
        if pid and alive(pid):
            os.killpg(os.getpgid(pid), signal.SIGTERM)
        (job / "state.json").write_text(json.dumps({**state, "state": "failed", "error": "cancelled"}))
        return answer(job)
    return wait(job, given.get("accept", False))


def fits(value, schema):
    kinds = {"string": str, "number": (int, float), "array": list, "boolean": bool, "object": dict}
    if not isinstance(value, kinds[schema["type"]]) or (schema["type"] == "number" and isinstance(value, bool)):
        return False
    if schema["type"] == "string":
        return bool(value) and not value.startswith("-")
    if schema["type"] == "array":
        return len(value) >= schema.get("minItems", 0) and all(fits(item, schema["items"]) for item in value)
    if schema["type"] == "object":
        return bool(value) and all(fits(item, schema["additionalProperties"]) for item in value.values())
    return schema["type"] != "number" or (value > schema.get("exclusiveMinimum", -math.inf) and schema.get("minimum", -math.inf) <= value <= schema.get("maximum", math.inf))


def serve():
    out = threading.Lock()

    def send(ident, **body):
        with out:
            print(json.dumps({"jsonrpc": "2.0", "id": ident, **body}), flush=True)

    def tool(ident, params):
        try:
            result, bad = call(params.get("name"), params.get("arguments") or {}), False
            bad = result.get("state") == "failed"
        except Refused as error:
            result, bad = {"error": str(error)}, True
        except Exception as error:
            result, bad = {"error": f"{type(error).__name__}: {error}"}, True
        send(ident, result={"content": [{"type": "text", "text": json.dumps(result)}], "isError": bad})

    for line in sys.stdin:
        try:
            message = json.loads(line)
        except ValueError:
            continue
        ident, method = message.get("id"), message.get("method")
        if ident is None:
            continue
        if method == "initialize":
            version = message.get("params", {}).get("protocolVersion", "2025-06-18")
            send(ident, result={"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": {"name": "routers", "version": "1"}, "instructions": GUIDE})
        elif method == "tools/list":
            send(ident, result={"tools": TOOLS})
        elif method == "tools/call":
            threading.Thread(target=tool, args=(ident, message.get("params") or {}), daemon=True).start()
        elif method == "ping":
            send(ident, result={})
        else:
            send(ident, error={"code": -32601, "message": f"no method {method}"})


if __name__ == "__main__":
    work(Path(sys.argv[2])) if sys.argv[1:2] == ["--job"] else serve()
