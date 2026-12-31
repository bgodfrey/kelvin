#!/usr/bin/env python3
"""Tests for order_check.py and order_files.py with small made-up files, without KiCad:  python3 test_order.py"""
import collections, csv, sys, tempfile, unittest, zipfile
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
import order_check as oc
import order_files as of


def layer(function, *draws):
    return ("%TF.FileFunction," + function + "*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.5*%\nD10*\n" + "\n".join(draws) + "\nM02*\n").encode()


def holes(function, *tools):
    text = f"M48\n; #@! TF.FileFunction,{function}\nMETRIC\n"
    for i, (kind, size, _) in enumerate(tools, 1):
        text += (f"; #@! TA.AperFunction,{kind},PTH,ComponentDrill\n" if kind else "") + f"T{i}C{size}\n"
    return (text + "%\n" + "".join(f"T{i}\n{points}\n" for i, (_, _, points) in enumerate(tools, 1)) + "M30\n").encode()


OUTLINE = layer("Profile,NP", "X0Y0D02*", "X9000000Y0D01*")
TOP = layer("Copper,L1,Top", "X1000000Y1000000D03*")
BOTTOM = layer("Copper,L2,Bot", "X2000000Y1000000D03*")
DRILL = holes("MixedPlating,1,2", ("Plated", "0.300", "X1.0Y1.0"), ("NonPlated", "3.200", "X5.0Y5.0"))
BOARD = {"o.gm1": OUTLINE, "t.gtl": TOP, "b.gbl": BOTTOM, "d.drl": DRILL}


def compared(sets, fresh=BOARD):
    """What the check says about these order files if the board draws the fresh ones."""

    def export(*args, ok=(0,)):
        folder = Path(args[args.index("-o") + 1])
        for name, data in fresh.items():
            (folder / name).write_bytes(data)

    with tempfile.TemporaryDirectory() as name, mock.patch.object(oc, "kicad", export), mock.patch.object(oc, "shifted_origin", lambda board: True):
        origins = set()
        return list(oc.order_drawings(Path("b.kicad_pcb"), Path(name), sets, origins)), origins


def states(findings):
    return collections.Counter(f.state for f in findings)


def said(findings, state):
    return "\n".join(f"{f.title} {' | '.join(f.detail)}" for f in findings if f.state == state)


