# VME USB, 27 December

KiCad accepts both USB lines on the first pair pass. Keep the two vias. Route each rear pad directly from its via and carry the front pair together farther toward J2. The original proposal ran apart for 7.7381 mm against a 5 mm limit.

## Reproduce the first pass

On kelvin-c-1 copy m0-58-false.kicad_pcb as board.kicad_pcb with the stripped VME board.kicad_pro and board.kicad_dru. Change only /user_interface/USB_D_P and _N. All coordinates are mm. Keep 0.115 mm tracks and both 0.6/0.3 mm vias.

* Replace all rear USB tracks with two straight diagonals. P runs from (142.066, 98.6745) to (142.62, 99.2285). N runs from (141.841, 100.812) to (142.62, 101.591).
* End the last front P diagonal at (136.3044, 101.02875) inside J2 pad 3.
* From (141.127469, 99.671095) take front N through (138.407175, 99.671095) and (138.3554, 99.72287) to (138.3554, 100.10) inside J2 pad 2. Keep all other front tracks.

Run `timeout 300 "$KICAD_CLI" pcb drc --refill-zones --format json -o out.json board.kicad_pcb` on each copy. Errors stayed at 46. Warnings fell from 253 to 252. Comparing type, severity, description and sorted item UUIDs removed only USB's uncoupled warning and added nothing. Both reports hit the 499 open-item cap. Their totals cannot prove connectivity. The J2 ends lie 0.550 and 0.542 mm from the pad centres inside a 0.625 mm radius. Each IC4 end lies 0.066375 mm inside the nearest pad edge. All four contacts cover the full trace width. Combined track length fell from 19.7733 to 15.9964 mm.

## Search order

For a three-site pair, hold the trunk and taps fixed first. Intersect the eight rays from each via independently with its rear pad inset by half the trace width. Check each segment for clearance. Prefer short direct hits when the pads diverge. For the connector, slide the last bend along the shared straight and try both orders of diagonal and axial exit to the inset pad. Score each whole tree against the uncoupled limit before ranking by same-layer proximity. KiCad and the arena measure different things. At an illustrative 0.4 mm reach, sampling every straight at midpoints of equal pieces no longer than 0.1 mm gives 64.30% together after the change, up from 56.84%. This is not a measured arena score.

Moving P's via onto its trunk shorted N and IC4 ground. Moving it to (142.1, 99.504214) left only 0.015 mm clearance to IC3 ground. With the original vias, direct rear diagonals to (142.666, 99.2745) and (142.671, 101.642), P trimmed and N stopped at (138.5154, 100.17287), KiCad still measured 5.4448 mm apart. The final rear endpoints and an N turn at x = 138.567175 gave 5.0205 mm. Sliding the turn another 0.160 mm toward J2 cleared the warning.

The unchanged front taps join the diagonals by copper overlap. P ends at (141.2785, 99.462), 0.01465 mm off the diagonal centreline. N ends at (142.066, 100.587), 0.01600 mm off its centreline. Each is within the 0.0575 mm half-width. A graph built only from equal endpoints would miss both joins.
