# 026-parts

## Done
- Part ZIP (SnapEDA, Ultra Librarian, Samacsys, EasyEDA, Eagle) on the window, `kelvin parts import <zip>` and `kelvin.parts.importZip`: `crates/engine/src/parts/archive.rs`.
- LCSC number in the command palette opens the chooser and imports it; stock and price carry their read date; the part check result is shown.

## Left
- A real drag and drop on a desktop window (scenes call `dropped_file`).
- 3D placement of vendor STEP files that come without a transform is not checked.
- The several-parts dialog has no picture.
- The ZIP is read on the frame thread; a very large ZIP (limit 200 MB) would stall the window.

## Decisions
- Library writes are outside engine undo, as for LCSC import; placing is undoable.
- A drop on the board view places the footprint, else the symbol.
- The palette offers LCSC C numbers only; manufacturer numbers go through the chooser's LCSC search.
- "Keep both" names the second part NAME_2.
- No deviation entry: KiCad 10 has no part ZIP import.

## Evidence (box kelvin-f-1, 2026-12-25)
- Real ZIPs: SnapEDA 5, Samacsys 2, Ultra Librarian 3; Eagle-only and legacy-only cut from a Samacsys ZIP; EasyEDA built from a repo fixture only.
- Two parts imported, placed, `pcb update`; `kicad-cli` plotted schematic and board.
- C2040, C8734, C7950, C14663, C6186: footprints (66, 48, 8, 2, 4 pads) and symbols equal those of the base build.
- Pictures: `~/kelvin-build/026/parts/`.
- `cargo check --workspace --all-targets` clean; engine parts 34, zip 4, plugins 209, app palette 16 pass; app `scene` filter segfaulted once at exit, then passed 4 of 4.
- comments, dead-pub, dup-fn, swallow, file-size, theme-check, agent-text pass; test-bar fails only on engine 2213 > 2211.
