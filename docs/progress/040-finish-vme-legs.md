# VME, 27 December 2026

On Edge, changing 15 connected pairs takes the 38-pair mean from 92.5902% to 95.0462%. The four missing pairs must still average 94.5612%. Start with the six LVDS and TTC paths at J15 and P2. They buy 1.192 points on the 42-pair board without moving any vias.

## How much the open pairs can fix

A perfect pair contributes one unit. The target is 39.9 units. Edge needs another 0.715736 even with four perfect finishes. Harbor needs 0.433405 with six perfect finishes. A single open pair caps the new Edge geometry at 93.1370% if the other three score 100%.

| Copper | Closed | Units | Mean of all 42 | With perfect finishes | Required mean of finishes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Harbor | 36 | 33.466595 | 79.6824% | 93.9681% | 107.2234% |
| Same 36 with edits | 36 | 34.283544 | 81.6275% | 95.9132% | 93.6076% |
| Edge | 38 | 35.184264 | 83.7721% | 93.2959% | 117.8934% |
| Edge with edits | 38 | 36.117555 | 85.9942% | 95.5180% | 94.5612% |

I sampled the judged tracks of both runs in ~/finish/runs on c-1. The copper hashes start with 73f0fab9437e for harbor-full-v and e97e2f85dfec for edge-full-v. I used each pair's reach_nm from gauge/vme. Split each straight into ceil(length / 0.1 mm) equal intervals. Count an interval's length if its midpoint is within reach of the opposite track on that layer. Pool both legs by length, average pairs equally and give opens zero. Every closed share matched record.json within 0.0000001. Edge added the two SansDAC pairs. The other 36 results matched Harbor. I edited Edge and reread its board. The Harbor projection excludes SansDAC. The mean of its 36 closed pairs rises from 92.9628% to 95.2321%.

| Pair | Before % | After % | Gain on 42, points | New P / N track mm |
| --- | ---: | ---: | ---: | ---: |
| USB_D | 54.88 | 66.70 | 0.281 | 9.123 / 6.423 |
| TURNCLK2 | 81.63 | 92.31 | 0.254 | 12.958 / 13.022 |
| TTC_DATA1 | 82.70 | 93.24 | 0.251 | 16.867 / 16.809 |
| TTC_DATA0 | 86.56 | 96.42 | 0.235 | 17.036 / 17.084 |
| TURNCLK1 | 89.32 | 96.49 | 0.171 | 18.568 / 17.656 |
| BUNCHCLK1 | 88.47 | 95.60 | 0.170 | 17.592 / 16.709 |
| GTH_BCLK_B1 | 85.67 | 92.28 | 0.157 | 22.486 / 22.862 |
| SansDAC_BCLK_B2 | 88.68 | 95.26 | 0.157 | 33.838 / 35.218 |
| SansDAC_BCLK_B1 | 83.09 | 88.14 | 0.120 | 28.639 / 28.380 |
| BUNCHCLK2 | 95.34 | 100 | 0.111 | 11.945 / 11.981 |
| IC122_O1 | 93.03 | 96.79 | 0.089 | 18.777 / 17.199 |
| IC121_O1 | 95.34 | 99.09 | 0.089 | 18.785 / 17.199 |
| TRAFO1 | 85.01 | 87.78 | 0.066 | 21.544 / 23.069 |
| RS485_DATA1 | 98.34 | 100 | 0.039 | 22.515 / 22.867 |
| RS485_DATA0 | 98.71 | 100 | 0.031 | 21.741 / 21.961 |

Across the 38 pairs the sum of actual straight lengths fell from 3,004.058 to 2,996.222 mm. These sums include branches and exclude via barrels. They do not measure electrical skew. No DDR path, pad, via, width or locked track changed.

## Reproduce on Edge

Coordinates are mm. Replace the old path between the indicated anchors or up to the named pad. Keep the existing layers. All rows below run on the front.

