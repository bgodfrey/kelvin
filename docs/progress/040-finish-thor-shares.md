# Thor on lead75-full-t, 27 December

Moving two pairs of layer changes and shortening pad exits raised the measured mean from 93.759892% to 95.033848% across 144 pairs. The board lost 61.756 mm of track and one via. All changed inner traces run on In5 or In7.

## Repair after the board closes

1. Walk each surface leg from its terminal pad to the first via, branch or bend beyond 2.5 mm. Hold that far end fixed. Search back to any point at least 0.015 mm inside the pad on a 0.025 mm grid. Use the widest track in the replaced section. Try ordinary shortest paths and charge three or eight times the distance away from the mate, with two grid steps per bend. Keep only shorter or equal paths that improve the pair. Recheck clearance and connectivity after both legs. This alone improved 78 pairs, saved 48.416 mm and reached 94.164725%. Even the best accepted exits in this pass left 0.835275 points to find.
2. When both legs change layers far apart, try moving both transitions beside either old via. Try both polarities and both routing orders independently on each layer. For CAM2.CSI4_CLK, the old changes were 17.9 mm apart horizontally. Put the positive via at (176.13, 76.25) and the negative at (175.53, 76.25) mm. Keep the four end vias. On In5, route the long straight section at 0.25 mm pitch, then take the shortest clear paths from each end of that section. On In7, route the positive leg first, follow it with the negative and reroute the positive against its mate. A 0.05 mm grid and 0.125 mm tracks gave 83.2290% together, up from zero. Planar lengths are 77.674 and 75.306 mm.
3. Where front and back pads overlap, try a common junction per leg. DP0.AUX had loops on In5 and three vias. Place one via per leg in the gap above the resistors, at (213.38, 94.25) and (213.93, 94.30) mm. Connect each to its chip and resistor on the front and capacitor on the back. Alternate legs twice at 0.19 mm width. This raised 49.2833% to 95.5424%. The closest new drill centre is 0.325 mm from the nearest pad bounding box. All four new vias use 0.45 mm copper and a 0.10 mm drill.

Use project pitches and actual pad shapes in the router. The scratch search used gauge distances to rank paths and simplified rounded rectangles. Check the final board before accepting a repair. The stripped input had no segments or vias. No replacement went below the narrowest removed width on its net. The minimum new width was 0.10 mm on existing narrow escapes, above the 0.0969 mm board minimum.

## Evidence

On kelvin-c-1 in `/tmp/kelvin-040-thor-shares`, `changes.json` gives all additions and removals by net in mm. Track tuples hold layer, start x and y, end x and y, width. Via tuples hold x, y, diameter, drill. Apply all removals first. The patch removes 357 tracks and five vias and adds 375 tracks and four vias across 152 nets. Its SHA-256 is `2008c5e0ce8fa38b99c786c92bcad7f3338e889d8eafb4ce4b287387c3cbb3c8`.

Run `python3 verify` to read the written board. All 18,155 segments and 1,833 vias matched the candidate. The sampler reproduced every baseline share within 1.4e-14. It uses the gauge distances and samples both legs every 0.1 mm or less. `python3 check` found zero new track or via clearance failures against other tracks and vias. The original project and rules accompany the scratch board. To fit the memory cap, the writer omitted cached fills and 322,607 footprint lines on User.5 and User.9. The exit-only KiCad refill found zero opens, three existing courtyard errors and 221 warnings.

The combined board gained 1.273956 points. KiCad after refill found zero opens, the same three courtyard errors by item ID and 221 warnings, down from 222. Of 224 findings, 223 matched by severity, type, description and item IDs. The 0.0063 mm front +5V warning named a different neighbour. Run `bash drc` then `python3 audit` in scratch. The run peaked at 693,688 KiB sampled RSS. Board SHA-256 was `1716be045ec20b559f3416751469a238e907750c1a8976d5c46187ff3ded99f8`.

The scratch result leaves 0.033848 points above the target. Replay the patch on the full artwork and run the arena judge before shipping. Kelvin integration, timing and impedance remain unverified.
