# Thor pair exits, 27 December

Reserve paired via sites before routing the trunks. On the stripped Thor board, 17 replacements together passed KiCad refill without copper errors. Substituting their measured shares in the steep proposal raises 89.0525% to 92.5005%. This is a geometry estimate. Ten of those pairs conflict with other tracks or vias in the older proof board.

## What 95% takes

The judge averages 144 shares equally. The steep log has 131 complete proposals, 11 partial and two missing (DP2.AUX_C refused, DP3.TX1_C absent). Scoring the partial tracks as drawn gives 89.0525%. Giving all 11 zero gives 82.1211%. To reach 95% from the optimistic figure takes 8.5645 additional whole pair equivalents. Even perfecting the worst 23 gains only 5.8252 points. At least 24 pairs must improve. After the 17 changes below at least eight more must improve if those changes stay fixed. Perfecting the two missing pairs then still leaves 1.1106 points to find.

| Combined track length | Pairs | Total mm | Apart mm | Points lost |
| --- | ---: | ---: | ---: | ---: |
| Missing | 2 | 0 | 0 | 1.389 |
| Through 10 mm | 21 | 126.023 | 20.904 | 2.119 |
| Over 10 through 40 mm | 43 | 1034.981 | 140.381 | 4.555 |
| Over 40 mm | 78 | 10246.248 | 480.166 | 2.885 |

Assign each separated sample first to the nearest own pad on that layer within 1 mm, then to an own layer change within 1 mm, then to the middle. Connectors cost 2.859 points (J18 1.259, J1 0.710, J12 0.306, J14 0.186), capacitors 2.202, ICs 0.663 and layer changes 2.080. In the middle only 0.191 lies within 20 microns of reach. Of the medium group, connectors and layer changes alone cost 2.667. These circles identify promising searches, not compulsory loss.

## Share one gap between four pads

For adjacent circular pads, try the two cells beside the pair midpoint. Place both vias along the pad axis in one cell. Solve clearance to all four surrounding pads and to the opposite ring. Bring each trace straight into the near side of its own ring on both faces. Keep the trace endpoint inside the annulus with room for its radius. Search these positions as a unit before assigning independent grid escapes. Keep the centre of each via for drill and collision checks. Verify connectivity by copper overlap across layers.

For DP3.AUX the B.Cu pads at x 82.125532 have y 103.075 and 104.345 mm. Put vias at x 82.760532 and y 103.434 and 103.986. With 0.450 copper and 0.100 drill the ring gap is 0.102. Nearest pad centre distance is 0.7295, leaving 0.1845 copper gap to a 0.640 pad. Start at y 103.380 and 104.040 inside the circular pads. Run 0.145 in x and inward in y at 45 degrees, then horizontally to the via x. Both layers meet the rings at y 103.525 and 103.895. The endpoint offset 0.091 plus track radius 0.095 fits inside 0.225. Opposite ring clearance is 0.141. The 0.190 tracks maintain the preferred 0.180 gap along the trunk. DP3.AUX went from 55.16% to 99.05% and 15.746 to 14.455 mm combined.

The same construction brought DP2.TX1, TX2 and TX3 from 62.43%, 72.72% and 64.53% to 98.93%, 98.74% and 98.87%. TX3 grew from 10.505 to 12.131 mm to reach the common escape. M2_E_PET0 kept x 112.131 and moved the ring contacts inward, from 60.51% to 100%. These five gain 1.252 points. Reject a diagonal longer in x than the available span (DP2.TX0). DP3.TX0 crossed TX3, so I omitted it.

## Match the contacts before choosing bends

For two-terminal surface links intersect the usable lateral pad intervals at each end with a common pitch. Allow the trace centre near the pad edge with positive copper overlap, then check the entire end cap against neighbours. The experiment used half pitch max(0.200, half capacitor pitch minus half transverse pad size plus 0.012) in mm. This allows the end disc to extend outside the pad. Width remains 0.190. The project gap is an optimum. This trial uses about 0.210 gap and does not establish impedance.

Translate both tracks by the same transverse displacement between the two end midpoints. Stagger the two 45 degree bend starts along travel by pitch times (sqrt(2) minus 1), with the leg on the inside of the turn bending earlier. Slide the whole bend along the straight runs for clearance. Moving it 1.1 mm toward the capacitor cleared C132 on DP0.TX3. All twelve reached 100% for 2.196 points gained. They were Recovery USB USBSS_RX and USBC2_TX1, Alt mode USBC1_TX1, USBC1_TX2 and USBSS1_RX_C, both SFI_CONN links, DP0.TX0, TX2 and TX3, and USB Hub USBSS_TX and RX. Recovery USB USBSS_RX rose from 50.52% with unchanged 5.817 mm combined.

## Checks and limits

On kelvin-c-1 in ~/finish/thor-access use taskset -c 15 with python3 -B loss.py proof-t, python3 -B trial.py, bash drc and python3 -B screen.py. The sampler uses gauge reach, same-layer nearest segment distance and ceil(length / 0.100 mm) equal midpoint intervals on each segment of both legs. The candidate generator never uses reach. Combined length fell from 162.429 to 155.885 mm. Both legs of each new pair have equal drawn length and equal via count.

The stripped board with these 17 pairs and original project rules had 240 violations after refill, including three courtyard errors (J7/D24, D24/J2, J19/J12), 237 warnings and 499 reported unconnected items. That report is capped. It cannot certify closure. No via lies in a pad. On a copy of proof-t the 45 s refill and 25 s ordinary DRC timed out. The separate 0.100 mm geometric screen against remaining straight tracks and via copper found seven clear candidates worth 1.398 points against steep (M2_E_PET0, USBC1_TX1, both SFI_CONN, USBC2_TX1, DP0.TX3 and USB Hub USBSS_RX). It omits zones, arcs and custom clearances. All four J18 examples conflict, including DP2.TX2 against DP3.TX1-. Reserve these sites before routing competing nets. The saved steep run, final connectivity, tuner behaviour and full-board DRC remain unverified.
