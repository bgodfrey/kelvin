# VME supply exits after bank

**Fifteen of 27 named chip pads have no local exit with the routed copper fixed.** A 0.10 mm front trace cannot reach another pad, track or via of its net or a fresh 0.40 mm through via outside the pad. This covers continuous trace centrelines, including turns on either side of a row. It says nothing about the minimum number of gaps after moving other routes. Twelve pads remain undecided.

## Board and count

On kelvin-c-1, `cd ~/finish && python3 classmore.py tide-full-v` counted 150 gaps, including 56 on nets with fills (25 GND, 20 P1V2). The log at `/tmp/supply040/bank/log` ends at 139. I used the KiCad 10.0.8 report and matching project in `/tmp/supply040/bank/replayed/vme/judged`. Its decompressed board has SHA-256 `fb7bab63bbf9b8b820714820a58bb4e9c9781b3fc956c0adae39575d26ed829b`. The report has 19 GND and 18 P1V2 gaps. Both ends of each gap together name 27 distinct pads on IC5, IC13 and IC14. A pad count cannot be subtracted from a gap count. The project and custom rule files match tide-full-v byte for byte. KiCad recorded seven padstack and five isolated copper errors already present in bank.

## Which routes to move

IC14.AG27 (GND, 161.127820, 208.274395) and IC14.AF24 (P1V2, 160.327820, 210.674395) have the smallest reachable regions. All dimensions are mm. At the four diagonal offsets of 0.4 on each axis, these signals block a through via. Names omit /DDR4-PS.

| Offset signs (x, y) | AG27 | AF24 |
|---|---|---|
| +,+ | DQ18 on top plus DQ8, A10, DQS_P2, DQS_N2 and DQ22 below | DQS_P1 via |
| +,- | DQ18 via | DQ8 via |
| -,+ | DQS_N2 via | DM1 via |
| -,- | DQS_N3 via | DQ9 via |

I repeated the geometric search while ignoring one signal's segments and vias at a time, keeping its pads. For AF24, ignoring DQ8, DM1 or DQ9 let the relaxed search reach beyond 1.5. Ignoring DQS_P1 alone still trapped it within 0.966 with zero sites. For AG27, DQ18 or DQS_N3 opened the search. DQS_N2 alone still trapped it within 0.975 with zero sites. This is a screening experiment. No copper moved and no replacement signal path has been proved.

Try the ordinary data lines first. For each trapped pad, index the nets that exclude cells on its reachable boundary. Skip locked and input copper. Ignore each candidate's movable copper in turn and reject it if the pad stays trapped. For survivors, reserve a legal branch to an existing connected supply track or via, a shared pad escape or a fresh hole. Reroute the displaced signal between its original anchors under its length and pairing rules. Commit both together only if refill and the join check keep all old connections and reduce gaps. A route that reaches the edge of the search still needs a real destination.

## Evidence against straight shots and doglegs

The direct A2 to B2 GND link crosses DQ29 on IC5 and DQ20 on IC13. The P1V2 link C1 to D1 on IC13 crosses DQ12. F2 to G1 crosses DQ0 on IC13 and DQ16 on IC5. An eight-direction search at 0.025 pitch, radius 3, reached no same-net via or second chip pad from any of the 27 starts. That sample alone cannot rule out narrow paths.

The following stronger check covers the space between samples. Each entry gives the largest distance to a reachable cell centre. Each region has zero same-net contacts and zero candidate holes.

| Chip | Trapped pads and radii |
|---|---|
| IC14 | AG27 0.444, AF24 0.459, AB27 0.555, AC25 0.555, AG22 0.966, AE21 0.997, AF14 1.069 |
| IC13 | D9 0.538, G8 0.592, A2 0.869, G1 0.899, F2 1.038, K9 1.369, K1 1.478 |
| IC5 | B2 0.885 |

## AF24 has an eight-object obstruction

This pad has a short proof independent of any grid. Set the origin O at AF24. The four foreign pads AE24, AG24, AF25 and AF23 have radius 0.225 and centres 0.8 away on the axes. The four foreign vias have radius 0.2. Their offsets are (0.399180, −0.427395), (0.400000, 0.400000), (−0.400820, −0.427395) and (−0.400820, 0.372605).

Connect the eight centres in angular order. Every edge from a pad A to a via V is shorter than 0.586. Even with clearance relaxed to 0.090, a 0.100 trace centre must stay 0.365 from A and 0.340 from V. These exclusion discs overlap along every edge. A trace cannot cross the polygon. A new via touching an interior trace cannot reach across an edge either. Its centre must stay 0.515 from A and 0.490 from V, so even its copper cannot cross the ring of foreign copper and clearance.

Inside each triangle OAV, mark P and Q at distance 0.225 from O on OA and OV respectively. Mark R at distance 0.400 on OA and M halfway along AV. Triangle OPQ lies in the source pad. Triangle ARM lies within 0.400 of A. The remaining polygon PRMVQ lies within 0.463 of V. Its vertex distances to V are at most 0.462147, 0.427396, 0.293, 0 and 0.360938 respectively, and a disc is convex. This excludes every new via centre outside the source pad. Moving just the traces, even on top, cannot break this ring. At least one of those four vias must move for this style of escape. The arithmetic is in `minimal.py`.

## Reproduce the bound

The temporary scripts are in `/dev/shm/sites040` on kelvin-c-1. Run `python3 bound.py` for all pads, `python3 shifts.py` for the seven signal exclusions and `python3 zones.py` for the four diagonal holes. Run `python3 front.py` to omit all inner and bottom tracks from via screening. Its output matched `bound.py` byte for byte. Moving only those tracks cannot release any of the 15 pads. The scripts import `geom.py`. The file `base` is the decompressed board. The scripts read the copied `judged.drc.json`. No board edits are needed.

1. Centre square cells of side 0.010 on each pad. Let e = 0.007072, rounded up from half a cell diagonal. Use distances to segment centrelines, via centres and round BGA pad centres. Let r be half the width or diameter. Ignore arcs and other obstacles when excluding space. No GND or P1V2 track is an arc. No same-net front zone or outside pad reaches the trapped regions.
2. Seed every cell within pad radius + 0.050 + e. Flood all eight neighbours. Reject a cell only if its centre lies closer than r + 0.050 + 0.090 − e to foreign front copper. The under-chip rule requires 0.100 clearance. The extra 0.010 relaxation and e make this an overestimate. Distance can change by at most e within a cell, so no rejected cell can carry a legal centreline. Stop without a verdict if the flood exceeds 1.5.
3. Count contact if any reached centre lies within r + 0.050 + e of other same-net front copper. AG27 has 3,048 reached cells and AF24 has 3,542.
4. Test every potential via cell within 0.250 + 2e of any reached centre, allowing even edge contact between via and trace. Exclude centres inside the source pad radius minus e or closer than r + 0.200 + 0.090 − e to foreign copper on any layer. Ignore drill spacing and fill availability. Even these relaxed conditions leave zero cells for each listed pad.

The result applies to the bank geometry, the stated trace and via sizes and a continuous centreline. It does not cover blind vias, new pours, wider variable shapes or rerouting obstacles. No new test or production change.

I verified the private CLI version as 10.0.8. A fresh single-core refill started while rustc was idle. Another build began during the run, so I stopped my refill before it wrote a report. Counts above come from the existing KiCad 10.0.8 bank report. The obstruction is a geometric proof on its unchanged board. No additional join is claimed.
