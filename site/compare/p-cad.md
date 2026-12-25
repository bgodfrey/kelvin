# Kelvin vs P-CAD

Kelvin imports ASCII P-CAD `.pcb` files and saves the layout as a KiCad 10 board. Check the first line before deciding how to recover an old design.

If the original P-CAD environment still works and the customer wants a P-CAD file, keep that setup for the revision. For ongoing work in a current local editor, export an ASCII copy and try Kelvin.

## Is this a P-CAD or gEDA board?

A [P-CAD ASCII file](https://dev-docs.kicad.org/en/import-formats/pcad/index.html) typically starts with `ACCEL_ASCII`. The header can also name the program and original units. A file with a `PCB[` record may be a [gEDA layout](/compare/geda/). A binary file needs a different step.

| Starting point | Original environment | Kelvin |
| --- | --- | --- |
| ASCII board | Retain the source document and its library. | [Import the board](/manual/from-kicad-and-altium/#import-a-board-or-schematic) into an empty project. |
| Binary board | Ask for an ASCII export. [Altium also documents a binary conversion path](https://www.altium.com/documentation/knowledge-base/altium-designer/convert-p-cad-file-to-altium). | Use the resulting ASCII board as input. |
| Schematic | Preserve the P-CAD schematic and netlist. | This import covers the layout only. |
| Cost | Recovering the original tools or paying for conversion is a separate step. | [The editor is free](/pricing/). |

## Test the units before editing

The [four-layer P-CAD example](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/pcad/pcad_4layer_glyph_test_ascii.PCB) identifies its source as P-CAD 2000 and gives the units as mils. The imported board contained four zones. Inspect the layer names and compare a known dimension with the drawing.

For example, a header with a **100 mil pitch** should measure **2.54 mm** between adjacent pin centres. Check a second, longer dimension such as the spacing between mounting holes to catch scaling errors.

Once the scale is right, compare the copper and cutouts on each layer against the original plots. Preserve the drill chart and the untouched ASCII export with the new project.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
