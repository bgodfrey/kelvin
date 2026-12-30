# Ocellus exits

Kelvin closes all 661 Ocellus connections at e3d5bc4633. Retrying a branch after pruning closes pad 37. Moving two obstructions on a checked draft closes pads 35 and 25. KiCad independently refilled the saved board and found zero errors and zero gaps.

On kelvin-c-4, cd4c52c463 closed 658 of 661 connections in 150.5 s. KiCad found three gaps on U203. The route from pad 26 to 3V3_ETH crosses the way out of pad 25 (ETH1_ENSW). A 1V0_ETH via blocks pad 35 (ETH1_X1). Pad 37 (1V0_ETH) has no track. Both A_BAT and pad 26 joined.

## Reproduce

Use the two-core arena with a 900 s limit. From ~/wt/kelvin use `KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set open --board ocellus --cores 2 --limit 900 --no-pictures --kelvin ~/finish/oc040/base --out <fresh directory>`. The baseline records are in ~/finish/oc040/base-{open,core}. All runs used the full stripped board. Times include concurrent work.

## First repair at 8e51ad3d30

After pruning, if one to four gaps remain, retry each open signal with three or more groups and no copper pour. Use the original costs without penalties from earlier conflicts. Keep existing branches. Restore the old paths unless the whole signal joins without a conflict. The usual placement, refill and guard checks still run.

The binary /var/tmp/oc040-calm and results /var/tmp/oc040-calm-{open,core,controls} are on kelvin-c-4. Ocellus went from 697 to 347 vias and 57.51% to 58.24% of paired length together. All 21 pairs joined. Zero new errors or warnings, broken joins, lost shapes or lost locked copper on all six. The five controls kept identical copper. Concurrent runs do not establish a speedup.

| Board | Open before / after | Copper SHA-256 prefix | Wall seconds before / after | CPU seconds before / after |
| --- | --- | --- | --- | --- |
| Ocellus | 3 / 2 | 08a7d62be0 | 150.5 / 118.7 | 157.3 / 149.8 |
| OpenRX | 6 / 6 | 34893a66d2 | 330.2 / 296.7 | 299.6 / 303.9 |
| Neo-81 | 2 / 2 | 8d6470a848 | 598.5 / 555.0 | 781.9 / 784.6 |
| CM5 | 0 / 0 | a2669264a0 | 359.9 / 298.1 | 409.8 / 404.4 |
| Stickhub | 0 / 0 | 910cc10ea9 | 36.1 / 30.2 | 44.3 / 39.3 |
| Falera | 0 / 0 | 33f6cb5d75 | 111.0 / 85.7 | 133.2 / 117.2 |

KiCad 10.0.8 independently refilled private copies in ~/finish/oc040/proof-{base,calm}. CM5 had the same two edge clearances on J1 pads 15 and 16. The drill check uses ~/finish/exits/drills.py. It checks the anchor only on custom pads in OpenRX, Neo-81 and Stickhub. Ocellus has no custom pads. No overlap was found across 347, 88, 428, 235, 51 and 155 vias in table order. KiCad matched every gap count in the table. It substituted Noto Sans for Tokyo on OpenRX.

## What fits

In ~/finish/oc040/joined-0.5, three tracks from pads 26, 34 and 37 reach vias at (67.375, 37.2), (70.125, 40.325) and (70.875, 40.325) mm. KiCad refill with all track errors found zero errors with 0.50 mm vias and four with 0.60 mm vias. The drill stayed at 0.30 mm. The back pads of C241 and C242 block the positions directly opposite pads 34 and 37.

That leaves a second constraint at pad 26. C216 ends at x 66.925 mm. A 0.50 mm via must lie at x 67.325 mm or farther right to keep 0.15 mm clearance. At y 37.2 mm the rounded corners of pads 25 and 27 limit x to 67.3963 mm. The only 0.125 mm grid column in that interval is 67.375 mm. From that via centre to the copper of pad 28 the distance is hypot(0.3375, 0.7375) − 0.0625 = 0.74856 mm. The via radius, two clearances and the 0.20 mm ETH_5V neck need 0.750 mm. That rules out passing the neck between the via and pad 28 at this position. It does not rule out a different grid or another route.

## Trials

- In lift-open, lifting up to eight nearby paths and keeping the change only if each signal rejoined closed pad 37. Copper 08a7d62be0, 124 s. Independent KiCad refill found two gaps and zero errors. No drill hit a pad in 347 vias and 1,073 pads.
- In /var/tmp/oc040-pockall-open and /var/tmp/oc040-edge-open, smaller vias left pads 26 and 35 open. The second moved the 1V0_ETH via to x 70.125 mm. The first measured the via farther from the end of the pad. Limiting that first trial to signals with fills reproduced the baseline copper 900f663294.
- Restricting the smaller vias to rows tighter than the requested trace width reached 659/661 but cut the paired share from 57.51% to 13.79%. Repeating on an 83,333 nm grid of 8,894,808 nodes kept the same copper. Offering the smaller vias only on the finer retry kept the original three gaps.

## Manual proof for the last two gaps

