# Kelvin vs SOLIDWORKS PCB

Kelvin imports a `.SWPcbDoc` board into KiCad 10 format. Use the electrical layout document from SOLIDWORKS PCB to start a local revision.

If you only need to adjust an enclosure, keep working in mechanical CAD. If you need to move a connector on an existing PCB, bring the layout into Kelvin and use the mechanical drawing as your reference.

## Which SOLIDWORKS file do I need?

Ask the archive owner for the [SOLIDWORKS PCB document](https://resources.altium.com/sites/default/files/2023-03/Migration%20Guide%20Solidworks.pdf), the drawing that defines the board origin and a copy of the original fabrication files. A part or assembly file describes the mechanical design. The PCB document carries the electrical layout.

| Revision | SOLIDWORKS PCB | Kelvin |
| --- | --- | --- |
| Starting file | The original project and its PCB document. | A copy of `.SWPcbDoc` for [board import](/manual/from-kicad-and-altium/#import-a-board-or-schematic). |
| Mechanical review | Keep the existing association with the enclosure and drawings. | Compare the new board outline and connector positions against the drawing. |
| Delivery | Preserve the project if the customer needs the original format. | Hand off a `.kicad_pcb` and the revised fabrication files. |

SOLIDWORKS lists [2023 SP3 as the last supported PCB and PCB Connector release](https://files.solidworks.com/Supportfiles/Release_Notes/2024/English/relnotes.htm). If you still have access to the project, export the reference data while you can. [Kelvin costs $0](/pricing/) for local board editing. That does not cover a separate mechanical CAD seat.

## Will the board still fit?

Check a mounting hole and a connector before laying out the revision. For example, take the lower-left corner of a rectangular board as the origin. If the drawing puts the hole 5 mm from the left and 8 mm from the bottom, measure both distances in the imported layout.

A single hole cannot catch a mirrored board. Use a second feature away from the centreline, check the component side and compare the connector face with the cutout. Share the updated [board and fabrication drawings](/manual/fabrication/) for mechanical review.

*Kelvin project · 24 December 2026 · Based on the linked documentation. [Compare all editors](/compare/).*
