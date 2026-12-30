# VME optical tracks beside power zones

## Baseline

On kelvin-c-3 I ran 993e9572f7 on the public VME input with four cores and a 1,200 s budget. The input SHA-256 starts with `4f177672ee09`. The board at the end of `couples::complete`, just before timed routing, matched the saved strobe probe byte for byte. The arena counted 34 of 42 pairs closed and 75.940156% together. The full strobe run later kept 33 at 73.828718% with 150 gaps.

The first rule check kept 49 of 58 proposed sections. It rejected GTH_BCLK_B2, DDR4-PS.CK, USB_D and BCLK_B1_DBG. Screening removed eight more sections across six pairs. Retries recovered SFP0.TX and PCIE.REFCLK, leaving SFP0.RX, SFP1.RX, WR_CLK.MAIN and WR_CLK.HELPER open. The second retry put both receivers on another layer and kept neither.

## Scratch trials

I copied the board and project files to separate directories under `/dev/shm/skirts040` and ran `timeout 110 "$KICAD_CLI" pcb drc --refill-zones --format json -o r board.kicad_pcb` on each.

* SFP1.RX moved around the corner of the power zone. Added to the first 41 sections it left one 0.048 mm connection width warning and no new errors. Added after retries it crossed PCIE.REFCLK three times. The latter board had 38 errors and 250 warnings against 35 and 249.
* SFP0.RX moved toward SFP0.TX, turned around the first via and passed the second on the left. I bent the other transmit track before its via. Adding both pairs to the first 41 sections left the KiCad findings unchanged by severity, type, description and item descriptions.
* Restoring SFP1.RX with the early SFP0 edits and shortening its hook at the via gave 35 errors and 249 warnings. The scratch file uses the original receive tracks before the retries. This does not establish that the clock could still route.
* Editing the entire batch before the first screen kept SFP0.RX and WR_CLK.HELPER but dropped WR_CLK.AUX. On `v1-result` the arena counted 35/42 at 78.222451%, 4,562 open by the second count against 4,565 before. SFP0.RX measured 97.727%, SFP0.TX 97.851%. Neither board added errors or warnings or broke a join. I tried keeping the first survivors fixed to avoid trading clocks.

## Repair the rejected proposals together

The first screen stays in charge. Before it runs, find a vertical pair with a power zone edge between it and a second pair. If the second pair ends at two aligned vias, move the first pair toward the second and bend it back before the vias. Shift the approach to the second via to close the remaining pocket. Keep all drills fixed. Retry this geometry only if the screen rejected both pairs. Run the pair checks and screen again against the survivors and accept the two pairs together.

On c-3 I built the arena judge from this checkout with the voltage prompt fix in b4ebf56400. The binary at `/dev/shm/skirts040/judge2` has SHA-256 prefix `25f119dcd960`. The `baseline-result` and `v2-result` replays used the same four cores and 1,200 s setting. The replay copies the cost from the saved run, so those times say nothing about routing speed.

The repair kept every baseline pair and added SFP0.RX. The count at entry to timed routing went from 34/42 to 35/42, the share from 75.940156% to 78.260901%. SFP0.RX ran together for 97.727% of its length. SFP0.TX changed from 98.106% to 97.851%. KiCad found 3,657 gaps against 3,659. Only SFP0.RX_P and SFP0.RX_N changed. The independent count went from 4,565 to 4,563. All 1,490 gaps on nets with zones matched by net. Both boards had 28 isolated copper errors, seven padstack errors, 249 warnings, no new findings, no split joins and no lost locked copper or shapes. Copper hashes start with `7225c555aa` and `0d4af9db24`.

## Resume on d0feb808d2

The old full trial was still running when c-3 resumed. Its clock spans a suspend, so discard its timing. The box had 225 MB free on /data and 1.6 GB in /dev/shm. The first probe build on the new base died with SIGKILL while the old route held 3.7 GB and all 4 GB of swap was in use. Retry on cores 6 through 10 with three Cargo jobs.

The draft predates the change to `check_pairs`. Pass the same plan and route specification as the normal retry. Preserve the first survivors and search only the rejected sections in four orientations. On the corner route, carry every section of the pair through both checks. The other section has the connection to the chip.

The probe writes the board after `check_pairs`, after the first `screen` and before time matching. The control skips the new repairs. Both inputs matched the full judge input, SHA-256 `4f177672ee09c06ab7c261c60c6e6a702cb782ff339dd9f660beee44849038f1`. The 58 checked sections and 49 first survivors matched byte for byte.

