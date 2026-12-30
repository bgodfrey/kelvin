import json
import shutil
import math
from pathlib import Path
import sys


def cases():
    register = Path(__file__).resolve().parents[2] / "docs/progress/040-finish-faults.md"
    rows = register.read_text().split("```")[1].strip().splitlines()
    if [row.split()[0] for row in rows] != [f"{i:02}" for i in range(1, 31)]:
        raise ValueError("Incomplete registration")
    for row in rows:
        number, net, kind, x, y, size, *other = row.split()
        for fault in (True, False):
            stem = number + ("-fault" if fault else "-clean")
            yield stem, [net, *other], kind, int(x), int(y), float(size), fault


def board(nets, kind, x, y, size, fault):
    layers = ["F.Cu", "In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "B.Cu"]
    lines = ['(kicad_pcb (version 20240108) (generator "kelvin_exam")',
             '(general (thickness 1.6)) (layers']
    add = lines.append
    for i, layer in enumerate(layers):
        add(f'({31 if i == 5 else i} "{layer}" signal)')
    add('(44 "Edge.Cuts" user)) (setup (stackup')
    for i, layer in enumerate(layers):
        add(f'(layer "{layer}" (type "copper") (thickness 0.035))')
        if i < 5:
            h = 0.79 if i == 2 else 0.15
            add(f'(layer "dielectric {i+1}" (type "core") (thickness {h}) (material "FR4") (epsilon_r 4.2))')
    add(')) (gr_rect (start 5 5) (end 100 60) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts"))')
    for i, name in enumerate(["GND", *nets], 1):
        add(f'(net {i} "{name}")')

    def pad(ref, a, b, net, side="F", hole=False):
        shape = "thru_hole circle (size 1.3 1.3) (drill 0.6) (layers *.Cu *.Mask)" if hole else (
            f'smd circle (size 0.32 0.32) (layers "{side}.Cu" "{side}.Mask")')
        name = "GND" if net == 1 else nets[net-2]
        add(f'(footprint "Coupon:Land" (layer "{side}.Cu") (at {a} {b}) '
            f'(property "Reference" "{ref}" (at 0 0) (layer "{side}.SilkS") hide) '
            f'(pad "1" {shape} (at 0 0) (net {net} "{name}")))')

    def track(a, b, c, d, layer="F.Cu", width=0.2, net=2):
        add(f'(segment (start {a} {b}) (end {c} {d}) (width {width}) (layer "{layer}") (net {net}))')

    def via(a, b, net, blind=False):
        add(f'(via {"blind" if blind else ""} (at {a} {b}) (size 0.65) (drill 0.3) '
            f'(layers "F.Cu" "{"In2.Cu" if blind else "B.Cu"}") (net {net}))')

    pad("J1", 10, 10, 1, hole=True)
    for layer in ("In1.Cu", "In4.Cu"):
        points = [(7, 7), (98, 7), (98, 58), (7, 58)]
        if fault and kind == "gap" and layer == "In1.Cu":
            left, right = x-size/2, x+size/2
            points[1:1] = [(left, 7), (left, y+8), (right, y+8), (right, 7)]
        polygon = " ".join(f"(xy {a} {b})" for a, b in points)
        add(f'(zone (net 1) (net_name "GND") (layer "{layer}") (hatch edge 0.5) '
            f'(connect_pads yes (clearance 0.2)) (min_thickness 0.2) '
            f'(fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts {polygon})))')
    pad("U1", 12, y, 2)
    pad("U2", 92, y, 2, "B" if kind == "return_via" else "F", kind == "stub")
    if kind in ("return_via", "stub"):
        track(12, y, x, y)
        via(x, y, 2, kind == "stub" and not fault)
        via(x, y + (size if kind == "return_via" and fault else 1), 1)
        track(x, y, 92, y, "B.Cu" if kind == "return_via" else "In2.Cu")
    elif kind == "gap" and size == 2:
        track(12, y, x-1, y)
        track(x, y, x-0.5, y)
        track(x+1, y, x+0.5, y)
        track(x-1, y, x-0.5, y)
        track(x, y, x+0.5, y)
        track(x+1, y, 92, y)
    elif kind in ("impedance", "branch"):
        track(12, y, x, y)
        track(x, y, 92, y, width=size if kind == "impedance" and fault else 0.2)
        if kind == "branch" and fault:
            track(x, y, x, y+size)
            pad("TP1", x, y+size, 2)
    else:
        track(12, y, 92, y)
        if kind == "crosstalk":
            b = y + (0.4 if fault else 2.2)
            pad("U3", x, b, 3)
            pad("U4", x+size, b, 3)
            track(x, b, x+size, b, net=3)
    return "\n".join(lines + [")"])


def generate(root):
    root.mkdir(parents=True, exist_ok=True)
    for stem, nets, kind, x, y, size, fault in cases():
        path = root / stem
        path.with_suffix(".kicad_pcb").write_text(board(nets, kind, x, y, size, fault))
        patterns = [{"netclass": "HighSpeed", "pattern": n} for n in nets if n.startswith("N")]
        project = {"net_settings": {"meta": {"version": 4}, "classes": [
            {"name": n, "clearance": 0.1, "track_width": 0.2} for n in ("Default", "HighSpeed")],
            "netclass_patterns": patterns}}
        path.with_suffix(".kicad_pro").write_text(json.dumps(project))


def drc(root):
    for stem, *_ in cases():
        report = root / (stem + ".drc.json")
        data = json.loads(report.read_text())
        issues = data["violations"] + data["unconnected_items"]
        if not data["kicad_version"].startswith("10.") or any(i["type"] != "lib_footprint_issues" for i in issues):
            raise ValueError((stem, data["kicad_version"], issues))
        print(stem, data["kicad_version"], [i["type"] for i in issues], flush=True)


def covered():
    return (case for case in cases() if case[2] in ("gap", "return_via", "branch"))


def native(root):
    dest = root / "native"
    dest.mkdir(exist_ok=True)
    for stem, nets, kind, *_ in covered():
        source = root / stem
        target = dest / stem
        text = source.with_suffix(".kicad_pcb").read_text().rstrip()
        if "(filled_polygon" not in text:
            raise ValueError("Run KiCad 10 drc first")
        chain = f'(net_chains (net_chain (name "SIG_A") (members (net "{nets[0]}"))))'
        target.with_suffix(".kicad_pcb").write_text(text[:-1] + chain + ")")
        shutil.copyfile(source.with_suffix(".kicad_pro"), target.with_suffix(".kicad_pro"))
        constraint = "stub_length (max 2mm)" if kind == "branch" else 'return_path (layer "In1.Cu") (net "GND")'
        rule = f"""(version 1)
(rule "signal" (condition "A.inNetChain('SIG_A')") (constraint {constraint}))
"""
        target.with_suffix(".kicad_dru").write_text(rule)


def collect(root):
    oracle = {}
    for stem, _, kind, *_ in covered():
        target = root / "native" / stem
        issue = "net_chain_stub_length" if kind == "branch" else "net_chain_return_path"
        report = target.with_suffix(".drc.json")
        stderr = target.with_suffix(".stderr").read_text()
        data = json.loads(report.read_text())
        if stderr or not data["kicad_version"].startswith("11.") or data["unconnected_items"]:
            raise ValueError((stem, stderr, data["kicad_version"]))
        issues = [v for v in data["violations"] if v["type"] != "lib_footprint_issues"]
        if any(v["type"] != issue for v in issues):
            raise ValueError((stem, issues))
        print(stem, [v["description"] for v in issues], flush=True)
        oracle[stem] = {kind: bool(issues)}
    (root / "oracle.json").write_text(json.dumps(oracle, indent=2) + "\n")


def matches(w, nets, kind, x, y, size):
    if w["kind"] != kind or sorted(w["nets"]) != sorted(nets):
        return False
    start, end, lines = x, x, [y]
    if kind == "gap":
        start, end = x-size/2, x+size/2
    if kind == "crosstalk":
        end = x+size
        lines.append(y+0.4)
    dx = max(start-w["x"], 0, w["x"]-end)
    return any(math.hypot(dx, w["y"]-line) <= 1 for line in lines)


def measure(root):
    import subprocess

    def check(board, args):
        query = 'return kelvin.query("board.check_signals", ' + json.dumps(args) + ')'
        cli = [sys.argv[3], "do", board, query, "--json"]
        response = json.loads(subprocess.check_output(cli, timeout=60))
        if response["ok"] is not True:
            raise ValueError((board, response))
        return response["reply"]["result"]

    for stem, nets, kind, *_ in cases():
        board = root / (stem + ".kicad_pcb")
        result = check(board, {})
        if result["rules"]:
            raise ValueError((stem, result))
        if kind in ("return_via", "branch", "gap"):
            native_board = board.parent / "native" / board.name
            verdict = check(native_board, {"nets": []})
            issue = "net_chain_stub_length" if kind == "branch" else "net_chain_return_path"
            if verdict["warnings"] or verdict["nets"]:
                raise ValueError((stem, verdict))
            if any(item["kind"] != issue or item["rule"] != "signal" or item["nets"] != nets for item in verdict["rules"]):
                raise ValueError((stem, verdict))
            native_board.with_suffix(".query.json").write_text(json.dumps(verdict, indent=2) + "\n")
            result["rules"] = {kind: bool(verdict["rules"])}
        board.with_suffix(".json").write_text(json.dumps(result, indent=2) + "\n")


def score(root):
    oracle = json.loads((root / "oracle.json").read_text())
    hits = worst = disagreements = 0
    for stem, nets, kind, x, y, size, fault in cases():
        result = json.loads((root / (stem + ".json")).read_text())
        warnings = result["warnings"]
        if not isinstance(warnings, list):
            raise ValueError(stem)
        hit = fault and any(matches(w, nets, kind, x, y, size) for w in warnings)
        wrong = len(warnings) - int(hit)
        hits += hit
        worst = max(worst, wrong)
        mismatch = False
        if kind in ("return_via", "branch", "gap"):
            expected = oracle[stem][kind]
            if type(expected) is not bool:
                raise ValueError(stem)
            mismatch = result["rules"][kind] is not expected
            disagreements += mismatch
        print(stem, "hit" if hit else "MISS" if fault else "control", wrong, "DISAGREE" if mismatch else "")
    print(f"{hits}/30 hits, max {worst} wrong, {disagreements} rule disagreements")
    sys.exit(int(hits < 27 or worst > 1 or disagreements > 0))


if __name__ == "__main__":
    {"generate": generate, "drc": drc, "native": native, "collect": collect, "measure": measure, "score": score}[sys.argv[1]](Path(sys.argv[2]))
