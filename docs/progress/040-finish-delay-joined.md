# Timing on the accepted Zynq board

The first combined build saved different copper on two and four cores. Neither result included a timed path. The multilayer version reached 434 gaps on four cores and 451 on two.

## Combined control

On kelvin-c-4, `5056f82ac3` built binary `e564f8c23145`. Both Zynq runs reached the 900 s limit and both independent counts agreed with KiCad. The input had 1,243 gaps. Neither run introduced an error, broke a pad group or lost a shape or locked item. The two-core result retained the sliver and the four-core result removed it.

| Cores | Gaps | Wall s | CPU s | Copper SHA-256 prefix | Judged file SHA-256 prefix |
| --- | ---: | ---: | ---: | --- | --- |
| 2 | 463 | 923.83 | 1,435.27 | 614accbad662 | 4ef276195e38 |
| 4 | 451 | 913.19 | 2,000.33 | 2b4095d9cb63 | 5a9b0a144388 |

The four-core file matches the earlier [ordinary result](040-finish-ordinary.md) byte for byte. The two-core file matches the [463-open control](040-finish-detours.md). The intact report and the check with those first reported nets renamed together gave the same 360 length findings and measurements on both. Run `python3 -B verify_join.py joined2 joined4` in `/tmp/detour040`.

In the new version a large board with more than half its search time left defers detours on the early mesh until the normal harvest threshold. The first timed pass competes with the ordinary repair for that time. The original run's logs do not give an exact duration for either pass.

## Fixed board experiment

On a scratch copy of the older 463-open result, KiCad 10.0.8 and Kelvin both counted 440 gaps. Of the 23 new joins, 17 stay on one layer and six use a through via. No net gained a gap. The non-length findings matched by type, severity and item IDs, including the existing sliver. All 23 measurements fell within their original windows on a diagnostic copy that raised the limits to print the times. Only the intact copy counts for clearance and connectivity.

The probe used the engine library, the layers of the two pads, the project profiles and the clearance evaluator. It did not make a checkpoint. It used 0.4 mm vias with a 0.2 mm drill. The automatic version takes sizes from the mesh, checks drill and pad exclusions, then runs the normal placement, refill, guard and checkpoint checks.

| Through-via signal | Minimum ps | Measured ps | Maximum ps |
| --- | ---: | ---: | ---: |
| PL_DDR_A7_S0 | 407.07 | 407.29 | 407.57 |
| PL_DDR_BA0_S0 | 409.43 | 409.49 | 409.93 |
| PL_DDR_CS_B_S0 | 413.03 | 413.10 | 413.53 |
| PS_DDR_A0_S0 | 440.78 | 440.91 | 441.28 |
| PS_DDR_BA1_S0 | 439.06 | 439.23 | 439.56 |
| PS_DDR_CAS_B_S0 | 451.25 | 451.41 | 451.75 |

The search starts on each pad's own layer. The project calculator supplies the delay for the part of the via the signal traverses. Each search uses its layer's width and delay per millimetre. The paths must meet at a legal drill site within the remaining time window. Single-layer joins go first. A later trace sees all the earlier additions.

## Rejected trials

- Approximating a rectangular pad by half its longer side missed capacitor corners. KiCad flagged three such clearances on two paths. Use the pad's bounding radius for shapes other than circles and ovals.
- Ignoring overlapping contacts on the front admitted nine more candidates. KiCad found 24 solder mask bridges. Keep those obstacles.
- A flat 0.1 mm clearance fit all 30 times and broke 26 clearances, crossed a track and added 14 ground gaps. With the rule evaluator, 31 proposals gave three clearance errors, a crossing and one time below its minimum. Shortening outer-layer runs increased the number of ground gaps from 11 to 19.
- Removing the four implicated proposals left 27 traces and 440 gaps, including four new ground gaps. On each refill the probe found the closest proposed copper to each separated island. Removing three routes and then one more retained 440 gaps with the ground connections intact. The engine repeats the checks after each removal.

On kelvin-c-4 the scratch directory is `/tmp/detour040/join-probe`. The input SHA-256 starts with `4ef276195e38` and the intact trial with `b10ac727b435`. Run `python3 -B report.py island` there for the 23 times. The files `rules.out`, `rules.report`, `rules-ok.out`, `islands.rs` and `island.out` hold the original proposals, findings, screened proposals, refill experiment and survivors. The scripts `drc` and `dopath` use private project copies and the box wrapper.

## Fixed 451-gap board

The same experiment on the exact four-core control above reached **435 gaps** by KiCad and Kelvin. The 25 proposals had two clearance faults and one short delay. The refill separated ground pads. Removing six paths next to those islands left 12 direct joins and four through vias. The 501 non-length findings matched by type, severity and item IDs. No net gained a gap. The 360 length failures fell to 344. Every remaining net and measurement matched. All 16 new measurements were inside their original windows.

