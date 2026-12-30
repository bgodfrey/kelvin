# OpenRX enable signals

The manual trial en9b closes 135/136 while keeping CHIP_EN in place. RXEN24 A remains. The earlier [southern route](040-finish-pockets.md) also needed to move CHIP_EN.

On kelvin-c-3, change to /tmp/pockets, source /tmp/channel040/env and prepend /tmp/rxs to PYTHONPATH. Run `python3 en9`, then `cd etest && bash check en9b`. SHA-256 46a856622c8be758f4f3f1036ab8013d49176aac04408faaef03464592b06302. KiCad refill found zero errors and 92 warnings (86 library, four edge, two courtyard). All 92 drills cleared the 491 pad shapes by at least 7.213 µm. KiCad substituted Noto Sans for Tokyo.

Starting from n134, remove the west branch of MOSI and reconnect its two other vias on In2. Move RST_A to (105.11, 116.30) and reconnect it to the same via on In2 instead of In1. Move BUSY_A into the space RST_A left. TXEN24 takes the space beside the old BUSY_A site and reaches its existing via on In2.

## Rejected trials

- encomb tried all 36 assignments and orders of the three back traces with fixed sites. The shortest paths blocked one another. The bend on BUSY_A has to leave room above it for RST_A.
- en5 put RST_A where the MOSI via used to be. KiCad found a split ground plane after refill.
- en6 moved RST_A south. Ground rejoined but In1 could no longer reach the other end. en7 found no direct path across the back. en8 reached a different RST_A via on In2.
- On n134, removing SCK alone leaves the new NSS_A via across the northern exit. Removing both gives a continuous front path to U4 in enline. This leaves both displaced signals to reconnect.

Next, test a search over chains of generated vias and verify each result after refill.

## Automatic route

On kelvin-c-3, run `bash /tmp/pockets/enbuild NAME` at the synced source root, with a fresh NAME. The script builds the perf binary, runs the arena with two cores and a 900 s deadline per board, copies each judged design, refills it with KiCad, checks the connection count and audits all drills. See /tmp/pockets/summaryNAME and /dev/shm/pockets/NAME. The earlier control set used four cores on the three loop boards.

| Board | Before en0 | Chain en2 | Seconds before / after | Warnings | Copper after |
| --- | --- | --- | --- | --- | --- |
| OpenRX | 134/136 | 135/136 | 286.91 / 271.87 | 92 | cb2a1f4671 |
| Falera | 235/235 | 235/235 | 104.84 / 88.94 | 143 | c7d4380cc3 |
| PIC | 86/86 | 86/86 | 7.73 / 6.02 | 63 | 1948740829 |
| Sonde | 48/48 | 48/48 | 0.88 / 0.64 | 25 | d211098089 |
| Mixer | 173/173 | 173/173 | 6.59 / 5.62 | 120 | 69b2d93e04 |

At bc2f0681f9 with the plane bridge, OpenRX copper cc9d4864b6 differs from n134 on five nets near NSS_A. Both runs kept the four control hashes from /tmp/pockets/summary1. The arena and KiCad agreed on all five boards. No lost joins, locked items or shapes. Zero errors and no new warnings. All drills clear. OpenRX had 92 holes against 491 pads, minimum gap 4.271 µm at U1.4.

The first search en1 stayed at 134 in 277.06 s. Half-width steps exhausted the 4,500 point budget between the MOSI vias. In en2, a full-width first step on inner layers found that path. The first choice for RST_A at (105.415, 115.030) failed the refill check. The second at (105.100, 116.245) passed on In2. The search reuses generated copper only. It checks drill clearance separately from trace clearance, including pads on the same net.

## Both signals out in nine nets

