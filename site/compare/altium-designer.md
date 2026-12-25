# Kelvin vs Altium Designer

Kelvin is a free, open-source Altium Designer alternative. View and edit `.PcbDoc` boards and `.SchDoc` schematics offline, then save the copy in KiCad 10 format.

Keep Altium Designer if your next deliverable is an updated Altium project. Choose Kelvin if you can hand off KiCad files and want to keep editing without a subscription.

## Can I open a PcbDoc without Altium?

Yes. For a browser-based file viewer, [Altium 365 Viewer](https://www.altium.com/viewer/) accepts uploads. If the design needs to stay on your computer, [download Kelvin](/#download), start an empty project and import the board locally.

Ask for the board document itself. An Altium [project file](https://www.altium.com/documentation/altium-designer/managing-project-documents) (`.PrjPcb`) points to the design documents. For a design with several sheets, request all the schematic files from the same revision.

| One board revision | Altium Designer | Kelvin |
| --- | --- | --- |
| Open | Load the project with its design documents. | Import the board and schematic into an empty project. |
| Edit | Keep the team's Altium libraries and project settings. | Edit the local copy. Check footprints and project rules before routing. |
| Deliver | Return the revised Altium documents. | Return `.kicad_pcb` and `.kicad_sch` files. |
| Cost for one editor | Use an existing seat or check [Altium's plans](https://www.altium.com/develop/pricing). | [$0 for the editor](/pricing/), including commercial work. |

## Try a board before moving the team

Download [HiFive1.B01.PcbDoc](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/altium/HiFive/HiFive1.B01.PcbDoc) into a fresh folder. Run these commands from that folder with the [Kelvin CLI](/manual/command-line/).

```sh
kelvin pcb import -o review.kicad_pcb HiFive1.B01.PcbDoc
kelvin pcb drc -o review.rpt review.kicad_pcb
```

We counted **116 footprints and 247 vias** in the imported board. Open `review.kicad_pcb` and find `D6`. Follow its pads and check the surrounding traces against the original layout. Read the report for violations. Counts alone cannot tell you whether the circuit behaves as intended.

For an agent-assisted review, [connect an MCP client](/mcp/#altium) and ask it to open the converted board and count the nets. Our read-only check reported **78 nets** and left the board unchanged.

## What should I bring besides the board?

Save a PDF of the schematic, a parts list and the original fabrication outputs. Ask the designer for the stackup and the constraints on the most sensitive signals. Check those against the new project before you change a trace.

Use the [schematic and board import steps](/manual/from-kicad-and-altium/#import-a-board-or-schematic) to try your files. If the document ends in `.CMPcbDoc` or `.CSPcbDoc`, see [CircuitMaker](/compare/circuitmaker/) or [CircuitStudio](/compare/circuitstudio/).

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
