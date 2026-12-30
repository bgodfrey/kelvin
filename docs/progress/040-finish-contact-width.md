# Same-net via and pad contact, 27 December 2026

Two straight links on the back layer cleared both width warnings in KiCad 10.0.8. Neither needs an arbitrary angle. Both start at a via centre and end inside a pad on the same signal.

## Independent refill

On kelvin-c-4 the unedited copy of `harbor-4-thor/thor/judged` matched SHA-256 `47927b53e444ca9a4340e8b27f017e31baae0f566de8d51347e63dcbdb59a8e0`. I used a separate project directory per run under `/dev/shm/width040` and the private command below.

```sh
timeout 600 "$KICAD_CLI" pcb drc --refill-zones --severity-all --all-track-errors --format json -o refill.json judged.kicad_pcb
```

The first run matched all 223 archived findings in 32.296 s. I sorted each finding's items and compared all fields and multiplicities with the replay's `compare.py`. Each of the three trials removed only the 0.0304 mm and 0.0520 mm width warnings against a minimum of 0.0969 mm. All four runs had zero open connections. KiCad substituted Noto Sans Regular for Lato.

| Trial | U6.1 end in mm | J18.H22 start and end in mm | Wall seconds |
| --- | --- | --- | ---: |
| diagonal | (187.03, 72.95) | (74.03, 105.35) to (74.295, 105.615) | 24.345 |
| branch | (187.03, 72.95) | (74.13, 105.35) to (74.395, 105.615) | 23.251 |
| radial | (187.03, 72.925) | (74.03, 105.35) to (74.259810, 105.579810) | 25.425 |

All U6 links start at (187.03, 73.25) on VCC_IN. J18 uses /Expansion connector/GPIO.USER_BTN0. Each link is 0.1 mm wide on B.Cu. The branch starts on the adjoining track. The other two start at the via. The radial trial uses the via radius plus one trace width, 0.325 mm. The diagonal and branch ran concurrently. These are KiCad times, not router benchmarks.

## Automatic repair, 28 December

The whole-board router now tries a short straight trace from a routed via toward the narrow contact. It snaps the direction to the nearest 45 degrees and extends one trace width past the rim. It leaves existing copper in place. The batch must pass the usual route checks and leave zero open connections after refill. The full findings must match exactly after removing the targeted warnings.

An isolated Rust run used Kelvin’s Direction45 and V2 resize code with the two manual link directions, a 225,000 nm radius and a 100,000 nm width. Both endpoints matched the radial trial exactly, (187030000, 72925000) and (74259810, 105579810) nm. This checks the arithmetic only. The lead still needs to build the workspace and replay Thor with actual warning positions and rule widths. Check for 221 findings, zero gaps, unchanged pair copper and no other changes to findings.
