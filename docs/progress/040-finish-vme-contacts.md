# VME contact limits, 27 December

Try moving the last bend at both ends of TURNCLK2 and TTC_DATA1 first. Keeping the vias and middle runs, the proposed tracks rose from 81.63% to 92.73% and from 82.70% to 93.29% coupled. No fixed-contact proof rules out 95% across VME.

## What the replay measures

On kelvin-c-1 in ~/finish I ran `python3 pairs2.py runs/base/vme logs/loop-v runs/gauge/vme`. I used the gauge's individual reaches, the base router board and the log's pseg lines. As in xtask/src/router_bench/arena/{pairs,lines}.rs, split each straight into ceil(length / 0.1 mm) equal parts. Credit each part by length if its midpoint lies within reach of any opposite segment on that layer. Pool both legs, then average the 42 shares equally. Pads and vias earn no credit. Either leg open zeros the pair.

Only 32 proposals exist. Scoring them as closed and the others zero gives 70.8345%. Even ten perfect additions give 94.644%. Of the 5.356 points lost on proposed geometry, DQS costs 1.264, LVDS 1.077, TTC 0.732, GTH_BCLK_B1 0.480, TRAFO1 0.357 and CK 0.304. See 040-finish-memory-pairs.md for the separate KiCad length and parallelism tests.

The changes below together give about 71.98%. The missing ten would need about 96.7% on average if all 32 survive unchanged. They are USB_D, SFP0 RX and TX, SFP1 RX, GTH_BCLK_B2, WR_CLK MAIN and HELPER, SansDAC_BCLK_B1, PCIE.REFCLK and BCLK_B1_DBG. These are geometry replays only. DRC, fills, connectivity, other routes and survival through tuning remain unchecked.

## Reproduce the changes

All dimensions are mm. For each through contact at the end of a proposal, walk back along the path to the boundary of the pad eroded by 0.060. Keep the first integer point inside that boundary on entry and discard the rest. P2, J15 and J13 have outer radii 0.85, 0.55 and 0.45 and drill radii 0.50, 0.30 and 0.20. J13's square roundrect has radius ratio 0.5. This leaves the endpoint on solid copper. Recompute both legs because shortening one can take credit away from the other.

| Pair | Logged % | Trim only % | Both ends redesigned % |
| --- | ---: | ---: | ---: |
| RS485 DATA0 / DATA1 | 98.71 / 98.34 | 100 / 100 | |
| PCIe PER / PET AC | 96.54 / 96.70 | 97.45 / 97.75 | |
| LVDS BUNCHCLK1 / TURNCLK1 | 88.47 / 89.32 | 91.11 / 91.84 | |
| LVDS BUNCHCLK2 / TURNCLK2 | 95.34 / 81.63 | 99.61 / 84.79 |  / 92.73 |
| TTC DATA0 / DATA1 | 86.56 / 82.70 | 90.69 / 86.89 |  / 93.29 |

Trimming alone gains 0.6145 points. For TURNCLK2 and TTC_DATA1 replace the trim with this L10 approach. Relative to the connector pair midpoint (221.501125, 193.997175) or (218.081125, 298.692175), keep each horizontal run to x = −0.060. Go 45° to x = 0, adding 0.060 to P's y and subtracting it from N's. Continue vertically to y = ±0.510 at J15 or ±0.480 at P2, positive for P. This scores 88.27% and 89.33% before changing the chip. The same bend alone gives BUNCHCLK2 100% at its 0.899 reach, though trimming already gives 99.61% with less track. The combined estimate uses trim there.

The chip pins are 1.55 × 0.60 on 1.27 pitch. The facing edges leave 0.67. At IC57 the logged horizontal runs are 0.478433 apart against 0.338 reach. At IC58 they are 0.501273 apart against 0.312. Keep the pad entry and the existing diagonal's far endpoint. Insert these two corners on the indicated leg to get 0.240 between the runs.

- TURNCLK2 N leaves (212.941125, 190.024675) through (213.179558, 189.786242) and (213.831734, 189.786242) to (214.577175, 189.040801).
- TTC_DATA1 P leaves (206.441125, 304.174675) through (206.702398, 304.435948) and (207.431734, 304.435948) to (208.097175, 305.101389).

The outside tracks are 0.115 wide and L10 tracks 0.100. Their 0.240 and 0.225 pitches leave 0.125. The four existing via centres are at least 0.492 from any pad edge, enough for 0.60 copper and a 0.30 drill outside the pads. Each changed approach stays over 0.762 from the opposite via centre. Combined sampled length alone falls from 4.771 to 1.887 on TURNCLK2 and 5.908 to 2.258 on TTC_DATA1.

