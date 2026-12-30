# Signal arrival times and via limits

On kelvin-c-2 the open arena input for zynq7035-hardware is in `~/arena/prepared/6cc44a1ce78237f5364d8d98`. Its independent KiCad check lists 199 length and 85 skew errors. The board before stripping has one length error and no skew errors. The 164 figure in the earlier diagnosis counts missing connections, not distinct rules or signals.

## Which signals must move together

The DDR rules compare all 11 signals in each byte against the slowest member. Each byte includes the two strobe signals. In all eight groups the lowest permitted arrival time exceeds the longest initial delay by more than the allowed spread. As soon as one signal meets its minimum, every untouched member gains a skew finding unless it already had one. A route that meets its own target can therefore fail on pads it never touches.

The table uses picoseconds. The last column names every member that starts without a skew finding. At least those members must move together to bring a byte into range without introducing any new skew finding. That condition alone does not prove a route legal.

| Byte | Lowest minimum | Highest initial delay | Spread allowed | Required members |
| --- | ---: | ---: | ---: | --- |
| PL0 | 258 | 133.85 | 5 | DQ0 |
| PL1 | 253 | 159.58 | 5 | DM1, DQ9 |
| PL2 | 238 | 102.93 | 5 | DQ20 |
| PL3 | 208 | 110.94 | 5 | DQ27 |
| PS0 | 245 | 116.38 | 10 | DQ0, DQ2, DQ5, DQ6 |
| PS1 | 245 | 137.12 | 10 | DQ15, DQ9 |
| PS2 | 250 | 139.39 | 10 | DQ16, DQ17, DQ22, DQ23 |
| PS3 | 250 | 156.40 | 10 | DM3, DQ28, DQ29, DQ30, DQ31 |

The storage rules cap eMMC at two vias and QSPI at four. All 13 named storage signals also have time windows. The input fails the lower bound on each. For instance PS_EMMC_CLK starts at 94.85 ps and must reach 242.49 to 252.49 ps.

## Experiments

The control starts at 42146df09d. Compare admitting via-limited signals during negotiation with adding them after a clean harvest. Also try adding the single-ended signals with time-based skew rules. Keep the judge, board settings and connectivity checks unchanged. Work files are under `/dev/shm/limited` on kelvin-c-2. Run `python3 groups.py` there to repeat the table from the input report.

## Trace of the active rules

The instrumented `net_spec` records the resolved rule on pads, tracks and layer probes. Joining the trace to the 557 KiCad rows from `~/finish/runs/area-rare` reproduces 88 byte-group gaps and 76 pair-specific time gaps. The latter cover 72 signals. Four clock signals each need two connections. A further 120 gaps have distance skew rules, 30 have via caps, two have a distance window, 104 have a delay window alone and 137 have none of these rules. The 104 already enter ordinary search. The mesh excludes skew and via limits through `counted`. Its distance window list skips time-domain lengths.

The original copper shows a pattern across the eight bytes. Every member of byte 0 or 2 uses two vias. Every member of byte 1 or 3 stays on the surface. The extra track beyond the shortest path using 45-degree turns has a median of 3.35 to 7.14 mm including arcs by byte. See `original.png` for the DDR groups in cyan, storage in yellow and the connector pairs in pink. The plot overlays the copper layers.

Use `python3 counts.py run-early`, `python3 coverage.py ~/finish/runs/area-rare` and `python3 lengths.py` to repeat those counts. The scripts use the open input and its reference copper only for measurement.

## What the cap hides

KiCad 10.0.8 lists at most 199 length failures here. It reports open connections separately, with a different limit. The arena already verifies the latter with a second count. Leave both the arena and Kelvin's acceptance checks unchanged.

On scratch copies of the stripped board I restored subsets of the reference copper to test the rules in isolation. The router never sees that copper. These are diagnostic checks only. They use `$KICAD_CLI pcb drc --refill-zones --all-track-errors --format json` with private settings, a private cache and a 100 second timeout on each copy. I compared violation types and item UUIDs to the input. Counts below exclude missing connections.

