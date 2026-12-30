# VME ordinary gaps on lean

**52 of 53 gaps touch a bare pad.** Try reserving short paths from pads through their first via before committing the long pairs. Keep the rest of each route free to change. A late pass that joins broken tracks has only one obvious target.

## What survived

I counted KiCad rows on 44 nets in `~/finish/runs/lean-full-v/vme` on kelvin-c-1. I used the order in `~/finish/classV.py` on `record.json` and `router/said.json`. Of 137 rows, 25 have length rules, 22 more have partners and 37 more have skipped net names. Three of the remaining nets have zones despite that classification.

| Ordinary rows | Where the copper ends |
|---:|---|
| 27 | Both pads bare. All 24 nets have zero segments, arcs or vias. ALERTN accounts for three rows and SPI_SCK for two. |
| 25 | One bare pad. The other end has a track or a pad with a track. IC126.10 appears twice. |
| 1 | VCC_PSPLL from bottom (161.827, 253.447) to top (165.927, 269.347) mm. The top trace joins C281.1 through a via to R206.2 on the back. The same trace faces bare IC30.23 in a separate row. |

There are 75 distinct bare pads. In the judged board each misses all same-net tracks and vias even using half the pad diagonal as radius. Each pad counted as touching has copper across its centre. I checked saved fill on the pad layer too. P2V5 misses IC5.B1 and IC13.R9 by over 30 mm from their centres. VTT_DDR4-PS misses C127.2 by 0.4796 mm from its centre against a 0.4385 mm half diagonal. VCC_PSPLL has no top fill at IC30.23. This measures contact, not whether a pad can ever escape.

IC14 accounts for 27 rows, 15 with both ends bare and 12 with one. Seven cluster along row C at x = 141.928, y = 218.674–225.074. Seven more run from Y12 through AA10, AA11, AB11, AD12, AE13 and AE14 at x = 155.528–159.528. Outside IC14 the largest groups are five PP_OE_N rows at IC125, IC126 and IC137, four OUT2 rows at IC121 and IC122, and three F_HWBYTE rows at IC123.

## What cleanup cost

Use the second offer in `router/log.txt` at 1048.776 s. Its 168 open jobs match 140 failed plus 28 untried. The 90-open attempt never reached an offer. In the accepted attempt pruning left 108 mesh opens unchanged at 1002.393 s. Jobs, mesh opens and KiCad rows count different things.

The following salvage removed **11 ordinary path slots on six nets covering 13 final gaps**. The other 40 rows have no removal on their net in this salvage. Earlier negotiation and pruning lack a per-path history.

* Three one-gap nets lost one path each in the round with seven splits. A24 and A26 lost all copper. WRITE_N_DIR retained five items and lost the IC14.B10 connection. These are the strongest direct cleanup targets. Their failed requests name IC14.G11 to IC37.9, IC14.J12 to IC37.13 and IC36.8 to IC14.B10.
* Eight slots already had loose ends. ALERTN lost both remaining paths and SPI_SCK its last one. PP_OE_N lost two tracks, then two more, then a via near (102.127, 199.947). Its seven failed requests correspond to five judged gaps. The log gives no pre-removal pad components. Counting all 13 as newly broken, or treating eight dangling paths as eight working connections, would overstate the evidence.

## Reserve the first via with the pair routes

Turn also has 53 ordinary gaps, yet completes 25 of lean's 44 nets covering 29 rows. Proof completes 43 covering 51, leaving P2V5. Proof offered only 19 pairs against lean's 39. These are alternative boards. They do not show a free gain.

I overlaid each completed net from turn, proof and storm on lean, keeping the alternative with the fewest distinct foreign nets within 0.125 mm of its copper. Among the 51 rows with an alternative, only one clears, two meet one net, six meet two and 42 meet at least four. Copying whole routes is a poor bet.

For each of the 27 IC14 pads I followed a touching top segment along matching endpoints through the first via in each completed alternative. At the local 0.10 mm clearance, the best choices meet **zero foreign nets for six pads, one for 13 and three to nine for eight**. Seven of the eight are exactly the row C cluster. Both FPGA-PL_CLKSYS halves obstruct five of those seven choices. The eighth is U25. The six clear exits are AA11, AF15, B10, G11, J12 and N8. That includes all three single-gap cleanup targets. G11 reaches (145.527, 221.447) in storm, J12 (147.027, 219.947) in turn and B10 (140.727, 221.447) in proof.

Try a local assignment before freezing pairs. Generate pad-to-via candidates on the actual lattice, including all-layer via clearance. Match competing pads to compatible candidates, fewest choices first. When both halves of a proposed pair erase several assignments, reroute the pair together around those reserved vias before accepting it. Keep the chosen exits as starting nodes during negotiation and release unused ones before inspection. For a split, reroute from the retained exit around the cut before deleting the entire path. Measure bare pads, completed nets, total gaps, pair coupling and new errors against lean. The 27 IC14 rows alone are a majority. No simultaneous assignment or gain is proved.

A small independent check is F_HWBYTE.H1_5 from IC63.5 to IC123.29. Storm's 0.10 mm top trace follows these points in mm.

    (196.527,194.647) (196.827,194.647) (197.127,194.347) (197.527,194.347)
    (197.627,194.447) (199.827,194.447) (200.227,194.847) (200.927,194.847)

The closest lean foreign track or via is H1_6 at 0.200 mm edge clearance. Proof's L1_2 and L1_3 both meet only L1_4. A single local reroute could help both.

## Reproduce and limits

On c-1 run `cd ~/finish && nice python3 /tmp/vme-ordinary040/a.py` while scratch remains. Inputs are the four VME run directories under `runs/{lean-full-v,turn-full-v,proof,storm}`, including `judged/judged.kicad_pcb` or its zstd copy. The overlay compares segment distances on shared layers, treats vias as disks on every layer and bounds arcs by enclosing disks. It omits same-net copper, pads as obstacles, holes, area rules and refill. The thresholds screen candidates only. No new router, KiCad or build ran.
