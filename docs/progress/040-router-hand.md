# 040-router-hand: routing by hand

Branch `040-router-hand`, box kelvin-c-3. Brief: `~/kelvin-build/briefs/040-router-hand.md`.

## Design

- **Speed.** First the same results in less time (caches, indexes), proven by equal digests of every preview along replayed mouse paths; then a time budget above the port, never inside its order.
- **Part drag** (`router/part_dragger`). Each cursor position is solved from the untouched board, so a part never drags old mistakes along, and it is all or nothing: the last legal preview stays when a move fails. The pads move, their traces are rerouted in closed form (`tether.rs`), vias in the way move aside (`vias.rs`), pressed traces are lifted and walked round, and what still does not fit is relaid on a grid over the troubled stretch only (`mend`). There are two efforts, counted in work and not in time: a small one for each move, a large one (`route.settle`) when the hand rests and before the drop. Lines are split at every pad, via and branch they pass (`pieces.rs`), so no pad loses its trace.
- **Ribbon** (`router/ribbon`). First closed forms: pads leave in one of 8 headings, columns of pads escape through channels, and the bundle follows the cheapest clean octilinear way. When that way is blocked, `router/maze` searches every lane on one grid with rising prices for shared cells. Every lane is checked exactly before it is shown. On a layer change the vias drop in two staggered rows. `board.route_ribbon` does the same for agents: nets or pads, the points of the path, and the points at which the layer changes. The owner's "draw the lane" needs nothing more: while a ribbon is routed, each click is a point of that path.
  Two efforts here too: a small allowance of searched cells for each move (`IN_HAND`), a large one at rest (`AT_REST`, `route.settle`); pushing other copper aside also waits for the rest. Every clean front is remembered as a knot (`ribbon/knot.rs`), so the next move goes on from there. At the first stop the ribbon finds its own order: two traces that cross change places between the rounds of the search.
- **Pair and bundle drag** (`router/bundle_dragger.rs`). Parallel tracks move as one rigid body: one offset for all, corners in closed form, staggered 45 degree legs where the tracks end at pads. All or nothing; when blocked it halves its way to the wall. In shove mode the push happens at rest. In the app D takes the other half of a differential pair along; G still drags one trace. `route.drag` has the argument `pair`, off by default, so scripts keep KiCad's behaviour. When the other half is locked it stays, and KiCad's own dragger moves the one trace.
- **Drag of one track** (`pns_router/hand.rs`, `move_dragging`). KiCad's dragger, with two efforts when a person drags in shove mode: a move spends a work-counted part of the shove limit. `route.settle` runs the full KiCad drag when the hand rests, and always before the drop, so what is committed comes from the full drag. A new move interrupts a settle. KiCad's logs run without the small effort.
- **Rule answers** (`pns_kicad_iface/rules.rs`). On a board with rules that read geometry, each answer is kept for its exact question (segment, neighbour, layer, kind) until the board changes. Neighbours whose shapes do not touch at the widest clearance of the board are not asked for at all.
- **Vias near the pointer** (`ribbon/site.rs`). When the vias of a ribbon do not fit at the pointer, they go to the nearest place that has room.
- **Bodies** (`crates/app/src/shell/tools/route/bodies.rs`). The dragged and the pushed parts are drawn where the engine puts them. Alt pushes other parts aside.
- **Ghost** (`router/ghost.rs`, `maze/field.rs`). One search field over all copper layers, grown from the target and kept while the board stands still. A mouse move reads the way back. The result is checked exactly, and `route.take_ghost` lays the lines that were shown. A ghost belongs to one branch of the router's world, so a late one can never be taken. The ribbon's ghost lives inside the shown ribbon and dies with it.

## Bench

`cargo build --profile perf -p kelvin-engine --example hand_bench`, then `hand_bench --board jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb --gesture trace --mode shove`. It removes two-pad nets and draws them again along the designer's own path with hand wobble, 0.17 mm a move. `--digest` hashes every preview with the router's wall-clock limits replaced by work limits.

## Answers to the advisors

