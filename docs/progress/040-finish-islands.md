# Joining two copper fills

Neo-81 finished 400/400 in 532 s with the bridge and the 1 mm +5V repair. The +5V repair alone left one gap. KiCad identifies the two ends as PWR_VBUS_IN2 and PWR_VBUS_C18. The c-1 report is in `~/finish/zoneproof/field/judged/judged.drc.json`. The existing planner skips edges between zones. Its short pad drops cannot reach across this gap.

The bridge searches the fill for a through via and routes to it from an existing via on the other side. The project minimum drill and annular width set the smallest legal diameter. The normal field search, refill, connectivity and design checks decide whether to keep a path.

## Saved board

On c-2, `/dev/shm/islands-040/base` holds copies of the board, project and rules from `/dev/shm/neck040/field-open/neo-81/judged`. The prior CLI skipped VBUS and added nothing. KiCad 10.0.8 found one gap and zero errors on the input and after that command. The arena judge confirmed 399/400 in `rejudge`.

The first build ran `pcb autoroute judged.kicad_pcb --net VBUS --max-seconds 90 --json` in `first`. It added six 1 mm tracks on In1 and a 0.46 mm via with a 0.20 mm drill. KiCad found zero gaps and zero errors with `pcb drc --refill-zones --all-track-errors --format json --severity-error`. All 6,181 original IDs and all original tracks, arcs and vias remained. The independent pad check found zero drill overlaps across 429 vias and 566 pads, including 104 custom pads.

The first report still listed VBUS as skipped. The final build checks the final refilled board before removing a skip. On a fresh run the planner starts with a pad pair, so the bridge also tries failed routes that leave a gap between fills.

## Combined build

The optimized build used the two `pcb_route_connect` files from bc0e711b4d in the private source copy. All ten source checks passed. Both `combined` (VBUS only, 5.25 s) and `whole` (no filter, 5.13 s) gave the same board as `first` (SHA-256 f829afa5956fff5c5fe06e2710d6efe15a432126bf2b346abc5a5b9ba19baf73). Both reported zero skips, gaps, dangling removals and unjoined routes. KiCad found zero errors and zero gaps. Neither run lost an ID or changed prior copper. The drill check found no overlaps. With `--net VBUS --no-vias` or `--net +5V`, no copper changed and the one gap remained.

The search handles two connected groups on a net and requires an existing via. It samples the opposite fill at 0.1 mm spacing, skips grids over 250,000 sites and tries at most six separated sites for each of the three nearest starting vias. It stops after one successful bridge. These checks establish connectivity and design-rule compliance on the saved copy. They do not establish current capacity.

## Fresh arena runs

On c-2, `/dev/shm/islands-040/kelvin` combines 7beccb6667 with the two +5V files. From the private source copy I ran `~/finish/bin/judge2 router-arena` with a 900 s limit, two cores per open board and four per core board. Results are in `open` and `core` under the same directory. The five input hashes match the prior neck040 runs. Across all five boards the judge found no new errors or warnings, split connections, lost locked copper or lost shapes. The independent drill check found zero pad overlaps on every board.

Neo (6271787e0a98) closed 400/400. The CLI reported 387/387 planned routes with zero failures, unjoined routes or dangling removals. Compared with the previous 399/400 result, the only copper change was the same seven additions as the saved-board trial. The 1 mm +5V contact stayed intact. The new via is at (174.4, 149) mm.

Pic (86/86, 6 s) and Koppar (171/171, 41 s) matched the prior copper. Stickhub (128/128, 28 s) went from 65 to 51 vias. CM5 (208/208, 214 s) kept 235 vias and went from 2734.860 to 2735.087 mm of track. Both repeated with identical copper on the combined build, 910cc10ea9 and a2669264a0 respectively. The prior comparison predates the plated-pad change in 3a6a06305e. Neither board needed the bridge. These timings include concurrent work.

The box is paused. No permanent tests or gate allowances changed.
