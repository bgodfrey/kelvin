# VME memory pairs, 27 December

Move the extra length on each DQS pair onto one long straight. For CK, combine the three shared detours into one and keep the short branch on L3. In a connected replay of all four pairs, KiCad cleared all four coupling warnings and both CK length errors. DQS3 had only 0.0029 mm to spare.

## What KiCad measured

All numbers are mm. Each path length below is the reading for **both** legs to four decimals. The 5 mm limit applies to the inner tracks of the whole pair, including both CK branches.

| Pair | Uncoupled before | After | Path length | Allowed |
| --- | ---: | ---: | ---: | ---: |
| DQS0 | 5.6148 | 3.3999 | 29.5326 | 29.5–30.5 |
| DQS2 | 6.1059 | 4.6458 | 39.2270 | 39–40 |
| DQS3 | 11.6570 | 4.9971 | 33.1683 | 33–34 |
| CK | 8.5041 | 4.6971 | 42.5779 IC14–IC13, 17.0180 IC13–IC5 | 42.5–43.5, 16.5–17.5 |

Kelvin's `pcb/drc/diff_pair_coupling.rs` (187–245, 393–453) follows KiCad's `drc_test_provider_diff_pair_coupling.cpp`. Subtract credited N overlaps from the longer track total. Only parallel runs on the same layer count. The edge gap must fit 0.1–1 mm and copper can block the connector between the projected runs. Counting every parallel overlap also counts the far side of a U through the nearer trace. Path length is a separate check that includes layer changes and pad corrections.

## Replace the individual folds

Number each leg's inner `pseg` records from zero in log order. Replace each inclusive range by its chord. The ramps column measures how much of the original straight they spent going out and back, projected along the run. The gain is how much copper to put back.

| Leg | Ranges | Ramps | Gain | Start of straight (x,y), travel, outward | Height |
| --- | --- | ---: | ---: | --- | ---: |
| DQS0 N L10 | 11–31 | 2.782867 | 1.152694 | (168.584675,199.686540), +y, −x | 0.371355 |
| DQS2 P L8 | 23–35, 37–41 | 1.636084 + 0.545360 | 0.903580 | (167.769675,202.477694), −y, +x | 0.309077 |
| DQS3 N L10 | 1–21, 23–31, 35–43, 45–49, 51–71 | 2.757435 + 0.787840 + 0.731566 + 0.534606 + 2.416416 | 2.993862 | (160.409675,207.556250), −y, +x | 0.831647 |

Use the [fold geometry](040-finish-vme-pair-rules.md#candidate-geometry) twice, starting 1.0 and 2.2 along the straight. Plateau 0.300, chamfer 0.071. Each height is gain/4 + (4−2√2) × chamfer. The two folds spend only 0.568 of straight overlap while preserving each leg within 2 nm. DQS3 needs all five stretches, including the short folds on the shared U. DQS2's final diagonal only partly overlaps its mate, so its projected ramp savings overstate the actual improvement.

At 0.040 chamfer, eight diagonals total 0.45255. KiCad measured DQS0 N at 29.0800 and DQS2 P at 38.7745, short by that amount despite equal nominal lengths. A 0.071 chamfer makes each diagonal just longer than the 0.1 track width. Check the connected path after tuning.

## CK needs a different return

N's four tuning stretches cost 0.7911 of projection on L3 and 1.5906 on L5. Recovering all of that still leaves 6.1224. The three shared U turns also lose overlap at every offset corner. Extending the larger diagonal U by (−3.533035,−3.533035) crossed both CLKSYS tracks. Extending the vertical U alone ran into the DQS2 vias.

On L5 remove both diagonal U turns. Extend the vertical one 5.974304 toward −y and translate it (−0.150,+0.150). Lower the left exit 0.648701, moving its join along the diagonal. This restores (2−√2) × 0.648701 = 0.3800 on each leg without lifting the cap toward DQS2. Bring N inward 0.0235 around the U. Merge the short collinear approach and tune N from the measured path. Keeping the old 0.658850 gain before merging left 0.1664 skew. The merged approach needs 0.392694.

On IC13–IC5 the log predicted 17.4349, but KiCad measured 19.2868 on both legs with the reconstructed vias. Run L3 directly to the IC5 escape vias. Remove the two intermediate L3–bottom vias and the bottom runs from them to the resistors. Keep both IC5 bottom resistor stubs and the top escapes. This removes a layer change on each leg.

For replay, both layers start at P (172.298800,196.200665) and N (171.498800,196.200665). The vertices below omit the two individual folds. Use the same plateau and chamfer as above. On L3 P start 1.000 down the −y run toward −x, height 0.349451. On L5 N start 1.009734 down the −y run toward +x, height 0.279529. These coordinates describe the experiment only.

```text
L3 P
172.298800,196.480220 172.377175,196.558595 173.680872,196.558595
173.934971,196.304496 173.934971,186.410165 173.684971,186.160165
171.875320,186.160165 171.515320,185.800165
L3 N
172.081730,196.783595 173.740070,196.783595 174.135971,196.387694
174.135971,186.309165 173.626971,185.800165 172.315320,185.800165
L5 P
172.298800,196.268570 169.666725,198.900645 169.553774,199.013595
168.980576,199.013595 168.674675,198.707694 168.674675,189.773390
168.500576,189.599291 168.113774,189.599291 167.939675,189.773390
167.939675,199.356395 167.633774,199.662296 165.305073,199.662296
155.492975,209.474395 155.127820,209.474395
L5 N
171.737625,196.439490 171.737625,196.511545 169.437076,198.812095
169.064040,198.812095 168.876175,198.624230 168.876175,189.689926
168.584040,189.397791 168.030310,189.397791 167.738175,189.689926
167.738175,199.272931 167.550310,199.460796 165.188375,199.460796
155.657625,208.991545 155.444970,208.991545 155.127820,208.674395
```

## Scope of the proof

On kelvin-c-1 I replayed all 1,020 tracks from `~/finish/logs/loop-v` (SHA-256 prefix `4ccf5d6f087567a5`) on a private copy of `~/finish/runs/base/vme/router/board.kicad_pcb`. I inferred 0.4/0.2 through vias at the four pairs' layer joins, 20 before and 18 after. The stripped board's cached ground fills crossed the added vias. I removed cached filled polygons on both copies and left the zones in place without refilling.

With byte-identical project and rule files, `timeout 90 "$KICAD_CLI" pcb drc --format json -o pass.json board.kicad_pcb` went from 355 to 349 reports and nine to seven errors. All seven remaining errors were padstack errors. Both RS485 gap warnings stayed. Both runs had 499 unconnected items, none on these four pairs. A separate diagnostic copy with tighter maxima (0.1 uncoupled and 1 path length) made KiCad print the passing measurements above.

The log omits other proposed vias. This proves a geometry on the reconstructed board. A fresh router run with all copper and filled zones still has to establish clearance, retained connections and final skew.
