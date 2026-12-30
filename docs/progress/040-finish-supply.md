# VME-WREN power connections on tide

R113 and C199 can reach one P1V2 via from opposite faces. C199 already has a trace running north, so the new branch can stop at that trace. IC5 K1 and C175 looked like a second opportunity, but C175 already reaches ground through the via at (174.527, 195.347).

## Why nearby holes are rare

The private copy of `tide-full-v/vme/judged` on c-1 starts with 150 gaps including 20 P1V2 and 25 GND. Both nets use Default. The project requires a 0.30 mm drill and 0.10 mm annular ring, so the ordinary minimum diameter is 0.50 mm. Default requests 0.60 mm. The custom rule for items intersecting underDDR or underFPGA allows 0.40 mm copper, a 0.20 mm drill and 0.10 mm clearance. The 0.15 mm hole clearance and 0.25 mm hole separation still apply. The board already uses the smaller size for 20 of 30 P1V2 vias and 76 of 770 ground vias.

I sampled 1,257 positions per distinct pad endpoint on a 0.05 mm grid within 1 mm of its centre. I excluded the remote ground pad at x = 207.755. Each column counts the first obstacle in the order shown. This screen uses rectangular bounds for noncircular pads, excludes any overlap with same-net pads and ignores pours until refill. Counts measure search cost, not a proof of impossibility.

| Net | Pads sampled | Pad blocks | Existing vias | Same face traces | Inner traces | Opposite face traces | Clear |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| P1V2 | 22 | 23,053 | 1,626 | 2,118 | 788 | 63 | 6 |
| GND | 25 | 27,661 | 1,074 | 1,719 | 964 | 1 | 6 |

## Search order

1. Label connected copper after refill. Use existing tied pads, vias and wire interiors first. Skip a target in the source component.
2. Flood each open component on its own face using 0.10 mm traces and a 0.05 mm step. Keep a predecessor per point. Expand to 4 mm before giving up. Reject each drill against all layers and the actual pad boundaries. Check the matching filled plane at the drill centre.
3. At each surviving drill, try the opposite face too. Rank by distinct components joined per hole, then total length. Reuse the first branch as a target. A pair of floating pads can close one gap even without a hole.
4. Refill the batch and compare the original connected pad groups and violation identities. Reject any split. A drill can cut another supply plane even when every trace clears it.

## Geometry to replay

All positions are in mm. The two P1V2 sites fall inside the original In5 fill. Both GND sites fall inside the original In1, In3, In8 and In10 fills. Each new via uses 0.40/0.20 mm. The existing project and custom rules stayed unchanged.

| Net | Via centre | Branches |
| --- | --- | --- |
| P1V2 | 178.518800, 194.937785 | F to R113.2 via (176.768800, 193.187785). B around the east end of the obstacle at x = 179.048800, then north to y = 188.670965 and southwest to C199’s trace at (176.227000, 190.692765). |
| P1V2 | 175.948800, 197.900665 | F via (177.048800, 196.800665), (177.048800, 195.650665), (176.698800, 195.300665) to IC13 T9. |
| GND | 173.115320, 194.100165 | F to IC5 K1 at (171.915320, 191.000165). |
| GND | 171.515320, 185.700165 | F to IC5 K9 at (171.915320, 184.600165). |

The C199 branch trades length for a hole. If length matters more, try its separate via at (174.698800, 189.870965) through (176.248800, 191.420965). A candidate for C200 at (168.348800, 191.426485) duplicates an existing path to (169.427, 194.547). This is why the search must label whole components first.

On c-1 in `/tmp/supply040`, `edits` (SHA-256 `9ae396543662a52c4fa61d41d01e109a3856323062e8aa8793900b44e782bc5f`) has the 59 segments and four vias, including four ground links near the FPGA. Append before the final board parenthesis. `python3 exact` measures segment distances to fixed copper and pad bounds. Minimum trace clearance was 0.100 mm on both nets. The P1V2 and GND via clearances were 0.103665 and 0.100 mm, pad gaps 0.110542 and 0.100 mm, and drill gaps 0.346769 and 0.371724 mm. No hole touches a pad. `python3 s2` reproduces the screening counts.

## KiCad result

The first exploratory refill timed out at 600 seconds. The revised batch finished within the same limit on CPU 15. The private KiCad report `test/result.json` shows **142 gaps, down from 150**. GND fell from 25 to 19 and P1V2 from 20 to 18. Every other net kept its count. The gain beyond the four ground links in the separate shoal trial is four gaps. This run started from tide, without stacking the two experiments.

Both reports contain 269 violations. The same seven padstack and five isolated copper errors remain. All eight width warnings retain their measured widths, though three name a different nearby item. There is no new error. KiCad saved the refill in `test/judged.kicad_pcb`. Both P1V2 vias land in the same In5 polygon and both GND vias in all four main ground polygons.

The additions leave old tracks, pads and vias in place. `python3 keep` compared original via centres across the board and local pad centres, trace endpoints and midpoints against the GND, P1V2 and P2V5 fills. All 3,224 point memberships across 26 populated polygons stayed together after refill, with zero missing points or split groups. This samples fill contacts. It does not prove every edge-only contact or replace the router’s full pad-group check. The trial proves the combined gain only. Run that check on the saved board before adopting the batch, then test the search in a full route.
