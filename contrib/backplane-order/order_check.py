#!/usr/bin/env python3
"""Is this board ready to order? One list of what passes, what fails and what was not checked, for one board and its order files.

  order_check.py BOARD.kicad_pcb [--files FOLDER|GERBERS.zip] [--mate J3=other.kicad_pcb:J5 ...] [--system FILE.kicad_mbsch]
                 [--boards N] [--stock] [--json]
  order_check.py --mcp          the same as the tool `order_check` for Backplane's agents, on stdin and stdout, with `order_files` beside it

Nothing is written into the project, nothing is ordered or uploaded. --stock sends the part numbers of the parts list, and nothing else,
to the parts service. Exit code 0: nothing failed, 1: something failed, 2: the check could not run.

  ORDER_KICAD_CLI   kicad-cli of a Kelvin runtime (the pin check needs `kicad-cli multiboard`)
  ORDER_FAB         the fab's limits, a profile as Backplane keeps them (<home>/fab/profiles/<fab>.json)
  ORDER_PARTS_URL   the parts service (default https://pcbparts.dev/mcp)
"""
import argparse, collections, concurrent.futures, csv, io, json, math, os, re, shutil, subprocess, sys, tempfile, urllib.request, zipfile
from pathlib import Path

CLI, FAB = os.environ.get("ORDER_KICAD_CLI") or "kicad-cli", os.environ.get("ORDER_FAB", "")
PARTS_URL = os.environ.get("ORDER_PARTS_URL") or "https://pcbparts.dev/mcp"
SHOWN = 12
LIBRARY = {"lib_footprint_issues", "lib_footprint_mismatch", "lib_symbol_issues", "lib_symbol_mismatch", "footprint_link_issues"}
Finding = collections.namedtuple("Finding", "check state title detail", defaults=([],))


class Refused(Exception):
    pass


def kicad(*args, ok=(0,)):
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    done = subprocess.run([CLI, *map(str, args)], capture_output=True, text=True, env=env, timeout=1500)
    if done.returncode not in ok:
        raise Refused(f"kicad-cli {' '.join(map(str, args[:3]))}: {(done.stderr or done.stdout).strip()[-300:]}")
    return done.stdout


def few(items, n=SHOWN):
    items = list(items)
    return items[:n] + ([f"and {len(items) - n} more"] if len(items) > n else [])


def count(items, word):
    n = items if isinstance(items, int) else len(items)
    return f"{n} {word}{'' if n == 1 else 's'}"


