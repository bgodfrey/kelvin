# Reproducing timed repairs on two and four cores

Base `d0feb808d2`. On kelvin-c-4, `/tmp/detour040/clockbase{2,4}` resumed after suspension with 246 seconds on the process clocks. They use an instrumented build of `f7d516bfc3` and the earlier xtask. Use only their router logs for phase times.

The fresh build in `/tmp/detour040/resumesrc` uses the archived parent of the diagnostic snapshot plus the complete crates diff to the assigned base. The optimized target is `/dev/shm/detour040/target`. In the box-sh environment, run `bash runresume resbase fresh2 zynq7035-hardware 2 900` from `/tmp/detour040`. Repeat with 4 and a fresh output name, then falera on two cores. The runner uses `/tmp/040-freeroute/judge2` (520d2b89ed54) with the public open set. Use `python3 resummary fresh2 fresh4 fresh-f` and `bash resumecheck fresh2 fresh4`. The second check uses separate copies to uncover timing errors beyond KiCad’s reporting cap. Only the original reports count for the gate.

## Final result

Commit `606f6ac2bd` closed 810 of 1,243 connections on both two and four cores. The judged files are byte-identical. The standard judge still lists 17 newly visible errors. All 17 already appeared with identical measurements in the extended 451-gap report.

The final binary SHA-256 is `9e570e2075b6063d13f2f79b16ee54f2c12d03821eb30454dd71de2f063d34b7`. The copper hash is `1a7526453a4d06ca06437781f505d9f4c7c49253055e206be2e1612372fc7e8b`. The judged file hash is `36b2d8e549d643e671e2a1c9e18eee4473f3fbeaf4b6beda549d23dfe6e4e322`. No net gained a gap. All 18 newly routed signals met the original timing limits. PL_DDR_A12_S0 measured 404.31 ps against 404.06 to 404.56 ps. Both drill scans found zero overlaps across 592 drills and 3,000 pads. The smallest gap was 0.098522 mm.

From `resumesrc` use `CARGO_TARGET_DIR=/dev/shm/detour040/target CARGO_INCREMENTAL=0 CARGO_PROFILE_PERF_INCREMENTAL=false CARGO_BUILD_JOBS=5 TMPDIR=/tmp/detour040 cargo build --profile perf -p kelvin-app -p kelvin-cli --bin kelvin`. The three source hashes matched the assigned tree. The target used 6.1 GB. From `/tmp/detour040`, run `bash runnext reskeep reskeep2 zynq7035-hardware 2 900` and repeat with reskeep4 and 4, then `bash runnext reskeep reskeep-f falera 2 900`. Use fresh output names on a rerun. The runner executes the unchanged judge with `router-arena --set open --board zynq7035-hardware --limit 900 --cores 2 --jobs 1 --no-pictures` and explicit binary and output paths. Run `bash resumecheck reskeep2 reskeep4`, `python3 -B resumeaudit.py reskeep2 reskeep4` and `python3 resummary reskeep2 reskeep4 reskeep-f`. The box is paused. The 433 remaining gaps and the raw judge failure remain open. No claim of repeatability beyond these core counts and runs.

## Phase measurements

The first four-core delay call at 356.52 s skipped the search. Two cores reached it at 449.76 s and crossed the wall-time branch. The two-core search finished at 480.30 s. The first refill ended at 486.96 s, followed by three refills and inspections. The offer came at 540.30 s. The next call at 894.04 s had no search time. The interrupted two-core diagnostic left 467 gaps, one sliver and no new errors. Four cores started ordinary repair at 609.27 s, offered it at 674.20 s and offered the timed result at 758.24 s with 434 gaps. The grid took 33.59 s, the rest 50.37 s. The last ordinary refill took 5.90 s. Reusing it alone cannot cover the 90.54 s spent on an early attempt that the next checkpoint replaces.

The scheduling trial keeps the first checked mesh and defers pair and single timing work until the normal mesh effort threshold on large time-domain boards. The old wall-time condition made the slower run do more work. Logs are in `clockbase{2,4}/zynq7035-hardware/router/log.txt`. The trial uses `resgate.patch` and `runnext` on cores 8 through 15. Fresh baseline outputs are `fresh2`, `fresh4`, `fresh-f`. The first launcher used an archive without Git metadata. It failed before routing, so the judge runs from the existing Git checkout with an explicit binary. Use the recorded binary hashes to identify the source.

## Pad corners

The fixed 451-gap search used the diagonal of a non-round pad to exclude a through via near a corner. In `resprobe`, 25 proposals took 35.50 s. Three replaced earlier rejects. On a copy of the 434-gap board the three reached their time windows but split ground. Removing the nearest route restored ground. KiCad counted 432 gaps with the two surviving routes, PL_DDR_A12_S0 at 404.31 ps (404.06 to 404.56) and PL_DDR_CAS_B_S0 at 405.61 ps (405.55 to 406.05). See `resadd/extra.islands` and `resadd/two.report`. Tracking exact delay to every bend while searching produced the same proposals in 33.79 s. That saving does not justify the extra state.

## Public measurements

