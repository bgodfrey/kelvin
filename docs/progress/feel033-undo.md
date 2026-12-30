# Undo, Redo and drafts in Properties

A board edit on C1 can be undone while looking at R1. The notice names the part and restored value. An outline shows a visible target. Show C1 reveals one outside the viewport. Back restores the previous selection, view, sheet, center and zoom. Repeated steps expose History. A subsequent edit invalidates a stale notice.

The value in the ordinary cell is always the applied value. A retained edit has its own Draft line with Resume and Discard. If the applied text changed or a multi-selection is at a different revision, the first Resume warns. A second Resume rechecks the same selection and opens the draft for editing. Only a successful write of the same text clears the parked draft. A different successful write leaves it available.

## Windows runs on 30 December

Use the directories under `output/feel-033/implementation` in the original checkout. Each scene used a fresh copy of pic_programmer, scripted keys and pointer events, the debug app and D3D12 on the Intel UHD 770. The virtual timestamps measure ordering within replay. They say nothing about physical display latency.

* `pc-undo-base/at-object.png` reproduced the mismatch. After Undo from R1, C1's heading read 100µF and the cell read 220uF. The first implementation repaired this but `pc-undo-risk/commit-alt.png` lost a genuine draft of 220uF after a different edit to 470uF.
* `pc-undo2` rendered 58 of 62. Four early Resume clicks missed the control. The headless renderer holds a pending rebuild for half a second. In `pc-undo-speed/commit-72.png` and `commit-430.png`, both values still read 100µF after Enter. At 600 ms they showed 470uF with a draft of 220uF. Properties now reads the committed design while the canvas rebuilds. Canvas tools keep their own selection against the rendered board.
* `pc-undo3` rendered 93 of 93, binary SHA-256 `3944a589a123d875aba94372982ee9a3b4316e380aa333ee2c12c853cc9f84b0`. All 11 source checks passed. `verify_undo.py pc-undo3` checked the rendered text and accessibility tree, button bounds, visible focus, duplicate keys, warnings and files. Only the five explicit Save cases wrote files. The new value appeared in all three paths at 72, 430 and 600 ms. The 80 ms Resume click reached the warning.
* The 876 × 679 drawing region from (244, 169) matched pixel for pixel between `elsewhere` and `undo`, `elsewhere` and `back`, and `switch` and `back-sheet`. Back restored R1 at 585% and the schematic at 65%. No pan, zoom or selection change is necessary to read the result.
* The existing draft test now uses a live app runtime for the board refresh. It failed with a missing LT1235 draft on the first broken path and with LT1234 shown instead of LT1236 on the second. After both fixes, 14 selected tests passed and three release cases were ignored. See `logs/draft-runtime-negative.log`, `logs/draft-early-negative.log` and `logs/draft-early-positive.log`.

## Visual checks

Inspected the PNGs named above and `pc-undo3/{undo,show,back,real-history,revision,ack,draft-dark,draft-small,long,short,commit-72}.png`. The action and result fit at 720 × 432 and the draft stays readable at 800 × 540. The long description truncates with its full accessible name and tooltip. These first images earned a B. They exposed two issues with the history description and Edited indicator, addressed below. No physical mouse, trackpad, screen reader or native window was used in these runs.

## Which changes still need saving

Undoing an edit to a saved file used to leave Edited on even when the complete text matched the saved state. The existing text round-trip test failed at the first return to that state. The first fix used one save boundary for the entire project. In `partial-negative.log`, saving the schematic while holding back the edited board then undoing the board edit still produced the original board text with an Edited flag.

Each document now remembers its own save boundary. A history entry restores a clean state only for documents that started clean and whose save boundary has not moved since. A background save failure, direct write or independent edit invalidates that document's old boundary. The same rule covers cancelling placement, undoing a draft in steps and applying a combined action.

Windows debug build 818a5ca4 rendered all 100 cases in `pc-saved-point`. I checked early, dark-show, sheet-select, small-alert, small-move and delete-again. `verify_saved.py` checked the status, history and draft controls and compared nine pairs of board files. Undo then Save left all 643,403 bytes of pic_programmer unchanged. Redo to a saved 220uF cleared Edited, while redo to an unsaved 220uF kept it. All three 876 × 679 drawing comparisons matched pixel for pixel. The timer test with History open wrote only the normal local history cache.

The first timed Back replay left focus on Dismiss. In `pc-wire1`, Back focused canvas0 on the board and canvas1 on the sheet. At nine seconds the notice was gone after Back, still usable under the pointer and still present while inspecting the other part. All 77 scenes rendered and all 11 source checks passed. The connected move names C1 and its tracks. Grid undo names the three footprints. A for the tested pointer flow, B for the descriptions of mixed schematic selections, which still give a count. Native keyboard navigation and a physical device remain open.

The 32 selected engine tests passed in `clean-point-check.log` after supplying the missing ecc83 fixture. The 40-test selection in `partial-after.log` confirmed the separate-save case and exposed three project serialization differences. See the next result in the [main notes](feel033.md).
