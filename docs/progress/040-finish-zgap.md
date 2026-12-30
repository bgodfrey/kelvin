# Zynq pair spacing

The open board requires exactly 0.1800 mm between the edges of paired Free IO tracks. The project marks a gap outside that range as a warning. The pair planner in `pcb_pair/rules.rs` and the whole-board preflight in `pcb_route_guard.rs` reject errors. The mesh judge in `pcb_route_mesh/judge.rs` also checks gap warnings. Keep all three checks.

## Reproduction

On kelvin-c-4, use `~/kelvin-build/box-sh kelvin-c-4 --peek` and work in `~/finish/zgap`. The private source copy started at c4cbd09e63. I unpacked `../stacktrace-rs.tgz` over it, ran `python3 ../../zcoupled.py` from `src` and added a log in `Judge::blame` for each gap's two track coordinates, widths, layers and pair indices. The original `pcb_pair/even.rs` matches de2ea95b76 byte for byte.

The retained binary with `ADD=1 STACK=1 REASONS=1 ONLY=1` and four Rayon threads reproduced 60 proposals on the copied input in `probe`. Connectivity removed 37 and preflight removed 10. The 13 remaining links match the names and order in `../runs/z-link`.

The instrumented runs use `first.py` with a 900 s router budget. It stops its own process after the first mesh verdict. These runs measure draft geometry. They cannot establish the final open count or KiCad acceptance.

## Measurements

All 236 findings were above a 0.1800 mm maximum. In `link`, 18 used the general Free IO rule and 52 used the local Free IO rule. In `plus`, the counts were 24 general, 128 local and 14 local input clock. The endpoints of both tracks were available in the pair planner's copper. The gap range was 0.2136 to 1.3242 mm on the smaller run and 0.2067 to 5.4082 mm on the larger one.

The skew tuner in `crates/engine/src/core/pcb_pair/even.rs` adds length to the shorter track by moving it outward and back. Each detour has a parallel top two track widths long. On GTX_B112_TX0, a 0.090 mm wide diagonal track has a 0.180 mm long top and a 0.4440 mm edge gap. The top runs from (111.131020, 83.181664) to (111.258299, 83.054385) mm. In 55 of 70 and 137 of 166 findings, one segment measured twice its width within 3 nm.

The scratch patch `~/finish/zgap/triangle.diff` changes `bump` and `even` at lines 51, 80 and 92. The two 45° legs meet at one 90° apex. Removing the parallel top shortens the footprint by two widths and removes the same distance from the straight span. The added length stays 2 × height × (√2 − 1). The existing clearance checks still run on each leg. This trades a flat top for a right angle, which needs review for high-speed use.

The first mesh differs from the archived run on unrelated nets. The scratch runs kept all measurement checks on and used 12 mesh styles instead of nine on the smaller input. Compare variants against the scratch baseline. Both baselines matched the archived proposal and preflight counts, retained link order and gap totals.

## Joining the paired route

The remaining 15 warnings on the smaller run had the same net names and measured gaps before and after tuning. For example, GTX_B112_TX0 still has horizontal segments at y = 82.176359 and 81.650000 mm, with overlapping x ranges. Subtracting the 0.090 mm width gives 0.436359 mm. The old `gap_between` tests only the closest approach across both paths. A legal section near the join can coexist with a wide section nearer the pad.

The second patch, `~/finish/zgap/gate.diff`, adds `at_pitch` beside `gap_between` in `crates/engine/src/core/pcb_pair/gate.rs`. In `Maker::legs` and `direct` at original lines 108 and 126, keep the existing minimum and reject a candidate when parallel segments overlap in projection and their centre distance exceeds the planned pitch by more than 2 nm. This uses the same rounding allowance as the lower bound. It applies before path selection. Neither patch changes rules, clearance between pairs, via placement policy or judge severity.

The filter uses target pitch as a ceiling. On boards with a wider legal range, use the actual maximum where one exists before adopting it. The scratch variant can reject legal entrances. Its effect on the number of proposals is part of the result.

## First mesh results

A link joins two endpoints of a pair. A pair can have several links. The clean column counts distinct pairs with no gap finding on any retained link.

| Run | Proposed | Connected | Retained links | Gap findings | Clean pairs | Clearance | Hole clearance | Width | Length |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| link | 60 | 23 | 13 | 70 | 1/13 | 199 | 1 | 61 | 56 |
| link-t | 60 | 23 | 13 | 15 | 2/13 | 199 | 1 | 61 | 56 |
| link-g | 52 | 16 | 10 | 0 | 10/10 | 146 | 1 | 34 | 55 |
| plus | 107 | 73 | 29 | 166 | 2/27 | 122 | 0 | 67 | 57 |
| plus-t | 106 | 73 | 29 | 33 | 6/27 | 132 | 0 | 65 | 57 |
| plus-g | 104 | 69 | 26 | 5 | 21/25 | 228 | 0 | 71 | 52 |

The combined change clears the gap check for 10 pairs instead of one and 21 instead of two. The larger draft also has 106 more clearance findings. Do not treat the experiment as a routing win until a full run checks those conflicts, final connectivity, via placement and KiCad errors.

Five warnings remain on four pairs in `plus-g/log`. PL_B13_L14 accounts for two (1.8615 and 1.3835 mm) and PL_B13_L16 for one (1.7567 mm). PL_DDR_REFCLK has a 1.3242 mm gap between different links, indices 19 and 20. PL_B35_L10 has parallel 0.5 by 0.5 mm diagonal exits with a 0.6171 mm gap. Check the entire assembled pair, including exits and adjacent links, when choosing among entrances. A filter on one entrance cannot see the cross-link case.

To reproduce, run `python3 summary.py link link-t link-g plus plus-t plus-g` from `~/finish/zgap` on c-4. For fresh results use `timeout 580 python3 first.py NEW_NAME "$PWD/base"` with an unused directory name. Substitute `triangle` for the tuner alone or `gate` for both patches. Prefix the command with `MORE=1 CROSS=1 SOLOEXIT=1` for the larger set. Set the box environment through `--peek` and log background runs. The three binaries, original source files, diffs and all six logs remain there. I cleaned the 12.3 GiB private build target and paused c-4.
