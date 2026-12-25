# 040-router-escape: escapes, pairs, buses

Branch `040-router-escape`, box `kelvin-c-2`. The brief: `~/kelvin-build/briefs/040-router-escape.md`.

## Done

| Part | Module | Command |
| --- | --- | --- |
| Escapes of a whole chip | `crates/engine/src/core/pcb_escape` | `board.escape` |
| Pairs, all at once | `crates/engine/src/core/pcb_pair` | `board.route_pairs` |
| Equal lengths | `crates/engine/src/core/pcb_lengths` | `board.match_lengths` |

The core calls `pcb_escape::plan::Planner::new(..).plan(footprint)` and `pcb_pair::plan::plan(..)`.

### Escapes, escaped pins against the proven bound

| Chip | Escaped | Bound | Time |
| --- | --- | --- | --- |
| Generated, 2,116 pins | 1197 | 1197 | 0.71 s |
| Generated 32 x 32, random nets | 657 | 657 | 1.6 s |
| vme-wren IC14 | 375 | 375 | |
| thor J1 | 293 | 293 | |
| VCU118 U1 | 1151 | 1160 | 8.0 s |
| cm5 M301 | 37 | 38 | |
| Tiny Tapeout U6 | 44 | 46 | |
| RoyalBlue U5 | 22 | 23 | |

Escapes laid as fixed copper before the old router, open connections after refill: RoyalBlue 138 to 51, Tiny Tapeout 325 to 119, CM5 32 to 30, ColdFire 62 to 164 (worse: two signal layers, edge-row chips only, so fixed stubs take the room).

### Pairs alone, on the copper-free board

| Board | Links joined | Coupled | Vias | Time |
| --- | --- | --- | --- | --- |
| cm5 | 36 of 36 | 0.81 | 24 | 3 s |
| vme | 51 of 55 | 0.91 | | 33 to 48 s |
| thor | 198 of 198 | 0.89 | 151 | 39 to 41 s |
| zynq7035 | 110 of 111 | 0.89 | 107 | 88 to 105 s |

The four of vme that stay open cannot meet the length rule of their nets. KiCad finds no new error; it does not check zynq7035 here, because Kelvin refuses to save it with new skew findings on nets that are not routed yet.

### Pairs in `pcb autoroute`

`mesh` keeps a pair as fixed copper. An open end of a pair must be joined at that end (`stubs.rs`, `web.rs`). When a net stays open, `ways.rs` searches its cheapest way on the board without pairs, where the ground of a pair costs a toll, and `hunt.rs` drops only the pairs that this way crosses. It keeps the finished copper (`warm.rs`) and plans the dropped pairs again on the finished board. "Beside" is the share of the length of the pairs that runs next to the mate; the human's share is in brackets.

| Board | Open | Beside | Time or limit | Build |
| --- | --- | --- | --- | --- |
| cm5 | 0 | 0.85 (0.89) | 300 s | before the merge of core 4ccd6a658e |
| cm5 | 0 | 0.73 (0.89) | 52 s | 7649de492c |
| Tiny Tapeout | 0 | 0.90 (0.90) | 41 s | 7649de492c |
| onair | 0 | 0.78 (0.78) | 58 s | 7649de492c |
| RoyalBlue | 0 | 0.69 | 15 s | 7649de492c |
| qa6039 | 0 | 0.81 (0.76) | 300 s | before the merge |
| pcb-designs | 0 | 0.77 (0.80) | 300 s | before the merge |
| openairscope | 0 | 0.76 (0.85) | 300 s | 29742f79e1 |
| sisu | 28 | 0.76 (0.80) | 300 s | 78493ce998 |
| thor | 6 | 0.83 (0.91) | 1,200 s | before the merge |
| vme | about 420 | 0.83 | 1,200 s | before the merge |

cm5 drops more pairs since the merge; the cause is open.

### The three commands alone

Each of `board.escape`, `board.route_pairs` and `board.match_lengths` was run on 14 arena boards with `kelvin do --save` and with a script through the server (`three.py` in `~/esc` on the box). KiCad compared the saved boards after a refill. One undo restores every track and via.

