# Thor drift, 27 December

Two local repairs raised the mean paired length from 94.435889% to 95.100401% on the full artwork. The gains sum to 0.956897 across 144 pairs. The longest USB path still needs work.

## Why USB1 split

Each USB1 leg has five pads across J1, U38 and J9. From the first via near J1 to the via near x = 141 mm, D+ takes 73.271 mm and D− takes 52.969 mm. D+ leaves In7 at (104.03, 82.05), runs south 13.9 mm on the back and crosses In5 to (112.53, 107.65). It returns north on the front. That detour accounts for 20.302 mm of the 24.003 mm difference in total planar copper. The judge measures the longest pad path including layer changes and reports 27.748964 mm. Farther east, D+ runs 63.1 mm straight on In7 at y = 94.95. D− runs 47.5 mm at y = 91.55, well outside the 0.2925 mm pairing distance.

Reserve the long link between matched pad groups in the initial pair plan, before ordinary mesh routing takes its corridor. Check the two legs together after joining missing leads in `pcb_route_mesh/couples.rs`. The saved log has no per-link plan, so it cannot identify the exact pass that lost this link. The later `pcb_pair/recover.rs` skips any leg with a pad count other than two. Its fixed-via search also cannot replace the western detour across several layers. A direct D+ search between the western end vias on either In5 or In7 found no path on a 0.05 mm grid with a 7 mm margin.

## Two changes to try after closure

1. For a multi-pad net, consider a movable, unbranched via-to-via span if no pad touches its interior. Keep both vias and check the longest pad paths after rerouting. On USB1, route the shorter D− leg on In7 from (140.73, 91.65) to (200.63, 90.45) with 0.125 mm width. Use 0.05 mm steps, a 5 mm margin, twice the cost outside the mate's reach and two grid steps per bend. The path follows D+ at 0.25 mm pitch except for the obstacle near x = 179. It replaces six segments with eight, adds 2.899495 mm to D− and raises the pair from 8.2162% to 37.7360%. With unchanged transitions the expected skew falls to about 24.8495 mm. Following D− with D+ instead reached 40.6241% but made the longer leg longer.
2. When one leg changes layers between the other leg's end vias, try removing the intermediate via and routing both on the uninterrupted leg's layer. Keep the four end vias. On DP3.TX2, remove the negative via at (86.43, 93.35) and replace its front and In1 run. On In5 use 0.15 mm width, 0.025 mm steps and 4 mm margin. Route positive first by shortest path, negative against positive, then positive against negative, charging four times as much outside reach. Negative first blocked positive. Neither order worked on In7. Check local pours before accepting In5. Shorten the negative pad exits by 0.28 mm at J18 and 0.27 mm at C350 and the positive exit by 0.09 mm at C346. Coupling rises from zero to 66.1699%. Planar skew falls from 0.227208 to 0.090431 mm. With equal layer transitions, the shortest paths through pad and via copper differ by an estimated 0.000281 mm, down from the judge's 0.055208 mm.

## Reproduction

On kelvin-c-1 use `/tmp/kelvin-drift-fix`. The input is the judged project from `~/finish/runs/drift-full-t/thor`. The final board is `final/judged.kicad_pcb`. The four arrays per net in `changes.json` remove tracks, add tracks, remove vias and add vias, in mm. The patch changes three nets, removes 26 segments and one via, and adds 33 segments. Its SHA-256 is `71cd886b6a9b1604456424e568a8d802760dcd1abf33ecd5498fa34f1c913b1c`.

Run `python3 readback` to compare the written geometry. All 17,846 tracks and 1,809 vias matched. The independent sampler in `python3 verify` reproduced all baseline shares within 1.3e-14 using the gauge distances. The other 142 pairs kept their copper. Use class pitches for the router. The arena judge, automatic integration, timing and electrical performance remain unverified.

KiCad ran `pcb drc --refill-zones --format json -o report.json judged.kicad_pcb` in `final`. Both boards had zero opens, three courtyard overlap errors and 220 warnings. Run `python3 compare` from scratch. All 223 findings matched by severity, type, description and item IDs. Project and rule files matched byte for byte. Board SHA-256 was `4b3a5de8ed58ec3c43abfe24146588441d0a94534f8833f9763755c1b79eaa95`.