| Reference copper restored | Length findings listed | Old length findings cleared | Newly visible length findings | New skew findings | New gap findings |
| --- | ---: | ---: | ---: | ---: | ---: |
| PS_DDR_DQ0 alone | 199 | 1 | 1 | 3 | 0 |
| PS0 DQ0, DQ2, DQ5 and DQ6 | 199 | 4 | 4 | 0 | 0 |
| All 11 members of PS0 | 199 | 11 | 11 | 0 | 0 |
| All eight bytes | 199 | 88 | 88 | 0 | 0 |
| All 13 storage signals | 199 | 13 | 13 | 0 | 0 |
| All 199 listed length signals | 163 | 199 | 163 | 0 | 0 |
| All 64 J2 HR signals | 199 | 0 | 0 | 0 | 70 |

PS_DDR_DQ0 at 250.00 ps leaves the untouched DQ2, DQ5 and DQ6 behind by 133.62, 137.67 and 141.18 ps. Those are real new skew failures. The newly visible PL_DDR_CKE_S0 length error is on a signal with no added copper. It already falls short on its pads alone. The next three revealed are PL_DDR_CAS_B_S0, PL_DDR_CAS_B_S1 and PL_DDR_CAS_B_TAP1.

The two disjoint lists establish 362 failing signals. The 163 outside the initial list comprise 18 PL DDR, 49 bank 35 and 48 each from banks 12 and 13. The same-source control added no copper on any of those 362. With the same order and rule matches, clearing one listed length failure would expose another unless every hidden failure also cleared. The arena treats a newly listed item as a finding either way. This explains why solving one small group alone cannot pass the requested gate. The 64 J2 signals are outside the initial list and require a separate pair search.

Run `proof.py`, `proof2.py` and `census.py` on the box for the seven diagnostic checks. `cap.py` and `capped.py` read the stored outputs. The comparison scripts count length findings by signal, independently of the original 499-entry cap on open connections.

## Full arena trials

All c-2 trials use `~/finish/bin/judge2 router-arena --set open --board zynq7035-hardware --limit 900 --cores 4 --jobs 1 --no-pictures`, with `KELVIN_ARENA=$HOME/arena`. The judge freezes each binary, transplants only its copper onto the input, refills with KiCad 10.0.8 and runs an independent connectivity check. The two counts agreed on every result below. Both comparisons matter. The separate c-4 stack-base experiment reached 446. The unmodified source here at 42146df09d reached 465.

| Run | Open of 1,243 | Gain / loss vs 465 by net | New errors / warnings | Wall s | CPU s |
| --- | ---: | ---: | ---: | ---: | ---: |
| c-4 stack-base | 446 | separate experiment | 0 / 0 | 916 | |
| base | 465 | 0 / 0 | 0 / 0 | 913.36 | 2041.84 |
| early | 451 | 28 / 14 | 2 / 0 | 916.78 | 2248.35 |
| late | 461 | 14 / 10 | 1 / 0 | 911.37 | 2110.12 |

Gain and loss compare the number of open connections on each signal with the control. They can miss exchanges within one signal. The separate arena test for splits of existing pad groups returned zero. Locked copper and shapes were intact. A drill footprint check against 3,000 pads found zero overlaps in 567, 623 and 583 vias respectively. The narrowest margin was 0.098074 mm in each.

Early admission during negotiation closed PS_QSPI_IO2 and PS_QSPI_CS0_B, five connections. Two newly listed errors on PL_DDR_CKE_S0 and PL_DDR_CAS_B_S1 replace the two resolved length errors. Neither signal received copper. The late pass held the ordinary routes fixed within a clean harvest. Eight of 13 proposed nets met the via limit. Three survived the congestion check. PS_EMMC_DAT0 was 70.05 ps too short, PS_QSPI_IO1 was 23.17 ps too long and only PS_QSPI_CS0_B survived. Its two new connections exposed the PL_DDR_CKE_S0 finding. Preparing extra nets still changed which ordinary routes survived the overall search. Reject both versions.

## The last available place in the report

The first hidden signal in the one-route check was PL_DDR_CKE_S0. One of the later hidden signals, PL_B35_IO00_H16, cannot gain a real connection. Its only item is U1.H16, pad UUID `47d58a5b-c0c9-41a9-8a5f-e59d7472a407`, in both the stripped board and the original. The original already reports 0.00 ps against the 225.00 ps minimum. Adding a dangling track to change that measurement would not join anything.

