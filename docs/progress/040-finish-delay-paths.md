# Same-layer delay paths on Zynq

KiCad accepted four inner-layer detours together on fixed copper. Open connections fell from 463 to 459 and length failures from 360 to 356. The two front-layer ties cannot take a new same-layer trace without crossing a different net’s solder mask opening.

The obstacle-aware control used the same grid, layer widths and routing order but ranked meeting points by lowest cost. It also left 459 open and matched all 701 visible findings in 44.106 s. All 199 listed lengths matched. The hidden report still had 161 failures. Only CAS_B (92.40 ps), CKE (99.76 ps), RAS_B (85.61 ps) and WE_B (90.16 ps) changed from zero. All four arrived early. The cap hides the entire difference between the short and tuned routes.

## Search

Start with the judged 463-open board in `/dev/shm/free040/turn-open/zynq7035-hardware/judged` on kelvin-c-4. Keep every pad, track, via and zone. Read the signal layer from the two tie pads and take width and delay from the layer entry in DDR_SE40. The PL_DDR_AC default of 0.1493 mm fits L1. On L3 and L6 the profile gives 0.1964 mm and 6.836 ps/mm. The geometry rule excludes segments that intersect the named chip courtyards. Four short segments outside them failed at the default width in the first detour trial.

On a 0.1 mm grid anchored at the upper pad, block foreign pads, vias and tracks by their radius plus half the route width and 0.1 mm clearance. Treat the coincident tie pads as terminals. Search eight directions from each end, charging 0.004 mm for each turn. Rank meeting points by how close the sum of the two costs comes to the middle of the delay window divided by the layer rate. Trace both halves, reject loops and close returns, merge straight runs, restore the exact endpoints and check the actual length. Reserve each path before the next search. On L6, taking CKE before RAS_B split the reachable grid in the first trial. Reversing them let both through.

Check whole segments after the grid search. A diagonal on RAS_B passed the sampled points but missed the +1V5_DDR_1 via at (99.95465, 74.1561) by only 0.0972 mm. Moving the diagonal 0.05 mm down increased the clearance. The scratch search approximates pad shapes and leaves zone connectivity to KiCad.

## Reproduce the four inner paths

Each row gives the vertices in mm for PL_DDR_*_S1. Use 0.1964 mm throughout. The last short steps accommodate the pad positions off the grid. RAS_B ends 0.008 mm below centre. These are scratch paths, including small off-angle corrections, for testing KiCad acceptance.

```text
L6 CAS_B (97.98,62.39) (100.48,64.89) (100.48,72.09) (97.68,74.89) (97.5754,74.9938)
L6 RAS_B (98.78,62.39) (101.18,64.79) (101.18,65.49) (100.98,65.69) (100.98,73.74) (100.13,74.59) (98.78,74.59)
L6 CKE   (97.98,67.19) (96.38,68.79) (96.38,73.19) (96.78,73.59) (96.78,74.79) (97.68,75.69) (99.08,75.69) (99.18,75.79) (99.18,78.19) (98.08,79.29) (97.98,79.382)
L3 WE_B  (97.18,62.39) (99.38,64.59) (99.38,64.99) (100.88,66.49) (100.88,67.19) (97.68,70.39) (97.68,74.09) (97.28,74.49) (97.18,74.582)
```

## What the report hides

On the original and each intact candidate I compared findings by type, severity and sorted item UUIDs. I separately compared each length finding by net and reported ps. On diagnostic copies only, I gave each of the first 199 failing nets a distinct temporary name and compared the remaining length findings on unchanged names. Never use these copies for clearance, connectivity or the acceptance verdict. The renames affect net classes.

The shortest control uses the class width, five verticals and one diagonal followed by a vertical on CAS_B. All six joined in 48.765 s, leaving 457 open. KiCad added 33 shorts, 18 clearance violations, 14 hole clearance violations, 14 solder mask bridges and seven crossings. The first 199 lengths stayed identical. Of 161 hidden failures six changed from 0.00 ps to the short values below. None cleared.

