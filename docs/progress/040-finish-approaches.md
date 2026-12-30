# Matched pair approaches, 27 December

Try 967ee0a894 followed by a989fd856f with the core that supplies pad sizes on multi-pad nets. On the saved tend board, bringing two pairs closer between their existing contacts raises the 42-pair mean from 67.045154% to 67.206932%.

| Closed pair | Before | After | Straight length before |
| --- | ---: | ---: | ---: |
| GTH B1 | 79.8301% | 85.6679% | 1.60 mm |
| SFP1 TX | 97.3901% | 98.3470% | 1.55 mm |

The other 28 closed pairs keep their tracks. Four other aligned, wide runs in the scan were shorter than the two shoulders together. Both changed sections keep the 0.115 mm width. Each leg moves inward by 0.089167 mm at 45 degrees, follows the other leg at 0.316666 mm centre spacing, then returns to its original endpoint. Each leg gains 0.0739 mm. The edge gap is 0.201666 mm.

In Matched mode, try the existing slides first. Then use the contacts from parallel if both tracks are straight, axis aligned and equal in extent. Split the excess over the layer pitch equally, rounding down. Hold back the existing taper allowance of one third of a track width on each side and require a positive straight between shoulders. The candidate goes through the shifted path's spacing, wall and occupancy checks. The old short fallback stays available.

KiCad after refill found the same 12 errors by type, description and item IDs as the saved judge report, seven padstack and five isolated copper. Both reports have 153 missing connections with identical counts by net. Seven missing connections use different endpoint IDs. A fresh baseline refill timed out at 175 seconds, so this comparison uses the original judged.drc.json. Warnings were outside the check.

## Why the minimum pitch failed

At 0.240 mm pitch the mean reached 67.209505%. KiCad found two new errors after refill. The opposite via left 0.1172 mm on GTH B1 and 0.1211 mm on SFP1 TX against a 0.125 mm minimum. The earlier retention scan excluded both nets from its via check. See minimum.json in scratch. The wider middle gives up 0.002573 points.

## Reproduction and limits

On kelvin-c-1, use one CPU in ~/finish/approaches. The base and changed directories are separate copies of runs/tend-full-v/vme/judged. Run sh go to rewrite the changed board from base, then run the command below from that scratch directory. The script scores both legs against the gauge reaches with the midpoint sampler from retention/check.py. It changes four segments into twelve, leaving all other copper in place.

```sh
taskset -c 0 timeout 900 "$KICAD_CLI" pcb drc --refill-zones --format json --severity-error -o changed/report.json changed/judged.kicad_pcb
python3 compare.py
```

The integration owner still needs to build and replay the router. In the prepared checkout at c459289558, ends.rs withholds pad sizes unless both nets have exactly two pads. The tend archive allows them with MULTI. Both measured links need that support. Check which candidates survive occupancy near the adjacent vias, whether longer copper affects timing, and whether open counts or fills change after rerouting. The script can only measure the fixed board.