class OrderFiles(unittest.TestCase):
    def test_the_same_files_pass(self):
        found, origins = compared({"loose files": BOARD})
        self.assertEqual((states(found), origins), ({"pass": 1}, {"page"}), found)

    def test_a_layer_that_is_empty_in_the_order_is_a_mistake(self):
        found, _ = compared({"loose files": {**BOARD, "b.gbl": layer("Copper,L2,Bot")}})
        self.assertIn("copper L2", said(found, "fail"))

    def test_a_layer_that_the_board_does_not_have_is_a_mistake(self):
        found, _ = compared({"loose files": {**BOARD, "x.g2": layer("Copper,L3,Inr", "X1Y1D03*")}})
        self.assertIn("copper L3", said(found, "fail"))

    def test_plated_and_unplated_holes_are_not_the_same(self):
        other = holes("MixedPlating,1,2", ("Plated", "0.300", "X1.0Y1.0"), ("Plated", "3.200", "X5.0Y5.0"))
        found, _ = compared({"loose files": {**BOARD, "d.drl": other}})
        self.assertIn("plated on one side only", said(found, "fail"))

    def test_holes_that_do_not_say_whether_they_are_plated_are_reported(self):
        silent = holes("MixedPlating,1,2", ("", "0.300", "X1.0Y1.0"), ("", "3.200", "X5.0Y5.0"))
        found, _ = compared({"loose files": {**BOARD, "d.drl": silent}})
        self.assertEqual(states(found), {"pass": 1, "open": 1}, found)

    def test_an_arc_that_differs_has_a_place(self):
        arc = layer("Profile,NP", "G03*", "X-1000000Y2000000D02*", "X9000000Y0I500000J0D01*")
        found, _ = compared({"loose files": {**BOARD, "o.gm1": arc}})
        self.assertIn("-1.00, 2.00", said(found, "fail"))

    def test_a_zip_and_the_loose_files_are_each_compared(self):
        wrong = {**BOARD, "t.gtl": BOTTOM.replace(b"L2,Bot", b"L1,Top")}
        for sets in ({"loose files": BOARD, "a.zip": wrong}, {"loose files": wrong, "a.zip": BOARD}):
            found, _ = compared(sets)
            self.assertEqual(states(found), {"pass": 1, "fail": 1}, found)

    def test_sets_are_made_by_zip_and_folder_and_unread_files_are_named(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            (folder / "a").mkdir()
            (folder / "b").mkdir()
            for f in ("a/t.gtl", "b/d.drl", "parts.xlsx", "bad.zip"):
                (folder / f).write_bytes(b"x")
            with zipfile.ZipFile(folder / "good.zip", "w") as z:
                z.writestr("in/t.gtl", b"y")
            sets, unread = oc.order_sets(folder)
            self.assertEqual({k: sorted(v) for k, v in sets.items() if v}, {"loose files": ["d.drl", "t.gtl"], "good.zip": ["t.gtl"]})
            self.assertEqual([u.partition(":")[0] for u in sorted(unread)], ["bad.zip", "parts.xlsx"])
            (folder / "b/t.gtl").write_bytes(b"z")
            self.assertEqual(len([s for s in oc.order_sets(folder)[0].values() if s]), 3)

    def test_gerbers_and_placement_need_one_origin(self):
        for one, other, bad in (("page", "page", 0), ("drill origin", "drill origin", 0), ("page", "drill origin", 1), ("drill origin", "page", 1)):
            found = list(oc.one_origin({one.split()[0], f"placement on the {other}"}))
            self.assertEqual(len(found), bad, (one, other))


PART = {"DNP": "", "EXCLUDE_FROM_BOM": "", "MPN": "RC0402", "LCSC": "C1", "Numbers": {"C1"}}
PLACED = {"R1": (1.0, 2.0, "top", 0.0, "0402"), "R2": (3.0, 2.0, "top", 0.0, "0402")}


def bom(*rows):
    return [{**dict.fromkeys(oc.COLUMNS, ""), **row} for row in rows]


class Tables(unittest.TestCase):
    def placement(self, *rows, lists=()):
        return list(oc.one_placement("p.csv", bom(*rows), lists, {}, PLACED, PLACED, set(PLACED), set(), set()))

    R1 = {"refs": "R1", "x": "1.0mm", "y": "2.0mm", "side": "Top", "turn": "0"}
    R2 = {"refs": "R2", "x": "3.0mm", "y": "2.0mm", "side": "Top", "turn": "0"}

    def test_a_part_placed_twice_or_not_at_all_is_a_mistake(self):
        self.assertEqual(said(self.placement(self.R1, self.R2), "fail"), "")
        self.assertIn("R1 is placed more than once", said(self.placement(self.R1, {**self.R1, "x": "9"}, self.R2), "fail"))
        self.assertIn("not placed: R2", said(self.placement(self.R1), "fail"))

    def listed(self, row, part=PART, ask=False):
        return list(oc.one_list("b.csv", bom(row), {"R1": part}, {"R1": PLACED["R1"]}, {"R1"}, set(), ask))

    def test_part_numbers_are_compared_or_said_not_to_be(self):
        self.assertEqual(states(self.listed({"refs": "R1", "lcsc": "C1"})), {"pass": 1})
        self.assertIn("C2 in the parts list, C1 in the schematic", said(self.listed({"refs": "R1", "lcsc": "C2"}), "fail"))
        found = self.listed({"refs": "R1", "lcsc": "C2", "mpn": "RC0402"}, {**PART, "LCSC": "", "Numbers": set()})
        self.assertIn("not compared", said(found, "warn"))
        self.assertNotIn("numbers", said(found, "pass"))
        self.assertIn("more than one fab part", said(self.listed({"refs": "R1", "lcsc": "C1"}, {**PART, "Numbers": {"C1", "C2"}}), "fail"))

    def test_every_table_is_read(self):
        one, two = b"Designator,LCSC\nR1,C1\n", b"Designator,LCSC\nR1,C2\n"
        self.assertEqual(len(oc.order_tables({"a": {"1.csv": one, "2.csv": two, "3.csv": one}})[0]), 2)
        self.assertEqual([len(rows) for _, rows in oc.order_tables({"a": {"1.csv": one, "2.csv": b"Designator,LCSC\nR2,C2\n"}})[0]], [2])
        self.assertEqual(oc.order_tables({"a": {"other.csv": b"a,b\n1,2\n"}})[2], ["other.csv"])


class Supplies(unittest.TestCase):
    def test_a_supply_without_a_voltage_is_still_a_supply(self):
        for a, b, same in (("/VBAT", "/VBAT", True), ("/VBAT", "GND", False), ("VIN", "/SDA", False), ("VSYS", "+3V3", None), ("VBAT", "VIN", None), ("+3V3", "+5V", False), ("+3V3", "/P3V3", True), ("/VIN_SENSE", "/ADC1", True), ("VSYNC", "HSYNC", True)):
            self.assertIs(oc.pins_agree(a, b), same, (a, b))

    def test_only_a_full_check_is_ready(self):
        row = lambda state, title="x": oc.Finding("c", state, title)._asdict()
        self.assertTrue(oc.judged([row("pass"), row("open", oc.NO_MATE), row("open", oc.NO_STOCK)])["ready"])
        self.assertTrue(oc.judged([row("pass"), row("open")])["verdict"].startswith("NOT SURE"))
        self.assertFalse(oc.judged([row("pass"), row("open")])["ready"])
        self.assertFalse(oc.judged([row("fail")])["ready"])


def pad(ref, pin, x, y):
    return f"%TO.P,{ref},{pin}*%\nX{x}Y{y}D03*\n%TD*%"


class LikeEarlier(unittest.TestCase):
    ROW = {"Comment": "100nF", "Designator": "C1,C2", "Footprint": "0402", "LCSC Part #": "", "Manufacturer Part Number": "", "Quantity": 2}

    def number(self, old, **new):
        row = {**self.ROW, **new}
        of.same_number(row, {ref: bom({"lcsc": "C7", **old})[0] for ref in ("C1", "C2")}, "Capacitor_SMD:C_0402")
        return row["LCSC Part #"]

    def test_an_earlier_number_is_taken_only_for_the_same_part(self):
        self.assertEqual(self.number({"value": "100nF", "footprint": "C_0402"}), "C7")
        self.assertEqual(self.number({"value": "10nF", "footprint": "C_0402"}), "")
        self.assertEqual(self.number({"value": "100nF", "footprint": "C_0603"}), "")
        self.assertEqual(self.number({"mpn": "CL-05"}, **{"Manufacturer Part Number": "CL05"}), "C7")
        self.assertEqual(self.number({"mpn": "CL06", "value": "100nF", "footprint": "C_0402"}, **{"Manufacturer Part Number": "CL05"}), "")

    def test_an_earlier_place_is_taken_only_for_a_part_that_did_not_move(self):
        old = {"t.gtl": layer("Copper,L1,Top", pad("U1", 1, 1000000, 0), pad("U2", 1, 5000000, 0), pad("U2", 2, 6000000, 0))}
        new = layer("Copper,L1,Top", pad("U1", 1, 1000001, 0), pad("U2", 2, 5000000, 0), pad("U2", 1, 6000000, 0))
        places = {ref: bom({"x": x, "y": "0", "turn": "90", "side": "Top"})[0] for ref, x in (("U1", "1.0"), ("U2", "5.5"), ("U3", "8"))}
        with tempfile.TemporaryDirectory() as name:
            with mock.patch.object(of.oc, "kicad", lambda *a, **k: (Path(name) / "copper/t.gtl").write_bytes(new)):
                moved = of.moved_parts(Path("b.kicad_pcb"), Path(name), old, places)
            self.assertEqual(sorted(moved), ["U2", "U3"])
            table = Path(name) / "cpl.csv"
            table.write_text("Designator,Mid X,Mid Y,Layer,Rotation\nU1,1,0,Top,0\nU2,5.5,0,Top,0\nU3,8,0,Top,0\n")
            taken, left = of.same_places(table, places, moved)
            self.assertEqual(([t[:2] for t in taken], [t[:2] for t in left]), (["U1"], ["U2", "U3"]))
            self.assertEqual([r["Rotation"] for r in csv.DictReader(table.read_text().splitlines())], ["90", "0", "0"])

    def test_what_kelvin_finds_wrong_for_the_fab_counts(self):
        report = {"checks": [{"level": "fail", "title": "Board outline", "detail": "open"}, {"level": "fail", "title": "Reference designators", "detail": "R?"}, {"level": "fail", "title": "Silkscreen text size", "detail": "0.9 mm"}, {"level": "warn", "title": "x", "detail": ""}]}
        self.assertEqual([[f["state"] for f in of.fab_report(report, boards)] for boards in (0, 5)], [["fail", "warn"], ["fail", "fail", "warn"]])


if __name__ == "__main__":
    unittest.main()
