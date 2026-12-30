# Thor after ordinary routing, 27 December

Three replacements on a private copy of lead75 raised pairing from 93.7599% to 95.0344%. KiCad 10.0.8 found zero opens and no new errors after refill. The routes cut ground planes, so this proves geometry and connectivity only.

Try a paired repair between the first and last vias on each leg after the ordinary search closes the board. Keep the pad exits and the four end vias. Score the two possible routing orders. Keep a replacement only if it improves the pair, leaves all nets connected and passes refill. Rank by how much of the finished pair runs apart. The worst four pairs in lead23 all improved in lead75, while four different pairs took their place.

## Where the points went

The log columns measure the two legs as drawn before the ordinary search, including loose ends. The other columns use the saved reports. Each pair has the same weight. The log and saved means were 95.8755% and 94.3389% for lead23, 95.8306% and 93.7599% for lead75. All three saved runs closed all 144 pairs. Lead23 left USBC2_ADDR open. Lead75 and close closed the board.

| Pair | Lead23 log % | Lead23 saved % | Lead75 log % | Lead75 saved % | Close saved % |
| --- | ---: | ---: | ---: | ---: | ---: |
| CAM2.CSI5_D1 | 99.54 | 18.07 | 99.67 | 99.67 | 99.15 |
| USBC1_TX2 | 100 | 43.76 | 100 | 100 | 76.31 |
| USBSS0.TX | 98.81 | 48.67 | 99.54 | 99.36 | 99.67 |
| DP1.TX1_C | 96.78 | 54.07 | 97.49 | 97.12 | 97.19 |
| CAM2.CSI4_CLK | 97.93 | 97.44 | 97.32 | 0 | 96.55 |
| DP2.TX1_C | 94.58 | 94.58 | 94.90 | 5.97 | 93.16 |
| Expansion DP2.TX3 | 71.68 | 71.68 | 98.42 | 34.17 | 71.00 |
| USBSS2.TX | 98.25 | 98.10 | 98.68 | 51.78 | 97.21 |
| DP0.AUX | 81.53 | 62.73 | 85.39 | 49.28 | 58.56 |
| USBC1_TX1 | 100 | 85.44 | 100 | 85.44 | 55.02 |

For each run's four largest losses, no logged segment survived with identical ordered endpoints, layer and width. Splits or reversals can also lose exact matches. The loss in proximity confirms that these paths changed. On lead75, CAM2.CSI4_CLK went from 77.94 to 76.47 mm per leg on average. The shorter result put the two long In5 runs at y 75.55 and 76.45, well outside 0.2925 mm reach. Expansion DP2.TX3 went from 6.06 to 14.64 mm per leg. Its proposed front diagonals cross DP3.TX0 on the finished board. DP2.TX1_C and DP0.AUX both reported one open on each leg before ordinary routing. Restoring their logged segments would leave missing joins. Lead75 retained 192 sections at preflight and rejected none at the safety check.

## Full-board copper trial

I kept the outside tracks to each end via and replaced the intervening tracks and vias. The search used a 0.05 mm grid, eight directions and extra room around the first leg. The second leg paid a cost for leaving the first. I tried each leg first. The probe used measured reach for that cost and scoring. Production should derive spacing from project rules and use the gauge only for evaluation.

| Pair | Layer | Width mm | New share % | Board gain in points | Vias before and after |
| --- | --- | ---: | ---: | ---: | ---: |
| CAM2.CSI4_CLK | In3 | 0.125 | 94.34 | 0.6551 | 6 to 4 |
| DP2.TX1_C | In3 | 0.150 | 65.62 | 0.4143 | 8 to 4 |
| USBSS2.TX | In6 | 0.150 | 81.32 | 0.2051 | 10 to 4 |

Resampling all 18,141 segments on the edited copy of lead75 gave 95.034436%, up 1.274543 points. All 141 untouched shares agreed with the report within 1e-8. This is a Python measurement of the board, not a Kelvin arena rerun. The margin is only 0.0344 points.

Both reports have three courtyard errors (J7/D24, D24/J2, J19/J12) and 222 warnings. `py audit` matched 223 of 225 findings by severity, type, description and item IDs. Two front width warnings named different neighbours on unchanged nets. The widths stayed 0.0063 mm on +5V and 0.0561 mm on DP0.TX2_C-.

In3 and In6 carry the GND pour b531537a. Lead75 originally used no In3 traces and only 7.19 mm on In6. These cuts can interrupt return paths. Prefer designated signal layers and reject a fallback that violates the layer policy. USBSS2.TX has 136.30 and 128.41 mm of planar track length after repair. Its 7.89 mm difference exceeds the previous 7.60 mm. Check skew and impedance before using this geometry on hardware.

## Reproduction

On kelvin-c-1 under `~/finish/recoverthor`, define `py() { nice -n 15 taskset -c 5 python3 -B "$@"; }`. Run `source args`, `source args75` and `py cross` for the comparisons. The first two use the segment parser and sampler from pairs2.py with distances from the gauge record. Run `source prepare 0`, `py route2 > paths2`, `py validate routes2`, `py make2` and `py score final/trial.kicad_pcb`. The saved paths include both routing orders. The final board SHA-256 is `4c8af3ffc59937b94db30b6f924bc50b05f734f8a3f33af122a6139f7c610c2b`.

Run `(cd final && source ../drc)` for the private project. It invokes `nice -n 15 taskset -c 5 timeout 300 "$KICAD_CLI" pcb drc --refill-zones --format json -o trial.json trial.kicad_pcb`. The project and rule files matched the judged originals byte for byte. The first seven-pair trial timed out after 100 seconds. The first two-pair trial missed part of the obstacle on vertical tracks and added seven errors. The corrected search covers their full length and checks segment distances independently.