On kelvin-c-4 see `/tmp/detour040/via451`. The trial board SHA-256 starts with `20b320742ec7`. Run `python3 -B report.py island`. The checks are `island-trial/out.json` with the original rules, `island-hidden/out.json` with the listed nets renamed and `island-measure/out.json` with limits raised for measurement only. The last two never select paths or decide whether the board passes.

## Retrying on the fixed board

A reverse-order retry on the 435-gap trial proposed nine traces. Four failed clearance, one missed its delay and four split ground connections. A retry with an 80 µm grid and a larger exclusion around pad corners proposed 11. Three broke clearances and seven split ground connections. PS_DDR_A0_S0 survived. KiCad reported 441.28 ps against 440.78 to 441.28 ps. Both counts fell to 434 with no net loss. The uncapped length comparison removed that signal and left the other 343 measurements unchanged.

Starting with the finer grid and larger exclusion on the 451-gap input left 437 gaps, two worse than the original spacing. Neither retry is in the automatic build. See `/tmp/detour040/retry435` for `rules.report`, `fine.islands`, `single.report` and `single-hidden/out.json`. The finer first pass is `via451/refined.report`.

## Falera control

The two-core `bridged-falera` run closed all 235 gaps with no new findings, broken pad groups, lost shapes or lost locked items. Both counts agreed. Its judged file matched `falera-held` byte for byte, SHA-256 prefix `717c1b2c8870`. Wall time was 83.55 s and CPU time 111.26 s against 74.59 and 102.34 s. Both Zynq jobs were running at the same time as the new Falera run. This does not establish equal speed.

## Automatic multilayer result

Commit `6267c577d1`, binary SHA-256 `e1ac35bc8d66c52e315f3a7d1b510e2ae9495b0b96e422f6a2243e1acdc20821`. The two public runs shared a 900 s limit and used separate core locks and private folders. KiCad and Kelvin agreed on each count. Both kept all locked items, shapes and connected pad groups.

| Cores | Gaps | Wall s | CPU s | Copper SHA-256 prefix | Judged file SHA-256 prefix |
| --- | ---: | ---: | ---: | --- | --- |
| 2 | 451 | 919.23 | 1,461.59 | 2b4095d9cb63 | 5a9b0a144388 |
| 4 | 434 | 912.03 | 2,094.02 | d11b3f64b0f4 | 43d976efb8e0 |

Two cores saved the exact ordinary board. Four cores kept all 3,281 copper records and added 153 segments and four vias. Thirteen joins stayed on one layer. No net gained a gap. The drill scan found zero overlaps between 591 drills and 3,000 pads. The smallest gap stayed at 98,577 nm. The judged board SHA-256 was `43d976efb8e026831e954adceccbf9d26a49e4dd090864a0804fd79ad386a46b`.

**The standard gate flags 16 newly listed length errors.** Both intact reports list 199 length errors and the same 501 other findings. All 16 newly listed errors already appeared in the extended 451-gap report. Combining each intact report with a second pass that hides the first reported nets gives 360 failures before and 343 after. Exactly the 17 routed nets left the list. No other measurement changed. The original rule files matched byte for byte. The router never reads the report.

On kelvin-c-4 in `/tmp/detour040`, run `python3 -B cross.py bridged2 bridged4`. The diagnostic copy `bridged4-actual` forced KiCad to print all 17 times. All fell within the original bounds. The four through vias measured 405.88 ps (PL_DDR_A13_S0), 409.49 ps (PL_DDR_BA0_S0), 439.15 ps (PS_DDR_A9_S0) and 439.23 ps (PS_DDR_BA1_S0). The shortest join, PS_DDR_RAS_B_TAP1, measured 3.45 ps against 3.42 to 3.52 ps.

## Search cost experiment

The parallel grid trial tracked the best pending cost per cell and searched from both pads at once. The perf build `36280ddf88b0` reproduced both judged files and both copper hashes above byte for byte. At 900 s, `fast2` had 451 gaps (917.40 s wall, 1,447.01 s CPU) and `fast4` had 434 (908.76 s wall, 2,079.90 s CPU). The second counts agreed. The extended checks again gave 360 and 343 failures with no new or changed measurements. Parallel search did not bring the two-core publication inside the deadline, so the simpler search stays.

The remaining issue is time to publish after ordinary repair. Measure the ordinary checkpoint and refill times separately before moving work across that boundary. Neither run proves that every reachable link can be routed. The two-core run missed the target and the standard four-core gate still reports the 16 findings above. The remote target used 6.1 GB. Kelvin-c-4 is paused.