The manual route etest/en136 changes nine nets from en0, including TXEN24 and RXEN24 themselves. It copies no routes from another order. SHA-256 34391a45c3832c2f68e5e4635a612b1dcc9e6285fdc4137405f71f915c52f3ff. KiCad refill found 136/136 with zero errors. The 92 warnings matched en0 by type, description and item IDs. The project bytes and every board expression outside segments and vias matched the stripped input. All 91 drills cleared all 491 pad shapes by at least 4.271 µm.

In /tmp/pockets use the environment above. enbase is the judged board from en0. Run python3 on enalt, enalt2, enalt4, enright2, enclock and enproof in order. Then `cd etest && bash check en136`. The proof is independent of the automatic 135 route.

1. BUSY_A moves to (106.960, 113.460). RXEN24 passes to its left through a gap only 5 µm wider than the track. TXEN24 passes on its right. Their new vias are at (106.417, 113.990) and (106.890, 114.165). A ground via at (110.350, 106.580) keeps T2.10 connected beside the other RXEN24 via.
2. RST_A takes the eastern MOSI via site. MOSI uses the western CHIP_EN site. CHIP_EN runs on the back through the gap beside L1.1. Moving the RXEN24 via 92 µm to the right opened that gap. The first alternative, enfull, isolated C5.2 and crossed the supply.
3. Removing the ground via at C9.2 let CHIP_EN pass, but left C9.2 on an island. Moving the supply via down in enalt5 left the island. Instead, enright2 runs the supply to its other via at (109.915, 115.075). That cuts C25.2 off from TP4. Moving the clock via to (110.185, 116.320) lets ground pass between them.

The remaining automatic gap is RXEN24. The nine-net route needs both exits chosen together before the first signal occupies the path between them. Its 30.7 mm reset detour on In2 also needs a shorter path.

## Final build and searched exits

The build of 4de5c43a0d (en3) reproduced cb2a1f4671 at 135/136 in 266.42 s. Falera 235/235 in 87.59 s, PIC 86/86 in 7.22 s, sonde 48/48 in 0.84 s and mixer 173/173 in 6.22 s. All four hashes matched en0. `python3 enverify en3` found no added or removed warnings by item on any board. Independent refill, drill and preservation checks passed on all five. `cargo checks` passed 10/10. See /tmp/pockets/enchecks3 and summaryen3. The perf build reported future incompatibilities in nom 3.2.1 and quick-xml 0.22.0.

A second 136 proof replaces the three hand-picked exits with a geometry search. In /tmp/pockets/ensearched, with the same Python environment, run `python3 enreserve3 && bash run`. Keep enbare and etest/enalt2b. They supply the front and back obstacles after the surrounding branch changes. The search tries 10 µm offsets from the original two sites, removes placements that cut CHIP_EN off on the back, and ranks 1,415 pairs by total movement. For the first pair, it tries 5 µm offsets for BUSY_A and checks both front paths, one with the other in place. Candidate 1,665 passed at (106.960, 113.520), with RX at (106.410, 114.020) and TX at (106.865, 114.165). A direct reset trace on In1 reduced its length from 30.689 to 7.926 mm.

KiCad found 136/136, zero errors, 92 unchanged warnings and all 91 drills clear by at least 4.271 µm. The project and non-route expressions still match. The board is ensearched/etest/en136, SHA-256 247a6ab1c7ec0cf3f39b614bd7ac22d25c55dd54239576026f3941889358840e.

This is a scratch geometry result. The surrounding changes still depend on hand-selected branches and endpoints. The automatic chain needs an existing destination via. RXEN24 has none on this part of the board. At the other end, even after removing CHIP_EN, the only reachable via region on en135 lies within x 106.815–106.912 and y 114.142–114.175 mm. Moving CHIP_EN alone leaves it cut off from its other end (en135rx). The joint solution also passes through x 106.610–106.615 beside U3.16. The current fine grid from x 107.050 samples at 106.600 and 106.6225 on either side. A finer grid alone cannot choose the other branches or repair the ground islands. The next search needs to retain alternatives for the two exits together, including changes to power and ground, until after refill. No board identifiers or coordinates entered the engine.
