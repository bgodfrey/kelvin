# trace-shapes

Trace ends, corners and taper: **Route > Trace Shape**, the command `board_item.shape_traces` and the script call `kelvin.board.tracePlan`.

## Decisions

- A KiCad track always ends round and has one width. So every shape except curved corners with round ends becomes a filled copper polygon (`gr_poly`, stroke 0) on the same net, layer and mask. The file stays an ordinary KiCad file. A polygon does not turn back into tracks: undo and run it again.
- The outline is one computation: `crates/engine/src/pcb/line_shape.rs` (points in, polygon out), `trace_shape.rs` (which tracks, in which order), `core/shape_traces.rs` (the command). The live preview calls the same plan.
- A trace ends at every pad, via and unselected track, also when the tracks on both sides are selected. A new shape whose copper no longer touches a via, pad, track or drawn copper that the old tracks touched is refused with the place. The test is the connectivity check: two shapes that collide are joined.
- KiCad has no such shapes. Adaptive miter is Kelvin's own definition: for a 90 degree bend the cut is 52 + 65 exp(-1.35 W/h) percent of the corner's diagonal (Douville and James), times min(1, 2 sin²(θ/2)) for another angle θ, at most 80 percent.
- The field `when` in `kelvin-plugin.toml` shows a parameter only while another has one of the named values. The panel reads the selected tracks with `kelvin.selection()`, as Via Stitching does.
- X-ray counts drawn copper (`board.drawings`), because a shaped trace is a copper polygon. Copper text and copper drawn inside a footprint are still not counted.

## Checked

- Outline: 10 areas worked out by hand, and 4 shapes at 90 angles, each one polygon with the right area (`pcb/line_shape.rs`).
- KiCad 10 opens a board with the five shapes: no clearance or short error.
- openEMS, one 90 degree bend, 50 ohm microstrip on 0.508 mm RO4350B, |S11| at 12 GHz: square corner -14.7 dB, plain KiCad track -15.1 dB, adaptive miter -31.1 dB.
