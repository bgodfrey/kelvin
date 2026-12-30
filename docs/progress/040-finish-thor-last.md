# Thor's last exit, 27 December

KiCad 10.0.8 closed the last open on a manual copy of steep-full-t. Before refill on the edited copy, the source report had one missing connection on /Recovery USB/USBC2_ADDR between U56.22 on F (216.445,101.726) and B track 12bd8351 starting at (204.93,101.75). The reported points differ by 11.515 in x and 0.024 in y on opposite faces. After refill there were zero opens, shorts or clearance faults. The three existing courtyard errors remain (J7/D24, D24/J2 and J19/J12). The 238 warnings retain the same types, layers and reported widths. The original run closed 144/144 pairs at 85.55%. I did not rescore pairing after the edit.

## Make room for both adjacent exits

Try adjacent through vias together, then slide the neighbouring pairs' turns while keeping the two legs together. Check every layer before committing. Moving TX2 alone shorted RX2 in the first trial. The second left five clearance failures. The third passed with these changes in mm.

1. Move INT_R's first via from (216.93,101.25) to (217.06,101.06). On F run from (216.43,101.25) through (216.87,101.25). On In6 go through (216.97,101.06), (216.51,101.52) and (216.51,102.07) to the second via, moved from (217.63,103.35) to (217.79,103.35). Move the B elbow to (214.29,106.85).
2. On F advance both TX2 diagonal turns 0.250 in x and their far ends 0.250 in y. Do the same by 0.160 for RX2, translating the small jog intact. On In5 move both USB0.D horizontal runs 0.170 toward increasing y, extending the diagonals at each end. Keep the 0.190 outer and 0.125 inner pair widths.
3. Run 0.100 from U56.22 through (216.859,101.726) to (216.925,101.66). Change to In3, run through (205.44,101.66) to (204.93,101.15), then change to B and meet the old track at (204.93,101.75). Both vias use 0.450 copper and 0.100 drill. The closest pad edges clear their rings by 0.005 and 0.105 respectively. The two moved INT_R rings clear even the pad bounding boxes by at least 0.141 and 0.562. Allow an off-grid search near the pad. The first via has only 0.005 spare against its own pad.

## Evidence

On kelvin-c-1 in ~/finish/last-t, make.py reads ../runs/steep-full-t/thor/judged/judged.kicad_pcb. With the matching project and rules copied alongside, run `taskset -c 14-15 bash run --refill-zones`. The script uses `timeout 180 "$KICAD_CLI" pcb drc`. The final board SHA-256 is a65e27b0b742ebd71692b918b4f52d0e49d49c5a587d56340a85d038393c0452. Both settings files compared byte-identical. Only coordinates changed on 33 existing segments and two vias. Six segments and two vias were added. No existing item was removed. See first.json, second.json, out.json and pads.log. The pad screen uses conservative boxes for rounded rectangles and reports possible ring overlaps on the source board too. None of the four changed sites overlaps a pad.

compare.py matched 237 of 241 findings by severity, description and item UUIDs. Four width reports named a different neighbour on unchanged copper. On B the PDC track paired with f8809319, and J18.D27 with track 4c880daf. On F the C156 diagonal paired with track 08e644b8, and the CC2 diagonal with pad 8dd18b0a. The table uses the source report.

## Where the 20 width warnings come from

KiCad checks the narrowest copper connection against 0.0969 mm. The reported widths below are necks in the combined copper. All measurements are in mm. The eight characters after each item identify its UUID in steep-full-t.

Ten warnings at 0.0768 come from PDC_LDO_3V3. Two 0.450 vias, f8809319 (204.63,78.05) and baa21df4 (205.03,78.25), sit 0.447214 apart. Their rings barely overlap. KiCad names both vias on F and In1 through In8. On B it names track ddf163c7 from the first centre to (205.03,78.05) and the second via. Screen same-net ring spacing as well as drill spacing before accepting adjacent holes.

| Layer | Net | Neck | Copper KiCad names |
| --- | --- | ---: | --- |
| In4 | +1V8 | 0.0475 | Priority 2 zone d3e40d82 alone |
| B | +5V_SOM | 0.0486 | C4.2 0a34da24 (107.37,70.66) and via 3dcd927d (107.03,71.15) |
| B | USBPD2_HV | 0.0323 | Q23.5 9e661022 (183.08,79.237) and priority 27 zone 2d3d1b86 |
| F | 3V3_SW | 0.0756 | Track 381134b1 (182.93,131.15) to (181.73,131.15) and priority 40 zone 419368c1 |
| F | +5V | 0.0063 | Track 3b1bdc30 (65.83,86.55) to (65.63,86.35) and C156.1 150b39f1 |
| F | +5V | 0.0063 | Via ac550ab3 (199.63,73.95) and track d01f4f23 (199.23,73.65) to (199.63,74.05) |
| F | +3V3 | 0.0800 | Via 94315bac (153.03,108.95) and C10.2 55e08709 (152.96,109.5) |
| F | USBC3_CC_{2} | 0.0068 | Via 77013248 (219.93,115.15) and track 63a02975 from (220.03,115.05) to its centre |
| F | GND | 0.0478 | C132.2 a8dbab91 and track 91a77c21 (209.43,92.55) to (209.13,92.85) |
| B | I2C8.SDA | 0.0052 | J18.D27 b3f4941b (79.585532,111.965) and via fd050a49 (80.13,112.05) |

The report gives zone anchors. It does not locate the waist within the +1V8 fill. Use the UUID to identify the pour. A track listed beside a via can already end at its centre, so the item list alone cannot establish which nearby edge caused a neck.
