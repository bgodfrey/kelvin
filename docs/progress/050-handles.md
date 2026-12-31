# Edit handles, 31 December

For #297, based on #316. The board, footprint, schematic and symbol point editors keep one pending move per drag. Release applies its own coordinates and Escape discards the pending move. Board shapes use the same geometry code for preview and commit. Properties and connectivity wait for release on those shapes.

A temporary Windows debug harness opened Tiny Tapeout (309 footprints, 2,143 segments) and dragged line 0066e43e-424c-41bd-be8e-3897093374a5 through the tool dispatcher. It scheduled 125 moves 8 ms apart, feeding due moves at each 60 Hz headless frame and letting slow frames delay the next batch. Peak backlog measures frame completion against the newest input due at frame start. It excludes native input and GPU presentation.

| Run | Frames | Mean work per frame | Peak backlog |
| --- | ---: | ---: | ---: |
| 18d834fe76 | 4 | 1,888 ms | 6,553 ms |
| Coalescing alone | 19 | 56 ms | 78 ms |
| With shape preview | 62 | 8.2 ms | 24 ms |

Release took 35.8 ms. All three runs ended at (171, 75.5) mm and one undo restored the endpoint. The saved boards matched byte for byte, SHA-256 `e76583294239572f6cb9a80dc9f795c7f9ba5b2c957f16b2c2b9483a68e104e3`.

The app passed 29 focused tests plus the temporary benchmark. One Python plugin test needs its own environment. The original window-coordinate replay missed the handle and supplied no timings. Native pointer input, other platforms and saved-file comparisons for other handle kinds remain unverified.

The library pad resize and undo test passed. The six source checks covered comments, file size, duplicate functions, unused public items, test counts and swallowed errors. I inspected `arc050.png` and `arc050final.png` from the Windows `point-editor-arc-keep-center` scene at 1440 × 900, light theme. The preview follows the handles with the previous arc hidden. Properties keeps the original coordinates until release.

## Review follow-up

I inspected the Windows 1440 × 900 light-theme snapshots `holeBefore.png` and `holeAfter.png`. A temporary fixture added an inner contour to the grabbed polygon in the point-editor-angles scene and moved an outer corner. The original preview darkened the hole twice. The revised preview shows the underlying tracks and pad through it and keeps both contour strokes. The halo and label offset use shared theme values.

The extended carry test failed on the previous Undo path with zero history entries left instead of one. Undo now cancels the drag, and release drops the preview if the engine revision changed. The focused Windows run passed 29 tests with one Python plugin test ignored. All 11 source checks passed. The unrelated image-forwarding finding belongs to #316.
