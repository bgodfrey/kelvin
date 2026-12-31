# 0.6.0: products made of several boards. Shared contract

The owner's order of 30 December 2026: build multi-board assembly, in the app and in agent mode, plus the five open "Cases and manufacturing" items: 3D fit and height limits, complete product BOM, illustrated assembly guide, box-build package, snap-fit enclosure. High quality. This is the go to build. It is not a go to release, push or post.

## The owner's words for multi-board assembly

Start with two independently editable PCBs in one enclosure. The assembly work can proceed while the factory quote is deferred.

- **Place the boards together.** Link each board project, then position and rotate its populated PCB in one 3D view. Save the placement and pin map with the assembly so opening either board on its own preserves its design coordinates.
- **Check the wiring.** Map pins through mating connectors, cables or direct wire jumpers. Trace power, ground and signals end to end. Show both affected pins for a reversed header, swapped pair or conflicting supply.
- **Check the fit.** Align mounting holes and case openings. Show interference between boards, components, connectors, screws, standoffs and the lid. Flag missing models and unmapped pins as unchecked.
- **Follow revisions.** When a board changes, show which connections and clearances changed. Recheck the assembly before the Reviewer accepts it.

**Acceptance test.** Place two boards side by side with short wire links, mounting screws and connectors through opposite enclosure walls. Save and reopen the assembly. Compare the wiring with a known-good pin map and cable, and the fit with independent CAD measurements. In the model, introduce each wiring fault separately, move a connector away from its opening and position a screw so it overlaps a component. Kelvin must locate each fault and clear it after repair.

## The file

`<name>.kelvin-assembly`, readable JSON, written only through `assembly::write`. Types: `crates/engine/src/assembly/model.rs`. Board files are never changed by an assembly, and no `.kicad_*` file gains anything.

- `boards[].project` is the path of the board's `.kicad_pro`, relative to the assembly file, with `/`. `..` is allowed.
- **Assembly space** is in mm, x right, y back, z up. `boards[].origin` is a point of the board file in mm, as the editor shows it (y down). It is fixed when the board is added (the middle of the outline then), so a later outline change does not move the board. **Board space** has that point as origin, x right, y back, and z = 0 on the top face of the board: the frame that `kelvin.case` uses. `BoardLink::world` converts. Rotation is about x, then y, then z, in degrees (`Pose::turn_only`). A board upside down has `turn: [180, 0, 0]`.
- `things` are everything that is not on a board: case pieces, screws, standoffs, inserts, cables, battery, labels. Each entry of `places` is one copy. A thing without a shape is only in the parts list. The number needed is `quantity`, else the number of `places`, else 1.
- Shapes start at their own origin: `Screw` has its axis on z, the underside of the head at z = 0, the shank down to z = -length and the head up. `Tube` stands on z = 0. `Block` is centred in x and y and stands on z = 0. `Step` keeps the coordinates of its file; `file` is relative to the assembly file.
- `holes` are the board holes a fastener belongs in (`main:H1`), in the order of `places`. `grips` are ids of things (or boards) that it may touch or cut into, such as the insert or boss under a screw. Every other contact is a finding.
- `links[].pins` are the pairs of pins, written `main:J1.3`. A `Mate` is two connectors pushed together, a `Cable` has a connector at each end, `Wires` may join any pads. `unused` are pins that a person left open on purpose.
- `openings` say that a connector must be reachable from outside through one face of the product, in assembly space.
- `accepted` is what the Reviewer accepted: enough facts of each board to tell later what changed.

## Function signatures that every lane relies on

Engine, `kelvin_engine::assembly`: `Loaded::open(path)`, `Loaded::of(dir, assembly)` (its `boards` may be replaced by a board that is open and unsaved), `wiring::check(&Loaded) -> Report`, `wiring::traces(&Loaded) -> Vec<Trace>`, `revision::accept`, `revision::changes(&Loaded, &Report) -> Vec<Finding>`, `bom::rows(&Loaded, units) -> Vec<Row>`. Render, `kelvin_render::model3d::assembly`: `caches`, `fit(&Loaded, &mut Caches) -> Report`, `picture(&Loaded, &mut Caches, &Shot) -> PNG bytes`.

They exist now and return nothing. The owner lane fills them. If a signature must change, its owner changes it, says so in the commit message, and keeps the change small. A lane that uses one builds against the empty version until I merge the real one.

Every surface (app, script API, command line, agent, guide) shows the same `Finding`, and every action goes through one engine function. Messages name both places and the measured number in plain words: "main:J1.1 (5V) meets sensor:J2.4 (GND): the header is reversed". `Unchecked` never looks like a pass anywhere.

## Lanes

| Lane | Branch | Owns | Builds on |
| --- | --- | --- | --- |
| wiring | `060-wiring` | `crates/engine/src/assembly/` | box `kelvin-w60` |
| fit | `060-fit` | `crates/render/src/model3d/{assembly,fit}*`, height limits | the PC |
| app | `060-app` | `crates/app`: the assembly workspace | the PC |
| agents | `060-agents` | `crates/plugins/src/assembly*`, `crates/ax`, `crates/cli`, bots and crew | box `kelvin-a60` |
| snap | `060-snap` | `crates/plugins/src/enclosure*`: snap-fit and a case for several boards | box `kelvin-s60` |
| guide | `060-guide` | the guide, parts list exports and box-build package | box `kelvin-g60` |

When you need work of another lane, look at `git log 060-wiring` or `git log 060-fit` and merge that branch into yours as soon as the commit is there. The orchestrator merges everything into `060-assembly` at the end.
