#!/usr/bin/env python3
"""Tests for server.py without KiCad:  python3 test_server.py"""
import json, sys, tempfile, unittest
from pathlib import Path

sys.dont_write_bytecode = True
import server


def answered(accept=False, **more):
    state = {"state": "done", "board": "/b.kicad_pcb", "routed": "r", "base": "b", "changes": {"tracks": 3}, "pours": {"added": [], "removed": []}, "new_errors": {}, **more}
    with tempfile.TemporaryDirectory() as name:
        (Path(name) / "state.json").write_text(json.dumps(state))
        (Path(name) / "ask.json").write_text("{}")
        return server.answer(Path(name), accept)


class Answer(unittest.TestCase):
    def test_a_result_that_opens_connections_needs_the_person(self):
        opened = {"open_connections": {"before": 2, "after": 3}}
        self.assertIn("more open connections than before (3 instead of 2)", answered(**opened)["next"])
        self.assertNotIn("apply", answered(**opened))
        self.assertIn("apply", answered(accept=True, **opened))

    def test_more_open_connections_than_the_check_counts_are_counted_apart(self):
        check = lambda count: {"unconnected_items": [None] * count}
        counts = {"base": 600, "final": 640}
        self.assertEqual(server.open_connections(check(499), check(499), counts.get), {"before": 600, "after": 640})
        self.assertEqual(server.open_connections(check(7), check(5), counts.get), {"before": 7, "after": 5})

    def test_a_clean_result_comes_with_its_call(self):
        self.assertIn("apply", answered(open_connections={"before": 3, "after": 3}))


if __name__ == "__main__":
    unittest.main()
