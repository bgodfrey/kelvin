# Kelvin vs EasyEDA Pro

Kelvin reads boards and schematics from EasyEDA Pro `.epro` and `.zip` project archives. It saves the result as local KiCad 10 files.

Keep EasyEDA Pro when colleagues need to edit the shared Pro project. Kelvin fits a handoff where you want to route, check and export the next revision on your own machine. The same import path covers JLCEDA Pro.

## Do I have a Pro project or a Standard backup?

Both editions use ZIP files. The best clue is the command the designer used to export the project. A [Pro project archive](https://prodocs.easyeda.com/en/import-export/export-easyeda-pro/index.html) can include a `project.json` file and `.epcb` board documents. The [Standard edition](/compare/easyeda/) exports JSON design files. Keep a Pro archive together so the editor has the project data as well as the layout.

| Handoff | EasyEDA Pro | Kelvin |
| --- | --- | --- |
| Source | Work in the Pro project. | Start with a local archive of the agreed revision. |
| Output | Keep the shared project current. | Save the board and schematic in KiCad format. |
| Cost for one user | [EasyEDA offers free core features and paid services](https://easyeda.com/page/pricing). | [Local editing is free](/pricing/). |

## Check a board against its schematic

1. Record the board name and revision. Export the schematic PDF and parts list with the archive.
2. Use an empty Kelvin project. [Import the board and the schematic](/manual/from-kicad-and-altium/#import-a-board-or-schematic) in their respective editors.
3. Find a regulator in the PDF. Check that its input, output and ground pins connect to the same named nets in the schematic and on the board.

## Example from an OpenSTM controller

The [OpenSTM control board](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/easyedapro/Scanning%20Tunneling%20Microscope%20OpenSTM%20ControlBoard.zip) has separate power rails. Our imported board contained **152 footprints, 143 vias and 16 zones**. Find `+12V`, `3V3` and `AGND`. Inspect the pads and copper fills on each net, then compare them with the [fabrication outputs](/manual/fabrication/) from the design you received.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
