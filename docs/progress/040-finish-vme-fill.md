# VME loses the first trace out of a chip

Try protecting the last usable surface exit during negotiation. In storm, 43 of 56 gaps touch a bare chip pad. Proof puts a trace on 34 of those 38 distinct pads. Four stay bare in both runs (IC13.E1, IC5.B2, IC14.AE21 and IC5.B1).

| Judge rows | Storm | Proof |
| --- | ---: | ---: |
| Skipped fill name | 31 | 15 |
| With a bare chip pad | 25 | 13 |
| Ordinary | 25 | 12 |
| With a bare chip pad | 18 | 7 |
| Length and pair rows | 29 + 42 | 57 + 49 |
| All open | 127 | 133 |

Storm's fill rows divide into 15 GND, 13 P1V2, two P0V85 and one P3V3. Proof has ten GND and five P1V2. The two memory chips account for 21 and ten fill rows respectively. Neither run names a zone in these gaps or a gap pad in a skipped request. P2V5 has zones yet counts as ordinary (three and two rows). Three storm fill gaps have tracks on both sides, including both P0V85 gaps. The evidence for isolated contacts is stronger than for a split plane. A track on each side alone cannot identify a cut in a plane.

## What to try

For an unconnected pad with no copper, enumerate short legal surface paths to a via or connected copper using the existing width rules. Keep alternatives that conflict with just one movable net. Charge that net for taking the last exit and retry both together before fixing lengths. Refill and keep only a net improvement after the full guard. Proof traded 29 fewer gaps here for 35 more on length rules and pairs.

All 34 recovered contacts have a 0.10 mm top trace near the pad. Only 11 have a same-net via within 0.075 mm of a diagonal slot. Overlay the nearest trace segment from proof on storm at 0.10 mm clearance. Nineteen meet one foreign net, twelve of them length constrained. The other fifteen clear foreign straight tracks and vias on that layer. This checks the first segment only.

With storm copper fixed, 35 of 38 bare pads cannot take a 0.40 mm through via at any of four half-pitch diagonals (±0.40 mm on both axes). For 33, even moving any centre by up to 0.05 mm fails. Proof gives 17 of 18 for both bounds. At each excluded centre a foreign straight track or via lies closer than its radius plus 0.20 mm plus 0.10 mm clearance, less the allowed motion. This bounds those four neighbourhoods only. No gap is proved unavoidable.

## Reproduce

On kelvin-c-1 run `cd ~/finish && python3 -B classV.py storm proof && python3 -B fill-loss/check.py`. The scratch script reads both judged boards (including zstd), matches every raw DRC endpoint UUID pair to `record.json`, and uses the same group order as classV. Both second counts start at 4,651 and agree with the uncapped results. Neither run added an error.

Count each row once per group. Deduplicate pads by reference and pin. A bare chip pad here is a circular IC5, IC13 or IC14 endpoint with no same-net track, via or saved top fill touching its disk. The fill check uses the larger 0.225 mm radius for both chip sizes. Contact in proof does not establish end-to-end connectivity. No fresh routing or refill ran.
