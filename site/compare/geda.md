# Kelvin vs gEDA and Lepton EDA

Kelvin imports gEDA and Lepton EDA `.sch` schematics and `.pcb` layouts. Use it to keep working in a single PCB editor and save the result as KiCad files.

Keep the [Lepton tools](https://github.com/lepton-eda/lepton-eda) if your build depends on a particular symbol search path, netlister or script. If you want a local editor for both the circuit and the board, try one sheet in Kelvin first. Both options have free, open-source tools.

## Is this a gEDA file?

A gEDA schematic usually begins with a version record, such as `v` followed by a date. A gEDA board may have a `PCB[` record. Compare the first few lines with the [gEDA format reference](https://dev-docs.kicad.org/en/import-formats/geda/index.html). An XML `.sch` may belong to [EAGLE](/compare/eagle/). A `.pcb` starting with `ACCEL_ASCII` belongs to [P-CAD](/compare/p-cad/).

| Updating a circuit | gEDA or Lepton | Kelvin |
| --- | --- | --- |
| Sources | Keep the schematic, PCB file and referenced symbols. | Import the schematic and layout separately in an empty project. |
| Connectivity | Retain the existing netlist generation command. | Compare the imported nets and pin numbers with that reference netlist. |
| Handoff | Send the source tree and the build instructions. | Send the new KiCad project and the libraries needed for future edits. |

## Trace a crystal connection

Try the [GoodFET board](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/io/geda/goodfet50.pcb). After [importing the layout](/manual/from-kicad-and-altium/#import-a-board-or-schematic), we found **16 footprints, 172 track segments and 21 vias**.

Select `X1`. Look for `XTI` and `XTO` and follow the two nets to the controller. A connectivity check should compare which pins belong to each net, since generated net names can differ between tools.

Before migrating a repository, build it once with the existing scripts. Save the netlist and bill of materials with the revision ID. Those two files give you a reference for checking both connectivity and part attributes in the [new project](/manual/).

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
