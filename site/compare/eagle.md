# Kelvin vs Autodesk EAGLE

Kelvin imports EAGLE XML boards (`.brd`) and schematics (`.sch`) for free. You can keep working offline and save the next revision as KiCad 10 files.

Autodesk [ended EAGLE access on 7 June 2026](https://www.autodesk.com/products/fusion-360/blog/eagle-to-autodesk-fusion-transition/). If the team has already moved its designs into Fusion, work there to keep sharing revisions with them. Choose Kelvin when you have the EAGLE source files and want a local PCB editor.

## Is this an EAGLE board?

Open a copy in a text viewer. EAGLE XML has an `<eagle` element near the beginning. You may also see a version and an `eagle.dtd` reference. A binary `.brd` could be an older EAGLE file or a [Cadence Allegro board](/compare/allegro/). Confirm the original application before choosing an importer.

| Reusing a design | Autodesk Fusion | Kelvin |
| --- | --- | --- |
| Start with | The EAGLE project you want to continue in Fusion. | The matching XML board and schematic. |
| Continue in | A Fusion electronics design. | A KiCad 10 project on your computer. |
| One local revision | Check the terms of your Fusion plan. | [Free](/pricing/), with no account required. |

## How do I move a matched pair?

1. Check the base name and revision of the `.brd` and `.sch`. Preserve both originals and any custom libraries.
2. Start an empty Kelvin project. [Import each file in its editor](/manual/from-kicad-and-altium/#import-a-board-or-schematic). Save the board and schematic under the same project name.
3. Pick a connector on the schematic. Trace pin 1 to its pad on the board and compare the neighbouring pin numbers. Check the board outline and run [electrical and design rule checks](/manual/checks/) before you edit.

## Try one connection

The [small EAGLE example](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/eagle/issue18515_managed_lib.brd) uses a managed library. Our local import contained two footprints, `D1` and `R1`. Highlight `N$1` to see which pads share the LED connection.

Try the same check on your design with a net you recognise. Keep the original [EAGLE XML](https://dev-docs.kicad.org/en/import-formats/eagle/index.html) files and compare the first set of new Gerbers with the last released set.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
