# Ocellus after the merge

Kelvin now closes all 661 connections automatically. KiCad found zero errors and zero gaps. The two controls kept identical copper.

## Automatic repair

At 9f7c8d7a40 the two-core arena reproduced 660/661, copper 1cc7683b1414. The only gap ran from U203 pad 25 to R208 pad 2. The first trial offered a smaller via after the signal search failed. It produced identical copper because the search never started.

The trace showed zero candidate sites for pad 26. Five short pieces of one ETH_5V run crossed the proposed via. Kelvin had allowed three pieces and joined only the first matching pair. It now considers up to six pieces, joins both ends of each piece until no more touch and still displaces at most three runs. That gave 11 sites. At the eighth, the displaced run and the pad 26 connection both fit.

The last signal still needed space at the ETH_5V via. On a failed search Kelvin tries the nearest unlocked via that it added on a displaced net and that overlaps the direct signal line. It keeps the drill and tries the board minimum diameter only if the drill matches and the rules allow it. The search margin grows by the new radius for this retry. The placement, refill, route and pad checks still have to pass.

On Ocellus the via at (65.75, 36.575) mm went from 0.60 to 0.50 mm with a 0.30 mm drill. That leaves the required 0.10 mm copper ring. ETH1_ENSW passes at y 36.125 mm. The 0.40 mm 3V3_ETH track above it keeps its full width.

## Verification

On kelvin-c-4 I ran `~/finish/bin/judge2 router-arena --set open --board ocellus,falera --cores 2 --limit 900 --jobs 3 --no-pictures --kelvin <binary> --out <run>` and the same command with `--set core --board stickhub`. Each run used a private copy of the prepared inputs and two CPUs per board within 8–15. Records are under `/tmp/occlusion040/{baseline,final}-{open,core}`. The instrumented Ocellus run and the final build produced the same copper.

| Board | Joined before and after | Final copper SHA-256 prefix | Final wall seconds | Unchanged warnings | Via drills / copper pads |
| --- | --- | --- | --- | --- | --- |
| Ocellus | 660 to 661 of 661 | 48c2197868b5 | 45.3 | 237 | 350 / 1,073 |
| Falera | 235 of 235 both | c7d4380cc33f | 97.3 | 143 | 155 / 546 |
| Stickhub | 128 of 128 both | a463dbb64cd8 | 26.7 | 94 | 65 / 274 |

The arena found no broken joins, lost shapes, lost locked copper, new errors or new warnings. Ocellus gained one via. All 21 pairs stayed connected with 57.87% of their length together.

On isolated copies of each judged project I ran `timeout 120 "$KICAD_CLI" pcb drc --refill-zones --all-track-errors --format json -o check.json judged.kicad_pcb`. KiCad 10.0.8 found zero errors on all six copies. Only baseline Ocellus had a gap. The full warning records matched as multisets on each board. The independent drill scan found zero pad overlaps before and after, including Stickhub’s custom polygon interiors and edges. These checks cover the three boards above.

## Earlier manual experiment

The merged board needs a second opening 2.31 mm west of U203 pad 25. On a Python-edited copy of the 660/661 board, KiCad found zero gaps and zero errors after I opened both passages. Restoring the old width at the second opening alone gave three clearance errors.

### What changed

I compared the judged boards and records under kelvin-c-4 /var/tmp/oc040-final-open/ocellus (e3d5bc4633, 661/661, copper c4ad8edcc2) and kelvin-c-2 /dev/shm/finish-040/runs/link-test2/ocellus (b6cf903e4a, 660/661, copper 1cc7683b14). Both stripped inputs hash to 4e7c7ad4e900 after removing UUID strings. The project files match byte for byte. Both boards have the 1V0_ETH via at (70.025, 40.2) and ETH1_X1 at x 70.475. Only ETH1_ENSW from U203.25 to R208.2 remains open on c-2.

On c-4 the 3V3_ETH via from pad 26 at (67.325, 37.15) connects on In2 to (65.25, 35.95). ETH_5V changes layers at (66.125, 38.075). The signal runs west at y 36.625.

On c-2 the front branch from pad 26 crosses the exit at x 67.25 and forks at (66.875, 35.825). Even after lifting it, the 0.60 mm ETH_5V via at (65.75, 36.575) blocks the old signal line. Its front track runs southeast. Above the via the 0.40 mm 3V3_ETH track at y 35.7 leaves 0.375 mm of free space. The signal needs 0.10 plus twice 0.15 mm. Below the via C216 pad 2 and the ETH_5V track obstruct the return to R208.

### Reproduce the manual repair

All coordinates and widths are in mm. Keep the existing vias. Remove the five front segments from pad 26 to the fork. Use a 0.50 mm via with a 0.30 mm drill at the c-4 site. Run 0.20 from (68.0625, 37.2) through (67.375, 37.2) to it. Run 0.40 on In2 through (66.425, 37.15), (66.325, 37.25), (65.425, 37.25) to the existing via at (64.125, 35.95).

Replace the front ETH_5V run with 0.20 through (68.0625, 37.6), (67.55, 37.6), (67.5, 37.65), (66.825, 37.65), (66.625, 37.45). Narrow 3V3_ETH from 0.40 to 0.20 only between x 66.25 and 65.125 at y 35.7. Route ETH1_ENSW at 0.10 through (68.0625, 36.8), (67.6125, 36.8), (67.0125, 36.2), (66.4125, 36.2), (66.25, 36.0375), (65.375, 36.0375), (64.7875, 36.625), (63.4375, 36.625), (63.3125, 36.75).

On private project copies I ran `timeout 90 "$KICAD_CLI" pcb drc --refill-zones --all-track-errors --severity-error --format json -o check.json test.kicad_pcb`. At 0.40 all three errors measured 0.0875 against 0.15 required. At 0.20 both counts fell to zero. Scratch removed.
