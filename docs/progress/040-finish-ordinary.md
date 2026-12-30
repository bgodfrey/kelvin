# Ordinary Zynq connections

The combined repair closes 12 more connections than link-z4, keeps every existing join and removes the copper sliver. Two and four cores saved identical boards with **451 of 1,243 gaps left**. That is five more than stack-base, which used different source and left six more constrained gaps open.

## Final proof

The repair runs after an improving mesh checkpoint gains a checked pair. It tries each open non-pour net with prior search work once, starting with the shortest spans. It keeps the paths already on the board and checks proposed additions against each other and the accepted copper. If one sliver lies beside a generated via, the repair tries extending its track by one grid step, checking the actual via size. The same full inspections cover both changes. Up to five passes remove implicated proposals. Any split of the accepted pad groups blocks the offer. The search resumes from the original mesh.

On c-2 the binary SHA-256 starts with `2d7f05ee8b21`. Both runs hit the 900 s limit. The judged files have SHA-256 `5a9b0a14438886c882957ea0516fe02285119469be4b584237600beb296660ae`. Their geometry hash starts with `2b4095d9cb63`, the same as the separately partitioned four-core small-via result below. Both counts agreed on all four runs. No new errors, broken pad groups, lost locked items or missing shapes.

| Public open board | Cores | Open / input | Wall s | CPU s | Peak MB | New warnings against stripped input |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Zynq | 2 | 451 / 1,243 | 921.43 | 1,487.84 | 916 | None |
| Zynq | 4 | 451 / 1,243 | 911.76 | 2,129.27 | 1,001 | None |
| Falera | 2 | 0 / 235 | 73.69 | 102.26 | 856 | None |
| Sisu SSE 9 | 2 | 2 / 396 | 685.88 | 997.78 | 866 | Same 12 off-center tracks and four width warnings |

Falera and Sisu retained their integrated hashes `c7d4380cc33f` and `152d19facf35`. The two Zynq results have 3,281 elements. Of 3,133 link elements, only the generated feedback via and its inner segment changed. KiCad found the same 700 remaining issues by type, severity and item IDs. The 587 drills cleared all 3,000 pads by at least 0.098522 mm. The 12 gains are listed below. No net lost a join.

Evidence on paused kelvin-c-2 is under `~/finish/ordinary/analysis`. Extract `joint.tar.zst` in a scratch folder and run `python3 verify.py joint`. The source files are in `joint.tgz`. Build with `CARGO_INCREMENTAL=1 CARGO_TARGET_DIR=/dev/shm/limited/target cargo build --offline --profile perf -p kelvin-cli -p kelvin-app --bin kelvin` in the box-sh environment. From the checkout run `KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set open --board zynq7035-hardware --limit 900 --cores 2 --jobs 1 --no-pictures --kelvin /dev/shm/limited/target/perf/kelvin --out /tmp/fresh-z2`. Repeat with four cores and a fresh output directory.

unverified: No sealed boards or full corpus. This does not establish that the remaining five-gap difference is unavoidable. The current repair never displaces an accepted route to make room for another net.

## Starting point

The two and four core link runs left 463 openings. The earlier four core stack-base run left 446. The category totals in [the repair log](040-finish-limited-repair.md) put the difference at 23 more ordinary gaps and six fewer constrained gaps.

The link-z4 judged board has 3,133 track and via records across 153 nets. Its only generated front copper within 0.7 mm of the reported sliver at (154.11, 98.8637) mm belongs to Net-(U8-FB). Removing this net in the prior diagnostic also reopened three connections. Any repair must preserve those joins.

I compared geometry and open counts by net on stack-base and measured openings before and after the mesh removed conflicting paths. The existing repair in stubs/repair.rs requires at most four openings and runs outside the intermediate checkpoint.

## Compare the saved boards

On c-2 compare `~/finish/ordinary/stack-base` with `~/finish/runs/link-z4`. For each judged board, group tracks and vias by net, remove UUIDs and compare the remaining fields including start and end order. Just 872 of 3,497 stack and 3,133 link items matched. Only 22 nets had identical geometry. Stack alone had copper on 15 nets and link alone on seven.

KiCad's missing connections grouped by net show 27 losses and 10 gains. Five losses on +1V8_AUX and three on +1V5_DDR_2 coincide with 13 and 54 fewer copper records respectively. PS_B501_MIO16, 23, 26, 29, 32 and 39 lost all 127 records and one join each. The link report lists all six as failed searches. Both runs timed out. Link reported 162 failed and 310 untried, stack 122 and 325. These reports cannot by themselves distinguish an unsuccessful search from a path removed after routing.

## Isolate the sliver

The routes share a point at (153.9281, 98.3382) mm on R23.1. Stack exits to the right, link to the left. On a scratch copy of link-z4, substituting stack's entire feedback net cleared the sliver but introduced two clearance errors and a crossing. Moving only the lower via and its two incident endpoints from (153.4295, 98.8368) to (153.55415, 98.71215) mm cleared only the sliver. The 700 remaining findings matched by severity, type and item IDs. All 463 openings remained on the same nets. The minimum pad to drill gap fell to 0.06218 mm, less than the 0.1 mm ring, so the via ring overlaps a pad.