The first sweep failed on seven boards (tiny, neo, scope, sisu, thor, vme, qa14559), and RoyalBlue's pairs split its ground zone without a rise in KiCad's total. New copper cut pads off their zones, and a pair with two open ends was laid as a strip that joins nothing. Now `pcb_escape/whole.rs` pours the board before and after, takes back the lanes nearest to a pad that lost its zone, and puts back each lane that does no harm. Since the merge of core's `pcb_route_guard.rs`, all three commands end with its check of the exact copper that is kept: every pad group of every net, every rule at error severity, zones refilled, and a stop refuses the change. What breaks something is taken out and the rest is checked again.

Pins or pairs done, and new errors by KiCad. A lower count than before is copper that did harm.

| Board | Escape, before | Escape, now | Pairs, before | Pairs, now | New errors now |
| --- | --- | --- | --- | --- | --- |
| thor | 1640 of 1654, refused | 1628 | 193 of 193, refused | 188 | none |
| vme | 2273 of 2288, refused | 2260 | 51 of 55 | 50 | none |
| scope | 200 of 201, refused | 198 | 15 of 15 | 15 | none |
| sisu | 124 of 125, refused | 119 | 10 of 10, refused | 7 | none |
| neo | 155 of 159, refused | 154 | 3 of 3 | 3 | none |
| tiny | 66 of 73, 1 cut pad | 66 | 1 of 1 | 1 | none |
| RoyalBlue | not noted | 131 of 141 | 3 of 3, zone split | 1 | none |
| cm5 | 247 of 261 | 247 | 36 of 36 | 33 | none |
| ColdFire, pcb-designs, qa11814, qa6039 | all | all | all | all | none |
| onair | 94 of 94, refused | 90, refused | 6 of 6 | 6 | see below |
| qa14559 | 76 of 76, refused | 23 | 2 of 2, refused | 0 | none |

- onair: a refill of the untouched board gives the same two mask bridges between its own zones and its own mask lines. The save is refused with or without an escape.
- qa14559: the project sets `track_dangling` to error. An escape or a pair with an open end is such an error until the rest is routed, so only the 23 pins that reach a plane keep their copper, and the board saves.
- `match_lengths` adds no error on the nine boards that have a bus. vme: 27 signals matched, 1 short.
- Time of vme's escape, both builds side by side on a busy box: 90 s before the shared check, 87 s with it. A script may run 120 s.
- thor with `pcb autoroute`, 900 s, build of `ca2f82bc35`: 32 open by KiCad after a refill, 148 pairs beside each other on 0.94 of their length (human 0.91), no new error, 5 new `connection_width` warnings.

In the app the three forms open without a trial run, with `preview` off. Proof by a test that was not kept: opening takes 0.5 ms and Apply 2 ms on the interface thread, the search runs on the worker (tiny escape 8.8 s, cm5 pairs 27.8 s, tiny lengths 5.8 s in the debug build), and one undo restores the board text.

### Equal lengths

`board.match_lengths` reads the net chains of a KiCad 11 board, finds series parts by itself on other boards, and counts the way across a part from pad to pad. Two bytes of vme's bus as declared chains: KiCad 11.0.0-rc1 finds 13 length errors before and 1 after, and measures the same lengths as Kelvin on all 16 signals. The last one is boxed in.