For all four SFP RD_C and TD_C links keep the end coordinates. Replace each end diagonal by a vertical exit, a 45° bend spanning 0.020 in each axis, then the horizontal run. Reverse at the other end. All four score 100% at 0.312 reach, up from about 99%, with 12.763 combined instead of 12.617. The short vertical pieces each have one sample. This does not imply continuous coverage. PCIe PER, PET and WR_CLK_SFP_AC already score 100% at 0.557, 0.557 and 0.568.

## What can be bounded

One limited model gives **at most 99.63%**. Assume the terminal centrelines end on or inside their pads, with a continuous approach on one layer. In the final split assume a separating strip of width b = 0.225 normal to the pad-centre axis, with each leg staying on its side and no other opposite run coming within reach there. The strip can be off centre. Each approach starts at its strip boundary or closer to the middle. Cap each pair's combined length at its logged length. These are restrictions on the design family.

Project onto the pad axis. If the facing edges are g apart, the two terminal depths beyond the respective strip boundaries sum to at least g − b. At depth greater than R − b no opposite trace can reach the point. From the last crossing of that depth, each leg must travel at least its remaining projected depth. Discount up to 0.05 per leg for the one midpoint interval straddling the crossing. Thus at least max(0, g + b − 2R − 0.100) combined mm score alone. Use unrounded gauge reaches.

| Site | g | Minimum alone, rounded | Combined length cap |
| --- | ---: | ---: | ---: |
| TR2 TRAFO1 | 4.18 | 3.681 | 44.507 |
| TR1 BCLK_B2_DBG | 4.18 | 3.629 | 199.652 |
| J15 BUNCHCLK1 | 0.90 | 0.401 | 33.860 |
| J15 TURNCLK1 / 2 | 0.90 | 0.349 each | 35.782 / 25.971 |
| P2 TTC DATA0 / 1 | 0.84 | 0.341 each | 34.457 / 34.153 |

Subtract the seven loss fractions divided by 42 from one, giving every other pair full credit. TR3 BCLK_B1_DBG has the same 5.08 pitch as TR1 but no logged cap. The middle unused transformer pad blocks a straight split along the row. At TR2, relative to (189.941125, 140.267175), a feasible local front approach runs at x = ±0.120 from y = 2 to 0.810, bends to (±0.180, 0.750), runs to (±2.090, 0.750) and turns into (±2.150, 0.690), then (±2.150, 0.440). The unused pad ends at y = 0.500. This clears it by 0.1925 after half-width. The long separated arms explain why this site deserves a different approach if more credit is needed.

USB J2 illustrates the limit of the model. Relative to (137.2154, 101.01775), P and N are at (−1.3, 0.4) and (1.3, −0.4), radius 0.625. Feed vertically from y = 1.6 at x = ±0.120, turn left at y = 0.4 for P and right at −0.4 for N, ending at x = ±0.735 respectively on the facing annuli. The adjacent column pads at (−1.3, −1.2) and (1.3, 1.2) leave room on either face. This local approach says nothing about joining IC3 on front and IC4 on back. Staggered approaches, returning opposite tracks, edge overlap outside the pad, different layers or extra length invalidate a universal strip bound.

A separate local constraint applies at a centred via of radius a. On each connected layer, the opposite centreline stays at least a + clearance + half its width away. A long enough incident run loses at least max(0, that distance − R − 0.05) from its centre. For a 0.60 via at 0.125 clearance and R = 0.312 this gives 0.1205 outside and 0.113 inside. Do not add overlapping intervals or assume the same vias are compulsory. Under the FPGA, DQS3's IC14 via sites are 0.3407 from neighbouring pad edges. A 0.40 via with 0.20 drill and 0.10 clearance fits there. A 0.60 via does not. IC5 N has only 0.200 to its own pad edge, still outside for a 0.10 drill radius. At 0.358 reach the small via forces no loss by this argument.

Generate both edge and centre entries, both orders of the via pair and several last-bend positions. Intersect the first shared straight with the existing 45° departures at minimum legal pitch. Reject pad, hole, track and area-rule conflicts before scoring the whole pair. Rank by recovered share, then shorter copper. Recheck KiCad coupling and length, then open count and fill integrity. The arena alone supplies no route-length cap or separating strip, so the only unconditional ceiling established here is 100%.
