# Kelvin vs Siemens PADS

Use a PADS Layout ASCII `.asc` file for a board and a PADS Logic `.txt` file for a schematic in Kelvin. The imported design saves in KiCad 10 format.

Stay with PADS for a revision that must go back into the customer's PADS database. Use Kelvin to take over a design when the customer can supply the text exports and accept a KiCad project.

## Why are there two kinds of ASC file?

A [PADS ASCII export](https://dev-docs.kicad.org/en/import-formats/pads/index.html) has a PADS header near the top. A file beginning with `Version 4` and `SHEET` may instead be an [LTspice schematic](/compare/ltspice/). In Kelvin, the schematic editor treats `.asc` as LTspice. Request the PADS Logic schematic with the `.txt` extension.

| Handoff | PADS | Kelvin |
| --- | --- | --- |
| Layout | Export the board from PADS Layout as ASCII. | Import the `.asc` in the board editor. |
| Circuit | Export the matching sheet data from PADS Logic. | Import the `.txt` in the schematic editor. |
| One review | Siemens offers a [free viewer](https://resources.sw.siemens.com/en-US/product-demo-overview-of-pads-standard-and-standard-plus/) for PADS Standard and Standard Plus. | [Editing and checks are free](/pricing/) after import. |

## How do I check the export?

1. Ask for both exports, the board's layer stack and the schematic PDF from one release. Keep the original PADS database.
2. Make a new project and [import the files](/manual/from-kicad-and-altium/#import-a-board-or-schematic). Match the copper layers by function as well as name.
3. Choose one connector. Compare its pin 1, supply and ground connections against the original drawing. Check the same nets in the exported board.

## Example from PADS Layout

[ClaySight MK1](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/pads/ClaySight_MK1/ClaySight_MK1.asc) begins with `!PADS-POWERPCB-V10.0-BASIC-250L!`. Our import contained **36 footprints and 247 track segments**. Open the resulting board, highlight `VCC` and check the supply path before making the first routing change.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
