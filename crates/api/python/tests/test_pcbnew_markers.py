import json
import os
import tempfile
import types
import unittest

import test_pcbnew_life  # noqa: F401
from pcbnew._markers import project_exclusions

SERIALIZED = "text_height|1000000|1000000|00000000-0000-0000-0000-000000000000|00000000-0000-0000-0000-000000000000"


class Exclusions(unittest.TestCase):
    def read(self, exclusions):
        with tempfile.TemporaryDirectory() as folder:
            with open(os.path.join(folder, "p.kicad_pro"), "w", encoding="utf-8") as handle:
                json.dump({"board": {"design_settings": {"drc_exclusions": exclusions}}}, handle)
            return project_exclusions(types.SimpleNamespace(_session=types.SimpleNamespace(filename=os.path.join(folder, "p.kicad_pcb"))))

    def test_an_exclusion_with_a_comment_reads_as_kicad_reads_it_issue59(self):
        self.assertEqual(self.read([[SERIALIZED, "checked by hand"]]), ([SERIALIZED], {SERIALIZED: "checked by hand"}))
        self.assertEqual(self.read([SERIALIZED]), ([SERIALIZED], {}))


if __name__ == "__main__":
    unittest.main()