Two further KiCad controls isolate that pad. I restored the reference routes of all 162 other hidden signals. The report still named exactly the original 199 length failures. I then restored only PS_QSPI_CS0_B in addition. Exactly one entry changed. U1.H16 replaced PS_QSPI_CS0_B. Both controls also produced the same counts of 138 new gap warnings and one isolated copper finding. Neither control is a routing candidate.

KiCad 10.0.8 `pcbnew/drc/drc_engine.cpp` sets the per-code limit at line 61, assigns it at lines 929 to 936 and decrements it under a lock at lines 2277 to 2286. Length gets 199. The larger limit applies only to clearance and open connections. Each of the input's 199 length entries names a distinct signal. The arena in `xtask/src/router_bench/arena/referee.rs` compares the type, severity and sorted item IDs, consuming each old entry once.

Suppose k of the original length entries remain and k is less than 199. The single pad guarantees at least k + 1 failures. KiCad must list at least k + 1 entries, of which only k can match the old list. At least one new entry must surface, regardless of ordering. It will name H16 if that is the only hidden failure left. While others remain it may name a different signal. That is a limit on the report comparison. It does not imply that physical routing of the DDR or storage signals is impossible.

The programs `solo.py` and `lastslot.py` repeat the checks. The paired reference control in `pairproof.py` found 70 maximum-gap warnings on 29 of the 32 J2 pairs. The other three pairs together passed a separate refill with zero new findings. They were PL_B12_L15, PL_B12_L21 and PL_B13_L08. Restoring the REFCLK and SYSCLK reference copper added seven gap findings.

## Measuring and tuning the single-ended routes

Both runs used the same 85 candidates, 72 DQ and DM signals plus 13 storage signals. The raw pass measured the surviving routes after checking congestion. It logged 22 lower-bound failures, seven upper-bound failures and 18 skew findings. The fitted pass measured the path with the effective tuning profile, including pad and via delays. It converted the missing delay to distance on the longest segment's layer for the existing length tuner. The time budget expired after 19 measurements, before a fitted checkpoint.

| Run | Open of 1,243 | Gain / loss vs 465 by net | New errors / warnings | Wall s | CPU s | Vias |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| raw | 449 | 24 / 8 | 1 / 0 | 920.26 | 2205.36 | 582 |
| fit | 451 | 22 / 8 | 0 / 0 | 918.55 | 2105.42 | 580 |

The two extra raw joins were PS_QSPI_CS0_B. Its resolved length again exposed PL_DDR_CKE_S0. The other gains came from changes in ordinary search. Both versions lost eight joins across six nets relative to the control, including three on VREF_DDR_1. Both counts agreed with the independent check. Neither version broke existing groups, lost shapes or locked copper, or overlapped a pad with a drill. Reject both.

## An escape outside the connector pads

The three J2 pairs with no gap warnings use ten vias. All ten drills overlap pads. Restoring all three pairs on the occupied 465 control also produced 55 clearances, 38 shorts, 15 crossings and two hole clearance errors. PL_B13_L08 alone reduced the control to 463 without new findings but put both drills in J2 pads.

For a geometry check I kept that reference trunk and replaced the two ends on a scratch copy. Both vias moved beyond the pad ends, with matching 45 degree flares on the front and short returns on the back. At 0.27 mm outward and 0.27 mm beyond each pad end, the local 0.15 mm clearance measured 0.1445 mm twice. At 0.31 mm on both axes the refill passed. Among 569 vias and 3,000 pads the minimum drill margin was 0.098074 mm. The full severity report had 699 findings, none new by type, severity and sorted item IDs. Exactly two open entries disappeared and none appeared.

To check the hidden length results separately, I added the same modified pair to the scratch input with the 199 listed routes restored. The length count fell from 163 to 161. Neither member appeared in any finding. This second board has unrelated warnings and pad overlaps from the other reference routes. The exercise establishes physical feasibility for one pair. It is neither an arena submission nor a route Kelvin generated. See `occupied.py`, `fan.py`, `fan31.py`, `unmasked.py` and `fancompare.py`.

## Two searches for timed pairs

