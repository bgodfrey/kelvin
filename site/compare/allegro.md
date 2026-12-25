# Kelvin vs Cadence Allegro

Kelvin imports Cadence Allegro `.brd` layouts into KiCad 10 board files. Choose Kelvin to inspect or edit a local copy. Keep Allegro for an Allegro handoff.

If the board has timing or impedance constraints, start by asking who signs off on the next revision. A team that releases through [Cadence's constraint system](https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/allegro-x-design-platform.html) will need the original project and its rule checks.

## Which .brd file is this?

[Allegro boards](https://dev-docs.kicad.org/en/import-formats/allegro/index.html) use a binary format. An XML document with an `<eagle` element belongs to [Autodesk EAGLE](/compare/eagle/). A binary extension alone cannot identify the authoring tool. Ask for the editor and version with the board.

| Reviewing a board | Allegro | Kelvin |
| --- | --- | --- |
| Input | The board and the project's constraint data. | A copy of the Allegro board. Request the schematic separately for reference. |
| Task | Check routes in the original constraint environment. | Inspect physical paths and compare them with the supplied stackup and rule report. |
| Output | A revised Allegro database. | A new `.kicad_pcb` file. |
| One reviewer | Use the team's Cadence entitlement. | [No seat fee](/pricing/) to open the copy. |

## Follow a route on a CutiePi board

The [CutiePi V2.3 example](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/allegro/boards/CutiePi_V2_3_v166/CutiePi_V2_3.brd) comes from an Allegro 16.6 project. In an empty folder with the downloaded board, run the [Kelvin CLI](/manual/command-line/).

```sh
kelvin pcb import -o cutie-review.kicad_pcb CutiePi_V2_3.brd
```

The imported board had **313 footprints and 1,146 vias**. Select `VBUS` and trace its path across layers. Use the same method on a critical net in your design. At every layer change, check the start and end layers of the via against the stackup.

## Before you change the routing

Ask for a length report for one differential pair. Measure both routes in the copy, confirm the reference layers and check the pair spacing. Agree with the original designer which rules to use for the [design rule check](/manual/checks/). A board layout alone cannot tell you the receiver's timing budget.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
