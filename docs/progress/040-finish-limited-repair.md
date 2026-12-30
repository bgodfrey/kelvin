# Repairing timed pairs on accepted copper

Both runs at `b6cf903e4a` left 463 of 1,243 connections open. KiCad found one new copper sliver on the front layer. Removing the two PL_B13_L15 routes left the sliver and reopened both connections.

## Compare the checkpoints

On kelvin-c-2, `~/finish/runs/link-test2` took 923.76 s on two cores and `link-z4` took 914.66 s on four. Both used the 900 s limit. Each judged board has 3,133 copper items. The earlier c-4 `stack-base` result in [the router log](040-finish.md) left 446 open. It had 164 open connections with time limits, 120 with distance skew, 30 with via limits, two with length limits and 130 others. The new runs had 160, 120, 30, zero and 153 respectively. The difference is 23 more ordinary gaps and six fewer constrained ones. The earlier run used different source. Its checkpoint history is unavailable on c-2.

## Check the report limit

Work in `/dev/shm/limited/repair`. The script `intact.py` copies the original, stripped and judged board with its own project and rule files to three private directories. In each it runs `timeout 100 "$KICAD_CLI" pcb drc --severity-all --refill-zones --all-track-errors --format json -o out.json board.kicad_pcb` with private settings and cache. The original has one length finding. The stripped and judged files both reach 199. On diagnostic copies only, giving the 199 listed nets distinct temporary names exposes 163 further length findings on the stripped board and 161 on the judged board. The two cleared names are PL_B13_L15_N and PL_B13_L15_P. Use these copies only for the length rules on nets whose names stayed intact.

Never blank the excluded names. The first experiment in `shard.py` did that and produced 20 false TAP1 findings. In `attribution.py`, clearing just PS_DDR_ODT_TERM made KiCad report 120.48 ps against a 0.05 ps maximum on PS_DDR_ODT_TAP1. The two named pads, NT1048.2 and U9.K1, share (153.72, 67.19) mm. The In5.Cu segment `16e2054c-57ee-5a60-8d39-38566af81129` starts there and ends at (153.06985, 67.19) mm. The judged board assigns it to PS_DDR_ODT_TERM and has no tracks on PS_DDR_ODT_TAP1.

## Trial

The ordinary pair planner offers paired vias at the pad only above 2,500 connections. The trial enables those exits for a pair search that has to cross layers. A second mesh uses the proposed trunks as obstacles and their loose tips as terminals. The checker accepts or rejects each pair together with its new leads.

## Witnesses

`membership.py` partitions net names by SHA-256 modulo four, gives every excluded net its own temporary name and leaves each selected net alone. It checks only the selected length findings. On the stripped input the groups gave 94, 83, 84 and 101. On link-z4 they gave 93, 83, 84 and 100. All 360 remaining measurements and rule names matched. In the first blank-name group, restoring only the PS_DDR_ODT_TERM label reduced 98 to 97 and removed the 120.48 ps finding. The intact board has no such error. The footprint check in `shard.py` keeps one group of footprint UUIDs per copy and counts library issues only. Both boards had 150, 124, 119 and 130, or 523 in total.

The KiCad JSON gives the layer of the sliver but no items. The script `sliver` refills and saves a scratch copy with KiCad, then runs `kelvin ax check --per-rule 2 --json`. Kelvin located the sliver at (154.11, 98.8637) mm. The nearest front segment is `6db5f501-1de2-51ed-8b62-377e89ef2506` on Net-(U8-FB). It runs to via `4a12952c-2272-552f-b123-10cb01c9a054`. Removing only that net's tracks and vias on a diagnostic copy and refilling cleared the sliver and raised the open count to 466. See `point.py`, `isolate.py`, `sliver-remove.log` and `isolate.log`. The pair trial keeps this copper.

The first diagnostic checkpoint had 1,758 tracks and vias and 527.34 s left for search. Both planner modes returned 36 sections on this checkpoint. The ordinary planner left 32 loose tips. The extra diagnostic call spends part of the search budget, so its later checkpoints cannot establish how much time the baseline had.

On Falera, link and via both finished all 235 connections with no new findings. Wall time fell from 117.29 to 102.02 s and CPU time from 128.25 to 123.96 s in one run each. All 1,438 copper elements matched, with SHA-256 beginning c7d4380cc33f. All 155 drills cleared 571 pads, with at least 0.075532 mm to spare.

## What the pair planner could use

On the diagnostic run (`stage/stages.log`), the second accepted checkpoint had 3,090 items with 222.35 s left for search. The ordinary planner returned 36 sections again. It left 48 loose tips across 22 sections, so 14 reached both ends, down from 20 on the first checkpoint. The final output matched all 3,133 baseline items after stripping UUIDs. The 43 extra items were 35 on PL_B13_L15 and eight on PL_DDR_SYSCLK. This puts the difference from the earlier 446 run in the ordinary search before this extension. It does not establish why the earlier source made different choices.

