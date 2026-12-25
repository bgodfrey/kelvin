# Kelvin vs CADSTAR

Kelvin reads Zuken CADSTAR PCB archives (`.cpa`) and schematic archives (`.csa`). Use these exports to continue a design locally in KiCad 10 format.

Keep CADSTAR if a supplier expects changes in its native project. For an independent revision, ask the supplier for both archives from the last build. You can then work in Kelvin without a CADSTAR licence on the receiving computer.

## Which files should I request?

| Design data | In CADSTAR | In Kelvin |
| --- | --- | --- |
| Layout | Export a PCB archive, `.cpa`. | Import it into the board editor. |
| Circuit | Export a schematic archive, `.csa`. | Import it into the schematic editor. |
| Reference | Keep an assembly drawing and a layer list from the original revision. | Compare layers and component positions before saving the KiCad project. |

The [CADSTAR export instructions](https://www.altium.com/documentation/altium-designer/design-tools-interfacing/cadstar-import) and [archive format reference](https://dev-docs.kicad.org/en/import-formats/cadstar/index.html) describe the two archive types. The difference between a board archive and the working database matters. Changing the suffix of a project file does not create an archive.

## How do I check a curved route?

Download the [small CADSTAR route example](https://github.com/KiCad/kicad-source-mirror/blob/e432beac2668303194ba2040274f9e5efe773fc0/qa/data/pcbnew/plugins/cadstar/route_offset/minimal_route_offset_curved_track.cpa). Create an empty project and [import the CPA](/manual/from-kicad-and-altium/#import-a-board-or-schematic). The example yielded **two footprints and seven track segments**.

Find pad 1 of `UE1` and follow the route towards `UE2`. Check where the curved section meets the straight sections. Zoom in on the endpoints and compare the copper with a plot from the source editor.

## Is moving one design worthwhile?

The [Kelvin editor costs $0](/pricing/). If you already have CADSTAR and only need to move one component for a customer who still uses it, keep the job there. If the customer wants to maintain the next revision in KiCad, spend the review time once and hand over the new board, schematic and layer mapping together.

*Kelvin project · 24 December 2026 · Board example checked with the macOS CLI. [Compare all editors](/compare/).*
