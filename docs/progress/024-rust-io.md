# 024-rust-io: engine importers, exporters, schematic, project files, plot, fab, fonts, simulation

Branch `024-rust-io`, started from `fe4440934c`. Brief: `~/kelvin-build/briefs/024-rust-common.md`. Tools: `~/kelvin-build/024/rust-io/`.

## Scorecard

Counts per 1,000 non-test lines, by `score.py` over the area of this lane.

| Measure | Start | Now | Bar | Met |
| --- | --- | --- | --- | --- |
| clone | 12.4 | 12.0 | 12.3 | yes |
| casts | 16.5 | 9.6 | 9.65 (half of Kelvin's 19.3) | yes |
| indexing | 32.7 | 22.6 | 20.7 (half of Kelvin's 41.4) | no; 20.7 without the four folders below |
| to_string, to_owned | 12.3 | 11.0 | 4.7 | no |
| collect | 8.6 | 8.7 | 3.7 | no |
| unwrap | 0.7 | 0.7 | no worse | yes |
| expect | 2.6 | 2.6 | no worse | yes |
| allow | 0.2 | 0.2 | no worse | yes |
| 99th percentile function length | 104 | 100 | no worse | yes |
| functions over 100 lines | 1.13 % | 0.99 % | no worse | yes |

Non-test lines went from 262,276 to 259,211. With the `tests_*` files left out, the figures are clone 12.1, to_owned 10.8, collect 8.6, casts 9.7, indexing 22.5.

Lane 024-rust-pcb edits `pcb/export/{step,odb,ipc2581}` and `pcb/export/vrml/libtess`, so this lane left them alone. Without them the area has casts 9.1 and indexing 20.7. Against this area's own start (16.5 and 32.7), casts fell 42 % and indexing 31 %, so neither is halved by that reading.

Why the three open numbers stand:

- `collect`: a sample of 110 sites showed that most build a value that is kept, sorted, or read more than once. The raw count went from 2,264 to 2,244, and the line count fell by about the same share.
- `to_owned`: 2,846 calls left of 3,232, spread over some 700 files. Most fill an owned field of a model, a report or an error. Lower numbers need borrowed or shared text in the model types, a change of its own.
- Indexing: what remains is mostly typed handles into arenas (`sch/connectivity`, the outline tree of the PDF writer, `xnode`) and JSON keys.

## After the merge of 024-main

The table above is the lane alone. With 024-main merged (`1864d6a1b9`, `fc6e0643cf`) the area has 261,385 non-test lines: unwrap 0.7, clone 12.1, to_owned 11.1, collect 8.9, casts 9.3, indexing 21.9, expect 2.6, allow 0.2, p99 100, 0.99 % over 100 lines. The same three bars stay open; casts and clone stay met.

15 files conflicted. Each keeps the behaviour of 024-main. `SimError` and `DesignBlockError`, which 024-main still used, are `IoError` now. New code of 024-main broke the lints at 20 places, all repaired.

## What changed

- One `IoError` for all importers, with its cause.
- Schematic connectivity, bar codes, potrace, nanosvg, PADS, gEDA, Fabmaster, Altium, EasyEDA, x-ray, PNG and JPEG reading: typed points, cursors, slice patterns and iterators in place of index loops.
- The CADSTAR board loader borrows its archive. It copied each board, figure, text, net, component and template before.
- Float points become integer points through `V2D::to_v2` at about 50 places that cast both coordinates by hand.
- The number, header and variable parsers of the DXF reader, `wx_file_config`, the BOM model and the annotator walk text by slices.

## Lints

`[workspace.lints.clippy]` in the root `Cargo.toml` denies the `correctness` group (without `approx_constant`: ported literals stay) and 20 single lints. Every other lint is off. Each member has `[lints] workspace = true`. The Linux check job of `ci.yml` runs `cargo clippy --locked --workspace --all-targets`. A `dbg!` and a `.cloned()` on integers, put into the launcher as a trial, failed the run. Not on the list because lanes that own the files are at work there: `manual_let_else`, `uninlined_format_args`, `implicit_clone`, `clone_on_copy`, `needless_borrow`, `semicolon_if_nothing_returned`, `explicit_iter_loop`. Each has fewer than 65 places left in the workspace.

## Proof

All old-against-new comparisons use a `perf` build of `fe4440934c`.

- Exports: `compare.py`, 5,362 runs of 20 kinds of export and check over every corpus project. Two files differ, `ZoneFill-4.0.7` and `tools/newstroke/font` in `pcb drc`: the known listing order of the base.
- Foreign files: 19,220 runs of `pcb import`, `sym upgrade`, `fp upgrade` and `pcb export vrml` over the corpus and 40 damaged copies of each foreign file (`imp.py`), with UUIDs and times masked and UUID-ordered items sorted. No difference.
- X-ray: 326 JSON reports, no difference outside the timing fields (at commit `790e8bcd55`; later commits changed only two short expressions there).
- Fuzz, old function against new, no difference: zint 2.7 M, bus names 30 M, potrace 400 k bitmaps, kiid 20 M, Bezier 3 M, CSV 5 M, SVG 600 k and 1,433 real files, PADS 3 M damaged files, PNG 150 k images, JPEG headers 2 M, splines 4 M, DXF numbers with BOM and annotation text 6 M, `wx_file_config` 1.5 M.
- Tests at the merge `1864d6a1b9`: `cargo test --workspace`, 4,420 passed, 0 failed, 254 ignored.
- After the merge: `compare.py` with `perf` builds of 024-main (`6edf22ecbd`) and of `fc6e0643cf`. Three `pcb drc` reports differ: `ZoneFill-4.0.7`, `tools/newstroke/font`, `drc_proto/basic_hole_clearance`. In 40 runs of each build on each file, both builds changed the order of the findings from run to run and always gave the same set of lines, UUIDs masked. The import, fuzz and x-ray comparisons were not repeated on the merged tree.
- Clippy, `cargo check` and the source checks passed again at `fc6e0643cf`; the tests ran at `1864d6a1b9`, before the last two commits of 024-main (plugin host and app). The tests of `kelvin-plugins` passed at `fc6e0643cf`, 233; those of the app were not repeated.
- Source checks: `comments file-size dup-fn dead-pub swallow test-bar words`, each run alone.

No claim is made about speed.

One fault of the proof itself: an earlier `imp.py` ran the VRML export on the files in the reference corpus of box `kelvin-1`, and Kelvin wrote 305 `.kicad_prl` files beside them. One test failed because of them. They are deleted, `imp.py` works on copies now, and nothing else in `~/ref` changed.

## Damaged files (2026-12-24)

The orchestrator decided that a damaged file must never end Kelvin. Fixed, with four entries in `docs/deviations.md` under "Lane 024-rust-io":

- A count or size that the file cannot hold is an error: `claimed::check` for Altium, DXF, legacy boards and libraries, Gerber and drill repeats, images and raw files. PADS has a limit of 250 layers, KiCad's own (`pads_parser.h:103`).
- An Altium library symbol without a display mode is an error, and a polygon without points is left out.
- The DXF spline code ends for close or decreasing knots. It also read past its lists for such knots.
- Angles such as 1e30 are reduced in one step. The loops ran forever in PADS, Altium and DXF.
- The copper reader of a Gerber set (Kelvin's own, no port) refuses copper beyond 2.1 m. One such zip kept the polygon clipper busy for more than 80 s.

Proof, on box `kelvin-1`, scripts in `~/kelvin-build/024/rust-io` on the MacBook:

- `replay.py`: every saved damaged file, all of which ended or hung an earlier build, now ends with an error or a result.
- `crash.py`: random damage to every foreign file, 4 GB and 20 s for each run. The unfixed build failed in 25 of 38,657 runs. The last round of the fixed build: 36,958 runs over PADS, Altium, CADSTAR, Eagle, legacy, EasyEDA, Allegro, DXF, Gerber, drill, zip, image and raw files, no abort, panic or hang. The corpus has no raw file, no GIF and no spline with close knots, so `seeds.py` makes them.
- `spl2`: 289 million random splines, old code against new. The same bits where the old code ended.
- `angles.rs`: 111,748 angles over 360,000 degrees, KiCad's loops against the new code. The same bits.
- `same.py`: the 463 undamaged foreign files through the build before and after, UUIDs and times masked and lines sorted. No difference.

After that, `024-tokens` was merged (`98b09cedee`): 4 conflicts and 3 type errors, no clippy finding. Clippy, `cargo check --workspace --all-targets`, the six source checks and theme-check pass. The tests of engine, plugins, app, api and render: 4,012 passed, 0 failed, 246 ignored. The crash runs were made before this merge and not repeated.

No test was added: the count is capped, and each fault needs a damaged file that no weaker test stands in for.

## Findings, not changed

1. PADS shortcut pin tokens that hold both non-ASCII bytes and `{}`: the old code read each byte as one character, the new code keeps the text, as KiCad does. No corpus file and no fuzz case has one.
2. Fixed in round 3: the Gerber zip reader loaded an entry with a wrong checksum without a message.

## Not touched

The save, history and recovery files of `vcs/` and the updater need the `verify-save-recovery` and `verify-update-launch` runs, so they got no rewrite. Three small edits are there: `core/save.rs` passes an `Option<&mut _>` on without `as_deref_mut`, `update/unpack.rs` passes `bad` instead of a closure, and two tests changed a literal and a borrow.

## Round 3 (2026-12-24): the weakest code by measurement

Tools on the MacBook in `~/kelvin-build/024/rust-io`: `smells.py` counts patterns by area, `prof.sh` counts allocations and takes the best user time of three runs, `prof.c` with `top.py` samples stacks by CPU time or by allocation. Numbers below are of the optimized build on `jetson-agx-thor-baseboard` (the largest demo board). Loading the board and writing its position file makes 0.57 M allocations; the rest is the work of each job.

| Rank | Place | Count before | What is weak |
| --- | --- | --- | --- |
| 1 | `pcb/plot/start.rs`, `initialize_plotter` | 25 % of the CPU time and 26 % of the 18.4 M allocations of the Gerber export | the bounding box of the whole board, with every text laid out, once for each output file |
| 2 | `plot/gerber.rs`, `emit_dcode` | 22 % of the allocations, 11 % of the time | a new `String` for each point |
| 3 | `plot/gerber.rs`, `plot_text` | 19 % of the allocations, 8 % of the time | to read |
| 4 | `plot/gerber_metadata.rs`, `format_net_attribute` | 13 % of the allocations | five strings for each item, also when nothing changed; UTF-16 and back for each name |
| 5 | `pcb/export/ipc2581`, `add_xy` and `float_val` | 34 % of 14.5 M allocations | a new `String` for each coordinate, grown twice |
| 6 | `pcb/export/hash_eda.rs`, `write_shape_key` | 15 % of the IPC-2581 allocations, 5 % of the time | the key grows from empty; two point lists for each shape |
| 7 | `pcb/export/odb`, `add_system_attribute`, `gen_legal_entity_name` | 33 % of 7.4 M allocations | the name of the same attribute made legal for each stroke of each letter |
| 8 | `geom/shape_poly_set/split.rs`, `CrossingChain::new` | 30 % of 22.9 M DRC allocations, 8 % of the time | a list for each chain |
| 9 | `pcb/expr/functions.rs` | 20 % of the DRC allocations | a copy of each string argument, an `Arc` for each true or false |
| 10 | `plot/pdf.rs`, `circle`, `pen_to`, `emit_set_rgb_color` | 18 % of 3.5 M allocations | a new `String` for each operator |

By pattern (tests left out, areas of other lanes left out): `xtask` has 594 `Result<_, String>` and 28 index loops, `engine/core` 70 and 121, `app/shell` 130 and 11, `engine/geom` 115 index loops and 2,253 integer casts (most in ported Clipper code). `app/shell/actions.rs`, `run_unflashed`, is the longest function with 733 lines, one `match` with an arm for each action.

### What changed

Ranks 1 to 10 of the table (`2cc4bee8a6`), and:

- `fab_check.rs`, one function for eight checks, is split into `layers`, `package` and `drills` (`ce9f4b7cd6`).
- The scene gate of `xtask`, a `run` of 459 lines, is `scenes/gate.rs` with one function for each check (`ce9f4b7cd6`).
- `copy_rule_area_contents` copies routing, other items and placement in three steps; the parent of a group comes from a map (`81da4ae19e`).
- The DRC finds the net tie group of a pad without a map of all pads of the footprint for each pair, and reads net class names without a copy (`f6b8bd84ff`).
- `ShapeLineChain::clear_arcs` drops all arcs in one pass (`27ec95b5c2`). It scanned every point once for each arc.

### Measurements

Box `kelvin-1`, optimized builds (`opt-level` 3) of `6fd399a2c6` (before) and `f6b8bd84ff` (after). Allocations of one run on `jetson-agx-thor-baseboard`; user time in interleaved runs, 7 of each build (`ab.py`). The rows marked * were measured at `ce9f4b7cd6`.

| Job | Allocations before | after | Best time before, s | after, s | Best | Median |
| --- | --- | --- | --- | --- | --- | --- |
| Gerber * | 18,359,869 | 3,799,211 | 2.975 | 2.227 | -25.1 % | -22.6 % |
| DRC | 22,912,640 | 13,317,765 | 7.623 | 7.162 | -6.0 % | -2.7 % |
| IPC-2581 | 14,493,709 | 8,476,227 | 3.112 | 2.993 | -3.8 % | -3.1 % |
| PDF * | 3,496,820 | 2,479,982 | 1.923 | 1.883 | -2.1 % | -3.6 % |
| ODB++ * | 7,407,744 | 4,288,335 | 3.504 | 3.467 | -1.1 % | -1.3 % |
| SVG * | 2,447,537 | 2,024,022 | 1.545 | 1.559 | +0.9 % | -0.5 % |

Only the Gerber gain is far above the noise. The changes behind PDF, ODB++ and SVG stay because they read better and allocate less, not for speed.

### Proof

- Exports: `compare.py` with builds of `6fd399a2c6` and `27ec95b5c2`, 5,362 runs, 109 differ. In 104 of them only fresh UUIDs of old files differ, in 3 IPC-2581 files only the `NOREF_` names made from such UUIDs, in 2 (`ZoneFill-4.0.7`, `tools/newstroke/font`) only the known random order of the DRC findings (`classify.py`).
- Checksum warning: the copper file of `GERBER-RoyalBlue54L-NFC-Antenna.zip` with one changed digit and the old checksum. `kelvin.fab.read` gives `warnings: ["The checksum of the zip entry RoyalBlue54L-NFC-Antenna-CuTop.gbr is wrong, so the layer may be damaged"]`, and `kelvin.import` has the same line in its notes and writes the board. The undamaged zip gives no warning. The Gerber viewer, EasyEDA zips and `kelvin.export.fab_check` were not run on a damaged zip.
- The file of the first report (`c-6-89-any-GERBER-RoyalBlue54L-NFC-Antenna.zip`) is refused now, because its damaged copper reaches further than a board can.

- Fuzz on the merged head (`f6b8bd84ff`), once, 12 minutes, 4 GB and 20 s for each run: 623,134 runs, no abort and no panic, 4 hangs. Three were one fault, an Altium stackup whose links form a loop (`45173784c9`). The fourth was an Allegro board with a circular chain of segments, which gave 50,000 arcs to the quadratic `clear_arcs`. It took 45 s before and takes 11 s now, one run of each beside a test run. Reading the other link loops showed one more, the holes of an Allegro shape (`6b31fafc1f`); no file shows it. `replay.py` at `27ec95b5c2`: all 34 saved files end. The long run was not repeated after the fixes.
- Undamaged foreign files (`same.py`): the 463 files give the same result before and after.
- Scene gate: the old and the new `xtask` with the same app on three simulator scenes, once with the contract and once with three wrong lines added. The same report and failures. The picture of `simulator-ac` changes from run to run with the old gate too, so its determinism probe can fail at random. The full gate over 1,388 scenes was not run.

### Left alone, already good

`plot/fmt.rs`, the pinch and overlap search of `split.rs`, `project/zip.rs`, `font/layout.rs`. Long but true to KiCad: `pcb/drc/eval.rs`, `inspection_clearance.rs`, `core/pcb_cleanup_tracks.rs`, `core/pcb_cleanup_graphics.rs`. One `match` with an arm for each action: `api/pcb/query_shape_poly.rs`, `run_unflashed`. The about 20 `&Vec` and `&String` parameters left are not in hot paths. The deflate of ODB++ costs time, but its bytes must stay. The DRC profile is flat: no function has more than 4 % of its own.

### Checks at the end of round 3

Tests of engine, plugins, api, render, ax, app and `xtask` at `27ec95b5c2`: 4,253 passed, 1 failed, 251 ignored. At `cb0a9ccff4` the same set passed whole, 4,254. The failure is `project::manager_tests::a_lock_held_by_a_live_handle_is_reported_and_a_dead_one_is_not`, line 166: the lock is still held after its file is closed. It passed 40 times alone and 12 times with the other project tests, and this branch does not change the lock code. A child process that another test starts at that moment can inherit the open file; that cause is likely, not proven. The seven source checks pass.

## Round 4: embedded 3D models for each footprint

An embedded model was looked up by its file name for the whole board. When two footprints embed different files as `body.step`, both showed the file of the last footprint, and a footprint without the file showed it too.

- `ModelOrigin` (`model3d/resolver.rs`) says where a model name comes from: the folder of the footprint's library, the board and the footprint. `FilenameResolver::resolve_path` takes it and looks in the footprint's own files, then in the board's, as KiCad's `ResolvePath` does. The 3D view, ray tracer, studio, stand-ins, STEP, VRML, IDF, glb, pcb3d and the message about missing models use this one lookup.
- Removed: `embedded_models`, `ModelCache.embedded`, `load_embedded`, the STEP decoder of the 3D view (`embedded_step`), and two copies of the search for the library folder.
- The temporary file of an embedded file has KiCad's name, `kicad_embedded_<checksum>.<extension>`. So a VRML export with a models folder writes one file for each model. Before, both were `body.wrl`. A file without a checksum is not opened, as in KiCad.
- The 3D view keeps its models under the checksum (`model_key`). KiCad's OpenGL view keeps them under the name and has the same fault; `docs/deviations.md` has the entry, open for the orchestrator.

### Proof

`embed_board.py` in `~/kelvin-build/024/rust-io` makes the board: CUBE and SPHERE each embed their own `body.step`, BOARD names the file and has none.

- Pictures (`r4/all.png` there): before, three spheres; after, a cube, a sphere and nothing on BOARD. This holds for the ray tracer in both qualities, the studio picture (`r4/st-hero.png`), and the app's 3D view in the classic and studio look (`r4/3d-grid.png`, `r4/3d-turned.png`). The app says that 1 model could not load, which is BOARD.
- STEP: after, one sphere and one cube; `kicad-cli` also reports a missing model only for BOARD. VRML with a models folder: before, three links to one file; after, two links to two files.
- The third footprint that takes the board's file is proven only in the test `a_changed_file_is_read_again_and_an_embedded_model_loads_until_it_is_removed`, for the lookup and for VRML. A board file cannot show it: when a board is loaded, a file of the board replaces each footprint file of the same name (KiCad's `BOARD::FixupEmbeddedData`).
- Corpus: 10 boards, 5 of them with embedded files, 8 exports each with a build of the parent commit and of this one. Only dates, temporary folders and the file names of linked VRML and pcb3d models differ.
- `jetson-agx-thor-baseboard`, interleaved runs, CPU time before and after: render 6.33 and 6.37 s (best of 10), studio glb 7.29 and 7.44 s (best of 4), STEP 2.01 and 2.00 s (best of 9). VRML, wall time, best of 5: 9.19 and 9.29 s. The medians differ by less than 1 %.

### Found, not changed

- Saving loses the second file. A board file holds the data of embedded files once for each name, in KiCad and in Kelvin. After `pcb upgrade --force` of the proof board with either program, both footprints have the cube, and the sphere is gone without a message.
- KiCad's STEP export also tries embedded files with the same base name and another extension (`exporter_step.cpp`). Kelvin looks only beside the resolved file.

### Checks at the end of round 4

Tests of engine, plugins, api, render, ax, app and `xtask`: 4,254 passed, 0 failed, 251 ignored. The changed test fails when the board's file is taken before the footprint's. `compare.py` against the parent commit: 5,362 runs, 109 differ, 103 only in fresh UUIDs, 3 in the known random order of the DRC findings, 3 in `NOREF_` names made from such UUIDs. Clippy and six of the seven source checks pass. `theme-check` fails on `vcs/scenes.rs` and `viewer3d/studio.rs`: each has 7 places that touch a file where 5 are allowed. This branch does not change either file; the fault came with the merge of 024-tokens.