The 68 signals admitted for this trial comprise the 32 J2 pairs plus REFCLK and SYSCLK. Each of the latter has two connections per signal and a 2 ps skew limit. Including the signals in the survey raised its starting count from 286 to 354. Deferring their paths until after the ordinary search still changed which ordinary joins survived.

| Run | Open of 1,243 | Gain / loss vs 465 by net | New errors / warnings | Wall s | CPU s | Vias |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| pair | 451 | 22 / 8 | 0 / 0 | 922.19 | 2046.35 | 580 |
| coupled | 449 | 24 / 8 | 0 / 4 | 922.96 | 1997.35 | 584 |

The individual search proposed 64 single paths and four two-path clocks. Only single paths entered the tuner. Three pairs survived congestion. PL_B12_L03 measured 360.23 and 365.17 ps against a maximum of 350. PL_B12_L16 still differed by 2.78 ps after tuning against a maximum of 2. PL_B13_L08 started at 291.54 and 312.56 ps, passed measurement after tuning, then failed the final route checks. The resulting copper matched fit exactly.

The coupled planner proposed 36 sections. Two inspections discarded 30 and then three. The surviving REFCLK section closed one connection on each member. The other two sections left four dangling tracks on SYSCLK and PL_B12_L11. Those are real new warnings. The independent counts agreed. Neither run lost existing pad groups, locked copper or shapes. Both had zero drill overlaps, with 0.098074 mm minimum margin. Both traded away the same eight ordinary joins as fit. Reject both.

## Keep the ordinary survey intact

Commit `6140a0c9b6` runs the existing coupled planner against an accepted checkpoint. It requires time-domain skew within pairs on both members. It skips sections with unattached tips, checks the remaining sections together and removes rejected sections. Before offering new copper it checks pad connectivity against the previous pour. It never changes the survey, board settings or judge.

The closed run reached **463 of 1,243 open** in 915.67 wall seconds and 2190.93 CPU seconds including the judge. KiCad and the second count agreed. One join on each REFCLK member accounts for the entire difference from 465. Comparing segments, arcs and vias without UUIDs retained all 3,427 control elements and added four per member. Zero new errors or warnings, broken groups, lost shapes or lost locked copper. All 569 drills cleared all 3,000 pads by at least 0.098074 mm.

This is a small gain. It leaves 88 byte and 74 timed pair connections open, including one on each REFCLK member. It does not beat the separate 446 result or establish how the changes combine. J2 still needs a coupled path with pad-safe escapes and delay tuning that preserves the gap. DDR and storage still face the report bound above.

| Open control | Open / input | Base wall / CPU s | Pair wall / CPU s | Closed wall / CPU s | Added warnings vs input |
| --- | ---: | ---: | ---: | ---: | ---: |
| Falera | 0 / 235 | 88.03 / 132.94 | 87.32 / 131.56 | 92.56 / 137.20 | 0 |
| Sisu SSE 9 | 8 / 396 | 714.55 / 1173.08 | 712.80 / 1166.52 | 641.07 / 1180.14 | 16 |

All three binaries produced identical copper hashes per control and identical finding multisets by severity, type and item IDs. Sisu already had 12 off-center track warnings and four connection width warnings from the baseline router. Neither candidate added any. Both counts agreed, with no new errors, losses or drill overlaps. Minimum drill margins were 0.075532 mm on Falera and 0.002461 mm on Sisu.

Evidence is in `~/finish/limited` on paused kelvin-c-2. Each run archive holds the judge record, copper, DRC and logs. Extract them next to `compare.py`, `coverage.py`, `subset.py`, `control.py` and `drills.py`. Use `python3 compare.py base closed`, `python3 subset.py` and `python3 control.py pair-controls closed-controls`. The proof archive holds the separate KiCad diagnostics. Binary SHA-256 prefixes are f37bf7ea2d25 (base), 6f9a9d21fe4b (early and late), 426f6445583c (raw and fit), 52eff181fa3f (pair and coupled), 50f35c622718 (closed) and 520d2b89ed54 (judge2). The source archives preserve experimental hooks. Only whitespace changed after the closed build. The private target measured 1.9 GB.

unverified: Only these three open boards ran. No sealed data, combined stack run or full corpus.