Extending the same via by one grid step along its inner track to (153.4295, 98.96145) mm clears just the sliver with all 463 openings and the original 0.098522 mm minimum drill margin across 568 drills and 3,000 pads. The extension adds a short vertical front segment. Two changes to the front track alone left the warning. Moving the via west introduced shorts. These are isolated KiCad experiments on scratch copies with the original settings and rules. See `~/finish/ordinary/analysis/variations.py`, `variations.log` and `south.tar.zst` on c-2.

## Reconnect immediately after pruning

The first diagnostic binary starts with `95aca377bf9f`. At 4,013,791 search expansions on each core count, the mesh had 27 openings with conflicts and 203 after pruning. Reconnecting the 132 affected non-pour nets shortest span first, with the settled costs and a 60,000 conflict penalty, left 109 mesh openings at 7,464,593 expansions. The pass took 0.72 s on two cores and 0.65 s on four. The next observed harvest had 126 openings and zero paths to prune at 41,662,129 expansions, above the 40 million threshold. The extra 3,450,802 expansions alone account for crossing that threshold.

The independent result was worse. Both runs left **535 open** and one reported new length error. Both second counts matched. No split groups, lost locked items, lost shapes or new warnings. Two cores took 924.64 wall and 1,353.96 CPU seconds, four took 915.69 and 1,814.61. Both reached the 900 s limit. The judged boards matched byte for byte, SHA-256 prefix `c4f4bc2582a8`. See `measure.tgz` and `trial.tar.zst` in the analysis directory. Reject this version.

The two original KiCad reports list 199 length errors each. The trial adds PL_DDR_CKE_S0 from U1.G5 to NT2039.1 at 63.57 ps against 405.30 to 405.80 ps. It drops PS_DDR_A2_S1 at 0.00 ps against a minimum of 100.63 ps. The trial has no tracks or vias on PL_DDR_CKE_S0. Two independent KiCad refills per file reproduced all 199 names, measurements and item IDs for each input and each output. The rule file hash starts with `176fa1c2f9a6` throughout. The prior partitioned stripped and link-z4 checks both report 63.57 ps on the same net in `/dev/shm/limited/repair/{stripped,link4}/all.json`. The listing limit hides that finding on the intact stripped board. The judge result stands. See `length.tar.zst`.

Using the raw count for the next harvest threshold and checking every restored path against all surviving copper did not fix this. With binary `2ca048808b75`, two cores gave the same 535 gaps in 917.88 wall and 1,391.67 CPU seconds. Four left 510 gaps, one sliver and one newly listed PL_DDR_CAS_B_S0 length error in 910.81 wall and 1,913.54 CPU seconds. The 82.68 ps reading against 405.55 to 406.05 ps also appears in the prior partitioned input check. Neither run broke groups or lost locked copper or shapes. Falera finished with 0 of 235 open, no new findings, identical copper hash `c7d4380cc33f` and 106.51 wall and 127.22 CPU seconds against 117.29 and 128.25. See `raw.tgz` and `raw.tar.zst`. Reject this version.

## Repair after acceptance

The first accepted mesh had 244 openings after the full checks, 41 more than the 203 after pruning. The internal checkpoint score was 241. Reconnecting only open non-pour nets with a search history added paths on 106 nets and brought the mesh to 117. The first check marked 28 paths. After the implicated changes were undone, the next check marked a path outside the changed nets. Both core counts followed this sequence. The next experiment limits changes to an improving checkpoint and uses the reported positions to identify additions close to an existing path implicated by the checks.

The after-acceptance binary `94c03423682f` used 42,252,861 expansions by its next checkpoint, with 198 mesh gaps and 207 by the internal score. It added 79 routes to reach 113 and rejected 20 paths then one outside the changed nets. Only four cores reached a third checkpoint. At 844.69 s, 152 mesh gaps became 82. Checks rejected 17 paths, then found one broken join. No proposed repair survived. With two cores KiCad counted 510 gaps, the same capped CAS_B_S0 finding and one sliver in 918.96 wall and 1,437.01 CPU seconds. Four cores left 466 and one sliver with no new error in 911.25 wall and 2,039.92 CPU seconds. Neither lost a join, shape or locked item. See `after.tgz` and `after.tar.zst`.

## Defer the added search until a better checkpoint

The `second` trial (`9cefa32673f7`) skipped the first offer. The next score was 162 at 44,019,211 expansions. The mesh reached 153 openings in 621.22 s on two cores and 448.23 s on four. The repair proposed 70 additions, leaving 83. Three checks rejected 25, two and 35 paths. The fourth passed with score 149 at 728.45 and 517.66 s.

