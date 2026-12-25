# 040-router-core

Branch `040-router-core`, box `kelvin-c-1`. Design: `docs/plans/040-router-core.md`. Harness: `~/kelvin-build/040/core/` (`bg`, `wait`, `arena`, `pic.py`), inputs on the box in `~/040/in`.

## State

- `core/pcb_route_mesh.rs` and `core/pcb_route_mesh/` hold the whole-board router. It runs for a whole-board request with vias and no repair; every other request takes the old path. Merged: 024-tokens, `024-speed-route`, `040-router-hand`, `040-router-arena`, `040-router-escape`.
- `core/pcb_route_guard.rs` is the one final check. It takes the board before the run and the exact copper that would be kept, refills the zones and compares: no pad group of the input may split on any net, and no rule may report a new error. A bridge of a mask opening is one error of the opening: it is new when a net is bare there that was not bare before (`Openings`), as the arena counts it. A stop during the check counts as failed. Every board that the automatic router publishes or returns passes it: the mesh's checkpoints, the tries of `after_mesh`, the final board. The escape commands use the same function. Cost: thor 0.6 s to make and 0.3 to 0.7 s a check, vme 1.1 s and 0.44 to 1.2 s.
- `judge.rs` removes copper that splits a pour group by the exact cut between the two pieces (`cuts_of`), not by everything near it.
- When the mesh leaves connections open and time is left, the old path runs from the mesh's copper (`one_by_one.rs::after_mesh`). It runs from nothing too when the board has at most 50 connections, or when the mesh joined less than half. The board with more joined connections wins, a tie goes to the mesh. It is a safety net: a board where it wins is an open bug of the mesh.
- The mesh leaves nets with a length window, a skew rule or a via-count rule to the old path, which checks those rules.
- With a time limit and more than 2,500 connections (thor, vme) the pair stage is left out. The mesh then finishes more connections, but the two halves of a pair run apart more often. The escape lane's thor with pairs: 32 open at 900 s, pairs beside each other on 0.94 of their length.
- A salvage of a large board (over 500 connections) waits until half of it is joined, then until a twentieth more is joined.
- `places.rs`: nets, pads and tracks that no rule can tell apart share a rule answer. A rule whose text holds a quote inside quotes shares none.

## Numbers

Own harness (`~/kelvin-build/040/core/full`): `kicad-cli pcb drc` with refilled zones, stripped boards, four cores a board, limit 1,200 s, state c02e7b245a. New KiCad errors: 0 on every board. Split pad groups on thor and vme: 0.

| Board | Open | Seconds |
| --- | ---: | ---: |
| thor | 2 | limit |
| vme | 603 | limit |
| cm5 | 0 | 241 |
| video | 0 | 164 |
| tinytapeout | 0 | 151 |
| coldfire | 0 | 108 |
| onair | 0 | 52 |
| qa14559 | 0 | 50 |
| royalblue | 0 | 47 |
| qa22475 | 0 | 26 |
| stickhub | 0 | 25 |
| qa22826 | 0 | 20 |
| qa11814 | 0 | 12 |
| qa5102 | 0 | 11 |
| pic, qa6039, mixer, sonde, qa25101 | 0 | 1 to 6 |

qa8909 has 0 open when the run gets its three `--not-hv` nets; `full` passes them in a form that the judge refuses.

The arena's judge, 757756ad25: 18 of 21 finished on `core`, 0 new KiCad errors on 41 boards. 29742f79e1: 19 of 21, 1 new error, 28 split groups. Old router 44464a067b: 1 of 21.

## Refuted

| Idea | Evidence |
| --- | --- |
| Lift nets of one neighbourhood together in one batch | 3 times the expansions, more opens |
| Cut the sore piece of a path and reconnect locally | little speed, 15 % more vias |
| Greedy pass, then a corridor around it | same total effort |
| Look back of 20,000 to 100,000 nodes from the goal | no better than 3,000 |
| More patience or more checks | same opens |
| Weighted A* (1.1) | staircases, more conflicts later |
| The same repair pressure in every check | twice the opens of a rising pressure |
| Overlapping batches, also with an ordered commit | no gain |
| Tracks to the pad centre, haste in the search | no gain |
| Other via prices | 12 mm first, 6 mm in the polish won the sweep; on boards over 3,000 connections the first price is the plain one |
| Skew and via-count nets in the mesh | 31 new skew findings on zynq7035 at 900 s, two failing rule tests |
| Widen the scar where a track cut a pour, so that no track goes under the neck again | the neck stays joined with or without it, no more connections |
| Remove every track near a split pour group | cm5 lost 153 joins for one group; the exact cut replaced it |
| Route a board from nothing by the old path when the mesh has nearly finished it | koppar: 164 of 167 after 70 s, then six minutes for nothing; no board of 41 gained |
| Count every new mask bridge as an error | qa22826 lost 25 joins; a bridge counts when the net was not bare before |

## Advice

`astra-plan-review.md`:

- 8 (false impossibility proofs): taken. The mesh gives no proof. "Unreachable" means only that no path exists on this lattice with these stubs, and the report must say that.
- 9 (no conflicts can mean no routes): taken. A check counts open parts of each net from its real components, and the best checked state is kept. A net without a path stays in `broken`.
- 10 (a plane is no sink): taken. A net joins a pour only at the island that the real fill made (`ground.rs`), and after each fill the parts are computed again.
- 11 (disjoint boxes are not independent): taken. Only the search runs in parallel. Copper is written in batch order, and the whole board is poured and judged at once.
- 12 (sampling is a filter): taken. The lattice walls are a filter, stubs use exact collision, and `Judge` runs the exact rules on the laid copper.
- 13 (budget the real graph): taken. Measured: 1824 x 1024 x 10 nodes on thor take 2.2 GB in the whole process.
- 14 (ordering and costs): taken in part. Costs are integers, keys are total. The bound counts a via only where a via is needed.
- 15 (the control has moved): not measured yet. The via rejoin was not measured alone.

`neon-core.md`: negotiation with history taken. The global plan stage (GCell, cuts) is not taken: the detailed lattice closes the boards without it. Pull-taut finish: open, see "Next".

## Next

1. zynq7035: 385 to 395 open, by cause. Its length error and its 946 s of 900 s.
2. openrx: 15 rounds of the hunt for its last open connections, each with a salvage of 6 s.
3. Nets with length, skew and via-count rules in the mesh.
4. The boards where `after_mesh` changes the result, with their cause.
5. vme: about 600 open at 1,200 s.
