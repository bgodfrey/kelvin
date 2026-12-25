# Fabmaster files in Kelvin

Kelvin imports Fabmaster `.fab` and `.txt` manufacturing data into a KiCad board. Use the copy to inspect placement or recover a layout for a new revision.

Fabmaster is an exchange format. If a manufacturer asks for the exact data used in the last build, send the approved export. If an engineer needs to inspect where a connector sits, open a working copy in Kelvin.

## Do I have a Fabmaster export?

Look at the beginning of a text copy. A [Fabmaster file](https://dev-docs.kicad.org/en/import-formats/fabmaster/index.html) groups data into sections with field names separated by exclamation marks. A component header might start with `A!REFDES!COMP_CLASS!`. A [PADS Logic](/compare/pads/) file can also end in `.txt`, but it describes a schematic.

| Question | Original export | Kelvin |
| --- | --- | --- |
| What can I inspect? | Manufacturing data supplied by the exporter. | Footprints, geometry and layers on a PCB canvas. |
| What can I send? | The original file for the assembly process that expects it. | A `.kicad_pcb` or new [fabrication outputs](/manual/fabrication/) after review. |
| What does a review cost? | Ask the supplier about regenerating missing source data. | [No licence fee](/pricing/) to inspect an existing file. |

## Check the orientation of a connector

The [two-component example](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/fabmaster/cds2f_only_2_comp.txt) makes the inspection straightforward. [Import the file](/manual/from-kicad-and-altium/#import-a-board-or-schematic) in an empty project's board editor. We found two connector footprints, including the shielded RJ45 assembly.

Pick an asymmetric feature such as the location of pin 1. Compare it with the assembly drawing. Then check the component side and rotation. A connector can be centred correctly and still face the wrong way.

## Can I recover the schematic?

This import gives you a board. For a circuit change, request the source schematic, netlist and bill of materials from the designer. A placement export alone cannot tell you which parts were deliberately left unpopulated or why a trace has a particular width.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
