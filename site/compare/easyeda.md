# Kelvin vs EasyEDA Standard

Kelvin imports EasyEDA Standard boards from `.json` or `.zip` files and schematics from `.json`. You can then edit the project offline in KiCad 10 format.

Stay with EasyEDA if your team shares the original project and orders directly from that workflow. Choose Kelvin if you want the next revision, checks and fabrication files to live in a local folder.

## Which EasyEDA export do I need?

In EasyEDA Standard, use [Export EasyEDA Source](https://docs.easyeda.com/en/Export/Export-EasyEDA-Source-File/) on the board and each schematic. Save the source JSON. A Gerber ZIP contains manufacturing artwork, so ask for a project backup if you want editable tracks. For an `.epro` file, use the [EasyEDA Pro guide](/compare/easyeda-pro/).

| One design | EasyEDA Standard | Kelvin |
| --- | --- | --- |
| Board | Edit the original EasyEDA source. | Import the board JSON or Standard project ZIP. |
| Schematic | Work on the project's sheets. | Import the schematic JSON in the schematic editor. |
| Manufacture | Keep the existing order workflow. | Export [Gerbers and drill files](/manual/fabrication/) for a fabricator. |
| Software fee | [Core features are free](https://easyeda.com/page/pricing). | [Free](/pricing/) for local design and exports. |

## Can I keep the same parts?

Start with the parts list from the revision you're moving. Match a component's reference, footprint and manufacturer part number across both copies. Keep supplier codes in the list you send for assembly. Two capacitors can share a footprint and have different voltage ratings.

## Try a smartwatch board

Download the [ESP32-PICO-D4 watch backup](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/easyeda/BackupProjects_ESP32-PICO-D4_smart_watch.zip) and [import the ZIP](/manual/from-kicad-and-altium/#import-a-board-or-schematic) in a new project's board editor. We counted **70 footprints and 171 vias**. Locate `U7`, follow one signal from a pad and check the part against the assembly list.

Save your edits as a new `.kicad_pcb` file. Your original EasyEDA or JLCEDA project remains the place to make any changes you need to share in that editor.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