Every Zynq run started at 1,243 gaps and hit the 900 s limit. The arena times include finishing and saving. The two counts agreed. All rows retained every shape, locked item and joined pad group. No new warning appeared. The raw error column counts newly listed length errors. Every intact Zynq report reached the cap at 199 length findings and had the same 501 other findings. In the diagnostic copy only, renaming those first nets let KiCad print the remaining failures. The combined reports found no new or changed measurement. Use `python3 -B resumeaudit.py fresh2 fresh4 resgate2 resgate4 corner2` after the separate checks. Run `python3 resummary` with the same names for full SHA-256 hashes.

| Run | Gaps | Wall s | CPU s | Raw errors | Extended failures | Copper SHA-256 prefix | Judged file prefix |
| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |
| fresh2 | 451 | 922.56 | 1470.27 | 0 | 360 | 2b4095d9cb63 | 5a9b0a144388 |
| fresh4 | 434 | 912.75 | 2088.33 | 16 | 343 | d11b3f64b0f4 | 43d976efb8e0 |
| resgate2 | 434 | 922.53 | 1477.01 | 16 | 343 | d11b3f64b0f4 | 43d976efb8e0 |
| resgate4 | 434 | 914.04 | 2121.88 | 16 | 343 | d11b3f64b0f4 | 43d976efb8e0 |
| corner2 | 433 | 920.32 | 1473.84 | 17 | 342 | 1a7526453a4d | 36b2d8e549d6 |
| corner4 | 433 | 912.70 | 2116.64 | 17 | 342 | 1a7526453a4d | 36b2d8e549d6 |
| reskeep2 | 433 | 921.12 | 1464.27 | 17 | 342 | 1a7526453a4d | 36b2d8e549d6 |
| reskeep4 | 433 | 911.19 | 2070.65 | 17 | 342 | 1a7526453a4d | 36b2d8e549d6 |

The binaries are resbase (07592d029b75), resgate (b88355bae36c, commit 51d1065937) and rescorner (17c7cc9daf0c). The automatic corner check gained PL_DDR_A12_S0. It did not reproduce the second additional join on the fixed board.

## When the first checkpoint stays best

The initial scheduling change also suppressed timing on a final mesh below 40 million expansions. An unlimited job used to run the timing pass in this case. In `early`, `make.py` builds 501 straight links and a 12 mm link with a 101.49 to 108.49 ps rule from the public project. The fixture omits text UUIDs, which differ after save. Removing UUID lines gives identical files for the original unlimited router and both fixed runs, hash a52a3d71ecb6.

Run `bash run resfinish free` and `bash run resfinish 120` in a fresh copy of the fixture directory, followed by `bash check resfinish-free` and `bash check resfinish-120`. KiCad and Kelvin agreed. The original unlimited run closed 502/502 in 2.956 s. The broad gate closed only 501/502 in 8.598 s unlimited and 8.262 s at 120 s. Both had one length error. The fixed binary closed 502/502 in 3.176 and 3.093 s respectively, with zero KiCad errors.

The first attempted fix (d6b2910319, resfinish) deferred only the first intermediate checkpoint on a bounded job. The router saves the accepted nets and the published checkpoint identity. It checks that identity at the next normal harvest and at negotiation exit. A newer winner already got its own timing pass. An unchanged winner runs both passes on the stored nets, then restores the live search. A final submission, an unlimited job and a recursive retry with different pairs run timing immediately. A cancelled job keeps the last verified checkpoint.

To exercise an unchanged winner directly, the temporary build `resreplay` (c946c0d25b78) also requested an intermediate harvest when the live mesh reached zero gaps. The diagnostic patch is `early/replay.diff`. It changed the trigger and logged the two branches. The timing rule, search and checks stayed intact. The intermediate inspection left one open after 10,180 expansions. The log at `early/resreplay-120/err` records the same checkpoint resuming at 10,180 expansions. The result closed 502/502 in 5.995 s, zero errors and zero opens in KiCad. That diagnostic used d6b2910319. Production uses the regular harvest schedule.

The first fix failed the full 900 s trial. Four cores kept 433 in 912.94 wall and 2058.77 CPU seconds. Two cores dropped to 463 in 921.73 wall and 1452.37 CPU seconds, with the old copper sliver, 360 extended length failures and hashes 614accbad662 and 4ef276195e38. The two-core result lost all twelve ordinary gains relative to fresh2. Reject the gate that resumes at the end of each negotiation round. The trial did not log which submission used the budget.

The next version keeps the winning proposal through the entire attempt. The same effort gate applies to early direct and recursive submissions. Any later accepted board invalidates that proposal. If the winner survives to attempt exit, restore its nets and pair subset for both passes. This also covers a final submission below the threshold. Unlimited jobs still run timing immediately.

The production reskeep build closed all 502 in 3.009 s unlimited and 3.027 s at 120 s. Both passed KiCad with zero errors and zero unconnected items. Both matched the original unlimited file after stripping UUID lines. The bounded run exercises the saved winner because the zero-conflict mesh finishes below the effort threshold. See `reskeep.early` and `early/reskeep-{free,120}`.

## Falera

Two cores, same 900 s limit. Each run closed 235 of 235 with no new findings or losses. Copper hash c7d4380cc33f, judged file 717c1b2c8870. The 155 drills cleared all 571 pads. Wall and CPU seconds were 72.14 and 100.30 for fresh-f, 74.45 and 102.67 for resgate-f, 76.82 and 105.39 for corner-f 72.50 and 100.78 for final-f and 67.41 and 93.54 for reskeep-f. Concurrent work limits the speed comparison.