Both runs left **453 gaps** and the sliver with matching copper hash `50c2fdc99967`. Second counts agreed. Zero broken original pad groups, lost locked copper, missing shapes or pad overlaps. The 585 drills cleared 3,000 pads by at least 0.098522 mm. Two cores used 920.57 wall and 1,485.45 CPU seconds with no new error. Four used 911.48 and 2,135.96 with CKE_S0 newly listed. This time the same copper crossed the report limit on one run only.

Compared with link-z4 the trial added 147 pieces on 12 ordinary connections. It also missed all 35 pieces of PL_B13_L15_P and PL_B13_L15_N. Reordering the search before those pairs changed the board the pair planner saw. Restoring just those 35 pieces on a scratch copy left 451 gaps after an intact KiCad refill. Keep the pair planner's inputs intact. Apply the repair only to the accepted board after the existing pair step, with that board's joined pad groups as the minimum. See `second.tgz` and `second.tar.zst`.

On a diagnostic copy of the 453-gap board I kept one quarter of the net names unchanged per run and gave the rest distinct temporary names, with the original rules. KiCad reported 94, 83, 84 and 101 length findings. All 362 names and measurements matched the corresponding stripped partitions, including CKE_S0. The `shift` build reproduced the same copper at both core counts. Both reports had zero new errors, a further example of the 199-entry list changing on identical copper. It detected the sliver at (154.109952, 98.863700) mm but skipped the small via. The default net class uses 0.6 mm and this via uses 0.4 mm. See `partition.tar.zst`, `shift.tgz` and `shift.tar.zst`.

## Keep the accepted pair

The `kept` build (`a5f36c26e1b7`) runs the added search only after an improving checkpoint and an accepted pair extension. It uses the existing pair board to check that no joined pads separate. Each run left **451 gaps**, verified by KiCad and the second count. Copper hash `061a62f94566`. Two cores took 919.61 wall and 1,478.92 CPU seconds and four took 910.10 and 2,144.86. Both reached the limit. All 3,133 link records remained. The added 147 records made 12 joins with no losses by net. All 701 findings matched, including the sliver. Zero lost pad groups, missing shapes, lost locked copper or drill overlaps. The minimum gap across 587 drills and 3,000 pads remained 0.098522 mm.

The gains were PL_DDR_DRST_B, PL_DDR_A5_TERM, PL_DDR_A7_TERM, PS_DDR_A0_TERM, PS_DDR_A13_TERM, VREF_DDR_2, PG_1V0_GTX, PG_1V8_AUX, PS_DDR_CKE_TERM, PS_DDR_A12_TERM, PS_B501_MIO29 and PS_B501_MIO23. Ten recover joins from stack-base. PL_DDR_A5_TERM and PS_DDR_A0_TERM were open in both prior results.

The two-core controls retained the integrated hashes. Falera closed 235/235 with zero new findings in 74.53 wall and 103.23 CPU seconds. Sisu closed 394/396 in 691.82 wall and 989.30 CPU seconds with the same 12 off-center track and four width warnings. Neither lost a pad group, shape or locked item. See `kept.tgz` and `kept.tar.zst`.

## Move a small via without losing the repaired checkpoint

The `small` binary (`5cfe552c6218`) used the wall map for the actual via size and extended the adjacent tracks one step. Four cores retained 451 openings, removed the sliver and added no finding. CPU time was 2,105.94 s and wall time 912.03 s. The two-core run kept the unchanged link result at 463, with the sliver, in 920.56 wall and 1,463.45 CPU seconds. Both ran to the limit. Checking the via separately requires a second full inspection before the offer. The combined version proposes the move before the ordinary paths go through the same inspection. No constraint or judge change.

The four-core copper hash starts with `2b4095d9cb63`. The only two link elements replaced were the generated feedback via and its inner segment. All 12 added joins survived. KiCad on new distinct-name partitions counted 94, 83, 84 and 101 length errors for the stripped input and 93, 83, 84 and 100 for the result. The only two cleared names were PL_B13_L15_N and PL_B13_L15_P. No new name or changed measurement. See `small-partition.tar.zst`.

Keeping the negotiation cost history instead of using the settled costs left exactly the 463-gap link copper on both core counts, with one sliver and no new errors. Binary `be21f4855474`, two cores 919.84 wall and 1,472.29 CPU seconds, four 911.74 and 2,111.18. Reject this option.

## Why the old copper cannot simply be restored

The 451-gap board has 17 missing joins relative to stack-base and 12 gains. Eight losses are on +1V8_AUX and +1V5_DDR_2. The other nine nets have no tracks left. I copied the 181 stack-base elements on just these nine nets to an isolated scratch copy and reran KiCad with the original rules. Each old route conflicts with one to ten other nets. KiCad reported 110 shorts, 106 clearance errors, 89 hole clearance errors, 54 crossings and six holes too close to each other. This board fails and must never be used. The conflicts on PS_DDR_A2_TERM are all with PS_DDR_A0_TERM, and those on PS_DDR_BA1_TERM all with PS_DDR_A12_TERM. PS_B501_MIO26 touches ten other nets. See `lost.tar.zst` for the script, log and full report.