* `ctrl27-result` kept 52 sections, 38/42 pairs at 83.772057%, 3,640 open and 4,546 by the second count.
* `try27-result` kept 51 sections, 37/42 at 81.439528%, 3,643 open and 4,549 by the second count. SFP0.RX closed at 97.727%. WR_CLK.HELPER lost three connections and PCIE.REFCLK lost two. BCLK_B1_DBG passed the pair check but failed the first screen and stayed open on both. Its return needs a horizontal leg to clear a via. Neither repair makes that turn.
* Both replays kept the same 1,490 zone gaps. Neither added errors or warnings or lost joins, shapes or locked tracks. The arena copies timing on replay.

The first corner search missed the closing edge of the polygon. Use cyclic points instead. On c-3, `skmerge27` and `bash drc <name> <name>.pcb` tested the geometry separately with KiCad. Adding both lost clocks to the SFP0 trial (`union27`) gave 36 errors and 249 warnings. The PCIE.REFCLK_P through via at (151.539675,199.871095) shorts SFP0.RX_N on L3. Adding the SFP1 corner alone (`corner27`) gave 35 errors and 250 warnings. The original SFP1.RX_N hook leaves a 0.048 mm neck on L5. Combining both (`all27`) gave 38 errors and 250 warnings. Both 74.2179 mm clock diagonals cross the 67.6932 mm SFP1.RX_P track on L5. No report named WR_CLK.HELPER.

## Both optical pairs and the missing clock

`stock27-result` ran the full automatic router from d0feb808d2. It closed 36/42 pairs at 79.682369%. Both counts gave 174 open, three new connection width warnings and no new errors or losses. Both RX pairs and BCLK_B1_DBG stayed open. PCIE.REFCLK and WR_CLK.HELPER closed. The clock ran for 1,205.08 s wall and 2,074.71 s CPU. Peak memory was 4,666 MB. Copper starts with `73f0fab9437e`.

With the closing edge included, `next27-result` kept both RX pairs before time matching. SFP0.RX ran together for 97.727% and SFP1.RX for 97.772%. WR_CLK.HELPER survived. The first retry proposed PCIE.REFCLK but the pair check removed it. The total was 39/42 at 86.090239%, 3,636 gaps and 4,542 by the second count. Six receiver connections closed and two clock connections opened. No new error or loss. The narrow SFP1 hook remained.

I calculated the WR_CLK.MAIN transfer holes from the exit spacing and the two long tracks in `ctrl27/checked.kicad_pcb.gz`. On rows 11 through 17 the nearest SFP1.RX segment to either hole was the shifted negative track on In9.Cu, 1.62218 mm away from the closer hole center. This checks the transfer sites only. The combined refill with the third terminal remains untested.

`sklayers27` checked the original PCIE.REFCLK diagonals against the first optical repair with WR_CLK.HELPER restored. In2.Cu, In4.Cu and In9.Cu had 16, 4 and 16 track crossings. In7.Cu had none. With both receivers and the helper in place, KiCad found an extra MGT_1V2 island on the original In7.Cu route (`direct27`). Moving the retry to In7.Cu and joining its tracks in place of the transfer vias split P5V_VME (`joined27`). Both had 36 errors and 250 warnings.

In `bend27` and `mid27` the original diagonals turn horizontal, pass above MGT_1V2, turn vertical outside its right edge and rejoin their original lines. KiCad gave 35 errors and 250 warnings in both cases. The second bend starts halfway to the top edge. Both keep the initial exit holes and avoid the two transfer vias.

## Why the clock bend failed

`diag27-result` shortened the SFP1 hook across its two sections. It kept both receivers and cleared the warning. PCIE.REFCLK passed the pair rules but failed screening. The arena replay of that bend on the retained board (`exact27-result`) exposed a lost join despite no new errors. CHASSIS at B3 pad 1 lost contact with the In7.Cu fill, item 49437a47. A diagnostic build to try wider offsets ran out of space writing the engine archive. I compressed my scratch copies and moved the compressed KiCad trials to `/tmp/skirts27archive`.

The old route reached the connector on In7.Cu through the CHASSIS area. On `via4-result` I moved the approach to In4.Cu and added two transfer holes on the diagonal beyond that area. This kept the 1,490 zone gaps but introduced two drill errors. The chip exit permits a 0.2 mm drill and the new sites require 0.3 mm. With 0.6 mm vias and 0.3 mm drills, `legal27-result` retained all baseline pairs and added both receivers. It had 3,634 gaps with no new finding. The router must use the sizes at the transfer and keep the pair check and screen in force.

`final27-result` kept both receivers and the clock transfer. Kelvin rejected the single-layer detour because CHASSIS split. The transfer passed both checks. But WR_CLK.HELPER then lost three connections. The replay had 3,637 open and no new findings. Try the diagonal routes after ordinary retries so the helper can keep its path. The receiver repairs still go first.
