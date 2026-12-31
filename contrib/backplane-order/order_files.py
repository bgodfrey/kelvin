#!/usr/bin/env python3
"""Everything for ordering one board from JLCPCB with your own account: the files, the settings to choose, and the check of both.

  order_files.py BOARD.kicad_pcb [--out FOLDER] [--boards N] [--assemble N] [--hand-soldered-too] [--find-parts]
                 [--like EARLIER_FOLDER] [--open] [--json]

Writes a new folder, by default mfg/<date>-<board>, and never into one that exists. ORDER.md in it says what to upload and what to choose.
Nothing is uploaded or ordered: that and paying are done by a person on the fab's page. --find-parts looks up the fab's number for parts that
only have a maker's number, and the stock; it sends the part numbers, and nothing else, to the parts service. --like takes the fab's
numbers, the angles and the small shifts of an earlier order of this board, which somebody has already compared with the fab's preview, for
the parts that are the same and have not moved since.
--open shows the fab's quote page in the browser if the check found nothing wrong. Exit code 0: ready, 1: something to fix first, 2: it could not run.

The settings are those of order_check.py (ORDER_KICAD_CLI has to be Kelvin's).
"""
import argparse, csv, json, re, sys, tempfile, time, webbrowser
from pathlib import Path

import order_check as oc

QUOTE = "https://cart.jlcpcb.com/quote"
CHOOSE = "**you decide**"
ASSEMBLY = ("Assembly files", "Reference designators", "Part numbers")


def number(text):
    return float(re.match(r"[\d.]+", str(text))[0])


def short(value):
    return f"{value:.4f}".rstrip("0").rstrip(".")


# ---- what the board says ---------------------------------------------------------------------------------------------------------------


def facts(board, tmp):
    oc.kicad("pcb", "export", "stats", "--format", "json", "-o", tmp / "stats.json", board)
    stats, text = oc.report(tmp / "stats.json"), board.read_text(encoding="utf-8")
    setup = re.search(r"^\t\(setup\n.*?^\t\)", text, re.M | re.S)
    setup = setup[0] if setup else ""
    layers = []
    for name, body in re.findall(r'\(layer "([^"]+)"((?:[^()]|\([^()]*\))*)\)', setup):
        values = dict(re.findall(r'\((type|thickness|material|color|epsilon_r) "?([^")]*)"?[^)]*\)', body))
        if values.get("type") in ("copper", "prepreg", "core"):
            layers.append({"name": name, "kind": values["type"], "mm": float(values.get("thickness") or 0), "material": values.get("material", ""), "er": values.get("epsilon_r", "")})
        elif name == "F.Mask":
            layers.append({"name": name, "kind": "mask", "mm": 0, "material": values.get("color", ""), "er": ""})
    said = lambda key: (re.search(rf'\({key} "?([^")]+)"?\)', setup) or ["", ""])[1]
    copper = re.findall(r'^\s*\(\d+ "([^"]+\.Cu)" ', text[:20000], re.M)
    order = ["F.Cu", *sorted((n for n in copper if n.startswith("In")), key=lambda n: int(n[2:-3])), "B.Cu"]
    vias = {}
    for kind, hole, start, end, pad in via_rows(text):
        kept = vias.setdefault((kind or "through", order.index(start), order.index(end)), [hole, pad, 0])
        vias[kind or "through", order.index(start), order.index(end)] = [min(kept[0], hole), min(kept[1], pad), kept[2] + 1]
    return {"stats": stats, "stack": [layer for layer in layers if layer["kind"] != "mask"], "mask": next((layer["material"] for layer in layers if layer["kind"] == "mask"), ""),
            "finish": said("copper_finish"), "impedance": said("dielectric_constraints") == "yes", "layers": order, "vias": vias}


def via_rows(text):
    for block in re.finditer(r"^\t\(via(?: (blind|buried|micro))?\n(.*?)^\t\)", text, re.M | re.S):
        size, drill, span = (re.search(p, block[2]) for p in (r"\(size ([\d.]+)", r"\(drill ([\d.]+)", r'\(layers "([^"]+)" "([^"]+)"'))
        if size and drill and span:
            yield block[1], float(drill[1]), span[1], span[2], float(size[1])