Next item, after the 0.2.4 release (the roadmap's test: KiCad 11 finds no length error on a memory bus with resistors):

- The test is not met in full on vme. H1_6 has no free room beside its track, so the step left is to move its neighbours.
- Work on that is on branch `040-router-escape-bus` (`b7d6686e3d`), not for 0.2.4: `pcb_lengths/spread.rs` moves the neighbours aside. With all moves at once H1_6 reaches 42.13 mm like the other seven, without a new error. The version that moves as few neighbours as possible compiles but has not run.
- KiCad 11 measured the build before the fixes of F and G. The build after them gives the same lengths on this bus by Kelvin's own count; run KiCad 11 again on it.

### Blockers of `astra-release-review.md`

Each input was built and seen to fail first (`rel.py`, `rel.sh`, `km.sh` in `~/esc` on the box).

| Finding | Before | After |
| --- | --- | --- |
| F, arc of a locked group, pad on its middle | arc replaced, pad cut off | left alone, reported too long |
| G, run of 2,000 arcs | the server ends on a failed allocation | 1,200.012 mm for 1,200, 0.4 s, 110 MB |
| H, stop during the pair search, 900 mm board | 2.5 s | 0.01 s |
| H as written, 200 mm board | no fault, the flood ends in 0.2 s | same |
| K, 20 mm pair under a 10 mm maximum | laid as routed | refused with the reason |
| K, 20 mm signal under a 10 mm maximum | reported matched | reported too long |
| M, cutouts in both planes | 2 dangling ground vias | none; with solid planes still 2, clean in KiCad |
| own, 1,200 mm board, 8 layers, 0.1 mm pairs | the server ends on a failed allocation | refused with the reason, 70 MB |
| own (as B), via limit or uncoupled limit on a pair | laid with a new error | refused with the reason |

### Blockers of `astra-rereview.md`

Boards from `rr.py`, run with `rr.sh` and `st.sh` in `~/esc` on the box. Before is `ca2f82bc35`.

| Finding | Before | After |
| --- | --- | --- |
| A refused shortcut leaves a short | S2 laid over S1, 2 new errors | both left as they were, both reported refused |
| Return via cuts VCC | 2 vias, VCC split, 1 new error | 1 via, VCC whole |
| F, chord over the neck of another net's zone | GND split, reported matched | arc left alone, reported refused |
| Dropped link breaks the length of the other | 10 mm link laid under an 18 mm minimum | both links refused with the reason |
| K, limit on the mate only | reported matched at 20 mm | too long, 10 mm maximum |
| K, 10 mm maximum with a skew rule | stretched to 15 mm, reported matched | 9.9 mm, the skew row says short |
| G, 16,362 arcs in two runs | the server ends under a 14 GB limit | 234 MB |
| G, stop | 3.7 s | 0.6 s |
| D, 200 pairs with own planes, 480 mm board | the server ends at 32 GB | 400 return vias in 37 s, clean in KiCad |
| H, stop with 1,000 pairs | 1.3 s | 0.03 s |

### Lanes

The polish charges 40 % more for a step without a neighbour and 3 steps for a corner. It never takes a change that adds a via. Share of all track that runs beside another trace, before and after: ColdFire 15.5 to 35.3 % (human 34.4), pcb-designs 18 to 22.5 %, cm5 44 to 47 % (human 36.5). The same charge during the negotiation gives as much but costs 10 to 40 % more vias.

## Experiments

- Equal lengths, one maximum for each net: refuted. A net can have one rule for each section (vme's DDR commands: 43 mm to IC13, 17 mm on to IC5), and the short limit capped the long section: 27 matched fell to 13 and the save was refused. A maximum now caps only rules that measure the same length.
- Escapes, 32 x 32 random nets, time and track: negotiation only 24 s, 771 mm; flow then improve 0.9 s, 678 mm; negotiation then improve 40 s, 642 mm; greedy, flow, improve, uncross 3.5 s, 628 mm. Negotiation refuted for escapes.
- Pairs, weight of the distance map 1.25, 1.5, 1.8: 1.5 is best.
- Pairs, price of a bend 0.125, 0.4, 1 mm of track: 1 mm is best (a third of the bends, half of the skew).
- Pairs below a ball grid start at the pad's escape exit or at its via: the via gives fewer single tracks inside the grid (dangling ends on thor 148 to 60).
- Distance map that ignores side, crowding and room for vias: searches flood; vme and thor over 120 s. With them: the table above.

- Pair ends in the mesh, from the nearest grid point: breaks clearances by up to half a pitch. Exact rays from the end: right.
- Closing the pads of a pair whose end is open, by clearing their grid points: works only for a pair with one open end. The rule in `Web` covers both.
- A coupled link between the two rows of a USB-C connector: refused. The polarity turns there, single tracks join them better.
- A harvest while pairs are in: three times 16 s on cm5, no result. Now only after half of the time.

- Tracks that hang only on a via of the mesh's own pour as extra terminals: RoyalBlue unchanged, KiCad finds it whole without it. Left out.
- Blind and buried vias: no board of the corpus needs them. RoyalBlue's 183 all go from F.Cu to B.Cu.
- Exits priced again for each leg: 96.5 % of the time on vme's ground net. Priced once for each net: first round 207 s to 15 s, same copper.

## Advice, taken or not

- Astra 8: taken. The bound comes from a relaxation only, vias are packed by the largest distance that applies.
- Astra 16: taken in part. An exit is planned as a sketch and can be dropped; the mesh makes its own exits, so no list of alternatives is handed over.
- Astra 17: open. Pairs come from KiCad's pair names plus the rules; a name alone still makes a pair.
- Neon's ring proof, tile capacity, via stagger, bus spacing and skew formulas: not taken, Astra's counterexamples hold.
