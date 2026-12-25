# 023-cleanup

Brief: ~/kelvin-build/briefs/023-cleanup.md. Survey: ~/kelvin-build/023/cleanup/survey.md. Box: kelvin-4. Base: 49209291d2.

## Done
- Stage 1 survey (2026-12-23).
- Stage 2, one package per commit: rendered films and site pictures (125 MiB) and the pf-drc compare scripts; unused imports and `mut`; uncalled functions, constants and statics; dead test-only modules; the theme check now reads past a file's first test item, and what it then found is fixed; desktop test-driver helpers; uncalled ported items; one wildcard matcher and one filter chip; the 3D marks cache holds its sheets, not their address; the joined `mod` line in engine `core/mod.rs`.

## Numbers
- Rust: +121 -1480. engine +22 -749, app +76 -654, ax +4 -48, render +0 -16, api +2 -7, xtask +23 -81 (all files of each crate). scripts -133.
- Tests at 8ff3338b79 (box): engine 3028 passed 161 ignored, app 506 passed 47 ignored, render 84 passed 33 ignored, all source checks and network-check pass. ax, api and xtask tests passed at c02438f52d, unchanged since. engine test-count line 3290 -> 3289 (the test of the removed legacy hotkey parser).
- `cargo check --workspace --all-targets`: PC and Mac mini pass at 8ff3338b79.
- Cold release build of kelvin-app + kelvin on kelvin-4, one run each: 358 s before, 365 s after. kelvin-app 194915560 -> 194974592 bytes, kelvin 116446528 -> 116414792.
- Snapshots judged: manager-jobset, manager-jobset-log, net-inspector, search-pane, sheet-net-navigator, history-open, footprint-editor-display-origin. Not judged: vertex pane row number, confirm dialog count, "N undone", footprint match count, the scrolling of the history list and of the form help pane. No before pictures.

## Left, and why
- Joined declaration lines in app keymap.rs, shell/mod.rs, palette/menubar.rs and render/scene.rs: each file sits exactly at its file-size budget, so splitting a line needs a real file split.
- Router ports (branch 030-router), clipper oracle and kernel fuzz, xtask oracles and benches, tools/, scripts/mac-ax-probe, scripts/test-refs.sh, vendor.
- Items only tests call, where the tests guard a port.
- Unused fields that look like unfinished ports: pcb_array numbering (ArrayPadNumberProvider: Create Array pad numbering looks unwired, check as a possible missing feature), pcb_route_tune lengths, pns counters, xray reused counters.
- Warnings in files 023-attach-sim touches: NoArgs in ax/mod.rs; OnceLock in sim/simulator/ngspice.rs (Windows).
- Windows-only warnings: `existing` in atomic_file.rs (save path), `field` in vendor/rune minimize.rs.
- frame_touch_budget.txt is also edited by 023-attach-sim; merge-tree merges it cleanly.