- Astra 18 (late ghost): taken. A ghost carries the generation of the request (cursor, layer, sizes, fixed part, board revision); only the ghost on screen that still matches can be accepted.
- Astra 19 (impossible ribbon): taken. The ribbon names the member or the width that does not fit and commits all members or none.
- Astra 20 (faked frame time): taken. The bench reports the time to the shown preview, the age of the preview, and checks the committed copper with KiCad.
- Astra (escape and hand): walkaround was the slow part on Jetson, confirmed by profile. The one worker in `route/loan.rs` now takes drags too.
- Neon: a via bank whose stagger is always zero and a fat spine that misses lanes with a larger clearance were both right. The ribbon checks each lane.

## Refuted

- One fat trace walked round obstacles, then split into lanes: finds nothing in dense areas, because a bundle can split round a via and a fat line cannot. Kept only as the last resort.
- Lanes walked one after the other with KiCad's walkaround, in three orders or re-inserted: the first lanes close the corridor for the rest.
- Lane ends placed off the search grid: the spacing came out one cell short. The grid now runs through the cursor and the slots lie on it.
- Settling all traces of a dragged part in one shove: one bad head fails all of them. One at a time works.
- A ceiling on clearances alone as the speed fix: about 5 %.

- A part drag that shoves: 99.5 % of the time went into shoves that failed (34 of 288 worked, up to 163 ms a move). Replaced by the relaying above.
- The spine tree of a ribbon with its own pads passable: wrong lane orders. Pulled-back cursors in fixed fractions: no gain.
- A finer grid alone for blocked part traces, and rerouting whole long traces: no gain, or the search runs out.

- Fifteen times the search effort for a bundle deep inside a BGA (vme, nets 383 and up): still no escape. The search needs a better plan for its channels, not more work.
- Solving each ribbon move from the pads: in a BGA the front lost its place at every move. Knots replaced it.
- KiCad's multi-dragger for pairs: one trace hops round each via and the other does not, and a move takes 125 ms (median) on the longest pairs of jetson. Kept for selections that are not parallel.
- Stopping a walkaround drag 0.02 mm short of the wall while the hand moves: faster, but the drop then lays something that was not shown.
- Remembering shove clusters between moves: about 20 % on the dense tail of a single shove.

## Faults found by proof, not by the check

- The ribbon laid its vias and went on along the same layer: KiCad's check was clean and nothing was open. The start of a ribbon did not register the layer pair. Only the count of tracks for each layer showed it. A test of this needs a line in `test-count.txt`; the sentence would be: "without this test, a ribbon drops a via bank and stays on its layer, and no check notices".
- `board.route_ribbon` with `nets` took for each net the pad nearest the first point, so half of a bus could start at the wrong end. All nets now start at one end.

- The closed form refused every straight landing on pads: the last leg was exactly as long as its bend needs, rounding made the outer trace 1 nm too short, and it counted as running backwards. A ribbon of 32 did not finish between two connectors on an empty board. No corpus replay showed it, only a plain board did.
- A ribbon that was finished at rest was found and not drawn.
- A settled part drag was computed and never drawn, so a drop could lay something that nobody had seen. `settle` now redraws.

## State (2026-12-24)

Ready to merge. Nine of the eleven source checks are at 0. The other two fail in `024-tokens` too: file-size (`crates/engine/src/core/mod.rs`, 1,001 lines) and agent-text (the pinned hash and size of the tool list). The app's route tests (17) and the engine's router, tool and route tests (520) pass, and KiCad's router logs pass. Replays of single traces give the same copper as before (walkaround `da459eb16cc84d52`, shove `f4c2ae3889b8abef`).

Drag of one track, ms per move (median / 95 % / 99 % / worst), same replay on `040-router` and here:

| Board, mode | `040-router` | here |
| --- | --- | --- |
| jetson walkaround | 0.42 / 15.6 / 119.5 / 2308 | 0.22 / 10.5 / 44.2 / 998 |
| jetson shove | 3.7 / 51.5 / 88.4 / 235 | 1.7 / 9.4 / 16.4 / 37 |
| vme walkaround | 40.4 / 398 / 408 / 1144 | 1.3 / 8.0 / 12.0 / 76 |
| vme shove | 406 / 1009 / 1012 / 1015 | 9.9 / 19.6 / 20.5 / 34 |

KiCad's check after these drags (new errors, zones filled again), before and after the check of the drop (`router/clean.rs`):

