# Backplane compatibility

This branch (`backplane-compat`) makes Kelvin a backend for [Backplane](https://github.com/BackplaneWorks/Backplane), which
otherwise runs its own KiCad fork, [Backplane_KiCad](https://github.com/BackplaneWorks/Backplane_KiCad) (KiCad 10.99).
Upstream Kelvin ports KiCad 10.0.8; where Backplane's KiCad behaves differently, this branch follows it when the
environment variable `KELVIN_BACKPLANE=1` is set. Without it Kelvin behaves exactly as upstream, so upstream's oracle
gates against `kicad-cli` 10.0 still apply.

Reference build: `10.99.0-bp.17.3` (source commit `b4f6375116`, upstream KiCad `261e1b10f3`); until 21 December 2026 it was
`10.99.0-bp.13.5` (`df21887f51`, `f4c75f2513`), which the port lines name. Branch base: upstream
`f49b30f`. Rust 1.99.1.

## Why the schematic results differ

KiCad 10.99 has a new schematic connectivity engine (`eeschema/connectivity/`, about 60 files, with its own ERC in
`conn_engine_erc.cpp`). It is upstream KiCad, not Backplane's own code, and it is on by default
(`ADVANCED_CFG::m_ConnectivityEngine`; `SCHEMATIC::RebuildConnectivity` falls back to the 10.0 `CONNECTION_GRAPH` only when
it is off). Since bp.13.5 the headless loader (`eeschema/eeschema_helpers.cpp`) also runs `FixupJunctionsAfterImport`
for files older than the current format and `CleanUpConnections(GLOBAL_CLEANUP)` before connectivity.

## Ported

| Behaviour | Source in Backplane's KiCad | Kelvin code |
|---|---|---|
| A connection point (pin, wire end, sheet pin, bus entry, label, junction, no-connect) inside a wire or bus connects to it, without a junction | `conn_islands.cpp`, the segment search over every point | `sch/connectivity/graph.rs`, `update_item_connectivity` |
| A wire end inside another wire, or a bus end inside another bus, is not dangling | `conn_islands.cpp`, `ClosesDangling` | `sch/connectivity/dangling.rs`, `screen_dangling` |
| DRC `line_width`: graphic and text box border widths; text thickness is reported under it. Settings `min_silk_line_width` and severity `line_width` win over the old `min_text_thickness` and `text_thickness` | `drc_test_provider_line_width.cpp`, `drc_test_provider_text_dims.cpp`, `board_design_settings.cpp` | `pcb/drc/line_width.rs`, `code.rs`, `pcb/design_settings.rs` |
| DRC `copper_outside_board` | `drc_test_provider_edge_clearance.cpp`, `testCopperOutsideBoard` | `pcb/drc/copper_outside_board.rs` |
| DRC `microvia_stack_not_filled`, `microvia_crosses_core`, `microvia_spans_dielectrics` | `drc_test_provider_via_stack.cpp`, `pcb_track.cpp` `CollectMicroviaColumns` | `pcb/drc/via_stack.rs` |
| The microvia diameter minimum is the board's microvia minimum, not the net class's preferred diameter; new names of net class rules | `drc_engine.cpp`, `loadImplicitRules` | `pcb/drc/engine.rs` |

Not ported, because no board seen uses them: DRC `microvia_stack_depth` and `hole_aspect_ratio` (custom rules only),
`malformed_microvia_stack_span` (via stack objects), the name `line_width` in custom rule files (a parse error; the old name
`text_thickness` works), hole distances of slots, and the flex, net chain and via stitch checks.

The switch is read once per process (`engine/src/backplane.rs`).

## Reading the fork's files

With the switch, Kelvin reads the formats bp.17.3 writes: board and footprint files up to 20261031, schematics and symbol
libraries up to 20261130.

| Change in the fork's format | Source (`pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp` unless named) | Kelvin code |
|---|---|---|
| Footprint `(transform (translate x y) (rotate a) (scale sx sy))` replaces `(at x y a)` | `T_transform` in `parseFOOTPRINT_unchecked` | `pcb/footprint_transform.rs`; a scale other than 1 1 is refused |
| Footprint `point` positions are in the footprint's frame from 20260616 (`FIRST_FP_AFFINE_TRANSFORM`) | `T_point` in `parseFOOTPRINT_unchecked`, `PCB_POINT::recomputePosition` | `pcb/footprint_transform.rs`, `point_in_board_frame` |
| Footprint files wrap the footprint in `(kicad_footprint_lib (version) (generator) (generator_version) (footprint …))` | `T_kicad_footprint_lib` in `ParseFootprintLib` | `pcb/footprint_transform.rs`, `parse_footprint_lib_header` |

## Writing the fork's files

With the switch, Kelvin saves in bp.17.3's formats: boards and footprints 20261031, schematics and symbol libraries 20261130,
`generator_version` 10.99. Without it, it saves 10.0 files as upstream does.

| Rule | Source | Kelvin code |
|---|---|---|
| Footprint `transform`, footprint files in `kicad_footprint_lib`, points and zone outlines in the footprint's frame | `pcb_io_kicad_sexpr.cpp` | `pcb/footprint_transform.rs`, `pcb/mod.rs` `write_footprint_lib` |
| Footprint drawings are sorted by their positions in the footprint; arcs by their mid point | `FOOTPRINT::cmp_drawings`, `EDA_SHAPE::Compare` | `cmp_drawings` |
| Board text style goes only to new fields without an `effects` list | `parsePCB_TEXT_effects` | `pcb/footprint.rs`, `style_from_settings` |
| A hidden `fp_text user` that becomes a field keeps its UUID | `parsePCB_TEXT` | `pcb/text.rs` |
| Stackup `spec_frequency`, `dielectric_model`; plot `pngdpi`, `pngantialias` | `board_stackup.cpp`, `pcb_plot_params.cpp` | `pcb/setup.rs`, `pcb/plot/params.rs` |
| Every unit and body style of a symbol is written, also an empty one | `sch_io_kicad_sexpr_lib_cache.cpp` | `sch/lib_symbol.rs`, `unit_draw_items` |
| Bold stroke text: explicit thickness is a base width from 20260826; older files are divided by 1.6 on load, the pen is multiplied | `EDA_TEXT` | `backplane.rs`, `migrated_text_thickness`, `bold_pen_width` |
| Reference images: PPI with its fraction from 20260623; older files are rescaled on load | `parsePCB_REFERENCE_IMAGE`, `parseImage` | `backplane.rs`, `drawing_sheet/png.rs` |
| Negative line widths become 0; a footprint polygon drops a last point equal to its first; a filled symbol polyline whose last two points are equal is closed | `PCB_SHAPE`, `parseSymbolPolyLine` | `pcb/shape.rs`, `backplane.rs` |
| Checksums of embedded files use the corrected hash; the old one is accepted | `mmh3_hash.h`, `embedded_files.cpp` | `geom/mmh3_hash.rs`, `import/common/embedded_files.rs` |

Refused on load, so never lost in a save: `custom_property`, ellipses, line endings (`start_shape`, `end_shape`),
`drill_symbol_profile`, a footprint scale other than 1 1, rule-area `instances` with variants, pin `number_display` and
`stack_icon_on_name`. Unknown stackup and plot items are dropped, as bp.17.3 drops them.

Differences left, on KiCad's demo projects only: hidden fields of rotated footprints are up to 1 nm off when a 10.0 file is
converted (StickHub), and the stored outlines (`render_cache`) of one text differ (RoyalBlue54L-Feather, cause not looked into).

## Checked

Netlist (pin-to-net partition and net names), ERC (item by item) and DRC schematic parity, Kelvin with the switch against
the fork, on 6 Backplane projects converted to 10.0 by the fork's `project downgrade`: equal on all 6. The same projects
with the switch off give the upstream (10.0) results: 41 extra ERC items, 70 parity errors, up to 640 pins on another net.
On the 9 KiCad demo projects the switch changes nothing.

Reading the fork's files: 22 of Backplane's commands (all but `glb-full`) on the 7 projects, Kelvin with the switch on the
fork's own files against Kelvin on the converted files (with the project's other files, such as 3D models, copied
alongside, since `project downgrade` writes only KiCad files): 145 equal, 7 IPC-2581 exports produced but not compared, 7
not applicable (board B has no schematic), 2 differ: DRC and DRC for editing on board A, one extra
`lib_footprint_mismatch` (SW1). That one is a rule, not the reader: the downgrade also rewrites the project's footprint
library, and with the original library stock KiCad 10.0 reports the same item; see the next table. Against the fork, the
other differences (DRC, ODB++, S-expression netlist, Gerbers of board C) are the same whichever file Kelvin reads.
`phase0/native.py` runs the check.

Against bp.17.3, on the 7 projects and board G (schematics only): 123 of 154 compared results equal, 31 differ, 7 IPC-2581
exports produced but not compared. ERC is equal item by item on all 7 projects with schematics and every connected pin is on
the same net. The differences are in the next table. Between bp.13.5 and bp.17.3 only the fork's DRC changed on these boards. These counts are from before the DRC checks were ported.

DRC after the port, item by item against bp.17.3 (`phase0/drc_check.py`): equal on 3 of 7 boards; the other 4 differ only as
listed in the next table. KiCad stops at 199 items per check, so where both reach the limit the lists hold different items; a
build without the limit contained every item bp.17.3 reports of the new checks. With the switch off, all 7 boards give what
they gave before.

Saving (`phase0/save_check.py`, `save_edge.py`, `save_project.py`): the 57 board, schematic, symbol and footprint files of the 8 projects are
saved with the same text as bp.17.3 saves them, apart from random UUIDs; saving again changes nothing, and bp.17.3 saves
Kelvin's files without a change. Of 26 small files with features the projects don't use, 18 are equal and 8 refused. An
edit and save adds only the edit, and the project file keeps every key (Kelvin adds a few 10.0 defaults).

Backplane learns a runtime's features from `manifest.json` in its root folder, not from `api-server --describe`. With
`{"version": "10.0.8", "capabilities": ["drc-zone-guard"]}` its zone-fill warning is gone.

## Open: where the fork still differs

| Difference from bp.17.3 | Where seen |
|---|---|
| DRC `holes_co_located`: the board has 685 pairs; bp.13.5 reports 199 (the limit), bp.17.3 1, Kelvin 68. A KiCad bug, not copied: `testHoleAgainstHole` returns false for a via that shares no layer, which ends the search, so the count depends on the search tree's order | board B |
| DRC `unconnected_items`, 24 of 499 (the limit) are other items | board D |
| DRC `silk_overlap`, one more in the fork | board F |
| ODB++: everything in a folder named after the board, plus stackup, metadata, tenting and rout files | all boards |
| S-expression netlist lists the symbol libraries | all with schematics |
| Netlist leaves out a no-connect pin (J1 pin 3) | board G |

Found with bp.13.5, on the demo projects and board A:


| Difference | Where seen | Count |
|---|---|---|
| New ERC check `wired_implicit_power` ("wired hidden power input pin also connects globally by name") | pic_programmer, video, jetson | 18 |
| `bus_to_bus_conflict` reported in more cases | video | 13 |
| `no_connect_connected` reported in more cases | cm5_minima, royalblue54L_feather | 11 |
| `pin_to_pin` reported in more cases | royalblue54L_feather | 2 |
| `multiple_net_names` reported in more cases | jetson | 1 |
| Netlist leaves some pins out (J701 M2, M3, M4 and one GND pin in cm5_minima) | cm5_minima | 4 pins |
| Library parity accepts a library polygon whose last point repeats its first against the board copy without it; 10.0 reports `lib_footprint_mismatch`. The fork drops the point when it loads a footprint; ported for the switch | board A, one switch | 1 |

Not yet started: the 3D model bugs that upstream Kelvin has.
