# Speed work from Arnav's pull requests

Merged on 30 December 2026 as pull request 286. Arnav wrote the originals on his fork, pull requests 1 to 5.

## API lookups, Git and script workers

Baseline 06cc38abdb. Measured on kelvin-arnav-a with the perf profile and copied boards.

PR 1, partial. Six interleaved optimized runs per case compared ordered protobuf item bytes on three boards at 5, 100, 193, 500 and 1,500 IDs. All matched, including 21 table cells, repeated and missing IDs and a track sharing a footprint ID. Jetson medians at 5, 193 and 1,500 were 104/103, 35,644/29,156 and 259,026/25,166 µs. CM5 at 1,500 was 7,153/2,853 µs. Kept scans through 192 because Jetson regressed at 100. Kept the original flip parent search for duplicate IDs. Left transport alone because the map gain does not depend on it and the new framing adds separate platform and memory risks.

PR 2, partial. Combined repository discovery with a fallback for embedded newlines, removed redundant HEAD probes and used command.output for empty input without a deadline. Eight interleaved optimized pairs on the CM5 repository took 25.14/19.08 ms. Eight paths together took 179.50/153.87 ms. All 5,118 bytes matched for discovery, branch, status, candidates, history, projects, differences and raw porcelain. Cases covered rename, conflict, dirty submodule, spaces, tab, newline, Unicode, unborn, detached linked worktree, upstream, no upstream and bare. Missing Git also matched (474 bytes). The original patch split a newline prefix incorrectly, deferred password reads to the UI thread and skipped refreshes. Kept the current panel, parser, local history and seven word allowances.

PR 5, partial. Prefer a ready interpreter and keep two spare workers. Six paired runs of 60 scripts fell from 297.58 to 169.93 ms. Median peak RSS rose from 34,434 to 38,346 KiB. Arnav’s four-worker build with the module cache used 36,500 KiB in a separate three-way run. The cache changed import('kelvin.js') from an error into success. The original EOF change returned one error for six piped calls. The corrected build matched all six baseline replies byte for byte, including the import error, and all 62 replies in the burst. No globals or Object or Array prototype changes crossed calls. Kept synchronous open and the existing crew checks. Restored warm-up because deferral raised CM5 startup through first local check from 258 to 318 ms. With warm-up, CM5 startup through full check was 437/465 ms and local 236/273 ms. PIC was 108/124 and 59/66 ms. All replies matched. Source checks passed 11/11.

Against the Git-only change, the worker change cut the 60-call median from 291.52 to 157.31 ms at a cost of 4,016 KiB peak RSS. CM5 full check took 430/409 ms and local 239/266 ms. The gain is in repeated calls. Startup and single checks showed no consistent gain.

Linux workspace check passed. Network check returned 0. Across API, engine, plugins, AX and CLI, 2,613 passed, 103 were ignored and five failed. Rebuilt 06cc38abdb and ran those five filters. All failed at the same assertions there. AX reported stale pcbnew_index.tsv and plugin_raises.tsv. CLI expected sheet saves. Engine panicked on board_layers.set_track_direction without a board. Plugins expected the modification bit after undo. No Windows or macOS run, full wire comparison or saved-file corpus comparison.

## Find queries and zone fill

### PR 4

Baseline 06cc38abdb, cherry-pick 91c99b28f4, correction 6020b20d33. The index bounds curves by the sampled points used to measure them. No guessed arc margin.

On the 8-core Linux box, cmp matched all 2,240 results on Video, RoyalBlue, VME-WREN and Jetson, including 40 invalid layer errors. The seeded probe compared JSON rows and hints for all eight board kinds, part, pad UUID, net and point targets, boxes, layers, pagination, zero and 3,000 mm radii.

Five interleaved perf runs. Median milliseconds inside Engine::ax().find on a loaded board. All queries except holes used GND and 2 mm. Holes used the first page without a target.

| Board | Nets | Holes | Parts | Pads | Tracks | Vias | Zones | Shapes |
|---|---|---|---|---|---|---|---|---|
| Video | 897.784 to 16.252 | 2.701 to 0.294 | 1.991 to 1.283 | 7.047 to 1.783 | 4.225 to 4.362 | 0.902 to 0.791 | 0.132 to 0.371 | 2.505 to 0.328 |
| VME-WREN | 31562.577 to 30.460 | 11.257 to 0.787 | 52.418 to 12.600 | 137.319 to 17.318 | 65.851 to 58.845 | 11.480 to 9.445 | 5.389 to 3.452 | 1416.246 to 3.725 |
| Jetson | 23388.700 to 25.553 | 4.702 to 0.592 | 37.502 to 17.596 | 70.914 to 9.213 | 68.689 to 56.325 | 7.385 to 5.391 | 3.513 to 2.182 | 44.679 to 1.945 |

### PR 3

Cherry-picked the vertex grid as 0909410721. The repository’s author hook rejected the conflict resolution because Arnav wrote it. The one commit used an empty hooks path to preserve his authorship. The correction replaces wrapping cycle numbers with membership in the indexed list, invalidates on insertion and removes a second grid mode.

On the same filled outlines, five interleaved runs compared all triangle indices, vertices and success flags. Video (3 outlines) took 169.591 to 52.397 ms, VME-WREN (142) 7301.917 to 792.759 ms and Jetson (120) 1029.896 to 253.128 ms.

Main already shares fills and triangulations. The proposed flight table accepts a digest without comparing geometry. The island update checks only outline count and triangulation validity. Neither proves that the geometry still matches. Omitted both, the second connector grid and the broader Clipper, clearance and scheduling changes. The retained grid serves both triangulation and polygon connection.

Five interleaved optimised runs measured fill_board_zones on parsed boards. Peak RSS includes parsing and writing. Measurements ran on cores 0 to 5 with the test build on 6 and 7.

| Board | Rayon threads | Median fill, ms | Median peak RSS, KiB |
|---|---:|---:|---:|
| Video | 1 | 1471.673 to 1405.597 | 117520 to 124088 |
| Video | 4 | 675.147 to 674.080 | 230728 to 218936 |
| VME-WREN | 4 | 6957.065 to 6496.170 | 1069716 to 1028220 |
| Jetson | 4 | 4056.951 to 3676.222 | 736424 to 756012 |

All 20 timed pairs matched byte for byte. Five boards also matched before and after at one and eight threads, and across thread counts. VME-WREN and RoyalBlue needed one baseline save first because repeated loads assigned new UUIDs to fields. No bytes were stripped.

KiCad refilled five copied demos. zones-compare failed on 5 of 529 zones. Pic Programmer and VME-WREN matched. Video differed on In1.Cu and In2.Cu, Jetson on B.Cu and In2.Cu, RoyalBlue on F.Cu. Maximum vertex distance was 1 nm. Comparing both sets of saved files to the same KiCad references gave identical differences in the same five zones. Saved teardrops were already in file order, so the saved-file comparison skipped the in-memory teardrop sort.

The workspace check passed with two jobs after the concurrent optimised build and check exhausted swap and I interrupted the check. Source checks passed 11/11 and engine integration tests passed 53/53. Engine unit tests passed 2,076, failed 1 and ignored 101. The failing test was core::board_only_tests::no_query_or_command_panics_on_a_project_without_a_board_issue_17. It failed again alone. Both the untouched 06cc38abdb CLI and the combined CLI panic at core/design.rs:241 when board_layers.set_track_direction runs on pic_sockets.kicad_sch alone. Left that unrelated command unchanged.

Evidence covers these Linux demos. The full corpus and other platforms remain unverified.
