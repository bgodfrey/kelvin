# Lane 026-kicad11-ellipse (box kelvin-f-10)

## Done
1. Board and footprint `gr_ellipse`, `fp_ellipse` and elliptical arcs: read, write, edit (move, rotate, flip, copy, delete, width, layer), bounding box, hit test, checks, zones, canvas, Gerber, SVG, PDF, DXF, board outline, STEP.
2. Elliptical arcs take line end shapes.
3. Schematic and symbol ellipses and elliptical arcs: read, write, edit, canvas, plots.
4. Properties: Major Radius, Minor Radius, Ellipse Rotation, Arc Start Angle, Arc End Angle.
5. A KiCad 10 file refuses an ellipse.

The geometry is in `geom/ellipse_shape.rs`. `geom/ellipse.rs` is an older, different file; it was overwritten once by mistake during this lane and restored from git.

## Evidence (against kicad-cli 11.0.0-rc1; the test boards are authored and KiCad 11 upgrades them)
- Board: Gerber 6 layers 0 lines differ; SVG numbers equal (only KiCad 11 formatting differs); DXF entities identical; DRC 0/0; unchanged file byte-identical.
- Violations: 8/8, 7 identical. 1 names another of two edges: KiCad 11 has a new DRC tree (PACKED_RTREE); a circle control matched, so it is not about ellipses.
- Rotate 37 degrees and flip, footprints included: 16 ellipses within 1.99 nm; KiCad 11 Gerbers of the moved file match Kelvin's.
- Arcs with line ends, solid and dashed: Gerber 0 differ, SVG numbers 0 differ, DRC equal. A dashed arc with ends draws solid, as in KiCad 11.
- Schematic: round trip byte-identical; ERC equal; 227 Kelvin SVG paths identical to KiCad's; KiCad has 5 more, all hatch strokes (see Left).
- Schematic rotate and mirror: 24 cases, 0 nm error.
- Properties: `item.set` on an ellipse and an elliptical arc, saved file holds the new values.
- Pictures: `~/kelvin-build/026/kicad11-ellipse/` (canvas.png, arc-ends.png, schematic.png).

## Left, or not as KiCad
- STEP: on a smooth polygon outline Kelvin fits arcs (16 circles, 336 faces) where KiCad keeps segments (0, 362). Arcs are within 1 um. Older than this lane: a plain `gr_poly` does the same against KiCad 10.0.8 (`wire_check.rs` accepts a wire that OCC rejects).
- Ellipses inside custom pads do not exist: KiCad 11 RC1 rejects `gr_ellipse` in pad primitives ("Expecting gr_line, gr_arc, gr_circle, gr_curve, gr_rect, gr_bbox or gr_poly. Got ''gr_ellipse''") and its writer has no case for it. Nothing to port.
- KiCad 11 hatches arcs and curves on boards; Kelvin's board drawing does not.
- IDF export ignores extrusion outlines of extruded 3D bodies; KiCad 11 uses them.
- Extruded 3D bodies cannot be edited. STEP groups a body's pins in one node; KiCad 11 names each pin.
- KiCad 10 files: the canvas hatches open polylines, which KiCad 10 plots leave empty. Text box hatch shows in plots, not on the canvas. Both older than this lane.
- Hatched schematic plots differ from KiCad 10 in draw order, also with every fill removed (older than this lane).
- IDF and GenCAD export drop ellipses, as KiCad 11 does.
- KiCad IPC API: an ellipse is sent as a polygon (the protocol has no ellipse).

## Second pass (brief 026-kicad11-second.md)
1. Line ends on schematic and symbol graphics: done. RC1 round trip byte-identical, SVG 309/309 paths equal, ERC equal, paste into a KiCad 10 schematic refused.
2. Ellipses in custom pads: not possible, see Left.
3. Extruded 3D bodies: done for read, write, flip, 3D view, studio and ray-traced renders, STEP and GLB. Round trip byte-identical; GLB bounding boxes and materials equal to kicad-cli 11; ray-traced top and bottom match by eye (no pixel diff); app 3D view judged in the Studio look.
4. Hatch fill in schematic and symbol plots: done. KiCad 10.0.8: 434/434 paths equal, 100 hatch fills. KiCad 11 RC1: 464/464, 4 paths off by 0.0001 mm. Proof is an authored schematic: no corpus file uses hatch fill, `plot-compare` finds 0 roots on the box and `oracle` has no schematic plot kind.
5. Pictures: `~/kelvin-build/026/kicad11-ellipse/pictures/`.

Tests added: `pasting_a_line_with_an_end_shape_into_a_kicad_10_schematic_is_refused` (without it, a paste writes a line end into a KiCad 10 schematic that KiCad 10 cannot open). The extruded guard is a case in the existing ellipse guard test.

Gates on the box: check clean; engine 2066, app 423, ax 112, render 26 passed; comments, file-size, dead-pub, dup-fn, swallow, theme-check 0; roundtrip 767 identical, 0 failed; kicad11-roundtrip 0 failed. test-bar: engine 2218 of 2217 (the new test; the orchestrator raises the line or drops a weaker test).

## Edits in pcb/drc/
The brief said not to edit it. Exhaustive matches on the shape kind forced small arms in `creepage_graph.rs`, `creepage.rs`, `describe.rs`, `footprint_needs_update.rs` and `physical_clearance.rs`. Lane 026-kicad11-drc should expect them at the merge.

## Catch-all arms
Fixed: `ax/geometry.rs` drawing_meets, pcb_outset, position of an elliptical arc (pcb_item, acc_board, pcb_convert_polys, board_connected_item), footprint drawing compare, `hash_eda.rs`, vcs diff `frame.rs`, `pred.rs` fill.
Left as they are (not about ellipses, or KiCad does the same): api textbox, render textbox text, find reach and closed, via position, snap, ar_matrix, convert to lines and tracks, expand, select point, specctra image, edge clearance centre, footprint silk clip, arc construction, palette and conversion lists, textbox geometry, legacy and Altium import, polygon boolean and modify lines, schematic point editor, symbol polyline corners, zero size checks, sch_tools, symbol body fill.