def names(refs):
    natural = lambda r: [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", r)]
    return ", ".join(few(sorted(refs, key=natural)))


# ---- the design ----------------------------------------------------------------------------------------------------------------------


def report(path):
    return json.loads(Path(path).read_text())


def messages(violations, each=3):
    out = collections.OrderedDict()
    for v in violations:
        at = "; ".join(i["description"] for i in v.get("items", [])[:2])
        out.setdefault(v["type"], []).append(f"{v['description']}: {at}")
    return [f"{kind} ({len(lines)}): {line}" for kind, lines in out.items() for line in lines[:each]]


def accepted(violations, check):
    """The violations that count, and a note on those somebody accepted in KiCad."""
    done = [v for v in violations if v.get("excluded")]
    why = collections.Counter(f"{v['type']}: {v.get('comment') or 'no reason given'}" for v in done)
    note = [Finding(check, "note", f"{count(done, 'message')} accepted in KiCad", few(f"{n} x {text}" for text, n in why.items()))] if done else []
    return [v for v in violations if not v.get("excluded")], note


def design_rules(board, tmp):
    kicad("pcb", "drc", "--schematic-parity", "--severity-all", "--format", "json", "-o", tmp / "drc.json", board)
    found = report(tmp / "drc.json")
    real, note = accepted([v for v in found["violations"] if v["type"] not in LIBRARY], "design rules")
    yield from note
    errors, warnings = ([v for v in real if v["severity"] == s] for s in ("error", "warning"))
    if errors:
        yield Finding("design rules", "fail", count(errors, "design rule error"), few(messages(errors)))
    else:
        yield Finding("design rules", "pass", "No design rule errors")
    if warnings:
        yield Finding("design rules", "note", count(warnings, "design rule warning"), few(messages(warnings, 1)))
    loose, note = accepted(found["unconnected_items"], "design rules")
    yield from note
    if loose:
        yield Finding("design rules", "fail", f"{count(loose, 'connection')} not routed", few(messages(loose)))
    if not board.with_suffix(".kicad_sch").exists():
        yield Finding("schematic", "open", "There is no schematic beside the board to compare with")
        return
    parity, note = accepted([v for v in found["schematic_parity"] if v["type"] not in LIBRARY], "schematic")
    yield from note
    bad = [v for v in parity if v["severity"] == "error"]
    if bad:
        yield Finding("schematic", "fail", f"Board and schematic differ in {count(bad, 'place')}", few(messages(bad)))
    elif parity:
        yield Finding("schematic", "warn", f"Board and schematic differ in {count(parity, 'place')}, warnings only", few(messages(parity)))
    else:
        yield Finding("schematic", "pass", "Board and schematic agree")


def electrical_rules(board, tmp):
    sheet = board.with_suffix(".kicad_sch")
    if not sheet.exists():
        return
    kicad("sch", "erc", "--severity-all", "--format", "json", "-o", tmp / "erc.json", sheet)
    found, note = accepted([v for s in report(tmp / "erc.json")["sheets"] for v in s["violations"] if v["type"] not in LIBRARY], "schematic")
    yield from note
    for severity, state in (("error", "fail"), ("warning", "note")):
        some = [v for v in found if v["severity"] == severity]
        if some:
            yield Finding("schematic", state, count(some, f"electrical rule {severity}"), few(messages(some, 3 if state == "fail" else 1)))
    if not any(v["severity"] == "error" for v in found):
        yield Finding("schematic", "pass", "No electrical rule errors")


# ---- the fab's limits ----------------------------------------------------------------------------------------------------------------

VIA, THROUGH = "A.Type == 'Via'", "A.Type == 'Via' && A.Via_Type == 'Through'"
RULES = [
    ("track width", "track_width", "", "track_min"),
    ("gap", "clearance", "A.Net != B.Net", "space_min"),
    ("via diameter", "via_diameter", THROUGH, "via_diameter_min"),
    ("via hole", "hole_size", THROUGH, "via_hole_min"),
    ("buried via hole", "hole_size", f"{VIA} && (A.Via_Type == 'Buried' || A.Via_Type == 'Blind')", "buried_via_hole_min"),
    ("laser via hole", "hole_size", f"{VIA} && A.Via_Type == 'Micro'", "microvia_hole_min"),
    ("pad hole", "hole_size", "A.Type == 'Pad' && A.Pad_Type == 'Through-hole'", "drill_min"),
    ("unplated hole", "hole_size", "A.Type == 'Pad' && A.Pad_Type == 'NPTH, mechanical'", "npth_min"),
    ("ring", "annular_width", THROUGH, "via_ring_min"),
    ("pad ring", "annular_width", "A.Type == 'Pad' && A.Pad_Type == 'Through-hole'", "pth_ring_min"),
    ("copper to edge", "edge_clearance", "", "copper_to_edge_min"),
]


def fab_limits(kind, facts):
    """The limits that hold for this board: per key the free value and the one that costs more."""
    kinds, out = json.loads(Path(FAB).read_text())["kinds"], {}
    for name in dict.fromkeys(("pcb", kind)):
        mine = {}
        for limit in kinds.get(name, {}).get("limits", []):
            when = limit.get("when") or {}
            fits = all(facts.get(k) in v if isinstance(v[0], str) else facts.get(k) is not None and v[0] <= facts[k] <= v[-1] for k, v in when.items())
            if fits:
                mine.setdefault(limit["key"], {})["extra" if limit.get("cost") == "extra" else "free"] = limit["value"]
        out.update(mine)
    return out


def fab_rules(board, tmp, part, layers):
    if not FAB:
        yield Finding("fab limits", "open", "No fab profile given (ORDER_FAB)")
        return
    options = part.get("options") or {}
    facts = {"layers": layers, "copper_oz": options.get("copper_oz", 1), "thickness_mm": options.get("thickness_mm", 1.6), "finish": options.get("finish", "hasl"), "color": options.get("color", "green")}
    limits = fab_limits(part.get("kind", "pcb"), facts)
    copy = tmp / "fab" / board.name
    copy.parent.mkdir()
    shutil.copyfile(board, copy)
    if board.with_suffix(".kicad_pro").exists():
        shutil.copyfile(board.with_suffix(".kicad_pro"), copy.with_suffix(".kicad_pro"))
    least = {key: limit.get("extra", limit.get("free")) for key, limit in limits.items()}
    usual = {key: limit.get("free", limit.get("extra")) for key, limit in limits.items()}
    if bad := too_small(copy, least):
        yield Finding("fab limits", "fail", "The fab does not make this", bad)
    else:
        yield Finding("fab limits", "pass", f"Tracks, gaps, holes and rings are within the fab's limits for {part.get('kind', 'pcb')}, {layers} layers")
    if dear := too_small(copy, usual):
        yield Finding("fab limits", "note", "Below what the fab makes at its usual price", dear)


def too_small(copy, limits):
    """What on the board is under these limits, a line for each rule."""
    rules = [(name, constraint, condition, limits[key]) for name, constraint, condition, key in RULES if limits.get(key) is not None]
    text = "".join(f'(rule "fab {n}"\n  (constraint {c} (min {v}mm))' + (f'\n  (condition "{w}")' if w else "") + ")\n" for n, c, w, v in rules)
    copy.with_suffix(".kicad_dru").write_text("(version 1)\n" + text)
    out = copy.with_suffix(".json")
    kicad("pcb", "drc", "--severity-all", "--format", "json", "-o", out, copy)
    found = collections.defaultdict(list)
    for v in report(out)["violations"]:
        rule, actual = re.search(r"rule '(fab [^']+)'", v["description"]), re.search(r"actual (-?[\d.]+)", v["description"])
        if rule:
            found[rule[1][4:]].append((float(actual[1]) if actual else 0, "; ".join(i["description"] for i in v["items"][:2])))
    return [f"{n}: {len(found[n])}{' or more' if len(found[n]) >= 199 else ''} under {v} mm, smallest {min(found[n])[0]:g} mm ({min(found[n])[1]})" for n, _, _, v in rules if n in found]


# ---- the order files -----------------------------------------------------------------------------------------------------------------


def kept_files(path):
    """The files of an order folder by name, zipped or not."""
    path, out = Path(path), {}
    for f in [path] if path.is_file() else sorted(p for p in path.rglob("*") if p.is_file()):
        if f.suffix.lower() == ".zip":
            with zipfile.ZipFile(f) as z:
                for info in z.infolist():
                    if not info.is_dir() and info.file_size < 300 << 20:
                        out[Path(info.filename).name] = z.read(info)
        elif f.suffix.lower() in (".csv", ".json", ".drl", ".xln", ".gbrjob") or f.suffix.lower().startswith(".g"):
            out[f.name] = f.read_bytes()
    return out


def purpose(text):
    found = re.search(r"TF\.FileFunction,([^*\n]+)", text)
    return found[1].strip() if found else ""


def gerber(text):
    """What a Gerber draws, whatever the order of its apertures, its attributes and its number format: counts of shapes in tenths
    of a micrometre (the last nanometre differs between KiCads)."""
    text = re.sub(r"G04[^*]*\*", "", text)
    macros, apertures, unit, decimals = {}, {}, 1e4, 6
    shapes, area, inside, mode, aperture, x, y, polarity = collections.Counter(), [], False, "G01", "", 0, 0, "D"
    for block, plain in re.findall(r"%([^%]*)%|([^*%]*)\*", text):
        if block:
            head = block.strip()
            if head.startswith("FS"):
                decimals = int(re.search(r"X\d(\d)", head)[1])
            elif head.startswith("MO"):
                unit = 25.4e4 if "IN" in head else 1e4
            elif head.startswith("AM"):
                name, _, body = head[2:].partition("*")
                macros[name.strip()] = re.sub(r"\s", "", re.sub(r"(^|\*)\s*0 [^*]*", "", body))
            elif head.startswith("AD"):
                code, shape, sizes = re.match(r"ADD(\d+)([^,*]+),?([^*]*)", head).groups()
                numbers = tuple(round(float(s) * unit) if shape not in macros else round(float(s), 6) for s in sizes.split("X") if s)
                apertures[code] = (macros.get(shape, shape), numbers)
            elif head.startswith("LP"):
                polarity = head[2]
            continue
        word = plain.strip()
        if word in ("G36", "G37"):
            if word == "G37" and area:
                shapes["area", polarity, tuple(sorted(area))] += 1
            inside, area = word == "G36", []
            continue
        if select := re.fullmatch(r"(?:G54)?D(\d{2,})", word):
            aperture = apertures.get(select[1], select[1])
            continue
        if turn := re.match(r"G0?([123])(?!\d)", word):
            mode, word = f"G0{turn[1]}", word[turn.end():]
        point = re.fullmatch(r"(?:X([-+]?\d+))?(?:Y([-+]?\d+))?(?:I([-+]?\d+))?(?:J([-+]?\d+))?D0?([123])", word)
        if not point:
            continue
        size = lambda v, old: old if v is None else round(int(v) * unit / 10 ** decimals)
        nx, ny, i, j = size(point[1], x), size(point[2], y), size(point[3], 0), size(point[4], 0)
        if point[5] == "1":
            line = tuple(sorted([(x, y), (nx, ny)])) if mode == "G01" else (mode, x, y, nx, ny, i, j)
            if inside:
                area.append(repr(line))
            else:
                shapes[polarity, aperture, line] += 1
        elif point[5] == "3":
            shapes[polarity, aperture, (nx, ny)] += 1
        x, y = nx, ny
    return shapes


def drill(text):
    """The holes of an Excellon file: counts of (diameter, points) in micrometres."""
    scale, sizes, tool, holes = 25400 if re.search(r"^INCH", text, re.M) else 1000, {}, "", collections.Counter()
    um = lambda v: round(float(v) * scale)
    for line in text.splitlines():
        if t := re.match(r"T(\d+)C([\d.]+)", line):
            sizes[t[1]] = um(t[2])
        elif t := re.fullmatch(r"T(\d+)", line.strip()):
            tool = t[1]
        elif points := re.findall(r"X(-?[\d.]+)Y(-?[\d.]+)", line):
            if any("." not in v for p in points for v in p):
                return None
            holes[sizes.get(tool), tuple((um(x), um(y)) for x, y in points)] += 1
    return holes


def layer_key(what):
    fields = what.split(",")
    if fields[0] in ("Plated", "NonPlated", "MixedPlating"):
        return ("drill", fields[1], fields[2]) if len(fields) > 2 else ("drill",)
    return tuple(fields[:2])


def layer_name(key):
    if key[0] == "drill":
        return f"drill file of layers {'-'.join(key[1:])}"
    if key[0] == "Profile":
        return "outline"
    return f"{ {'Copper': 'copper', 'Soldermask': 'mask', 'Paste': 'paste', 'Legend': 'silkscreen'}.get(key[0], key[0]) } {key[1]}"


def drawings(files):
    """What each layer's file draws, and the files that cannot be compared with the layer they are for."""
    out, unread = {}, {}
    for name, data in files.items():
        if name.lower().endswith((".csv", ".json", ".gbrjob", ".pdf")):
            continue
        text = data.decode(errors="replace")
        key, excellon = layer_key(purpose(text)), "M48" in text[:200]
        if key[0] in ("Drillmap", "Other", "AssemblyDrawing"):
            continue
        shapes = None if not key[0] or (key[0] == "drill") != excellon else drill(text) if excellon else gerber(text)
        if shapes is None:
            unread[name] = key
        else:
            out[key] = out.get(key, collections.Counter()) + shapes
    return out, unread


def spots(shapes):
    """Where a few of these shapes are, in millimetres of the drawing."""
    found = []
    for shape in shapes:
        x, y = re.search(r"\((-?\d+), (-?\d+)\)", repr(shape[-1])).groups()
        scale = 1000 if len(shape) == 2 else 1e4
        found.append(f"{int(x) / scale:.2f}, {int(y) / scale:.2f}")
    return "; ".join(list(dict.fromkeys(found))[:3])


def same_settings(files):
    """The options that make an export look like these files."""
    heads = [data[:3000] for data in files.values()]
    copper = [data for data in files.values() if b"TF.FileFunction,Copper" in data[:3000]]
    plot = ["--precision", "5"] if any(re.search(rb"%FSLAX\d5", data[:3000]) for data in copper) else []
    plot += ["--disable-aperture-macros"] if copper and not any(b"%AM" in data for data in copper) else []
    return plot, ["-u", "in"] if any(b"M48" in h and re.search(rb"^INCH", h, re.M) for h in heads) else []


def fresh_files(board, tmp, plot, holes):
    folder = Path(tempfile.mkdtemp(dir=tmp))
    kicad("pcb", "export", "gerbers", *plot, "-o", f"{folder}/", board)
    kicad("pcb", "export", "drill", "--excellon-separate-th", *holes, "-o", f"{folder}/", board)
    return drawings(kept_files(folder))[0]


def order_drawings(board, tmp, files):
    kept, unread = drawings(files)
    if not kept:
        yield Finding("order files", "open", "There are no Gerber and drill files to check")
        return
    plot, holes = same_settings(files)
    fresh = fresh_files(board, tmp, plot, holes)
    outline = ("Profile", "NP")
    if outline in kept and kept[outline] != fresh.get(outline):
        moved = fresh_files(board, tmp, [*plot, "--use-drill-file-origin"], [*holes, "--drill-origin", "plot"])
        fresh = moved if kept[outline] == moved.get(outline) else fresh
    legend = [k for k in fresh if k[0] == "Legend" and k in kept and kept[k] != fresh[k]]
    if legend:
        cut = fresh_files(board, tmp, [*plot, "--subtract-soldermask"], holes)
        fresh.update({k: cut[k] for k in legend if kept[k] == cut.get(k)})
    empty = {k for k, shapes in fresh.items() if not shapes}
    wanted = {k for k in fresh if k[0] in ("Copper", "Soldermask", "Paste", "Legend", "Profile", "drill")} - empty
    missing = sorted(wanted - set(kept) - set(unread.values()))
    needed = [k for k in missing if k[0] in ("Copper", "Soldermask", "Profile", "drill")]
    if needed:
        yield Finding("order files", "fail", f"Missing in the order files: {count(needed, 'layer')}", [layer_name(k) for k in needed])
    if len(missing) > len(needed):
        yield Finding("order files", "warn", "Paste or silkscreen is missing in the order files", [layer_name(k) for k in missing if k not in needed])
    stale = [k for k in sorted(wanted & set(kept)) if kept[k] != fresh[k]]
    if stale:
        lines = [f"{layer_name(k)}: {sum((kept[k] - fresh[k]).values())} shapes only in the order files, {sum((fresh[k] - kept[k]).values())} only on the board, for example at {spots((kept[k] - fresh[k]) or (fresh[k] - kept[k]))}" for k in stale]
        yield Finding("order files", "fail", f"The order files are not this board: {len(stale)} of {len(wanted & set(kept))} layers differ", lines)
    elif not needed:
        yield Finding("order files", "pass", f"All {len(wanted & set(kept))} Gerber and drill layers draw exactly this board")
    if extra := sorted(k for k in set(kept) - set(fresh) if kept[k]):
        yield Finding("order files", "warn", "The order files have layers this board does not have", [layer_name(k) for k in extra])
    if unread:
        yield Finding("order files", "open", "Files that were not compared: they do not say which layer they are, or hold the holes in another form", few(sorted(unread)))


# ---- the parts -----------------------------------------------------------------------------------------------------------------------

COLUMNS = {
    "refs": ("designator", "reference", "references", "refs", "ref"), "mpn": ("manufacturer part number", "mpn", "mfr part #", "manufacturer part", "mfr. part #"),
    "lcsc": ("lcsc part #", "lcsc", "jlcpcb part #", "lcsc part number", "jlcpcb part"), "qty": ("quantity", "qty"), "value": ("comment", "value", "val"),
    "x": ("mid x", "posx", "x"), "y": ("mid y", "posy", "y"), "side": ("layer", "side"), "turn": ("rotation", "rot"),
}


def table(data):
    rows = list(csv.reader(io.StringIO(data.decode("utf-8-sig", errors="replace"))))
    if not rows:
        return []
    heads = [h.strip().lower() for h in rows[0]]
    at = {k: next((heads.index(w) for w in words if w in heads), None) for k, words in COLUMNS.items()}
    return [{k: row[i].strip() if i is not None and i < len(row) else "" for k, i in at.items()} for row in rows[1:] if any(row)]


def split_refs(text):
    return [r for r in re.split(r"[,;\s]+", text) if r]


def order_tables(files):
    bom = places = None
    for name, data in files.items():
        if name.lower().endswith(".csv"):
            rows = table(data)
            if rows and rows[0]["x"] and rows[0]["y"]:
                places = (name, rows)
            elif rows and rows[0]["refs"]:
                bom = (name, rows)
    return bom, places


def schematic_parts(board, tmp):
    sheet = board.with_suffix(".kicad_sch")
    if not sheet.exists():
        return {}
    fields = "Reference,Value,Footprint,MPN,Manufacturer,LCSC,DNP,EXCLUDE_FROM_BOM"
    kicad("sch", "export", "bom", "--fields", fields, "--labels", fields, "--ref-range-delimiter", "", "-o", tmp / "parts.csv", sheet)
    return {r["Reference"]: r for r in csv.DictReader(open(tmp / "parts.csv", encoding="utf-8"))}


def board_places(board, tmp, *more):
    out = tmp / f"places{len(more)}{'o' if '--use-drill-file-origin' in more else ''}.csv"
    kicad("pcb", "export", "pos", "--format", "csv", "--units", "mm", "--side", "both", "--exclude-dnp", *more, "-o", out, board)
    return {r["Ref"]: (float(r["PosX"]), float(r["PosY"]), r["Side"], float(r["Rot"]), r["Package"]) for r in csv.DictReader(open(out, encoding="utf-8"))}


def plain(text):
    return re.sub(r"[^a-z0-9]", "", text.lower())


def number(text):
    found = re.match(r"\s*(-?[\d.]+)", text)
    return float(found[1]) if found else math.nan


def parts_list(board, tmp, bom, places):
    parts = schematic_parts(board, tmp)
    placed, surface = board_places(board, tmp), board_places(board, tmp, "--smd-only")
    skipped = {r for r, p in parts.items() if p["DNP"] or p["EXCLUDE_FROM_BOM"]}
    if not bom:
        yield Finding("parts list", "open", "There is no parts list to check")
    else:
        name, rows = bom
        listed, twice, bad = {}, [], []
        for row in rows:
            refs = split_refs(row["refs"])
            twice += [r for r in refs if r in listed]
            listed.update({r: row for r in refs})
            if row["qty"] and number(row["qty"]) != len(refs):
                bad.append(f"{names(refs)}: quantity {row['qty']}, but {len(refs)} parts named")
        for ref, row in listed.items():
            part = parts.get(ref)
            if parts and not part:
                bad.append(f"{ref} is not in the schematic")
            elif ref in skipped:
                bad.append(f"{ref} is marked as not to be fitted")
            elif part and part["MPN"] and row["mpn"] and plain(part["MPN"]) != plain(row["mpn"]):
                bad.append(f"{ref}: {row['mpn']} in the parts list, {part['MPN']} in the schematic")
            elif part and part["LCSC"] and row["lcsc"] and part["LCSC"].upper() != row["lcsc"].upper():
                bad.append(f"{ref}: fab part {row['lcsc']} in the parts list, {part['LCSC']} in the schematic")
        bad += [f"{r} is listed twice" for r in twice]
        if absent := {r for r in surface if r not in listed and r not in skipped and (not parts or r in parts)}:
            bad.append(f"surface mount parts of the board that are not in the parts list: {names(absent)}")
        if bad:
            yield Finding("parts list", "fail", f"{name} does not match the design in {count(bad, 'place')}", few(bad))
        else:
            yield Finding("parts list", "pass", f"{name}: {len(rows)} lines, {len(listed)} parts, the same parts and numbers as the design")
        if blank := [r["refs"] for r in rows if not r["mpn"] and not r["lcsc"]]:
            yield Finding("parts list", "fail", f"{count(blank, 'line')} without a part number", few(blank))
        if by_hand := {r for r in placed if r not in listed and r not in skipped and (not parts or r in parts)} - absent:
            yield Finding("parts list", "note", "Not in the parts list, so the fab does not fit them", [names(by_hand)])
    if not places:
        yield Finding("placement", "open", "There is no placement file to check")
        return
    name, rows = places
    rows, bad, shifted = {r["refs"]: r for r in rows}, [], []
    distance = lambda have: sum(math.dist((number(r["x"]), number(r["y"])), have[ref][:2]) > 0.02 for ref, r in rows.items() if ref in have)
    other = board_places(board, tmp, "--use-drill-file-origin")
    if distance(other) < distance(placed):
        placed = other
    for ref, row in rows.items():
        if ref not in placed:
            bad.append(f"{ref} is not a part to place on this board")
            continue
        x, y, side, _, _ = placed[ref]
        far = math.dist((number(row["x"]), number(row["y"])), (x, y))
        if not far <= 0.02:
            (shifted if far <= 3 else bad).append(f"{ref} is {far:.2f} mm from its place on the board")
        if row["side"].lower()[:1] not in ("t", "f") if side == "top" else row["side"].lower()[:1] != "b":
            bad.append(f"{ref} is on the {side} of the board, not on {row['side'] or 'an unnamed side'}")
    if bom:
        both = {r for row in bom[1] for r in split_refs(row["refs"])}
        bad += [f"{names(some)}: {text}" for some, text in ((both - set(rows), "in the parts list, not placed"), (set(rows) - both, "placed, not in the parts list")) if some]
    if len(shifted) > max(3, len(rows) // 20):
        bad += shifted
    elif shifted:
        yield Finding("placement", "warn", f"A little off their place on the board: {count(shifted, 'part')}. Right only if the fab's drawing has another centre", shifted)
    if bad:
        yield Finding("placement", "fail", f"{name} does not match the board in {count(bad, 'place')}", few(bad))
    else:
        yield Finding("placement", "pass", f"{name}: {len(rows) - len(shifted)} of {len(rows)} parts are where the board has them")
    numbers = {r: row["lcsc"] or row["mpn"] for row in (bom[1] if bom else []) for r in split_refs(row["refs"])}
    turns = min((turned(rows, placed, numbers, mirrored) for mirrored in (False, True)), key=lambda found: sum(map(len, found.values())))
    if uneven := [f"{key[0]} ({key[1]}): " + "; ".join(f"{names(refs)} by {turn:g}" for turn, refs in sorted(by.items())) for key, by in turns.items() if len(by) > 1]:
        yield Finding("placement", "warn", "The same part is turned differently from the board in different places", few(uneven))
    if other_angle := [r for by in turns.values() for turn, refs in by.items() if turn for r in refs]:
        yield Finding("placement", "note", f"At another angle than on the board: {count(other_angle, 'part')}. The fab's part drawings may need that: look at them in its preview", [names(other_angle)])


def turned(rows, placed, numbers, mirrored):
    """By part and side: how far each part is turned from the board's angle. Seen from below (mirrored), the bottom counts 180 - angle."""
    out = collections.defaultdict(lambda: collections.defaultdict(list))
    for ref, row in rows.items():
        if ref in placed:
            _, _, side, angle, package = placed[ref]
            angle = 180 - angle if mirrored and side == "bottom" else angle
            out[numbers.get(ref) or package, side][round((number(row["turn"]) - angle) % 360, 1) % 360].append(ref)
    return out


def service(url, name, arguments):
    def ask(body, session=""):
        head = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "User-Agent": "order-check", "MCP-Protocol-Version": "2025-06-18"}
        with urllib.request.urlopen(urllib.request.Request(url, json.dumps(body).encode(), {**head, **({"Mcp-Session-Id": session} if session else {})}), timeout=60) as answer:
            text, session = answer.read().decode(), answer.headers.get("Mcp-Session-Id") or session
        lines = [line[5:] for line in text.splitlines() if line.startswith("data:")] or [text]
        return json.loads(lines[-1]) if lines[-1].strip() else {}, session
    _, session = ask({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "order-check", "version": "1"}}})
    ask({"jsonrpc": "2.0", "method": "notifications/initialized"}, session)
    answer, _ = ask({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": arguments}}, session)
    result = answer.get("result") or {}
    if "error" in answer or result.get("isError"):
        raise Refused(json.dumps(answer.get("error") or result.get("content"))[:300])
    return result.get("structuredContent") or json.loads(result["content"][0]["text"])


def listings(answer, mpn):
    """The parts of the fab's stock with exactly this maker's number, the best stocked first."""
    some = answer["results"] if isinstance(answer.get("results"), list) else [answer]
    return sorted((p for p in some if p.get("lcsc") and plain(p.get("model") or "") == plain(mpn)), key=lambda p: -(p.get("stock") or 0))


def stock(bom, boards):
    if not bom:
        return
    lines = [r for r in bom[1] if r["lcsc"] or r["mpn"]]
    answers = []
    for i in range(0, len(lines), 50):
        asked = [{k: r[k] for k in ("lcsc", "mpn") if r[k]} for r in lines[i:i + 50]]
        answers += service(PARTS_URL, "jlc_get_parts", {"parts": asked})["results"]
    bad, tight, old, unknown = [], [], [], []
    for row, part in zip(lines, answers):
        if not row["lcsc"]:
            part = next(iter(listings(part, row["mpn"])), {})
        need, what = len(split_refs(row["refs"])) * boards, f"{names(split_refs(row['refs']))} ({row['mpn'] or row['lcsc']})"
        if (part.get("not_found") or part.get("gone") or part.get("stock", 0) < 5 * need) and row["lcsc"]:
            try:
                part = {**part, **service(PARTS_URL, "jlc_get_part", {"lcsc": row["lcsc"], "live": True})}
            except (Refused, OSError, ValueError):
                pass
        if part.get("stock") is None:
            unknown.append(f"{what}: {need} needed, the fab's stock does not list it")
            continue
        if row["mpn"] and part.get("model") and plain(row["mpn"]) != plain(part["model"]):
            bad.append(f"{what}: {row['lcsc']} is {part['model']}")
        if part["stock"] < need:
            bad.append(f"{what}: {need} needed, {part['stock']} in stock")
        elif part["stock"] < 5 * need:
            tight.append(f"{what}: {need} needed, {part['stock']} in stock")
        state = (part.get("lifecycle") or {}).get("status", "active")
        if state not in ("active", "unknown", None):
            old.append(f"{what}: {state}")
    if bad:
        yield Finding("stock", "fail", f"Too few in stock, or another part than the fab's number stands for: {count(bad, 'part')}", few(bad))
    if unknown:
        yield Finding("stock", "warn", f"To be sourced or sent in: {count(unknown, 'part')}", few(unknown))
    if not bad and len(unknown) < len(lines):
        yield Finding("stock", "pass", f"{len(lines) - len(unknown)} of {len(lines)} parts are in the fab's stock for {boards} boards")
    if tight:
        yield Finding("stock", "warn", "Little stock left: order soon", few(tight))
    if old:
        yield Finding("stock", "note", "In stock, but the maker is ending them", few(old))


# ---- the board on the other side of a connector ----------------------------------------------------------------------------------------


def pins(board, reference):
    text, start = Path(board).read_text(encoding="utf-8"), 0
    while (start := text.find("(footprint ", start + 1)) >= 0:
        depth, stack, item = 0, [], None
        for token in re.finditer(r'"((?:[^"\\]|\\.)*)"|([()])|([^\s()"]+)', text[start:]):
            if token[2] == "(":
                stack.append([])
            elif token[2] == ")":
                item = stack.pop()
                if not stack:
                    break
                stack[-1].append(item)
            else:
                stack[-1].append(token[1] if token[1] is not None else token[3])
        if any(isinstance(c, list) and c[:3] == ["property", "Reference", reference] for c in item):
            out = {}
            for pad in (c for c in item if isinstance(c, list) and c[0] == "pad" and c[1]):
                net = next((c[-1] for c in pad if isinstance(c, list) and c[0] == "net"), "")
                out[pad[1]] = "" if net.startswith("unconnected-") else net
            return out
    raise Refused(f"{Path(board).name} has no {reference}")


def rail(net):
    """What a supply net stands for: "ground", its voltage, or nothing for a signal."""
    name = net.rsplit("/", 1)[-1].upper()
    if re.fullmatch(r"[ADP]?GND\w?|VSS\w?|EARTH", name):
        return "ground"
    volts = re.fullmatch(r"([+-]?)(?:VCC|VDD|VBUS|V)?_?(\d+)(?:[VP.](\d+))?V?(?:_\w+)?", name)
    return float(f"{'-' if volts[1] == '-' else ''}{volts[2]}.{volts[3] or 0}") if volts and re.search(r"[+-]|V", name) else None


def mates(board, mate):
    try:
        mine, other, theirs = re.fullmatch(r"([^=]+)=(.+):([^:]+)", mate).groups()
    except AttributeError:
        raise Refused(f"--mate {mate}: write it as J3=other.kicad_pcb:J5")
    here, there = pins(board, mine), pins(other if Path(other).is_absolute() else board.parent / other, theirs)
    title = f"{mine} on {theirs} of {Path(other).stem}"
    bad, open_ends, differ = [], [], []
    if set(here) != set(there):
        bad.append(f"pins only here: {names(set(here) - set(there)) or 'none'}; pins only there: {names(set(there) - set(here)) or 'none'}")
    last = lambda n: n.rsplit("/", 1)[-1].upper()
    at = {last(n): p for p, n in there.items() if n and list(map(last, there.values())).count(last(n)) == 1}
    for pin in here.keys() & there.keys():
        a, b = here[pin], there[pin]
        if not a or not b:
            open_ends += [f"pin {pin}: {a or 'nothing'} to {b or 'nothing'}"] if a or b else []
        elif rail(a) != rail(b):
            bad.append(f"pin {pin}: {a} to {b}")
        elif last(a) != last(b) and rail(a) is None:
            (bad if last(a) in at else differ).append(f"pin {pin}: {a} to {b}" + (f", {a} is pin {at[last(a)]} there" if last(a) in at else ""))
    natural = lambda lines: sorted(lines, key=lambda t: [int(x) if x.isdigit() else x for x in re.split(r"(\d+)", t)])
    if bad:
        yield Finding("connectors", "fail", f"{title}: {count(bad, 'pin')} on the wrong pin", few(natural(bad), 50))
    else:
        yield Finding("connectors", "pass", f"{title}: {len(here)} pins, no supply on another supply or on a signal, no signal on another pin")
    if differ:
        yield Finding("connectors", "note", f"{title}: {count(differ, 'signal')} with different names on the two boards, read them once", few(natural(differ), 50))
    if open_ends:
        yield Finding("connectors", "note", f"{title}: {count(open_ends, 'pin')} connected on one board only", few(natural(open_ends), 50))


def system(path, tmp):
    kicad("multiboard", "erc", path, "--format", "json", "-o", tmp / "system.json")
    found = report(tmp / "system.json")
    for severity, state in (("error", "fail"), ("warning", "note")):
        if some := [v["message"] for v in found["violations"] if v["severity"] == severity]:
            yield Finding("connectors", state, f"{Path(path).name}: {count(some, severity)} between the boards", few(some, 50))
    if not found["error_count"]:
        yield Finding("connectors", "pass", f"{Path(path).name}: {found['connections']} connections between {found['modules']} boards without errors")


# ---- the whole list ------------------------------------------------------------------------------------------------------------------


def newest_files(board):
    """The folder of this board's newest Gerbers in an mfg folder beside or above it."""
    found = []
    for up in list(board.resolve().parents)[:4]:
        for f in (up / "mfg").rglob("*") if (up / "mfg").is_dir() else ():
            if f.suffix.lower() in (".gtl", ".gbr", ".zip"):
                inside = zipfile.ZipFile(f).namelist() if f.suffix.lower() == ".zip" else [f.name]
                if any(Path(n).name.startswith(f"{board.stem}-") for n in inside):
                    tables = any(f.parent.parent.glob("*.csv")) and not any(f.parent.glob("*.csv"))
                    found.append((f.stat().st_mtime, f.parent.parent if tables else f.parent))
        if found:
            return max(found)[1]


def fab_part(board):
    for f in sorted(board.parent.glob("*.fab.json")):
        part = json.loads(f.read_text())
        if part.get("source", board.name) == board.name:
            return part
    return {}


def check(board, files=None, mate=(), system_file=None, boards=None, ask_stock=False):
    board = Path(board).resolve()
    if board.suffix != ".kicad_pcb" or not board.exists():
        raise Refused(f"{board} is not a board file")
    folder, part = Path(files).resolve() if files else newest_files(board), fab_part(board)
    if files and not folder.exists():
        raise Refused(f"{folder} does not exist")
    kept = kept_files(folder) if folder else {}
    bom, places = order_tables(kept)
    boards = boards or part.get("assemble") or part.get("qty") or 5
    layers = len(re.findall(r'^\s*\(\d+ "[^"]+\.Cu" ', board.read_text(encoding="utf-8")[:20000], re.M))
    with tempfile.TemporaryDirectory(prefix="order-check-") as name:
        tmp = Path(name)
        jobs = [("design rules", lambda: design_rules(board, tmp)), ("schematic", lambda: electrical_rules(board, tmp)), ("fab limits", lambda: fab_rules(board, tmp, part, layers))]
        jobs += [("connectors", lambda m=m: mates(board, m)) for m in mate] + ([("connectors", lambda: system(system_file, tmp))] if system_file else [])
        jobs += [("order files", lambda: order_drawings(board, tmp, kept)), ("parts list", lambda: parts_list(board, tmp, bom, places))]
        jobs += [("stock", lambda: stock(bom, boards))] if ask_stock else []

        def run(job):
            try:
                return list(job[1]())
            except (Refused, OSError, ValueError, KeyError, subprocess.TimeoutExpired, zipfile.BadZipFile) as error:
                return [Finding(job[0], "open", f"Could not be checked: {type(error).__name__ if not isinstance(error, Refused) else ''} {error}".replace(":  ", ": "))]
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            found = [f for some in pool.map(run, jobs) for f in some]
    if not mate and not system_file:
        found.append(Finding("connectors", "open", "No mating board named, so no pins were compared"))
    if not ask_stock:
        found.append(Finding("stock", "open", "Not asked"))
    failed, left, look = (sum(f.state == s for f in found) for s in ("fail", "open", "warn"))
    verdict = f"NOT READY: {count(failed, 'check')} failed" if failed else "READY, nothing failed" + "".join(f"; {count(n, 'thing')} {what}" for n, what in ((look, "to look at"), (left, "not checked")) if n)
    return {"board": board.name, "files": str(folder) if folder else None, "ready": not failed and not left, "failed": failed, "not_checked": left, "verdict": verdict, "findings": [f._asdict() for f in found]}


WORDS = {"fail": "FAIL", "warn": "LOOK", "open": "OPEN", "note": "note", "pass": "ok"}


def text_of(answer):
    lines = [f"{answer['board']}: {answer['verdict']}", f"order files: {answer['files'] or 'none found'}", ""]
    for state in WORDS:
        for f in (f for f in answer["findings"] if f["state"] == state):
            lines += [f"{WORDS[state]:5}{f['check']}: {f['title']}"] + [f"       - {d}" for d in f["detail"] if d]
    return "\n".join(lines)


TOOL = {
    "name": "order_check",
    "description": "Check whether a board is ready to order from the fab: design rules, board against schematic, the fab's limits, Gerbers and drill files (zipped too) shape by shape against the saved board, parts list and placement file against the design, "
    "connector pins against the mating boards, stock. Answers a list: FAIL must be fixed, LOOK needs a person's eye, OPEN was not checked. Reads the saved files, writes nothing, orders nothing. Use it beside design_review, before any order and after every change to the board.",
    "inputSchema": {
        "type": "object",
        "properties": {
            "board": {"type": "string", "description": "Absolute path of the .kicad_pcb"},
            "files": {"type": "string", "description": "Folder with the order files, or the zip. Default: the board's newest set in mfg/"},
            "mate": {"type": "array", "items": {"type": "string"}, "description": "Mating connectors, each as J3=/path/other.kicad_pcb:J5"},
            "system": {"type": "string", "description": "A .kicad_mbsch that describes how the boards plug together"},
            "boards": {"type": "integer", "minimum": 1, "description": "How many boards are assembled (default: the fab file)"},
            "stock": {"type": "boolean", "description": "Look up the parts' stock. Sends only the part numbers to the parts service"},
        },
        "required": ["board"],
    },
}


def call(a):
    return text_of(check(a["board"], a.get("files"), a.get("mate") or (), a.get("system"), a.get("boards"), bool(a.get("stock"))))


def serve():
    tools = {TOOL["name"]: (TOOL, call)}
    if Path(__file__).with_name("order_files.py").exists():
        import order_files
        tools[order_files.TOOL["name"]] = order_files.TOOL, order_files.call
    for line in sys.stdin:
        try:
            asked = json.loads(line)
        except ValueError:
            continue
        method, params, result = asked.get("method"), asked.get("params") or {}, {}
        if "id" not in asked:
            continue
        if method == "initialize":
            result = {"protocolVersion": params.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}}, "serverInfo": {"name": "backplane-order", "version": "1"}}
        elif method == "tools/list":
            result = {"tools": [tool for tool, _ in tools.values()]}
        elif method == "tools/call":
            a = params.get("arguments") or {}
            try:
                if params.get("name") not in tools or not a.get("board"):
                    raise Refused(f"{params.get('name')} needs a board" if params.get("name") in tools else f"no tool {params.get('name')}")
                result = {"content": [{"type": "text", "text": tools[params["name"]][1](a)}]}
            except Exception as error:
                result = {"content": [{"type": "text", "text": f"It could not run: {error}"}], "isError": True}
        elif method != "ping":
            print(json.dumps({"jsonrpc": "2.0", "id": asked["id"], "error": {"code": -32601, "message": f"no {method}"}}), flush=True)
            continue
        print(json.dumps({"jsonrpc": "2.0", "id": asked["id"], "result": result}), flush=True)


def main():
    if sys.argv[1:] == ["--mcp"]:
        return serve()
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("board")
    p.add_argument("--files")
    p.add_argument("--mate", action="append", default=[])
    p.add_argument("--system")
    p.add_argument("--boards", type=int)
    p.add_argument("--stock", action="store_true")
    p.add_argument("--json", action="store_true")
    a = p.parse_args()
    try:
        answer = check(a.board, a.files, a.mate, a.system, a.boards, a.stock)
    except (Refused, OSError) as error:
        print(error, file=sys.stderr)
        return 2
    print(json.dumps(answer, indent=1) if a.json else text_of(answer))
    return 1 if answer["failed"] else 0


if __name__ == "__main__":
    sys.exit(main())
