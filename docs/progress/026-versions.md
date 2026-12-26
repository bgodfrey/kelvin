# 026-versions

## Done
- Engine `variant.compare` query (`core/variant_compare.rs`), factory files per version (`fab/versions.rs`).
- `kelvin pcb fab --all-versions [--zip]`, `kelvin.fab({all_versions: true})`, app export form, compare panel with marks (`shell/versions.rs`).
- Manual page.

## Evidence (25 Dec, box kelvin-f-9, pic_programmer copy with versions Lite, "No socket", Pro)
- Difference lists equal an independent script's count: Main/Lite 5, Main/"No socket" 3, Main/Pro 3, Lite/"No socket" 8.
- 60 files compared with `kicad-cli --variant`, 0 failures. PDFs compared by drawing streams; Gerber and drill headers ignore time and the "-kelvin" version suffix.
- A board with `${VARIANT}` on silk gets Gerbers per version.
- Snapshots viewed: `~/kelvin-build/026/versions/*.png` (board and schematic in both themes, export form, export run, zoom).
- Tests: reference 59, kelvin-plugins 209, kelvin-app 421, variant 12 passed. New test: 1.
- cargo check --all-targets, comments, dead-pub, dup-fn, swallow, file-size, theme-check, agent-text clean; test-bar differs by the 1 new test.

## Not proven
- Panel clicks and the From/To menus were not driven by real input, only scenes.
- Not tried on Windows or macOS.

## Decisions
- Plain KiCad files only for all versions (no board house preset).
- Parts not fitted are left out of the parts list and position file, crossed out in the drawings.
- Main version is a folder named "Main". Choosing a version in the fields table opens the comparison.
