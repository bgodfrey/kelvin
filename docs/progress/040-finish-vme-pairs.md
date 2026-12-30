# Which VME pairs can come back?

Start with the two RS485 links. Each needs three short joins on the saved bed board. Both have room for paired tracks without moving a track or a via. The next check must test the pair rules on the entire net, including the longer leg to the connector. Ordinary clearance alone missed the original fault.

## Count sections separately from pairs

On c-1 under `~/finish`, I matched the ordered `duo` entries in `logs/bed-v` and `logs/fitted-v` to the cuts in `runs/*/vme/router/log.txt`. For published counts I joined both names in each record's `quality.pairs.pairs` to the nets in `open[].items[0].what`. The 42 pairs have 58 planned sections. Only the four DDR strobes and DDR clock have length targets in the pair list. A section carries both legs. A pair scores zero if either leg has an open connection.

| Stage | bed-full-v sections left | hold-full-v sections left |
| --- | ---: | ---: |
| After clock length failure | 55 | 55 |
| After early rule removal | 55 | 43 |
| After requiring complete nets | 43 | 33 |
| After checking filled areas | 35 | 26 |
| After tuning 50 of 59 other signals | 35 | 26 |
| After first mesh rejection | 22 | 25 |

The clock misses by 0.168551 mm on two paths. The third section goes with them. Later, the log's “50 pairs 26 remaining” prints the length of the fixed list first. In `hold-src.tgz`, `pcb_route_mesh.rs` passes a copy with paired copper to `timed::route`. That call leaves the section list unchanged.

On bed, 199 connections remain open, 60 on pairs. The following groups assign each failed pair to its first loss. The [loose via trace](040-finish-vme-loose.md) gives section indices.

| First loss | Untimed pairs | Open connections on them |
| --- | ---: | ---: |
| Incomplete net | 7 | 15 |
| Filled area check | 5 | 11 |
| First mesh check | 9 | 20 |
| Total | 21 | 46 |

The five timed pairs account for the other 14. The 22 sections in both bed offers at 678 and 925 s represent 19 pairs. DATA0, DATA1 and SansDAC B2 each keep one section and remain open. The record gives 16 closed and 26.07% together. Storm published 23 sections, 17 closed, 36.58% together, 56 pair openings and 127 overall. The net gains over bed were DATA0 and BCLK B2 DBG, with FPGA-PL CLKSYS lost.

## What the early check buys

Bed rejected 13 sections at 378.50 s. Its diagnostic predicted 12, missing DQS1. In the separate fitted diagnostic, six of 35 failed instead. IC121, IC122, SansDAC B2, PER AC, BUNCHCLK1 and TURNCLK1 passed that screen. Those six untimed pairs account for 12 bed openings and at most 14.29 percentage points. The two LVDS clocks are especially good candidates. All 46 top segments per fitted clock clear bed's other top tracks and vias by at least 2.256 and 1.070 mm respectively. IC121 and IC122 instead cross OUT2 tracks on bed. Fit those before the mesh.

Hold runs the rule check before the completeness check. It discards all sections of both DATA pairs, USB D, TRAFO1 and DQS0/2/3. That includes both long DATA routes even though the report names only indices 5, 6, 40 and 41. The complete-net filter then removes GTH B1, SFP1 RX, WR AUX, HELPER and SFP, and SansDAC B1. The filled-area filter removes SFP0 RX and TX, DQS1, both WR MAIN sections, REFCLK and BCLK B2 DBG.

At 435.85 s hold rejected only index 12. Filtering the fitted order gives the long SansDAC B2 section there, with its short sibling at 11. This identification assumes unchanged order. The log gives no rule for 12. That leaves 25 sections on 22 names, 21 with all planned sections. In salvage rounds 0 through 3 at 593.54 to 595.47 s, the log removes 25 individual mesh entries, including three N and two P on each DATA pair, both TRAFO1 legs and both BCLK B2 DBG legs. No paired section is dropped in those rounds. These entries count single-track attempts after screening. The log still showed 25 paired sections at 710.26 s, with five split groups and no offer yet. Hold was in progress, so only bed and storm supply publication evidence.

## A local repair on the published bed board

For DATA0, take storm's 0.115 mm front tracks on the two exact DATA0 nets with both x coordinates at most 210.05 mm. Omit the already joined P path west of D30. The remaining 18 segments connect IC27 N to D30 N and both D30 pads to the next two pads. Endpoints on those last pads are at x 210.041125, y 233.332175 and 232.472175 mm. They sit 0.37 mm off centre inside a 0.45 mm half-height. Storm closed this pair at 98.72% together.

For DATA1, a 6.2 mm translation overlaps the ground via at (208.427, 239.747) by 0.242 mm. Instead reflect the 14 middle segments about their horizontal centre and swap sides, using y′ = 472.004350 − y on storm DATA0 coordinates. Keep bed's P join. Connect IC26 N to D29 N from (204.027, 238.372175) to (206.127, 238.372175). The reflected straight would end 0.005175 mm outside D29's rectangle. This adjustment puts its centreline 0.08 mm inside.

I checked minimum segment distance less both radii against all bed front tracks and vias and between opposite tracks, ignoring same-net contacts. The 18 and 15 additions leave 0.125 mm minimum opposite copper gap and 0.37659 and 0.46625 mm to ground. I checked the terminal positions against pad rectangles. These are geometric candidates. No refill, full pad clearance, maximum gap, uncoupled length, skew or KiCad replay ran on the combinations. In particular a straight N beside bed's existing P can exceed the 1 mm maximum gap. Try inward bends on both sides while preserving the P join if the full check rejects it. Six fewer opens and up to 4.76 points are conditional.

## Where to change the search

`pcb_route_mesh/hunt.rs::of` builds wanted counts **after** filtering. Even a clean mesh cannot put back a pair absent from that map. In `Hunt::from`, `couples::again` also requires zero open jobs. Bed never reached zero. That helper removes ordinary mesh tracks of the requested nets, including useful joins.

Keep rejected untimed endpoints before filtering. After a checked offer, use the actual connected pad groups to select pairs with only short local gaps. Keep all existing copper fixed first. Try both sides of an obstacle with inward pad contacts and a shared narrow run. If needed, replace only the local sibling route in the same trial. Check both nets together against the whole board. Require every old pad group to stay joined, every fixed length path unchanged, no new violations after refill and fewer opens. Keep the prior offer on failure. Do this before publishing the improved checkpoint so timeout cannot discard the proof.

For score alone, four closed optical links deserve a separate retry. Bed's SFP0 and SFP1 RD_C and TD_C each score zero. Storm's four shares sum to 3.4485, worth 8.21 points on 42 pairs with no extra closures. Storm's four routes clear unrelated bed top tracks and vias by at least 0.278, 0.797, 0.600 and 0.360 mm in RD0, TD0, RD1, TD1 order. Bed RD0 holds centres 0.414374 mm apart on the horizontal runs. Storm holds 0.240 mm through the middle. In `pcb_pair/direct.rs::shifted` the widest required pad landing sets a common half-spacing. Let the middle narrow independently on these short untimed links. Test this locally given the earlier global landing regression.