The via trial lost all 43 on two cores (467 open) and the 35 connector items on four (465 open). It added nothing and retained all 3,090 ordinary items. KiCad and the second count agreed. On two and four cores respectively, wall times were 920.90 and 916.52 s and CPU times 1,388.11 and 1,995.33 s. Both had the same sliver and no new error, split pad group, lost shape or lost locked copper. The 564 and 566 drills cleared all 3,000 pads by at least 0.098522 mm. Reject the change.

The next trial, balanced, delays the attachment search until the second half of the budget. It measures both members with the board's delay calculator, converts the difference to length on the shorter member's longest segment and asks the existing tuner for that much extra copper. The third trial, short, keeps the ordinary planner and only tunes attached sections that the native skew check names.

## Delay tuning trials

Balanced returned the same 467-open copper on two and four cores. The runs took 920.77 and 930.23 wall seconds, 1,303.40 and 1,665.23 CPU seconds. They retained the sliver. Short returned 556 open on both, with no new error or warning. It lost 1,817 baseline elements, added 442 and stopped with only 1,758. The runs took 916.87 and 908.00 wall seconds, 1,291.68 and 1,667.08 CPU seconds. Both counts agreed in all four cases. No split group, lost locked item, lost shape or drill overlap. The minimum margin was 0.098522 mm. Reject both. Falera was unchanged in each trial. Balanced took 122.10 wall seconds and 129.83 CPU seconds, a slowdown in this sample. Short took 104.33 wall seconds and 125.32 CPU seconds.

## A pair that fits

On a scratch copy of the 3,090 ordinary items I asked Kelvin to plan the 34 delayed pairs. The single preview could not prepare zones in time. Four smaller previews also hit their time limit. They suggested four connector pairs with both ends attached and equal track lengths. These previews alone establish no legal routes.

The checked save in `attached.js` routed those four pairs in 157 tracks and 15 vias, including five ground vias. KiCad found 459 open and 20 new gap warnings. PL_B12_L09 had three. Moving the two sloping legs of a detour together, while extending the straight runs on each side, removes its flat top without changing total length. Applying this to every apparent top left 16 gap warnings and caused two clearance errors. Restricting the move to tops named in the gap report left four gap warnings and no clearance error. None of the four named PL_B12_L09.

I copied just the 33 pieces for PL_B12_L09 onto the full link-z4 result, preserving all 3,133 elements. The intact refill found **461 open**. Only PL_B12_L09_P and PL_B12_L09_N improved by net. All 701 findings matched by type, severity and sorted item IDs, including the existing sliver. The hidden check fell from 161 to 159. Both gains were on the new pair and every other measurement matched. The two track lengths were 15.851148 and 15.851148 mm. All 572 drills cleared all 3,000 pads by at least 0.098522 mm. This is a scratch witness, separate from the automatic trial. See `attached.json`, `peaks.py`, `witness.py`, `check-witness`, `witness-hidden.py` and `witness-check.txt`. The automatic version uses the native gap check on the whole set of attached proposals.

## Automatic gap repair

Reject the peak trial. The router queried the native gap checker on the attached proposals, narrowed only the flagged detours and submitted the group to the existing placement, refill and connectivity checks. It retained all 3,133 items on four cores and added nothing. Two cores retained 3,090 and lost both baseline pairs. Neither run produced the 33-piece scratch repair. The four-pair scratch planner and the full planner see different obstacles from other proposals. These measurements do not isolate whether the planner offered the same detour, the checker rejected it or the search ran out of time. A useful next trace would record those three events per proposal before changing the search again.

Both runs hit 900 s. Two cores took 926.31 wall seconds and 1,465.70 CPU seconds, leaving 467 open. Four took 915.00 and 2,075.88 seconds, leaving 463. The second counts agreed. The 564 and 568 drills cleared 3,000 pads by at least 0.098522 mm. No split pad groups, lost shapes, lost locked copper or new errors. Both retained the sliver. Four cores gave the same geometry hash as link-z4, starting with 614accbad662. Falera finished all 235 in 97.54 wall seconds and 125.50 CPU seconds with identical copper and findings. One run per binary shows no slowdown on this control.

The input SHA-256 starts with 2160c35f1560. Both builds used CARGO_INCREMENTAL=1 and `cargo build --profile perf -p kelvin-cli -p kelvin-app --bin kelvin` with CARGO_TARGET_DIR=/dev/shm/limited/target. Baseline and peak binaries start with e00a8c9085f9 and 8964b7f43097. In `/dev/shm/limited/repair`, see `peak-src.tgz`, `peak.zst`, `peak-run`, `verify-peak.log`, `peak-falera.verify` and the three `peak-*.tar.zst` result archives. To replay after decompressing the binary, run `bash run peak 4 zynq7035-hardware fresh-four` and repeat with 2 and a fresh output name.

On the two-core result, the four length partitions gave 94, 83, 84 and 101. All 362 names and measurements matched the stripped input, including the two findings that link-test2 had cleared. The footprint groups gave 150, 124, 119 and 130. All 523 matched by type, severity and item IDs. The four-core result reused the link-z4 partition evidence on identical copper. No trial beat 446. The 461 witness proves two additional joins fit, but no automatic trial retained them on both core counts. No Rust change remains.
