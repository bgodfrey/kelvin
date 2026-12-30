# VME refill cuts near IC31

Find the missing strip of copper before picking a route to remove. Two 0.60 mm vias reproduced two breaks in KiCad. In both examples a different net runs much closer to the chip pin.

## First harvest

On kelvin-c-1, `~/finish/runs/hold-full-v/vme/router/log.txt` shows 21 failed inspections (rounds 0 through 20). The first offer came at 759.121 s, 178.912 s after the preceding routing round. From round 9 through 20 the router removed 50 path slots, including 44 on rounds reporting splits. The split counts on those rounds were 19, 9, 6, 5, 4, 1, 1, 1. A round reporting bad paths can skip the split check.

At 040-finish c57b050224, `pcb_route_check.rs::split_off` returns the first pad of each smaller piece of a formerly connected group. That pad can be at either end of a long strip. In `pcb_route_mesh/judge.rs`, `between` accepts a path that comes near the pad's group and any other group of that net. The two hits can be at opposite ends of the path or on different layers. The shortest qualifying path wins. A piece with no surviving fill cannot supply its own hit.

In `pcb_route_mesh.rs::salvage`, even the early checks for bad paths spend turns against SURE_CUTS. After turn 15 it discards every identified cut. This also holds in `hold-src.tgz`. In `negotiate.rs`, `nearby` ranks foreign paths by distance to the representative pad on any layer with a pour for that net, plus all vias. Rounds 17, 18 and 19 removed 2, 4 and 8 paths for one reported split each. Those 14 slots span ten names, including P1V8AUX_PG, IC31-VDRV and IC31-BOOT_A. The log omits pad IDs and path coordinates. It cannot establish which removals were necessary or whether the same piece persisted. Hold had no routed board at 1,015 s.

## Two measured cuts

Coordinates are in mm. Match top copper zones by UUID prefix in the VME router directories under `~/finish/runs`. Both have 0.25 mm minimum thickness. The input has no tracks or vias.

* **C300 pad 1, 50469e91.** At y = 193.847 the input and bed-full-v fill x = 142.639595 to 143.595505. Storm leaves that section empty. Its F_WR_DAC_SYNC via at (143.027, 193.847) leaves just 0.087405 and 0.268505 mm on either side before clearance. Even 0.10 mm clearance rules out both passages. From IC31 pin 5 the via is 1.037 mm away and a BOOT_D track endpoint is only 0.364 mm away. From L18 pin 1 five other vias are within 2.21 mm while the cutter is 3.62 mm away.
* **C298 pad 1, b308125f.** At y = 183.847 the input fills x = 143.896745 to 144.556395. In bed-full-v the P1V8AUX_PG via at (144.327, 183.847) leaves 0.130255 mm on the left and extends past the right edge. From IC31 pin 34 at (144.391125, 185.957175), a BOOT_B endpoint is 0.436 mm away and a P12V via is 1.895 mm away. The cutter is 2.111 mm away. Storm also splits this zone, with P1V8AUX_PG at (143.927, 183.747) and a track across the strip.

I copied the bed input board, project and rules into private scratch and ran KiCad 10.0.8 with `timeout 80 "$KICAD_CLI" pcb drc --refill-zones --save-board -o report board.kicad_pcb`. With only the two via records above added, C300 lost y = 193.633666 to 194.061976 and C298 lost 183.513168 to 184.181953. These match the saved storm and bed polygon bounds respectively to 0.0001 mm. Without the vias each strip was one polygon. KiCad reported 286 versus 284 violations and 499 unconnected items in both runs. This proves local fill cuts only. Other copper can reconnect the pads. Scratch was removed.

## Try one batch and one correction

Keep the old group and all its new pieces. For each affected layer, intersect the old fill with the gap between surviving pieces. Include pad contacts where a piece lost its entire fill. Index added track segments and via disks by path owner and layer once per inspection. Restrict candidates to owners whose clearance envelopes overlap missing copper there.

Within that old fill, search from one surviving piece to the others for a corridor wide enough for the zone minimum. Erode the boundary by half that width and expand obstacles by the same amount plus clearance. Keep fixed obstacles impassable. Label each blocked step with all movable owners covering it. Prefer a crossing with the fewest distinct owners, breaking ties by length and stable path ID. Both measured sections have a single blocking via owner. Union the selected owners across pieces and remove once. Refill and run the full guard. Recompute only remaining breaks for a second batch before falling back. Count split attempts separately from ordinary violations.

The one or two batches are a proposal. Measure failed inspections, distinct paths removed, elapsed time and final opens against hold. Log old group, pad, layer, gap and owner for each choice so a later run can distinguish an unnecessary removal from a second independent cut.
