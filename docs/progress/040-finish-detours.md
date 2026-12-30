# Independent delay joins on occupied copper

The automatic router at `8d6e75945b` closed four more Zynq connections on both two and four cores. KiCad 10.0.8 found 459 open instead of 463, with no new error and the same copper sliver. The full length count fell from 360 to 356. The earlier 446-open experiment used different source and remains ahead.

## Open arena

The stripped input had 1,243 gaps. Both builds reached the 900 s limit. Times include shutdown. The control was `7ed09cd639`. The revised binary's SHA-256 starts with `371f31ec30ea`.

| Build | Cores | Open | Wall s | CPU s | Copper SHA-256 prefix |
| --- | ---: | ---: | ---: | ---: | --- |
| Control | 2 | 463 | 919.17 | 1,438.31 | 614accbad662 |
| Detours | 2 | 459 | 918.55 | 1,451.26 | 90783fa8bb16 |
| Detours | 4 | 459 | 911.15 | 2,089.21 | 90783fa8bb16 |

Both runs produced byte-identical judged boards (SHA-256 prefix `e836e744a055`). Each retained every one of the control's 3,133 segments, arcs and vias. It added 30 segments, five on CAS_B, ten on CKE, nine on RAS_B and six on WE_B. The judge found no split pad groups, lost locked copper or lost shapes. In both runs the automatic delays matched the fixed-board measurements below. Every other length measurement matched the control.

Falera closed all 235 connections on two cores in both builds, with identical copper (`c7d4380cc33f`) and no new findings. Wall time changed from 80.54 to 74.59 s and CPU time from 98.07 to 102.34 s. The control shared the machine with a build. One run each cannot establish a speed change.

## How the search works

After the mesh publishes a checkpoint and the limited pass runs, compare the mesh and its existing pairs with the start of the latest accepted change list. Check that the fixed entries still match the end. Carry any intervening additions from the limited pass into the board and the candidate log. Skip a mismatch or a replacement. Check that the candidate still joins every pad group from that checkpoint.

Look for two pads without existing tracks on a single allowed layer. Exclude paired nets, counted constraints and distance windows. Both pads must match the same absolute time rule. Subtract the package delays and read the width and propagation rate from the effective net class's profile for that layer. No via is added. Foreign pad, via and track clearances come from the route rules. A coincident net-tie contact can have a track ending on another member of the tie. Blocking the entire contact lost CKE in all six orders of the three L6 paths. Solder mask openings still block the two front-layer exits.

Search from both ends on a 0.1 mm grid. Check the whole edge against obstacles and use the exact destination at the last step. Rank meeting points by delay, then score the paths in the window by distance from the midpoint plus one grid step per vertex. Keep each new trace as an obstacle for the next. Reject errors through the existing placement, refill, guard and checkpoint checks. Check the full length report on the poured result.

## Fixed board experiment

The table gives the measured delays in both automatic results and in a standalone grid experiment. The experiment used a private copy of `/dev/shm/free040/turn-open/zynq7035-hardware/judged`, board SHA-256 prefix `4ef276195e38`. The standalone probe linked the existing engine library. It read the board, project and rule file and used the Rust grid with the pad and track obstacles. The first run used 0.1 mm clearance. Repeating it with the rule evaluator and the same dummy items as `Spec::clearance_to` produced identical vertices. The probe bypassed mesh selection and publication.

| Signal | Layer | Allowed ps | KiCad ps |
| --- | --- | ---: | ---: |
| PL_DDR_CAS_B_S1 | L6 | 98.06 to 105.06 | 101.47 |
| PL_DDR_CKE_S1 | L6 | 101.61 to 108.61 | 105.20 |
| PL_DDR_RAS_B_S1 | L6 | 101.50 to 108.50 | 104.38 |
| PL_DDR_WE_B_S1 | L3 | 101.07 to 108.07 | 104.85 |

All four use 0.1964 mm traces at 6.836 ps per mm. The intact report matched by type, severity and sorted item UUIDs. All 199 listed length measurements matched. KiCad caps that category at 199. On a second copy, giving each listed net its own temporary name exposed 157 more failures, down from 161. A third copy raised the lower limits on the six S1 nets to 150 ps to make KiCad print their actual times. The two front-layer signals still read 0.00 ps. Use only the intact board for the verdict.

## Replay on kelvin-c-4

The scratch directory is `/tmp/detour040`. The scripts use the environment from `box-sh`. Each KiCad check runs in its own project directory with a private configuration and cache.

```sh
cd /tmp/detour040
python3 exact.py
bash probe
diff paths.fixed paths
python3 -B compare.py
```

The three diagnostic reports are in `trial`, `hidden` and `delays`. From each directory the check is `timeout 150 "$KICAD_CLI" pcb drc --severity-all --refill-zones --all-track-errors --format json -o out.json board.kicad_pcb`.

Build each checkout with `CARGO_TARGET_DIR=/dev/shm/detour040/target CARGO_INCREMENTAL=0 CARGO_PROFILE_PERF_INCREMENTAL=false CARGO_BUILD_JOBS=5 TMPDIR=/tmp/detour040 taskset -c 8-15 cargo build --profile perf -p kelvin-app -p kelvin-cli --bin kelvin`. Copy the binaries to the scratch directory as `control` and `held`. The arena script runs `~/target/perf/xtask router-arena --set open` from the synced checkout with private core locks and prepared input copies. Give reruns fresh output names.

```sh
cd /tmp/detour040
bash run control base zynq7035-hardware 2 900
bash run held held2 zynq7035-hardware 2 900
bash run held held4 zynq7035-hardware 4 900
bash run control falera-base falera 2 900
bash run held falera-held falera 2 900
bash diagnose base 8 9
bash diagnose held2 10 11
bash diagnose held4 12 13
python3 -B diff.py base held2
python3 -B diff.py base held4
python3 -B copper.py held2 held4
```

## What failed

The control reproduced the 463-open board byte for byte. The input SHA-256 starts with `2160c35f1560` and the control binary with `78f9aef927c7`. The first build (`new`, `42b6cb51db39`) required the entire change list to match the original mesh. That excluded a checkpoint where the limited pass had added a pair. It left 463 open in 920.17 s with identical copper and all 360 length failures. The revision kept the pair.

An instrumented run of that first build at six cores and 600 s accepted three S1 traces at an early checkpoint. A better overall checkpoint superseded them with only 3.05 s of search left. The result had 467 gaps and no S1 gain. A checkpoint alone cannot prove a gain in the saved output.

Running the whole router again on the 463-open board gave a different result from applying the grid directly. At 450 s on two cores the control and the first build joined PL_DDR_A7_TERM, PS_DDR_A13_TERM, PS_DDR_CKE_TERM and PS_DDR_BA1_TERM. Each left 459 open, added two dangling-track warnings and left all six S1 gaps. The control took 473.00 s and the first build took 479.04 s. Run `bash direct control 14,15` and `bash direct new 12,13` in fresh scratch directories. For each binary, run `python3 -B direct-report.py NAME` and `bash drc NAME-direct/intact 12`, then `python3 -B direct_compare.py control new`.

The trace of the 450 s direct run reached the hook with only 5.50 s of search left. At 720 s the revised build left 448 open in 744.25 s, including all six S1 gaps. KiCad still found both new dangling-track warnings. Use `bash longer held 14,15` for this run. The extra joins came from other routing. It is a separate diagnostic on an already routed input.
