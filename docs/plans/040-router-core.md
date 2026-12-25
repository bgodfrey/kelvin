# The whole-board router

Goal: an automatic route that closes every 1 to 8 layer board without a new KiCad error, in seconds on small boards and minutes on large ones, and that looks as if an engineer drew it.

## Why the old path stops at 67 %

`pcb_route_auto.rs` lays one connection at a time with exact copper. A later connection finds the channel full, can move at most two earlier ones, and then stays open. A pour that a track cuts is found after all tracks are laid, and the repair repeats the work behind the cut. More speed in one search does not change the order problem.

## Two designs, one experiment

| | A. Negotiated lattice | B. Exact lay with local rip-up |
| --- | --- | --- |
| Idea | All nets share one lattice. Overlap is allowed at a price that rises each round until none is left. | Each connection is laid with exact copper. A failure lifts the neighbours of the neck and lays them again. |
| Source | PathFinder (McMurchie and Ebeling, 1995) | the merged `030-router`, and Freerouting in spirit |
| Stripped arena boards, mean done | 96.3 % (18 boards, first version) | 67.3 % (21 boards) |
| Finished | 11 of 18 | 1 of 21 |
| coldfire, 4 layers | 0 open, 25 s | 46 open, 734 s |
| cm5, 6 layers | 0 open, 13 s | 30 open, 250 s |

A is the design. A global plan of coarse cells before the lattice (Neon's stage S1) was not built: the lattice alone closes the boards, and a coarse plan can only forbid ways that the lattice would find.

## The stages

1. **Styles.** Nets with the same width, neck, clearance and vias share a style. A style gets one map of the fixed copper for tracks and one for vias, for its normal size and for its smallest legal size.
2. **Lattice.** The pitch is a quarter of the finest width plus clearance (a half when a board would have over 10 million nodes). Its origin is in phase with most pads.
3. **Stubs.** Pads that the lattice cannot reach get straight exits, tested with the exact collision code. A stub ends on a node.
4. **Negotiation.** Each round lifts the paths that conflict and searches them again. The price of a conflict grows by half each round. Nodes that were fought over keep a history price. Nets whose areas do not touch are searched at the same time and placed in a fixed order, so the number of cores changes the time only.
5. **Search.** A* over position, layer and heading. The lower bound is an exact distance map to the nearest goal, seeded by a short search back from the goal, and it adds a via where the goal is on another layer.
6. **Pours.** A pour is not a sink. After each lay the real fill runs, and a net counts as joined only through an island that exists.
7. **Judge.** The laid copper goes through the exact placement check and the full rule check of the filled board. Copper that breaks a rule is lifted, its place gets a history price, and negotiation goes on at a higher price. The best checked state is kept.

## What the router promises

- Copper that was on the board stays as it was. The router's own copper is laid only if the check finds no new error in it.
- The same board gives the same copper on every machine. A time limit can end the run early, and then the best checked state is returned.
- An open connection means that this lattice with these exits found no way. It is not a proof that no way exists, and the report says so.

## Open questions, each decided by an experiment

- Pairs: fixed copper from `pcb_pair` before the mesh, or pairs that the mesh may lift.
- Escapes of ball grids: the exits of `pcb_escape` as extra stubs.
- Lanes: a step beside empty cells costs a quarter more.
- The finish: straight runs, fewer vias, ends in pad centres. It runs on conflict-free paths and never opens a connection.
