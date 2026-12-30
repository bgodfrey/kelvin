# VME pair losses, 27 December

Try fewer, steeper folds on the shorter track before rejecting the pair. On c-1, `~/finish/logs/fit-v` kept 36 proposals and rejected 12 after the first ten drops. The 13 `ahead` lines repeat slot 6 and cover 11 net pairs. Slots 5 and 6 share DATA0.

## What counts

KiCad 10.0.8 `pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp` lines 66–105, 312–390 and 578–765 agree with Kelvin `pcb/drc/diff_pair_coupling.rs`. Per pair and rule, subtract the sum of credited N clips from the longer track total. Both tracks must share a layer. Project N onto P, clip to their overlap, then project back onto N. Intervening copper can block the nearest-point connector. Counting every parallel projection overcredits folded DDR runs.

Both checkers reject intersecting infinite lines. A 1 nm mismatch in diagonal components can put the intersection outside signed 32-bit coordinates (`SEG::intersects` in `seg.cpp`, Kelvin `geom/seg.rs`), so exact slope equality undercounts. On SansDAC, strict slopes predict 7.4371 mm uncoupled. Including near-parallel clips gives 6.7184, as both checkers report. Lengths truncate per track, and Kelvin allows 500 nm on the 0.1–1 mm edge gap. The 5 mm uncoupled limit has no such allowance.

## Candidate geometry

Use local axes along the run and away from its mate. For height h, chamfer c and plateau p, step through (0,0), (c,c), (c,h−c), (2c,h), (2c+p,h), (3c+p,h−c), (3c+p,c), (4c+p,0). Each fold adds 2h−(8−4√2)c and costs 4c of straight overlap if the plateau still qualifies. Check clearance and self-spacing before accepting.

These trials use mm, c = 0.060, p = 0.250 and pitch 0.850. Start 0.250 into each run except where noted. Preserve the old added length to within 0.00001 mm.

| Run start (x,y), direction | Old uncoupled | Old axial span lost to ramps | Folds × height, outward | Predicted uncoupled |
| --- | ---: | ---: | --- | ---: |
| IC121 O1 P top (175.377175,218.080801), +y | 5.6298 | 3.790721 | 6 × 0.201142, +x | 3.2791 |
| IC122 O1 N top (182.737175,218.320801), +y | 5.5848 | 3.508814 | 4 × 0.251969, −x | 3.0360 |
| TRAFO1 P L10 (173.907175,138.638595), +x | 5.2616 | 3.088735 | 3 × 0.283527, −y | 2.8929 |
| SansDAC BCLK B2 P L5 (155.623774,223.903595), +x | 6.7184 | 2.478844 | 2 × 0.326987, +y | 4.7196 |

IC121's eight original folds added 1.570166 mm. Their ramps consumed 3.790721 mm along y opposite an 11.139412 mm vertical N track. Four taller replacements hit ground pads 1, 12 and 13. Six cleared them.

## Other losses

- DQS3 on L10 loses 11.6570 mm. Opposite P's 15.313044 mm vertical, five N folds spend 2.757434 mm of y on ramps. Against P's (+3.431380,−3.431380) diagonal, eight 0.393144 mm horizontal or vertical N legs alone spend 3.145152 mm off direction. Even restoring all 5.9026 mm leaves more than 5 mm. Move the shared detour or redistribute tuning across both legs and recheck the byte length.
- RS485 DATA0 top P (−1.478580,−1.478580) and N (+0.150188,+0.150188) overlap by just 0.061578 mm across branches. Their perpendicular spacing minus 0.115 mm gives 1.1086 mm. Move that N fold along its straight and recover at least 0.3236 mm elsewhere. DATA1 P (+0.587500,+0.587500) overlaps N (−1.196420,−1.196420) by 0.817178 mm at 1.0689 mm gap. Bring the parallel approach inward by at least 0.069 mm if pads allow. Check all branches together.

## Private KiCad replay

Under `~/finish/pairrules` on c-1, I added all 1,335 pseg tracks to a copy of the stripped board with its project and rules. KiCad 10.0.8 reproduced all ten Kelvin uncoupled values to 0.0001 mm. The pair checks are warnings. Compare `base.json` (errors) and `compare/base.json` (warnings) with `shifted.json` from `shifted.py`.

Start SansDAC 2.500 mm into the run. At 0.250, KiCad reported a new 4.8213 mm gap to the remote N launch on L5, labelled outer despite both tracks being on L5. Moving the folds removed it. The final replay cut uncoupled warnings from ten to six, kept the same five gap reports and all 58 errors, and left 499 unconnected items. The six remaining lengths in mm were DATA0 5.3236, DQS1 7.7951, CK 8.3766, DQS3 11.6570, DQS2 5.1376 and TURNCLK1 6.6345.

This targets four of the 12 rejected slots. The replay lacks proposed vias and other unlogged copper. Only a fresh Kelvin run can establish how many links survive and whether the final board improves.