| Replay | before | after |
| --- | --- | --- |
| jetson shove | 5 clearance (down to 0.0616 of 0.1 mm), 1 open | 0, 0 open |
| jetson walkaround | 9 clearance (0.0995 of 0.1 mm), 3 pair gaps | 0 |
| jetson pairs, walkaround | 6 clearance (0.0995 of 0.1 mm) | 0 |
| jetson pairs, shove | 0 | 0 |
| vme walkaround | 4 clearance (0.1245 of 0.125 mm) | 0 |
| vme shove | 0 | 0 |

The cause is KiCad's own. The arcs at `/CSI/CAM1.CSI0_D1+` belong to a tuning pattern, and `syncArc` locks those. The line to push ends at the locked arc, and the third attempt of `SHOVE::ShoveObstacleLine` moves that end, because only a via holds an end in place. The open connection is `SHOVE::pushOrShoveVia`: it moves a via off the pad that only this via connects. The 0.0995 mm reports come from Kelvin's walk to the nearest free place, which stopped exactly at the router's tolerance of 0.0005 mm.

`is_clean` compares the dragged copper with the board before the drag: no new clearance fault, and every piece that met the old copper still meets the new. It runs when the mouse rests and before the drop, never on a move. When it fails, `Router::step_back` starts the drag again from the untouched board and halves its way to the last clean place. `shoved_aside` (ribbon and bundle) refuses such a push as well.

Not covered: a via that connects a trace only to a pour can still be pushed out of the pour, because the router's world does not hold the pours.

Ribbons on a plain two-connector board: 2, 8, 16, 32 and 64 traces finish in both modes, 95 % of the moves within 5.5 ms, KiCad finds no error and no piece under 1 µm.

Left: the tail of single traces (worst 320 to 440 ms) and of the jetson walkaround drag (worst 1 s); vme ribbons past 16 ms at 95 % (23.7 ms); the escape of the 383-ball bundle on vme; a ribbon that changes the layer by itself to finish.

### Earlier measurements of the day

Ribbon of 8 on bare boards, ms per move (median / 95 % / 99 % / worst): video 2.9 / 9.7 / 15.8 / 17.4 (before: 12.0 / 35.5 / 41 / 42), vme, 6 bundles, 7.0 / 20.7 / 45.5 / 59.0 (before: 33.9 / 80 / 94 / 137). The finish at rest: median 137 ms, worst 364 ms, in the background. KiCad's check after the ribbons were laid: no new error in walkaround, in shove and with the ghost.

Pair drag on jetson, 30 pairs: walkaround 0.14 / 0.73 / 1.33 / 17, shove 0.2 / 3.6 / 21 / 38. KiCad's check: no new error in shove, nothing open. In walkaround 6 reports of 0.0995 mm against 0.1 mm, all on pairs whose other half is locked: KiCad's dragger allows 0.0005 mm less than its checker.


Part drag, ms per move (median / 95 % / 99 % / worst), parts up to 40 pads: video 1.8 / 5.5 / 8.7 / 18, jetson 0.8 / 2.2 / 3.1 / 4.0, vme 1.5 / 5.5 / 7.5 / 8.8. Parts up to 200 pads: video 4.3 / 5.0 / 5.4 / 5.7, jetson 3.1 / 3.9 / 4.1 / 4.3, vme 3.4 / 3.8 / 4.5 / 4.7. The settle at rest: median 43 to 152 ms, worst 765 ms.

KiCad's check after saved part drags: no clearance error on video, coldfire, jetson and vme. New are only overlaps of courtyards and silkscreen where the drag put a part there. Open connections: 0 on video and coldfire. On vme 7 and on jetson 1, all from pours: a power chip was pulled out of its copper areas, which no trace drag can keep (KiCad's does not either).

Ribbon command on a clean two-connector board, 8 nets: no layer change, one bank pair on a straight and on a bent path: no error, nothing open, both layers used. A ribbon that ends on the wrong layer is refused with that reason.

## For the orchestrator

- Dragging one track in shove mode: KiCad gives each move up to 1 s of wall-clock time. Kelvin's app gives a move a small counted effort and runs the full drag at rest and before the drop. The dropped copper comes from a full KiCad drag, but the shoves of the moves before it can differ from KiCad's. If you count that as a deviation, it needs an entry in `docs/deviations.md`.
- D on one trace of a differential pair drags both. KiCad drags one. G drags one in both programs.