On a private copy of the automatic 659 result, both gaps close. In ~/finish/oc040/manual on kelvin-c-4, move.py reads /var/tmp/oc040-calm-open/ocellus/judged/judged.kicad_pcb and writes test.kicad_pcb. The matching project is test.kicad_pro. The saved drc.json came from `timeout 90 "$KICAD_CLI" pcb drc --refill-zones --all-track-errors --severity-error --format json -o drc.json test.kicad_pcb`. KiCad found zero errors and zero gaps. No drill touched any of 1,073 pads across 348 vias. These numbers describe a manual feasibility check.

At pad 35 the 0.60 mm via at (70.25, 40.325) leaves 0.15 mm to X2. A 0.10 mm trace between them needs 0.40 mm with clearances. On the other side, the same via reaches pad 34 by a track. On a copy I moved it to (70.025, 40.30) with a 0.50 mm diameter and a 0.30 mm drill. The back 3V3_ETH trace from C241 turns at (69.25, 40.125) and (69.8, 39.575). X1 leaves pad 35 at x 70.30, turns at y 39.875, and runs at x 70.485 past the via. X2 stays at x 70.75. Both are 0.10 mm through the pinch. The intermediate south.json has zero errors and one gap.

At pad 25 the bridge joins pads 23 and 26 on the front. The 0.15 mm gaps between neighboring pads and the 0.225 mm gap behind them both fall short of the required 0.40 mm. I took out only the branch from pad 26 to the fork at (67.5, 35.95). A 0.50/0.30 mm via at (67.326, 37.132) takes pad 26 to In3, then a 0.40 mm trace reaches the existing via at (65.25, 35.95). ETH_5V stays 0.20 mm or wider. Its front trace passes at y 37.64 between x 67.555 and 67.125. Its back trace turns at (67.325, 38.075) and (68.075, 37.325). This leaves SW_1V0_ETH untouched. ETH1_ENSW turns from (67.64, 36.8) to (67.39, 36.55) and continues west to R208.

## Automatic escape through a blocked row

After the normal checks, consider at most two uncredited links up to 6 mm long on signals the mesh still reports open. A neighboring SMD pad must have a generated branch crossing the exit or a via blocking it. Follow at most 16 segments to a fork or via. On a copy, lift that branch and try up to 12 via sites at the board minimum size. Reject pad drills and fixed obstacles. A site may displace up to three intersecting straight tracks. Extend each end over at most six short segments to get past bends.

Use the existing mesh search on one layer at 12.5 µm pitch to restore displaced tracks, reconnect the neighbor and route the missing link. Allow an off-grid destination only when the snapped point lands inside its pad. A replacement for a bridge also needs a path to an existing via on an allowed inner layer. Run placement, refill and connectivity checks on complete candidates only. Keep a candidate only if it closes the requested link, reduces the open count, preserves every previous credit and keeps every previously joined pad group together.

The automatic route moves the 1V0_ETH via to (70.025, 40.20) and adds the 3V3_ETH via at (67.325, 37.15), both 0.50/0.30 mm. ETH1_X1 passes at x 70.475. ETH1_ENSW turns west at (67.4375, 36.625). The first trial reached 660 because the grid missed the center of R208. Accepting a point inside that pad closed the last gap.

## Full board gates at e3d5bc4633

Use /var/tmp/oc040-final with the same arena options. Results are in /var/tmp/oc040-final-{open,core}. The open run used --board ocellus,openrx,falera,neo-81 and the core run used --board cm5,stickhub. Both used --jobs 4 concurrently. All 21 Ocellus pairs joined with 58.24% coupled length. The final judged Ocellus file matched the earlier successful trial byte for byte.

| Board | Open before / after | Copper SHA-256 prefix | Wall seconds before / after | CPU seconds before / after |
| --- | --- | --- | --- | --- |
| Ocellus | 3 / 0 | c4ad8edcc2 | 150.5 / 56.6 | 157.3 / 57.0 |
| OpenRX | 6 / 6 | 34893a66d2 | 330.2 / 310.6 | 299.6 / 309.8 |
| CM5 | 0 / 0 | a2669264a0 | 359.9 / 324.0 | 409.8 / 417.2 |
| Stickhub | 0 / 0 | 910cc10ea9 | 36.1 / 47.4 | 44.3 / 44.2 |
| Falera | 0 / 0 | 33f6cb5d75 | 111.0 / 120.8 | 133.2 / 129.3 |
| Neo-81 | 2 / 2 | 8d6470a848 | 598.5 / 605.3 | 781.9 / 838.6 |

All five control copper hashes matched the baseline. Across all six runs the arena counted zero new errors or warnings, broken joins, lost shapes or lost locked copper. Neo-81 used 7.2% more CPU time. Stickhub took 11.3 s longer on the clock with almost identical CPU time. These are single concurrent runs.

KiCad independently refilled private copies in ~/finish/oc040/proof-final with the command above and a 120 s timeout. All gap counts matched. The only errors were the two existing CM5 J1 edge clearances, 0.2164 and 0.1914 mm against 0.3720 mm. OpenRX again substituted Noto Sans for Tokyo. The drill scan found zero overlaps across 348, 88, 235, 51, 155 and 428 vias in table order. For custom pads I also transformed each drill center into pad coordinates and checked polygon interiors, edge distances and circles including stroke widths. No custom primitive touched a drill.
