# 026-similar: Find similar

Done
- Engine query `select.similar` (crates/engine/src/core/similar.rs); `in` says board or schematic, because some projects give a footprint and a symbol one id.
- Properties panel section, Ctrl/Cmd+Shift+I, right-click, palette (crates/app/src/shell/similar.rs). Running the shortcut again selects.
- Footprint Value and user fields editable for many parts (field.set, one undo).
- "Change footprints..." button when several parts are selected.
- Selections over 10 list 3 members, so the editable rows stay in view.
- Manual pages, shortcut table.

Decisions
- Schematic selection stays on the sheet in view; other sheets are counted, not selected.
- Kinds: footprint, track/arc, via, pad, board text, symbol, sch text, labels.

Evidence (box kelvin-4)
- Query ids equal an independent file parse (~/kelvin-build/026/similar/proof.py), 0 differences: interf_u, video, complex_hierarchy, pic_programmer, StickHub, sonde xilinx, kit-dev-coldfire (board and root sheet).
- Width edit of all similar tracks, one undo: byte identical on pic_programmer (267), kit-dev (681), ecc83-pp and sonde xilinx in current format (59, 124).
- On complex_hierarchy, zone.fill then undo moves teardrop zones to another place in the file (same lines). Happens with zone.fill alone, without this feature.
- Query time, debug build: 8-21 ms up to 31,000 board items.
- Pictures: ~/kelvin-build/026/similar/find-similar*.png

Left
- Nothing for this lane. Not tried: real mouse clicks and keys in a window.