def build_up(vias, count):
    """How many laser layers there are on each side of the core."""
    laser = [(start, end) for kind, start, end in vias if kind == "micro"]
    top = max((max(s, e) for s, e in laser if max(s, e) <= count // 2), default=0)
    bottom = max((count - 1 - min(s, e) for s, e in laser if min(s, e) >= count // 2), default=0)
    return top, bottom


def weight(mm):
    ounces = min((0.5, 1, 2), key=lambda o: abs(o * 0.0348 - mm))
    return (f"{ounces:g} oz", True) if abs(ounces * 0.0348 - mm) < 0.004 else (f"{short(mm)} mm, about {mm / 0.0348:.1f} oz: not a usual weight", False)


def published(stack):
    """The fab's own stackups that are this one, layer by layer, and all it has for this many layers."""
    if not oc.FAB or not stack:
        return [], 0
    offered = [s for s in json.loads(Path(oc.FAB).read_text()).get("stackups", []) if s["layers"] == sum(layer["kind"] == "copper" for layer in stack)]
    alike = lambda s: len(s["seq"]) == len(stack) and all((a["type"] == "copper") == (b["kind"] == "copper") and abs(a["thickness_mm"] - b["mm"]) <= max(0.003, 0.03 * b["mm"]) for a, b in zip(s["seq"], stack))
    return [s["id"] for s in offered if alike(s)], len(offered)


# ---- the parts list --------------------------------------------------------------------------------------------------------------------


def parts_table(board, tmp, path, find, known):
    """Puts the fab's number and the maker's into their own columns; Kelvin writes whichever there is into the fab's."""
    parts, rows, asked, choices = oc.schematic_parts(board, tmp), [], [], {}
    for row in csv.DictReader(open(path, encoding="utf-8-sig")):
        refs = oc.split_refs(row["Designator"])
        part, given = parts.get(refs[0], {}), row["LCSC Part #"].strip()
        numbers = [n for n in (part.get("LCSC", "").upper(), given.upper()) if oc.FAB_NUMBER.fullmatch(n)]
        maker = part.get("MPN", "") or ("" if oc.FAB_NUMBER.fullmatch(given.upper()) else given)
        rows.append({"Comment": row["Comment"], "Designator": ",".join(refs), "Footprint": row["Footprint"], "LCSC Part #": numbers[0] if numbers else "", "Manufacturer Part Number": maker, "Quantity": len(refs)})
        if not numbers:
            same_number(rows[-1], known, part.get("Footprint", ""))
        asked += [(rows[-1], oc.plain(part.get("Manufacturer", "")))] if maker and not rows[-1]["LCSC Part #"] else []
    if find:
        for i in range(0, len(asked), 50):
            some = asked[i:i + 50]
            answers = oc.service(oc.PARTS_URL, "jlc_get_parts", {"parts": [{"mpn": row["Manufacturer Part Number"]} for row, _ in some]})["results"]
            for (row, maker), answer in zip(some, answers):
                offers = oc.listings(answer, row["Manufacturer Part Number"])
                makers = lambda offer: oc.plain(offer.get("manufacturer") or "")
                right = [o for o in offers if maker and makers(o) and (maker in makers(o) or makers(o) in maker)]
                if right or not maker and len({makers(o) for o in offers}) == 1:
                    row["LCSC Part #"] = (right or offers)[0]["lcsc"]
                elif offers:
                    choices[row["Designator"]] = ", ".join(f"{o['lcsc']} from {o.get('manufacturer') or 'an unnamed maker'} ({o.get('stock') or 0} in stock)" for o in offers[:4])
    with open(path, "w", encoding="utf-8", newline="") as out:
        table = csv.DictWriter(out, list(rows[0]) if rows else ["Comment", "Designator", "Footprint", "LCSC Part #"])
        table.writeheader()
        table.writerows(rows)
    return rows, choices


def earlier(folder):
    """The parts list and the places of an earlier order, by part, and its copper files. A part with two different entries is left out."""
    sets, _ = oc.order_sets(folder)
    lists, tables, _ = oc.order_tables(sets)
    copper = next((some for some in ({n: d for n, d in files.items() if b"TF.FileFunction,Copper" in d[:3000]} for files in sets.values()) if some), {})
    return by_part(lists, ("lcsc", "mpn", "value", "footprint")), by_part(tables, ("x", "y", "turn", "side")), copper


def by_part(tables, keys):
    out, unclear = {}, set()
    for row in (row for _, rows in tables for row in rows):
        for ref in oc.split_refs(row["refs"]):
            if [out.setdefault(ref, row)[k] for k in keys] != [row[k] for k in keys]:
                unclear.add(ref)
    return {ref: row for ref, row in out.items() if ref not in unclear}


def same_number(row, numbers, footprint):
    """The fab's number of the earlier order, if all parts of the line had the same one there and are still the same part: the same maker's
    number, or without one the same value and footprint."""
    old, maker = [numbers.get(ref) for ref in row["Designator"].split(",")], oc.plain(row["Manufacturer Part Number"])
    if not all(old):
        return
    prints = {p.rsplit(":", 1)[-1] for p in (row["Footprint"], footprint)} - {""}
    alike = lambda o: oc.plain(oc.numbers_of(o)[1]) == maker if maker else o["value"] == row["Comment"] != "" and o["footprint"].rsplit(":", 1)[-1] in prints
    if len(found := {oc.numbers_of(o)[0] for o in old}) == 1 and all(map(alike, old)):
        row["LCSC Part #"] = found.pop()


def pads(files):
    """Where the pads of each part are in copper files, from their pin attributes: by part the layer, the pin and the points drawn, in micrometres."""
    out = {}
    for data in files.values():
        text, pin, x, y = data.decode(errors="replace"), None, 0, 0
        layer, digits, inch = ",".join(oc.layer_key(oc.purpose(text))), re.search(r"%FSLAX\d(\d)", text), "%MOIN" in text
        scale = (25400 if inch else 1000) / 10 ** int(digits[1] if digits else 6)
        for attribute, ended, px, py, draws in re.findall(r"%T(?:O\.P,([^*%]*)|D(\.P)?)\*%|(?:X(-?\d+))?(?:Y(-?\d+))?(?:I-?\d+)?(?:J-?\d+)?D0([123])\*", text):
            if draws:
                x, y = int(px) * scale if px else x, int(py) * scale if py else y
                if pin:
                    out.setdefault(pin[0], []).append((layer, *pin[1:], x, y))
            else:
                pin = tuple(attribute.split(",")[:2]) if attribute else None
    return {ref: sorted(points) for ref, points in out.items()}


def moved_parts(board, tmp, copper, places):
    """Which parts are not where they were in the earlier order, and why: their pads are compared, so a part that was moved or turned shows."""
    old, new = pads(copper), {}
    if old:
        plot, _ = oc.same_settings(copper)
        (tmp / "copper").mkdir()
        oc.kicad("pcb", "export", "gerbers", *plot, "-o", f"{tmp / 'copper'}/", board)
        new = pads({f.name: data for f in (tmp / "copper").iterdir() if b"TF.FileFunction,Copper" in (data := f.read_bytes())[:3000]})
    alike = lambda a, b: len(a) == len(b) and all(p[:-2] == q[:-2] and abs(p[-2] - q[-2]) <= 2 and abs(p[-1] - q[-1]) <= 2 for p, q in zip(a, b))
    return {ref: "its pads are not in the earlier Gerbers, so nobody can tell whether it moved" if ref not in old or ref not in new else "it was moved, turned or changed since"
            for ref in places if ref not in old or ref not in new or not alike(old[ref], new[ref])}


def same_places(path, places, moved):
    """The parts an earlier order has at another angle or a little beside. With moved, the parts that are not in it get what they had there.
    Answers which were taken over and which were not."""
    with open(path, encoding="utf-8-sig") as text:
        rows = list(csv.DictReader(text))
    taken, left = [], []
    for row in rows:
        old = places.get(row["Designator"])
        if not old or old["side"].lower()[:1] != row["Layer"].lower()[:1]:
            continue
        x, y, turn = (oc.number(v) for v in (old["x"], old["y"], old["turn"]))
        far, why = ((x - float(row["Mid X"])) ** 2 + (y - float(row["Mid Y"])) ** 2) ** 0.5, (moved or {}).get(row["Designator"])
        if not (far > 0.02 or (turn - float(row["Rotation"])) % 360):
            continue
        line = f"{row['Designator']}: {float(row['Rotation']):g} degrees here, {turn % 360:g} there" + (f", {far:.2f} mm beside" if far > 0.02 else "")
        if moved is None or why or not far <= 3 or turn != turn:
            if moved is not None or far <= 3:
                left.append(line + (f" ({why or 'too far for a small shift'})" if moved is not None else ""))
            continue
        taken.append(line)
        row.update({"Mid X": short(x), "Mid Y": short(y), "Rotation": f"{turn % 360:g}"})
    if taken:
        with open(path, "w", encoding="utf-8", newline="") as out:
            table = csv.DictWriter(out, list(rows[0]))
            table.writeheader()
            table.writerows(rows)
    return taken, left


# ---- the settings ----------------------------------------------------------------------------------------------------------------------


def settings(found, part, boards):
    """The choices on the quote form as (setting, value, why), and what to write to the fab."""
    stats, vias, count = found["stats"], found["vias"], len(found["layers"])
    options, laser = part.get("options") or {}, [v for (kind, _, _), v in vias.items() if kind == "micro"]
    inner = [(s, e, v) for (kind, s, e), v in vias.items() if kind in ("blind", "buried")]
    top, bottom = build_up(vias, count)
    rows, remarks = [], []
    add = lambda name, value, why="": rows.append((name, value, why))
    if laser:
        add("Type", f"**FR-4, HDI, {max(top, bottom)}-step ({top}+{count - top - bottom}+{bottom})**", f"{sum(v[2] for v in laser)} laser vias")
    else:
        add("Type", "**FR-4**" + (", with blind or buried vias" if inner else ""), "the form may not offer blind vias without HDI: ask the fab" if inner else "")
    add("Layers", f"**{count}**")
    add("Size", f"**{short(number(stats['board']['width']))} x {short(number(stats['board']['height']))} mm**", "from the outline")
    add("Quantity", f"**{boards}**")
    thickness = number(stats["board"]["board_thickness"])
    add("Thickness", f"**{options.get('thickness_mm') or round(thickness, 1):g} mm**", f"the layers add up to {short(thickness)} mm")
    color = found["mask"] or options.get("color")
    add("Color", f"**{color.lower()}**" if color else CHOOSE, "" if color else "the design does not say")
    drawn = found["finish"] if found["finish"] not in ("", "None") else ""
    wanted = {"enig": "ENIG", "hasl": "HASL with lead", "hasl_lead_free": "HASL, lead-free", "osp": "OSP"}.get(options.get("finish"), "")
    clash = drawn and wanted and oc.plain(drawn)[:4] != oc.plain(wanted)[:4]
    add("Surface finish", f"**{drawn or wanted}**" if (drawn or wanted) and not clash else CHOOSE, f"the board says {drawn}, the fab file {wanted}" if clash else "from the fab file" if wanted and not drawn else "" if drawn else "the design does not say")
    stack = found["stack"]
    copper = [layer["mm"] for layer in stack if layer["kind"] == "copper"]
    if copper:
        add("Outer copper", f"**{weight(copper[0])[0]}**")
        for mm in sorted(set(copper[1:-1])):
            text, usual = weight(mm)
            add("Inner copper", f"**{text}**", "" if usual else "choose the nearest one the form offers and write the wanted thickness in the remarks")
        if any(not weight(mm)[1] for mm in copper):
            remarks.append("The copper thickness wanted for each layer is in the layer stack.")
    same, offered = published(stack)
    if count > 2:
        if same:
            add("Layer stackup", f"**{same[0]}**", "the design's layer stack is this one" + (f"; the same layers: {', '.join(same[1:])}" if same[1:] else ""))
        elif stack:
            add("Layer stackup", "**your own, see the table below**", f"none of the {offered} stackups in the fab profile is the same" if offered else "the fab profile has none for this many layers")
            remarks.append("Please use the layer stack in the table we send, or name your nearest one before production.")
        else:
            add("Layer stackup", CHOOSE, "the board has no layer stack (Board Setup > Physical Stackup), so the fab's usual one would be used")
    add("Impedance control", "**Yes**" if found["impedance"] else "No", "the layer stack asks for it. Give the wanted ohms and the track widths in the remarks" if found["impedance"] else "the board does not ask for it")
    named = {"through": "through", "blind": "blind", "buried": "buried", "micro": "laser"}
    small = {}
    for (kind, _, _), (hole, pad, _) in vias.items():
        old = small.get(kind, (hole, pad))
        small[kind] = min(old[0], hole), min(old[1], pad)
    if small:
        add("Smallest vias (hole/pad)", "**" + ", ".join(f"{named[k]} {short(h)}/{short(p)} mm" for k, (h, p) in small.items()) + "**")
    add("Smallest track and gap", f"**{short(number(stats['board']['min_track_width']))} / {short(number(stats['board']['min_track_clearance']))} mm**")
    if stats["pads"]["castellated"]:
        add("Castellated holes", "**Yes**", oc.count(stats["pads"]["castellated"], "pad"))
    if laser:
        spans = ", ".join(f"L{s + 1}-L{e + 1}" for (kind, s, e) in sorted(vias) if kind == "micro")
        remarks.append(f"HDI {top}+{count - top - bottom}+{bottom}, laser vias {spans}: please copper-fill them and plate them flat where they are stacked or in a pad.")
    if inner:
        remarks.append("Buried and blind vias: " + ", ".join(f"L{s + 1}-L{e + 1} ({short(v[0])} mm hole)" for s, e, v in sorted(inner)) + ". Please fill and cap them where a laser via or a pad is on top.")
    add("Confirm production file", "**Yes**", "you see the fab's changes before it starts")
    return rows, remarks


def in_pads(report):
    """How many vias are inside pads, as Kelvin counted them."""
    text = json.dumps(report.get("checks", []))
    found = re.search(r"(\d+) vias are inside pads", text)
    return int(found[1]) if found else 0


def fab_report(report, assemble):
    """What Kelvin's own check for the fab found wrong while it wrote the files. Small print is made all the same, only hard to read."""
    return [oc.Finding("fab files", "warn" if c["title"].startswith("Silkscreen") else "fail", f"{c['title']}: {c['detail']}")._asdict() for c in report.get("checks", []) if c["level"] == "fail" and (assemble or c["title"] not in ASSEMBLY)]


def sheet(board, found, rows, remarks, parts, choices, angles, sides, assemble, names, verdict):
    lines = [f"# Ordering {board.stem}", "", f"Made on {time.strftime('%Y-%m-%d %H:%M')} from the saved `{board.name}`. Nothing has been uploaded or ordered.", "", f"**Check: {verdict}**", "", "## What to do", ""]
    steps = [f"Open <{QUOTE}> and sign in with your account.", f"Upload `{names['zip']}` and look at the picture of the board.", "Choose the settings below. The form changes now and then: where a name differs, the value counts."]
    if assemble:
        steps += [f"Turn on assembly and choose {sides}, {assemble} of the boards.", f"Upload `{names['bom']}` as the parts list and `{names['cpl']}` as the placement file.",
                  "In the placement preview, compare pin 1 and the direction of each part with the board. The angles come from a table and can be wrong."]
    steps += ["Check quantity, price, delivery address and customs, then order and pay yourself."]
    lines += [f"{i}. {step}" for i, step in enumerate(steps, 1)]
    lines += ["", "## Settings", "", "| Setting | Choose | Why |", "|---|---|---|"] + [f"| {a} | {b} | {c} |" for a, b, c in rows]
    if remarks:
        lines += ["", "## Text for the remarks", ""] + [f"> {r}" for r in remarks]
    if found["stack"]:
        lines += ["", "## Layer stack", "", "| Layer | Material | Thickness (mm) |", "|---|---|---|"]
        lines += [f"| {layer['name'] if layer['kind'] == 'copper' else layer['kind']} | {layer['material']} | {short(layer['mm'])} |" for layer in found["stack"]]
    if angles and assemble:
        lines += ["", "## Angles"]
        for title, some in angles:
            lines += ["", title, ""] + [f"- {line}" for line in some]
    if blank := [r for r in parts if not r["LCSC Part #"]] if assemble else []:
        lines += ["", "## Parts without the fab's number", "", "Choose these by hand on the parts page, or leave them out and solder them yourself.", ""]
        lines += [f"- {r['Designator']}: {r['Manufacturer Part Number'] or 'no part number'} ({r['Comment']})" + (f". Not clear which maker's: {choices[r['Designator']]}" if r["Designator"] in choices else "") for r in blank]
    return "\n".join(lines) + "\n"


# ---- the whole step --------------------------------------------------------------------------------------------------------------------


def new_folder(board, out):
    if out:
        folder = Path(out).resolve()
    else:
        ups = list(board.parents)[:4]
        folder = next((up / "mfg" for up in ups if (up / "mfg").is_dir()), board.parent / "mfg") / f"{time.strftime('%Y%m%d-%H%M')}-{board.stem}"
    if folder.exists():
        raise oc.Refused(f"{folder} exists already; give another --out")
    return folder


def prepare(board, out=None, boards=None, assemble=None, hand_soldered=False, find=False, like=None):
    board = Path(board).resolve()
    if board.suffix != ".kicad_pcb" or not board.exists():
        raise oc.Refused(f"{board} is not a board file")
    if like and not Path(like).is_dir():
        raise oc.Refused(f"{like} is not a folder")
    before = Path(like).resolve() if like else oc.newest_files(board)
    numbers, places, copper = earlier(before) if before else ({}, {}, {})
    folder, part = new_folder(board, out), oc.fab_part(board)
    boards = boards or part.get("qty") or 5
    assemble = part.get("assemble", 0) if assemble is None else assemble
    if assemble > boards:
        raise oc.Refused(f"{assemble} assembled boards, but only {boards} ordered")
    folder.mkdir(parents=True)
    oc.kicad("pcb", "fab", board, "--preset", "jlcpcb", "-o", folder, "--no-refill", *([] if hand_soldered else ["--smd-only"]), ok=(0, 5))
    report_file = next(folder.glob("*-report.json"))
    report = oc.report(report_file)
    names = {"zip": report["zip"], "bom": report["bom"], "cpl": report["placements"]}
    for extra in (report["order"], report["fabrication"], report_file.name):
        (folder / extra).unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(prefix="order-files-") as name:
        found = facts(board, Path(name))
        parts, choices = parts_table(board, Path(name), folder / names["bom"], find and assemble, numbers if like else {})
        moved = moved_parts(board, Path(name), copper, places) if like and assemble else {}
    rows, remarks = settings(found, part, boards)
    if filled := in_pads(report):
        rows.insert(-1, ("Via covering", "**Epoxy filled and capped**", f"{oc.count(filled, 'via')} inside pads: solder would run down an open one"))
    taken, left = same_places(folder / names["cpl"], places, moved if like else None)
    angles = [(f"Taken over from the earlier order in {before.name}:", taken)] if taken else []
    if left and like:
        angles.append((f"**Look at these in the fab's preview.** The earlier order in {before.name} has them differently, but that was not taken over:", left))
    elif left:
        angles.append((f"The earlier order in {before.name} has these parts differently. If they were set right in the fab's preview then, make these files again with `--like` and that folder:", left))
    used = {p["side"].lower() for p in oc.table((folder / names["cpl"]).read_bytes())}
    sides = "both sides (Standard assembly)" if len(used) > 1 else f"the {next(iter(used), 'top')} side"
    if not assemble:
        for table in (names["bom"], names["cpl"]):
            (folder / table).unlink()
    answer = oc.check(board, folder, boards=assemble or boards, ask_stock=bool(find and assemble))
    if not assemble:
        answer["findings"] = [f for f in answer["findings"] if f["check"] not in ("parts list", "placement", "stock")]
    answer.update(oc.judged(fab_report(report, assemble) + answer["findings"]))
    (folder / "ORDER.md").write_text(sheet(board, found, rows, remarks, parts, choices, angles, sides, assemble, names, f"{answer['verdict']}. See CHECK.txt"), encoding="utf-8")
    answer.update(files=str(folder))
    (folder / "CHECK.txt").write_text(oc.text_of(answer) + "\n", encoding="utf-8")
    decide = [f"{a}: {c}" for a, b, c in rows if b == CHOOSE]
    return {"folder": str(folder), "ready": answer["ready"], "quote_page": QUOTE, "settings": [{"setting": a, "choose": b.strip("*"), "why": c} for a, b, c in rows], "decide": decide,
            "angles": [{"title": title.replace("*", ""), "parts": some} for title, some in angles] if assemble else [], "without_fab_number": [r["Designator"] for r in parts if not r["LCSC Part #"]] if assemble else [], "check": answer}


def text_of(answer):
    lines = [f"Files: {answer['folder']}", f"Read ORDER.md there. The quote page: {answer['quote_page']}", "Nothing was uploaded or ordered; a person does that.", ""]
    lines += [f"{s['setting']}: {s['choose']}" + (f" ({s['why']})" if s["why"] else "") for s in answer["settings"]]
    if answer["without_fab_number"]:
        lines += ["", f"Parts lines without the fab's number: {len(answer['without_fab_number'])}"]
    for angles in answer["angles"]:
        lines += ["", angles["title"]] + [f"  - {line}" for line in angles["parts"]]
    return "\n".join([*lines, "", oc.text_of(answer["check"])])


TOOL = {
    "name": "order_files",
    "description": "Make everything for ordering a board from JLCPCB with the person's own account, in a new folder in mfg/: the Gerber zip, parts list and placement file, ORDER.md with the settings to choose on the quote form (layers, stackup, "
    "finish, vias, impedance) and the steps, and the result of order_check. Uploads nothing and orders nothing: give the person the folder and the quote page, never fill in the form or order for them. Use it only when they want to order with "
    "their own account; Backplane's Buy it is another way, without layer stack and impedance settings.",
    "inputSchema": {
        "type": "object",
        "properties": {
            "board": {"type": "string", "description": "Absolute path of the saved .kicad_pcb"},
            "out": {"type": "string", "description": "A folder that does not exist yet. Default: mfg/<date>-<board>"},
            "boards": {"type": "integer", "minimum": 1, "description": "How many boards (default: the fab file, else 5)"},
            "assemble": {"type": "integer", "minimum": 0, "description": "How many of them the fab assembles, 0 for bare boards"},
            "hand_soldered_too": {"type": "boolean", "description": "Also list through-hole parts for assembly"},
            "like": {"type": "string", "description": "Folder of an earlier order of this board: take over its part numbers, angles and small shifts, for the parts that are the same and have not moved. Only if they were compared with the fab's preview, ask the person"},
            "find_parts": {"type": "boolean", "description": "Look up the fab's part numbers and stock. Sends only part numbers to the parts service"},
        },
        "required": ["board"],
    },
}


def call(a):
    return text_of(prepare(a["board"], a.get("out"), a.get("boards"), a.get("assemble"), bool(a.get("hand_soldered_too")), bool(a.get("find_parts")), a.get("like")))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("board")
    p.add_argument("--out")
    p.add_argument("--boards", type=int)
    p.add_argument("--assemble", type=int)
    p.add_argument("--hand-soldered-too", action="store_true")
    p.add_argument("--find-parts", action="store_true")
    p.add_argument("--like")
    p.add_argument("--open", action="store_true")
    p.add_argument("--json", action="store_true")
    a = p.parse_args()
    try:
        answer = prepare(a.board, a.out, a.boards, a.assemble, a.hand_soldered_too, a.find_parts, a.like)
    except (oc.Refused, OSError) as error:
        print(error, file=sys.stderr)
        return 2
    print(json.dumps(answer, indent=1) if a.json else text_of(answer))
    if a.open and answer["ready"]:
        webbrowser.open(QUOTE)
    return 0 if answer["ready"] else 1


if __name__ == "__main__":
    sys.exit(main())
