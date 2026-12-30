# Thor C2 clock, 27 December

Two straight 0.100 mm front tracks closed both clock connections on a copy of proof-t. KiCad reported 13 opens before and 11 after. Only Y1.4 and Y1.5 disappeared. The three courtyard errors were identical. No rip-up, via or change to project settings was needed.

## Why the pair disappears

Both names have a partner and class Default in base and proof-t. C2_REFCLK has a separate assignment. The 85 and 90 ohm custom rules do not cover C2_CLK. Default specifies **5 mm each** for differential width and gap, 0.100 mm ordinary width and clearance. Board minima are 0.0969 mm width and 0.100 mm clearance. The pair values are preferred sizes. In `pcb/drc/engine.rs:764–774`, the implicit rules use `min_opt` with board minima. Changing only the fallback in `core/pcb_route_spec.rs:493` leaves the implicit optimum in force. Default also fails `sets_track_width_only`.

The two end pitches, 1.199 and 0.980001 mm, pass the 4 mm match in `pcb_pair/ends.rs`. In `pcb_pair/plan.rs::read`, `sizes_of` takes the widest sizes and `Style::half` returns width plus half the gap. That gives 7.5 mm against a 1 mm limit. The loop skips the link before logging a search. The cut source archive has the same guard. There is no C2_CLK entry in `logs/pad-t-all`.

Releasing the pair changes occupancy but preserves sizing. `pcb_route_mesh/style.rs::of` takes the same width and allows necks only down to at least half, 2.5 mm here. From either Y1 centre the other pad starts 0.749 mm away. Allowing clearance leaves a maximum centred diameter of 1.298 mm even before routing the mate. The paired field request in `pcb_route_connect.rs:922` spans twice the width plus gap, 15 mm. The start-cell check in `pcb_route_field.rs:755` gives the failure recorded for both Y1 pads in both saved runs. The reports omit the final attempt width. These sizes follow from source and settings. The cut-t scouts went from 9 opens at 66.79 s to just these 2 at 81.27 s.

## Construction and proof

Y1.4 and Y1.5 are 1.1 by 0.9 mm rectangles at x 88.171001, y 149.289499 and 148.090499 mm. R8.1 and R190.1 are 0.59 by 0.64 mm rounded rectangles at x 89.55, y 149.18 and 148.199999 mm. Project each resistor centre horizontally onto the oscillator pad centreline. Both offsets fit inside the pads. Each segment measures 1.378999 mm. Their edge gap is 0.880001 mm.

On c-1 under `~/finish/c2clock`, each directory contains a separate board, project, rules and result.json. I ran `timeout 120 "$KICAD_CLI" pcb drc --severity-error --format json -o result.json board.kicad_pcb` in each. No zone refill.

- Stripped base input (zero segments), plain and thin had identical three courtyard errors. Wide used the same lines at 5 mm and added two shorts, 29 mask bridges and one gap error. KiCad reported 0.1000 mm minimum gap and −4.0200 mm actual.
- The stripped reports stopped at 499 opens. For connectivity alone, plaincheck and thincheck removed unrelated pad net assignments. Clock opens fell from two to zero. Disregard clearance results on those modified copies.
- Savedcheck and joinedcheck used the complete proof-t output with the original project and rules. The 13 to 11 result above needs no filtering or pad changes.

Base closed 143/144 pairs at 14.24%, proof-t 141/144 at 73.92%. Both recorded two open clock legs and no measured copper. The arena samples both legs every 0.1 mm or less. Their constant 0.980001 mm separation falls inside the recorded 1.2740013 mm reach everywhere. Equal lengths give zero drawn skew. The predicted share is 100% for this pair, raising proof-t to 142/144 and 74.62% if nothing else changes. The gauge is for scoring only. The separate fast-signal selector in `pcb_signals.rs` recognises CLK even though `ax/review/signals.rs::interface_of` returns Unknown for this name.

Try a direct pair before the oversized-style skip when implicit Default preferences cannot fit. Use the ordinary class width within hard limits, project the narrower pads onto the wider ones on a common layer, and validate both tracks together through existing clearance, preflight and connectivity checks. Preserve explicit sizing and intent. Keep this path independent of the grid style so it needs no extra board-wide allocation. The construction passed KiCad. Kelvin and the arena were not run.

## Automatic repair

The direct pair planner now considers the ordinary class width on both sides when the preferred width is wider than the distance between contacts at both ends on every layer. It requires a shared surface layer, ordinary surface pads and implicit width and gap rules. The other signals keep their normal grid resolution. The candidate still goes through the planner's checks.

On c-1 copy the three files from `~/finish/c2clock/savedcheck` to a separate folder for each run. Use `~/finish/bin/fresh do board.kicad_pcb 'return kelvin.apply("board.route_pairs",{nets:["/SoM_IO2/C2_CLK+"],preview:false})' --save --json`, then `timeout 120 "$KICAD_CLI" pcb drc --refill-zones --severity-error --format json --all-track-errors -o result.json board.kicad_pcb`.

- In saved-base, bin/clock with the experiment disabled reported an empty list and left 13 gaps.
- In saved-fresh, bin/fresh added just two 1.379 mm tracks, equal length, no holes. The saved file has 11 gaps and neither clock leg stays open. The three initial courtyard findings remain.
- In saved-explicit, an extra clock rule sets a hard 5 mm minimum and preferred track width. The same command correctly left 13 gaps and the same three findings. The rule file has not changed on any original board.

This exercises one pair on placed copper. The whole-board run still needs to meet the original two-gap ceiling and the 95% target. The command's side_by_side field reports zero for every short direct path because the current planner counts only the shared grid path.
