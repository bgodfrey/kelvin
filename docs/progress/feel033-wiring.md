# Wiring and moving connected parts

Windows, D3D12, Intel UHD 770. I replayed pointer motion, clicks, command search, keys and saves against private copies of pic_programmer. Evidence lives in the original checkout under output/feel-033/implementation. These are headless runs. They establish geometry and visible results, not physical input latency.

## Missed pin

I removed only the 2.54 mm VCC lead to C1. In pc-saved-point/wgap.png the running editor showed a generic hint over the work. The endpoint was 1.27 mm short. Grade C. In pc-wire4/gap-active.png the loose end is open. The button names pin 1, gives the distance and offers Snap with Tab. Moving to the button keeps the preview stable. Enter can end the wire short. The button stays available for the next decision. A fresh click, Escape or a design change invalidates it. I also inspected gap-after-dark.png, gap-click.png, test-two.png and the 800 px scene in pc-wire3/scene-tight.png. The real gap and dismissal states are grade A. The staged scene has a deletion toast from preparing the sample, grade B.

- pc-wire3 rendered 85/85. Its angled approach left a 1.27 mm stub when the stroke came back over the pin. I trimmed the returning leg and ran pc-wire4. It rendered 61/61. The same approach now saves exactly one segment, from (81.28, 168.91) to (81.28, 171.45) mm. All 130 original wires are unchanged.
- verify_wire.py compared 19 saved sets of wire endpoints, 13 visibility and pointer states and seven adverse designs. Tab and click connect the same lead as direct placement. Stopping short and dismissing preserves the shorter wire. Escape cancels, Undo removes the new lead and Redo puts it back. Continuing a loose lead from the existing endpoint also saved the correct single segment.
- No suggestion or wire addition on Tab for a no-connect flag, an electrically NC pin, a hidden pin, a crossing, a connected pin, two plausible pins or another loose endpoint. Modified Tab did not join. Rechecked the 0.635 mm sample on pin 3. An explicit action is required. The same path check serves the engine command and the preview.
- The focused Ubuntu engine run initially lacked the sallen_key fixture. With the stock reference restored, 13 passed, 0 failed. Windows source checks passed 11/11.

## Move and Drag

At C1, M now explains that tracks stay in place and names the current Drag shortcut. D takes the same grip into the router. M changes back without shifting the part. The drag readout uses the paths the router proposes. It identifies separate or branched paths instead of adding their lengths together. The preview checks the actual pad shape and copper layer for a stranded end.

- Inspected pc-wire-base/drag.png and stay.png, pc-wire3/drag-track.png, footprint.png, drag.png, shift-key.png, toggle.png and dupe-check.png. The connected part shows the consequence of each choice at the cursor. Grade A for the normal and multi-track previews.
- verify_copper.py checked seven board pairs. At (110.99, 78.367) mm, Move kept all 370 track segments. Drag changed three VCC segments. The preview said 29.23 mm, down 1.98 mm. The independently walked path between the fixed endpoint and first branch measured 31.2052561 mm before and 29.2294610 mm after.
- The larger drag changed VCC and Net-(U4-FB+). It showed two paths. Escape, switching and cancelling, and dropping then undoing all recovered the original board bytes.
- In pc-viaends/dupe-d.png, D during copy placement lost the copy. In pc-wire4, D leaves the copy in hand. Placing it added one footprint, preserved every original position and all copper, and cancelling left identical bytes. Board Duplicate still inherits C1's reference. Check annotation separately from copy placement.

The child work preceded the integration. Its two baseline app failures were repaired in 116617bb8e. Native interactive devices and long-session performance remain separate checks.
