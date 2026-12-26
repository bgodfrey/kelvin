# 026-windows: fewer pop-up windows

Done. Branch 026-windows.

## Which windows people meet
Read from the code for three tasks: draw a 10-part schematic, lay out and route it, make the factory files. "Opens" are estimates, not usage data. "Clicks" counts mouse clicks for one edit by mouse.

| Window | Opened by | Opens per task | Before | After |
| --- | --- | --- | --- | --- |
| Text Item Properties (reference, value, footprint) | V, U, F, double-click | about 20 | 1 window, double-click + Save | 0 windows, double-click + Enter |
| Label form | each label | about 8 | 1 window each | 0 windows, click, type, Enter |
| Track and via properties | E, double-click | about 4 | 1 window | 0 windows; E again for it |
| Footprint properties | E, double-click | about 3 | 1 window | 0 windows; E again for it |
| Pad properties | E, double-click | about 2 | 1 window | 0 windows; E again for it |

Total for these: about 37 window opens down to 0. Kept: zone properties (fields not in the panel), Update PCB, plot, drill, position and BOM (flows of their own), symbol and footprint choosers.

## Decisions
- E on a track, via, pad or footprint: side panel with Width, Diameter, Size X or Position X ready to type. E again (untouched field or same selection), the panel button, or right-click Properties: full window.
- Field box: Enter saves, Escape takes back, Tab saves and goes Reference, Value, Footprint; clicking elsewhere saves. Cmd/Ctrl+Enter or All properties: full window with the typed text.
- Label box uses the last shape and style. Class labels keep the form (they need the net class).
- One frame-thread engine write added to theme/frame_touch_budget.txt.
- New tests: none.

## Evidence
- Temporary headless drive of real keys on pic_programmer (removed after): ~/kelvin-build/026/windows/proof.log. One undo step per edit; label placed; windows open only on the second E, All properties and right-click.
- Pictures in ~/kelvin-build/026/windows/: inplace-* (after), *-properties and class-label-form (before).
- 421 app tests pass, 18 ignored. cargo check --workspace --all-targets passes.

## Not proven
- Not tried by hand in a windowed app; no macOS or Windows run.
- Orchestrator review: E, type, Enter can be repeated on the same track; only E twice in a row opens the window (replayed). A refused edit after a click elsewhere says what was not saved.
