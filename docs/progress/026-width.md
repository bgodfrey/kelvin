# 026-width: signal type, trace width and gap

## Done
- `board.set_signal_type`, `board.signal_widths`, `board.signal_marks` (engine, so app and agents share them).
- App: "Signal type" in the side panel, "Signal Type..." while routing, "Signal" tab in Checks. Manual pages updated.

## Decisions
- The rule is a KiCad tuning profile plus net class values. No new file tokens, no deviation.
- Marks are Kelvin's own and stay out of DRC results and exports.
- Width tolerance 5%, gap 10%, plane hole 0.25 mm. Neck-downs at pads (1 mm) and stubs (0.1 mm) are not marked.
- A two layer board with no pour assumes a plane on B.Cu and says so.
- "Signal Type..." while routing ends the route, selects the net's pads and opens the section.

## Evidence (box kelvin-f-4, 2026-12-25)
- Widths against `kelvin pcb stackup`, 5 stacks, 19 values: worst difference 0.014%.
- StickHub /D+ /D-: 4 marks untouched (real gap and plane differences in the demo), 6 after narrowing one segment and cutting the B.Cu plane. The 2 new marks are at those spots.
- Jetson board, debug build: widths 224 ms, set 204 ms, marks 77 ms (240 marks), undo 3.8 ms.
- engine, app, ax library tests pass. check, comments, dead-pub, dup-fn, swallow, file-size, test-bar, theme-check, agent-text pass.
- Pictures: ~/kelvin-build/026/width/.

## Not done / not proven
- Mark text is always in mm, whatever the app unit.
- No click test of the button, chips or list: pictures come from scenes.
- The `do` preview of `board.set_signal_type` takes 16 to 19 s on Jetson (the preview's review, not the command).
- The untouched-board marks on StickHub were not each checked by eye.
