# Keep the two SansDAC B1 pad links

Lean saved both ends of a removed route. Each end still reached the capacitors through a branch owned by the surviving section. Keep the two 1.770 mm top tracks. The two warnings identify the tips of 13 surplus items.

## Where the route broke

Evidence comes from c-1 under `~/finish`. Line numbers in this section refer to `runs/lean-full-v/vme/router/log.txt`. The separate diagnostic `logs/leanin-v` agrees on the lead counts, early checks, cut list and 41 survivors. It supplies the section order and proposed geometry.

1. Lines 34–43 show B1 N and P leads of 7 and 6 items. Only WR_CLK.MAIN_P appears under partial. The diagnostic at line 804 gives B1 two pieces and zero gaps on either side. Sum preceding `prepared` piece counts from zero to get slots 22 and 23. The second `duo` has a loose gate, but the added leads close it. Its last L10 segments run from (176.617625, 224.110645) to (176.857625, 224.350645) N and (176.776725, 223.951545) to (177.016725, 224.191545) P in mm. Both destinations exactly match the warned track starts.
2. Line 203 rejects {20, 23} at 596.560 s. These are the long B2 and B1 sections. The log gives no initial rule for 23. The first offer at line 298 has 39 sections. The saved board lacks both long runs to IC14 W3/W4 but retains the leads at the shared capacitor endpoint. The later length failures cannot explain the first rejection.
3. Lines 527–528 name all eight saved inner tracks and all seven other saved B1 items alongside temporary N copper. The attempted connection runs apart for 24.0321 mm inside and 6.6159 mm outside against 5 mm limits. Line 534 removes the N mesh path. Line 556 offers 39 sections again at 1048.776 s. Both nets remain stuck at line 663. The judge reports one gap per side, 137 overall and zero new errors.

Follow UUID prefixes in `router/routed.kicad_pcb` from each KiCad `track_dangling` item in `judged/judged.drc.json` toward its attachment. In9.Cu is L10.

| Side | Branch from free end inward | Keep on F.Cu |
| --- | --- | --- |
| N | 60cf7684, b661bb57, 88f0eb62, 0fe29b2d, via 28665ee9, bottom 59cf1a9a, via ce57d0be | b307416f |
| P | 2d29b01f, b55e8163, 4efadb51, 6f73be7b, via c45bb203, top 6b74b842 | 23e546d3 |

The last N via lands 0.0065 mm from the centre line of the through track. The P lead ends inside C480 pad 2. Neither branch reaches a second pad. Exact endpoint matching misses both attachments.

## Why it survives

Source locations refer to 420c606461 under `crates/engine/src/core`. In `pcb_pair/plan.rs:305–312` the first successful link consumes each exit by (net, endpoint). Both links share the capacitor endpoint. That key protects distinct endpoints but still gives the short link the long link's leads. The saved geometry and counts support this ownership inference. Lean does not print the owner map.

`pcb_route_mesh/couples.rs:55–80` checks vias once with all sections present. `hunt.rs:105–109` removes indices and resets paths on their nets. It leaves surviving sections intact. In `judge.rs:179–194,309–325`, a mesh path takes blame before a pair for mixed violations. Once the path goes, an open net can defer a pair-owned dangling end even during salvage. The log does not print skipped warnings. `judge.rs:196–226` credits joins but copies every pair item through `couples.rs:162`. `pcb_route_auto/checkpoint.rs:59–83` publishes that log and skips settle on equality. A timeout can therefore preserve the tips.

## Turn comparison

Both Turn records identify binary f66af9a37821. Both router logs are empty. The boards establish the outcome only.

- `turn-full-v/vme` has 154 gaps, seven width warnings and no added dangling items. B1 has just two 1.700 mm top tracks, 186597d8 and 7af1e06f. W3 and W4 each still lack a connection to the capacitor group.
- `turn-full-t/thor` has zero gaps, four width warnings and two new loose tracks. Both are 0.200 mm on In5.Cu at x = 231.143032. On /SoM_IO2/USB1.D+ follow 236664b1 from y = 89.31 through 8a78d00b, d01b3136, a6e852e8 and f468f1de to via c44d4cbd. On /USB Hub/USBC3_D+ follow f2cfae5a from y = 115.31 through 42b3ab62, ceb6d151, 2005fda9, a4263791 and a72ea141 to via 6441f724. Recheck each via for other layers. The two warnings alone do not prove the same rejection history. A filter limited to unconnected nets misses this board.

## Smallest change and proof still needed

Keep the tips available during search. Before publishing an improving mesh offer, reuse the dangling and prune loop in `pcb_route_check.rs:104–149` on a copy of the log. Limit deletion to new, unlocked, unreplaced items. Stop at a live junction. For speed, `pcb_route_repair.rs:239–259` shows how to retest with a deleted set before refilling. Recheck the actual saved log after spacing and extensions. Keep the original search state.

Retire just the dead branch when both sides still make their pad joins. If neither side has a useful join left, retire the empty section and its mate together. If losing one side invalidates a required matched route or a whole-net length rule, withdraw that pair proposal and replan both sides. Preserve independently valid siblings. Reject any cleanup that splits a working join. Turning off deferral alone can discard section 22 with both good tracks.

Replay the three saved candidates on private copies. Compare pad partitions before and after refill, then run placed, poured and pair checks without deferral and KiCad DRC with refill. Require identical unrelated copper, no new violations and no lost joins. Expect Lean to lose 10 tracks and 3 vias, Turn VME to stay unchanged and Thor to stay closed. Compare findings by type, severity and sorted UUIDs. Also inspect a forced early checkpoint and the final save. This was a read-only trace. No edited board, refill or executable replay was run.