```text
BUNCHCLK1 P 225.927469,184.231095 226.43,184.733626 226.43,185.574 226.61,185.754 227.351125,185.754 227.501125,185.904 227.501125,186.517175
BUNCHCLK1 N 226.026881,183.991095 226.67,184.634214 226.67,185.38 226.75,185.46 227.36,185.46
TTC_DATA0 P 206.441125,302.419675 206.674558,302.186242 207.351734,302.186242 216.737175,292.800801
TTC_DATA0 P 216.737175,292.080801 217.617976,291.2 218.021125,291.2 218.081125,291.26 218.081125,291.562175
TTC_DATA0 N 216.497175,291.981389 217.518564,290.96 218.021125,290.96 218.081125,290.9 218.081125,290.582175
USB_D P 142.42,100.33376 142.405,100.34876 142.144546,100.34876 141.226881,99.431095 138.438905,99.431095 136.41,101.46
USB_D N 142.42,100.64876 142.105134,100.64876 141.127469,99.671095 138.538317,99.671095 138.13,100.079412 138.13,100.23
TRAFO1 N 171.738625,140.247175 171.61,140.11855 171.61,140.087976 172.346881,139.351095
```

For TURNCLK1 add 8 to BUNCHCLK1's y values. Carry both traces around the near pad before splitting. Ending N on the earlier side of that bend scored only 92.54% and 93.16%. On USB preserve the front taps and rear tracks. Bring the IC3 exits from 0.315 to 0.300 pitch and move the J2 turn right so both diagonals follow it. On TRAFO1 the inward bend adds 0.107 mm to N. Going straight to y = 139.959351 then diagonally to the same join preserves its length and scores 87.10% in sampling alone.

Use the chip bends and L10 forks in [VME contacts](040-finish-vme-contacts.md) for TURNCLK2 and TTC_DATA1, with final offsets ±0.520 at J15 and ±0.490 at P2. Repeat TURNCLK2's fork 8 mm up for BUNCHCLK2. On both RS485 pairs remove the final verticals at P2 and stop the incoming diagonals 0.400 short in both axes on the annuli.

On GTH_BCLK_B1 delete the separate front runs from the vias back to y = 226.17. Split the existing verticals at y = 227.871095. Their x coordinates 177.666667 and 177.983333 put both joins inside the via rings. The two redundant runs cost 3.497 mm.

On SansDAC B2 replace the front returns and straights between y = 223.5 and 225.26. From x = 181.4275 and 181.9225 bend inward 0.0925 at 45°, run vertically to y = 225.1675 and mirror the entry. Split at the via row y = 224.591095. On B1 keep P. Take N from (178.0725,223.5) through (177.9,223.6725) to (177.9,225.0975) and (178.0725,225.27). Split at y = 224.2245. A via touching only the middle of a straight can escape the arena's path calculation.

At IC121 and IC122 take N vertically from the existing front pad endpoint at y = 218.4, then diagonally to the existing horizontal at y = 217.431095. Keep P. On IC122 also take P from (181.4275,229.68) through (181.49,229.7425) and (181.49,230.273626) to (182.167469,230.951095). Both IC pairs retain each leg's length.

## KiCad check

The first trial against stale fills added 18 clearance errors against P5V_VME on L10. On the final copy with zones refilled, KiCad 10.0.8 matched the judged board's 12 errors (seven padstack, five isolated copper) and 254 warnings by type, severity and item IDs. All 143 missing connections matched by net and count. Four unrelated rows named different endpoints on 5VREG, VMEF.DS_N_OE, VMEF.D_OE_N and PP_OE_N. Only SFP0.RX, SFP1.RX, WR_CLK.MAIN and BCLK_B1_DBG had open legs before and after.

To replay while the scratch files survive, use /tmp/legs040/edgecase on c-1. Decompress edge-full-v/vme/judged/judged.kicad_pcb.zst to base there. Run these on one CPU with nice 15 and OMP_NUM_THREADS=1.

```sh
python3 ../edgeedit.py
python3 ../verify.py
timeout 640 "$KICAD_CLI" pcb drc --refill-zones --format json --severity-all --all-track-errors -o new judged.kicad_pcb
python3 summ.py
```

This verifies one edited Edge board. The router still has to find the bends, preserve the other routes through cleanup and pass both arena counts. Harbor did not get a separate refill check.