The four inner routes added 28 segments. The intact refill took 44.392 s. All 701 findings matched, including the existing copper sliver. The same 199 names and times remained visible. The hidden count fell from 161 to 157, with only the four joined signals removed. The other 157 measurements matched. This gives 356 length failures against 360 before routing.

On a separate diagnostic copy of the hidden check I raised the six minima to 150 ps to make KiCad print the successful measurements. Only the unmodified rules count for acceptance.

| PL DDR S1 | Bare ps | Tuned ps | Allowed ps | Example obstruction on the bare path, mm |
| --- | ---: | ---: | --- | --- |
| CAS_B | 87.31 | 101.46 | 98.06 to 105.06 | U12 ZQ via (97.5863, 65.1813) |
| CKE | 83.34 | 104.82 | 101.61 to 108.61 | NT2042 clock pad (97.98, 77.782) |
| CS_B | 75.45 | open | 101.49 to 108.49 | VREF track starting at (96.46445, 66.4278) |
| ODT | 75.45 | open | 101.50 to 108.50 | U12 K9 (97.98, 67.19) |
| RAS_B | 83.34 | 102.40 | 101.50 to 108.50 | CS_B_TERM track starting at (98.5835, 72.1617) |
| WE_B | 83.34 | 104.31 | 101.07 to 108.07 | BA0_TERM via (96.8384, 71.78775) |

## Why the other two stay open

The front tie pads have copper. The problem is the solder mask opening over that copper. U12 and U13 have 0.34 mm circular pads and a 0.05 mm mask expansion. Each opening therefore has radius 0.22 mm. The CS_B tie pads have radius 0.20 mm at x 97.18, y 61.59 and 73.782. The ODT tie pads have radius 0.17 mm at x 97.98, y 60.79 and 72.982. Each sits inside the concentric opening of a different net, TAP0 or TAP1. Any new L1 trace touching the tie overlaps that opening. Existing project exclusions identify particular items and do not cover new tracks.

The six-detour trial produced eight mask bridges at L2 and K1 of U12 and U13 and opened two GND connections after refill. For CS_B I also stopped both trace centres 0.259 mm from the pad centres. With half-width 0.07465 mm the ends reach radius 0.18435 mm, outside the chip copper but inside the tie. KiCad joined CS_B and still reported both mask bridges. Reject that 458-open result.

## Remaining candidates

Of 108 independent ties, 91 already appear in the capped report. Clearing one can expose another name, so keep those separate from this comparison. Of the 17 outside the cap, six are the S1 signals above, four are clock halves that need pair routing and CAS_B_TAP1 exceeds the continuous centre-distance bound in [Delay limits](040-finish-delay-limits.md). That bound does not rule out every off-centre contact.

Five S0 signals merit a layer-changing search. WE_B and CS_B go from L1 to L3 and need at least 130.53 and 128.68 ps beyond their relaxed 45-degree estimates respectively. CAS_B, RAS_B and CKE go from L1 to L6 and need 179.50, 197.56 and 211.72 ps more. All five windows are only 0.50 ps wide. ODT_S0 has both ends on L1 but shares the same K1 mask obstacle. None of these six S0 links has a routing proof here.

## Evidence

On kelvin-c-4, `/tmp/taps040` contains the copied input (board SHA-256 prefix `4ef276195e38`), grid.py, fix.py, short.py, compare.py and the reports. The four-route board is `tune/board.kicad_pcb` (prefix `aa091087ecbb`). Each run used one low-priority CPU and a private project with `timeout 75 "$KICAD_CLI" pcb drc --severity-all --refill-zones --all-track-errors --format json -o out.json board.kicad_pcb`. The diagnostic reports are baseh, bh, sh, th and probe. Only KiCad ran on the candidates. This proves neither a Kelvin router result nor an arena score. It leaves the full arena checks, automatic path selection and repeatability across core counts untested.
