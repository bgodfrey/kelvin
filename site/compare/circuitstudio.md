# Kelvin vs CircuitStudio

Kelvin can turn a CircuitStudio `.CSPcbDoc` into a KiCad 10 board. Keep CircuitStudio when you need to send the revised project back in its original format.

A customer who needs a new set of Gerbers may be happy with an independent layout revision. A customer who wants to open your edits in the original project needs a CircuitStudio document. Settle that before you convert the board.

## Which document contains the tracks?

Find the `.CSPcbDoc` in the project folder. [Altium lists it separately](https://www.altium.com/documentation/altium-designer/design-tools-interfacing/altium-design-software-import-export) from the `.PcbDoc` used by Altium Designer. Request a copy of the matching schematic PDF, a parts list and the last set of fabrication files.

| Revising a layout | CircuitStudio | Kelvin |
| --- | --- | --- |
| Original project | Edit the board alongside its source sheets. | Import the PCB document. Keep the source schematic as a reference. |
| Deliverable | Retain the CircuitStudio project. | Save a `.kicad_pcb` and generate [fabrication files](/manual/fabrication/). |
| Editor access | Check the existing [CircuitStudio licence](https://www.altium.com/documentation/cstu/faqs). | [Free for one user or a team](/pricing/). |

## Check the net names on an example

The [CircuitStudio net-name example](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/altium/issue25374/altium_import_netname.CSPcbDoc) is small enough to inspect pad by pad. Our import had **eight footprints and eleven track segments**.

1. [Import the board](/manual/from-kicad-and-altium/#import-a-board-or-schematic) into a fresh project. Find `R6` and inspect each pad's net.
2. Highlight `GND`. Check that the same side of each resistor is connected as in the source.
3. Look at a named signal, such as `ALL_LOW_LETTER`. On your board, compare the spelling and case of the names used by any test scripts with the new net list.

For a new board revision, compare the outline and drill locations with the previous Gerbers before sending anything to the fabricator.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
