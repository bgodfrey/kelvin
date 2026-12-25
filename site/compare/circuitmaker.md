# Kelvin vs CircuitMaker

Kelvin imports a CircuitMaker `.CMPcbDoc` board for local editing. Keep CircuitMaker if you want to work with other people on the same shared project.

Both editors can be used for free. The decision is where your next revision belongs. In [CircuitMaker](https://www.altium.com/circuitmaker) you can keep working with the project's contributors. In Kelvin you save the layout as a KiCad board that you can keep in your own repository.

## What do I need from the project owner?

Ask for the `.CMPcbDoc` from the revision you plan to build. A link to a project page lets you find the design, but Kelvin needs the actual board file. For an open hardware project, check the project's licence before redistributing changes.

| Making a derivative board | CircuitMaker | Kelvin |
| --- | --- | --- |
| Start | Open the [CircuitMaker project](https://www.altium.com/documentation/altium-circuitmaker/quickstart-design-projects?version=2.1) and its documents. | Import the layout document into a new project. |
| Review | Share work within the original collaboration setup. | Share the `.kicad_pcb` with a teammate or review it in Git. |
| Schematic | Keep the linked source sheets. | Keep a schematic PDF beside the board as a reference. This import covers the board only. |

## Try a real ESP32 layout

We used the [ESP32-S3-STD2 board](https://github.com/szf2020/ESP32-S3-STD2/blob/4c65c6bd9a40e18aace782ce8e49ce85d13c63b0/ESP32-S3-STD2.CMPcbDoc) from szf2020. Copy the file to an empty folder and run this command.

```sh
kelvin pcb import -o driver.kicad_pcb ESP32-S3-STD2.CMPcbDoc
```

Our copy contained **38 footprints, 393 track segments and 26 vias**. Find `J1` on the board. Check how the connector sits against the edge, then trace `VBUS`. Compare pin numbers with the assembly drawing before replacing a connector with a different part.

## What if the file has a different name?

CircuitMaker has [its own PCB document format](https://www.altium.com/documentation/altium-circuitmaker/faqs). For a `.CSPcbDoc` see [CircuitStudio](/compare/circuitstudio/). For a `.PcbDoc` see [Altium Designer](/compare/altium-designer/). You can [import any of these boards from the editor](/manual/from-kicad-and-altium/#import-a-board-or-schematic).

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
