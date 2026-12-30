# Thor pair exits

Try moving both track ends within their pads before choosing the first bend. Two shorter routes lift the proposal estimate from 79.38% to 80.57%. Neither has passed a board check. The measurements give no proof that 95% is impossible.

## Where the length goes

On kelvin-c-1 under `~/finish`, run `cd thor-bound && python3 -B check.py`. The script reads stripped pads from `runs/base/thor/router`, streams the compressed result from `runs/near-thor/thor/router`, and compares it with the proposal in `logs/close-cost`. It uses the 144 recorded distances from `runs/gauge/thor/record.json` only for offline measurement. The largest absolute difference from a recorded near-thor result share was below 3e-14. The two runs describe different copper. Their difference does not identify which tracks the router removed.

Each cell gives combined millimetres apart and percentage points lost. Assign a missed sample to the first matching row. The first row measures proximity to a pad, regardless of why the tracks separated.

| Missed sample | Proposal | Saved near-thor |
| --- | ---: | ---: |
| Within 1 mm of a pad centre on its own net and layer | 409.02 / 10.13 | 467.91 / 11.04 |
| No opposite segment anywhere on that layer | 0 / 0 | 398.49 / 1.21 |
| Within 0.020 mm beyond reach | 346.39 / 3.35 | 348.16 / 3.07 |
| Remaining misses up to twice reach | 562.93 / 5.73 | 603.89 / 6.19 |
| Beyond twice reach | 53.18 / 0.71 | 1177.84 / 4.79 |
| Absent proposal or open pair | unknown / 0.69 | excluded / 0.69 |

The judge averages pair shares. It weights midpoint samples within each pair by length on both legs, excludes vertical travel and gives an open pair zero. The saved score was 73.01% with 17 gaps against two at baseline. Reaching 95% allows 7.2 total units of lost pair share. Even recovering the entire first row at unchanged lengths leaves the proposal about 5.5 points short. Recompute each denominator after routing.

## What the geometry forces

All 686 contacts are surface pads, 496 front and 190 back. For a centred continuous launch let r be half the smaller pad dimension, h the opposite track half-width and R the measured reach. The opposite centreline must stay at least r + 0.100 + h from the pad centre. Inside radius r + 0.100 + h − R it cannot couple. Cap the radius at half the nearest same-net pad spacing on that face to avoid double counting. Subtract 0.050 mm for the last midpoint interval and clamp at zero. This requires the track to leave that disk on the pad layer before changing layers.

Summing these lower bounds at the 0.0969 mm minimum width gives **4.815 mm across 50 pairs**. At widths of at least 0.170 mm on the outer faces the figure becomes 9.991 mm. M.2 USB3.D alone contributes 0.314 and 0.460 mm respectively. These bounds disappear or shrink with offset contacts. They do not explain hundreds of millimetres of observed separation.

All 757 observed pair vias have 0.450 mm copper diameter and a 0.100 mm drill. For two different nets the centre spacing must satisfy copper clearance (0.550), drill to copper (0.495) and drill to drill (0.350), all in mm. Copper controls. The 0.125 mm minimum annular width fits the actual 0.175 mm ring. To keep a drill outside its own circular 0.500 mm pad takes at least 0.300 mm from centre. That travel need not be apart. Against a centred via the opposite 0.170 mm track needs radius max(0.225 + 0.100, 0.050 + 0.220) + 0.085 = 0.410 mm on a layer with the ring. At R = 0.3575 this forces only 0.0025 mm after midpoint allowance for a centred incident track leaving the disk. Do not sum overlapping pad and via disks. Via pitch alone gives no compulsory length of separated parallel tracks.

## Two local constructions

Both use 0.170 mm back tracks. Coordinates are in mm. The endpoint discs fit inside the four pads of each pair. These examples check local dimensions and sampling only. Check neighbouring copper, fills, skew, impedance and all connections before accepting them.

* USB_FTDI runs straight from x = 221.900 to 223.566 at y = 78.040 on P and to 223.560 at y = 78.690 on N. The largest offset at U34 is 0.025 against 0.115 available. At R147 and R148 it is 0.190 against 0.235. The 0.650 pitch stays within 0.845 reach. Combined length falls from 3.48 to 3.326 mm and share rises from 15.4% to 100%.
* WIFI_BT_USB_D runs from x = 113.711 to 111.600. P stays at y = 120.820. N starts at y = 121.198, turns at x = 112.100 through (111.918, 121.380) and finishes horizontally. The J14 offsets are 0.061 against 0.065 available. The resistor offsets are 0.230 and 0.220 against 0.235. Minimum pitch is 0.378, leaving 0.208 between tracks. The proposed centre exits stayed 0.500 apart before diverging, beyond 0.48244 reach. Combined length falls from 4.43 to 4.297 mm and share rises from zero to 86.14%.

Enumerate contacts inside each pad inset by the track radius. Try straight paired runs and a shared direction with short 45-degree transitions before independent doglegs. Rank by short separated exits and the layer's preferred gap, then check the whole board. The wider FTDI gap illustrates a geometric possibility, not an impedance recommendation.

For longer runs also compare the cost of two shared layer changes with keeping the outer pitch. DP2.TX0_C scored zero over 20.92 mm combined in the proposal. Its 0.3575 reach falls just below the 85 ohm outer preferred pitch of 0.190 + 0.180 = 0.370 mm. The inner preference is 0.150 + 0.125 = 0.275 mm. The 90 ohm equivalents are 0.350 and 0.225 mm. These are project optima. Use the project rules alone to generate candidates. Reserve both exits together and retry displaced neighbours before retaining a change. A blanket layer penalty already regressed connections.
