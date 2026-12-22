# 022 PR #57: several PCB layouts for one schematic

Branch `022-pr57-layouts`: the PR's three commits, a merge of main, then ours. Brief: `~/kelvin-build/briefs/022-pr57-layouts.md`. Seat `seat-app3`.

## Done

- UI: the title-bar "Layout" control is gone. Layouts are in the project menu, File > PCB Layouts (board editor) and the palette; one "New layout" dialog; "Manage layouts" dialog.
- File safety: name checks, copy and delete roll back on failure, rename and delete wait for history, root project file is kept, a second tab on the folder leaves the first tab's draft alone, BOM and CPL fields read the shared sheet.
- Scenes `layout-*` in `shell/layouts/scenes.rs`.
- Manual section and `site/manual/board/index.html`.

## Proof (2026-12-22, seat-app3)

- 13 one-line breaks, each made its test fail; the engine assembly test passes again after its restore.
- `cargo test -p kelvin-app`: layout 42 passed, workspace 58 (1 ignored), saving 15, menubar 1, project_menu 1. `cargo te vcs::` 127 passed (4 ignored), `fab::assembly` 12.
- `cargo check --workspace --all-targets` 0; `cargo xtask` comments, dead-pub, dup-fn, swallow, test-bar, theme-check: 0 problems. Size check 0 over.
- KiCad, on files Kelvin wrote from a second layout (resistor placed and annotated there): netlist 63 to 64 components, new R22, none lost or doubled; R22's instance is under project "pic_programmer". Both boards: DRC 46 violations (46 footprint library warnings, as before), 0 unconnected. Parity on the root board: 1, the missing R22 footprint. ERC 49 to 52, all three from the unwired R22.
- Snapshots: `~/kelvin-build/022/pr57-layouts/layout-*.png` (light and dark; 1440, 960, 640), judged.

## Remaining

Nothing in this lane. The orchestrator pushes and merges.

## Known limits

- `kicad-cli pcb drc --schematic-parity` finds only `<board>.kicad_sch`, so it cannot check a sibling board. KiCad's own behaviour.
- Two tabs in one folder share local history (as before the PR).
