# Lane 024-live-speed: an attached agent's edit is instant

Branch `024-live-speed` from `024-tokens` (`0c1ce19240`), box kelvin-c-6, `--profile perf`. Round 1: `1452d73337`. Round 2: `1b505f37e2` (saved check), `3ead0a83eb` (pour triangulations), `ee29240f12` (`cargo xtask refill-diff`). Round 3 starts at `2fc9dd44cc` (024-tokens merged); its commits are listed in "Round 3".

**Targets not met.** On `jetson-agx-thor-baseboard` the live check now updates from the last one; a later checked move takes 1.25 to 1.5 s on a quiet box, of which the check is about 0.55 s and the edit about 0.75 s. On `vme-wren` every checked move falls back to the full check: its rules call `intersectsArea` and `fromTo`, which read the whole board (`RulesReadPlaces`). On `pic_programmer` the edit alone takes more than 100 ms.

## What changed

Round 1:

1. **Each wire line is one write, with `TCP_NODELAY`** (`attach/wire.rs`, `session/remote.rs`). Nagle and the delayed ACK held each request and each reply for about 40 ms.
2. **The saved and the live check of one `observe` run at the same time** (`attach/observe.rs`).
3. **The refill reach no longer builds the board's connectivity** (`pcb_zone_damage.rs`, `clearance_reach`).
4. **Bench host bug**: `--mode auto` and `trusted` ran as Review.

Round 2:

5. **The saved-files check answers again from its last read while every file it read is unchanged** (`ax/saved.rs`, `pcb/drc/incremental/outside.rs`). The kept report has a key over everything the check reads (list below). Each call hashes those files again; any changed byte, a new or a removed file, or a changed variable gives a fresh read. A stale answer needs a blake3 collision.
6. **The agent's refilled board finds its pour triangulations in the fill memo** (`core/draft.rs`, `connectivity/algo/triangulations.rs`). The draft's clone was filled with the memo, but the live board's triangulation cache had no link to it, so each merge, park and commit triangulated the board-sized pour again. On `pic_programmer` this halved the move: about 185 to 95 ms checked, in Auto-apply, measured on a quiet box with the `pic5.json` steps.

### The saved check: what it reads, and what the key holds

| input class | in the key as | test row |
| --- | --- | --- |
| the check's arguments | their JSON | (same call) |
| open project and board path, the expected board | the paths | (same call) |
| a default project when none is saved | one byte | (same call) |
| the board file | content hash (also at the same size and time) | "the board, at the same size and time" |
| every schematic sheet that the project opens | content hash | "a sheet of the schematic" |
| `.kicad_pro`, `.pro`, `.kicad_prl`, `.kicad_dru`, `.kicad_pcb`, `.kicad_sch` beside project and board | content hash, or "absent" | "the project file", "local settings that appear", "a custom rules file that appears" |
| `fp-lib-table`, `sym-lib-table`, `kicad_common.json` in the project and in the user settings folder | content hash, or "absent" | "the library table" |
| every `.kicad_mod` that a footprint of the board links to through the table, or the row's absence or disabled state | content hash | "a footprint of a linked library" |
| the drawing sheet (file or embedded) | content hash | "the drawing sheet" |
| the environment | every variable, sorted | (in the key, no row) |
| the library line of the reply | its text | (same call) |

No kept report if the read had load errors, a sheet that is not `.kicad_sch` (a legacy schematic opens through other files), or files that changed during the read. One test covers the eight classes: `ax::tests::saved::the_saved_check_answers_again_only_while_every_file_it_reads_says_what_it_said`. Broken twice to watch it fail: without the file hash the board row fails, and without the outside digest the footprint row fails. The saved part of the old `coverage.rs` test moved there; the test count did not change.

## Round 3: the agent's live check updates from its last check

1. **The agent's live check runs the incremental check of the Checks panel** (`ax/check.rs`, `pcb/drc/incremental/mod.rs`, `core/checks.rs`). It asks for every track error and, with a schematic, for schematic parity: `Wanted.parity` passes the netlist to the run through `Source.netlist`, on full runs and on updates. `schematic_parity` reruns whole and replaces all its old findings (`merge.rs` `scope`), so an update needs no rule of its own for it. A different `Wanted` is a different `Key`: a base checked without parity is never updated with it. The last `Checked` is kept in the session's `Slots`.
2. **The netlist is made on its own thread** from the open schematic (`core/sync` `schematic_for_netlist`, `netlist_of_loaded`). It starts when the check is prepared and the run waits for it only after the DRC board and connectivity are built. On jetson it takes about 280 ms; about 150 ms of it still shows.
3. **The saved check prepares no netlist.** It opens the saved files and checks those; the netlist that its prepare made on the window thread (about 280 ms on jetson) was never used.
4. **The saved check reads each file twice, not five times** (`ax/saved.rs`). It hashes each file once before the open (blake3, in parallel) and once after the run, and builds the key from the bytes it hashed after the run. Before: two stamps before, the key, two stamps after.
5. **Handles are built in parallel** (`ax/handles.rs`): 280 to 92 ms on jetson, same order (the comparator is a total order).
6. **Fixed, older than this round: an update put findings without an order key first** (`merge.rs`, locality F13). A finding whose item has a duplicated uuid has no order key, and the merge sorted it to the start of its provider; a full run reports it in item order. On `demos/royalblue54L_feather`, with refill off, 34 to 71 of each sweep's updates gave a misordered list, on `024-tokens` too (the Checks panel with refill off). The merge now refuses the update when one provider has findings with and without an order key, and the check runs whole (`Limits`).

### Where the time of a checked move on jetson goes

Quiet box, Review, timers in the app (removed again):

| part | ms |
| --- | ---: |
| the edit: script start, `item.move`, the app's redraw and ratsnest, until the `do` asks for its summary | 750 to 870 |
| the observe batch, window thread (the two prepares) | 76 to 110 |
| the live check, update: decide 22, DRC board 95, connectivity 5 to 10, wait for the netlist about 150, plan 50 to 60, tests 170 to 200, merge and report 40 to 80 | 540 to 630 |
| the saved check, from the key (in parallel with the live check) | 40 to 60 |

The first checked move: the saved check reads the saved files (hash 46 to 160, open about 210, a whole check 1306, key 49, hash again 85, before item 4) while the live check runs whole (1.0 to 1.5 s), both at the same time. **The second that the first move lost in round 2 was not the hash**: the key and both stamps took 180 to 300 ms. The rest was the unused netlist of the saved prepare (item 3, about 280 ms on the window thread) and CPU steal: two whole checks at once on a box whose steal was twice its user time.

### Fallbacks on the corpus

`incremental_sweep_tests`, setting 3 (the agent's arguments: every track error, refill off, parity where the schematic gives a netlist), every corpus board under 6 MB, 60 s a board: **7819 edits, 0 mismatches, 6881 updates (88 %)**. Fallbacks: batch BoardWide 60, CappedBefore 4, NoBase 312; chain BoardWide 76, CappedBefore 21, NoBase 83; drawing BoardWide 6; footprint BoardWide 32, CappedBefore 38, Limits 39, OutsideChanged 130; track BoardWide 45, CappedBefore 67, Limits 5; via CappedBefore 12; zone CappedBefore 4, Limits 4. Before item 6 the same sweep gave 36 mismatches, all on RoyalBlue54L-Feather. NoBase counts the first check of each batch and chain, not a fallback of an edit.

The 208 boards without a netlist were skipped in that run. Setting 3 now checks them without parity, as the agent's check does (every track error, refill off): **17366 edits, 0 mismatches, 14700 updates (85 %)**. Largest fallbacks there: footprint OutsideChanged 283, track RulesReadPlaces 287, chain BoardWide 215, footprint RulesReadPlaces 140, track Limits 115, footprint Limits 100, track ReachGrows 92.

The large boards are over the sweep's size cap. On them, `big-new.json` (three moves without a check, then five checked moves): jetson updates every later move (`Updated`, about 570 items examined); vme-wren takes `RulesReadPlaces` at every move.

## Times

### Round 3

`cargo xtask bench-attach --mode review`, `big-new.json` for the large boards, `pic-new.json` for `pic_programmer`, 3 runs alternating three builds: this branch, `2fc9dd44cc` (round 2 merged into 024-tokens, the start of round 3) and `024-tokens` before round 2. Each cell is the range of the per-step minimums. **The box was oversubscribed**: CPU steal was 2.2 to 4.5 times the user time, so every number is about twice a quiet run. Saved boards byte-identical between the three builds in every run.

| board | step | 024-tokens | round 3 start | this branch |
| --- | --- | ---: | ---: | ---: |
| jetson | move, `verify: "none"` | 1014 to 2216 | 1265 to 1906 | 957 to 1667 |
| jetson | first checked move | 6939 | 4973 | 4198 |
| jetson | later checked moves | 6930 to 8752 | 2677 to 3024 | 2334 to 3086 |
| vme-wren | move, `verify: "none"` | 762 to 1098 | 671 to 1009 | 397 to 783 |
| vme-wren | first checked move | 8190 | 8039 | 5530 |
| vme-wren | later checked moves (all whole checks) | 7844 to 9849 | 3856 to 4410 | 2648 to 3269 |
| pic, Review | move, `verify: "none"` | 572 to 794 | 387 to 506 | 421 to 556 |
| pic, Review | checked move | 994 to 1213 | 524 to 642 | 546 to 651 |
| pic, Auto | move, `verify: "none"` | 697 to 851 | 398 to 483 | 369 to 424 |
| pic, Auto | checked move | 1040 to 1257 | 630 to 810 | 448 to 649 |

On a less loaded run (steal about 1.2 times user), jetson, `jmove6.json` (six checked moves), this branch against 024-tokens: first checked move 3264 against 5335, later ones 1713 to 2040 against 4753 to 5932. Single runs on a quiet box: later checked moves on jetson 1249 to 1530.

Peak working set of the two processes, the 15-board run below: jetson 2232 to 2135 MiB, vme-wren 2318 to 2470 MiB (the kept `Checked`), pic_programmer 224 to 223 MiB.

### Round 2

`cargo xtask bench-attach`, wall ms. **The box was loaded**: CPU steal during these runs was about 2.5 times the user time, and the 024-tokens build ran about 1.4 times slower than in round 1 (default suite, checked move: 676 now, 488 then). Only the two columns of one table were measured at the same time, alternating; each cell is the minimum, with the maximum in brackets. Saved boards are byte-identical between the two builds in every run.

`pic_programmer`, default suite, Review, 3 runs each:

| step | 024-tokens | this branch |
| --- | ---: | ---: |
| part summary (U1) | 88 (92) | 5 (6) |
| move | 753 (840) | 253 (567) |
| script that changes nothing | 47 (52) | 2 (11) |
| move, `verify: "none"` | 416 (488) | 138 (419) |
| move with its check | 676 (1017) | 124 (550) |
| four moves | 716 (835) | 201 (675) |
| route one net | 1200 (1447) | 425 (1686) |
| verify | 100 (109) | 25 (87) |
| picture, warm | 388 (441) | 285 (407) |
| save | 708 (769) | 355 (413) |

`pic_programmer`, 5 moves with `verify: "none"` then 8 checked moves of C1 and C2, each to a new place (`bench-tmp/pic-new.json`, nothing for the memo to find), 3 runs each, range of the per-step minimums:

| | 024-tokens Review | 024-tokens Auto | this branch Review | this branch Auto |
| --- | ---: | ---: | ---: | ---: |
| move, `verify: "none"` | 296 to 352 | 347 to 472 | 211 to 267 | 126 to 159 |
| move with its check | 448 to 600 | 440 to 628 | 233 to 392 | 176 to 228 |

Large boards, Review, 3 moves with `verify: "none"` then 5 checked moves, each to a new place (`bench-tmp/big-new.json`), 2 runs each (jetson `verify: "none"`: 3 more runs):

| board | step | 024-tokens | this branch |
| --- | --- | ---: | ---: |
| vme-wren | move, `verify: "none"` | 400 to 664 | 219 to 328 |
| vme-wren | first checked move | 4614 | 3869 |
| vme-wren | later checked moves | 4571 to 4832 | 2399 to 2697 |
| jetson-agx-thor-baseboard | move, `verify: "none"` | 604 to 1018 | 503 to 790 |
| jetson-agx-thor-baseboard | first checked move | 3736 | 4892 |
| jetson-agx-thor-baseboard | later checked moves | 3701 to 4044 | 2359 to 2988 |

The first checked move reads the saved files and hashes them for the key; on jetson it costs more than before (85 MB board, the hash on top of the read). Each later move hashes the files again (tens of ms) and reuses the report.

## Same results

Round 3:

- **Replies and saved files**: `2fc9dd44cc` against this branch on all 15 demo boards with round 2's steps (three moves, a track delete, a check, a save, an open): saved boards byte-identical on all 15; replies equal on all 15 once pid, run path, handle ids and `job:` lines are normalised. The bench takes `--board` as both folder and file name, so seven demos ran through links in a copy of the reference tree (`~/eqref-ref` on the box).
- **Corpus sweep, setting 3**: above, 0 mismatches in 7819 edits with parity and 17366 without (boards with no netlist). Settings 0, 1 and 2 on the four default boards: 585, 607 and 705 edits, 0 mismatches.
- **Scenarios** (`verify.sh scenarios`): 45, 3 and 2 passed. The new one, `parity_findings_follow_dnp_part_and_pad_net_edits_through_updates`, sets a part to do not populate, deletes a part, puts a pad on another net, and undoes each, through updates; the parity rows change at each step and every step is an update.
- **Mutations**: `parity-netlist-only-in-full-runs` and `parity-findings-kept-as-items` are caught, each only by the new scenario. `mixed-order-provider-merged` (item 6 undone) is uncaught by the four-board mutation sweep; the whole-corpus sweep catches it (34 to 71 mismatches on RoyalBlue54L-Feather).
- `verify.sh protocol`: 7 ok. Engine tests `ax::` 167 passed, `ax::tests::saved` 8 and `ax::tests::coverage` 10 with the ignored ones, `core::checks` 8. `kelvin-app` `shell::attach`: 65 passed. `comments`, `dead-pub`, `file-size`, `dup-fn`, `swallow`, `test-bar`: 0 problems; `network-check`: 0 attempts; `cargo check --workspace --all-targets` clean.

Round 2:

- **Replies and saved files**: the previous head against this branch on all 15 demo boards (three moves, a track delete, a check, a save, an open): saved boards byte-identical on all 15, replies equal except pid, run path, per-run handle ids, and `job:` lines (each of these also differs between two runs of one build).
- **Refill against an empty memo**: `cargo xtask refill-diff` (`xtask/src/refill_diff.rs`). On every corpus board with a pour (159), it runs random steps (move a part, move a track or via, add a via at a track end, add a track, delete a track, a via or a part, undo, redo) through the agent's draft path in one engine. It runs the same step in a twin engine whose fill memo is released before each step, and compares the two boards item by item, plus undo and redo against the stored texts. Whole corpus: **159 boards, 1128 steps, 0 differences, 0 boards skipped**. Broken once to watch it fail: without `clearance_holes` in the zone-layer memo key (`copper.rs`), it fails on `pic_programmer` at step 1 and on `interf_u` at step 3.
- **Against a whole refill**: the same xtask also refills every pour of the board from scratch and counts the steps where a pour differs: 18 of 1128, all on four QA boards built for this case (`zone_refill_convergence_limit`, `notched_zones`, `issue22809`, `zone_refill_cascading_islands`). `024-tokens` gives the same 18. This is KiCad's behaviour: its after-edit refill (`board_commit.cpp` `propagateDamage`) refills only damaged pours, and its iterative refill (`Refill::run`, `MAX_REFILL_ITERATIONS`) depends on the fills it starts from. New teardrops get their outline as fill, as in `teardrop.cpp`; the comparison leaves them out.
- Engine tests (`ax::tests::saved`, `ax::tests::coverage`, `outside`, `zone_fill`, `zone_damage`, `triangulation`): 93 passed, 6 ignored. `kelvin-app` `shell::attach` and `zone_fill`: 15 passed. `comments`, `dead-pub`, `file-size`, `dup-fn`, `swallow`, `test-bar`: 0 problems. `network-check`: 0 attempts.

## Decisions

Round 3:

4. **Parity through a thread, not a memo.** The netlist reads disk: the root project file, the saved sheet files, `sym-lib-table`. A memo key would need every one of those, and a missed one gives a false parity row. The thread hides most of the 280 ms with no key to get wrong.
5. **A merge that cannot place a finding falls back.** Item 6 turns a wrong order into a whole check; on RoyalBlue54L-Feather every edit is now a whole check. In the setting-3 sweep, `Limits` went from 10 to 48 edits, most of them on that board.
6. **No model change.** The model gives every finding an order key, so it has no state for item 6, and item 6 only removes updates. The parity input enters through an existing scope (`Whole`) with no new fallback.
7. **The engine test count goes from 3281 to 3282** in `xtask/checks/test-count.txt` for the parity scenario. Only the orchestrator raises a line: this one needs its approval. Fault sentence: without this test, an update that drops the netlist or keeps old parity findings reaches the agent's reply, and nothing else catches it.

Round 2:

1. **The refill reuses whole shapes, not pieces of them.** On paper: a splice of a local change into an old fill is not byte-identical. Clipper's output order, start vertices, the fracture into one outline, and the order in which the fill is published all depend on the whole input. Knockouts, thermal spokes, island removal, hatch and the min-width pass reach across the zone. What is safe is what the fill already does: the content-addressed memo (each zone-layer job keyed by all its inputs) and the triangulations keyed by the fill, with the whole-zone booleans run again when an input changes.
2. **The gate is the twin with an empty memo, not a whole refill.** The brief asks for byte-identical to "a full refill"; on the four QA boards above KiCad itself does not give that after an edit. Making Kelvin refill every pour after each edit would differ from KiCad and cost the time this lane is about. A deviation would need the orchestrator, so none is made.
3. **The saved check keeps one report, not one per file set.** An agent works on one project at a time; the slot is replaced on a fresh read.

## Not done, and why

- **Under 1 s on jetson.** The check is about 0.55 s of a later checked move; the edit is about 0.75 s: the app's connectivity for the ratsnest (zone triangles, nearby search, clusters) and the render hit index after `item.move`. That edit path is not this round's work. The netlist wait (about 150 ms) and the DRC board (about 95 ms) are the largest parts of the check left.
- **Under 1 s on vme-wren.** Its rules call `intersectsArea` and `fromTo`; the incremental check falls back for rules that read places, and narrowing them needs a model and a proof of its own.
- **Under 100 ms on pic_programmer.** The edit alone is over 100 ms.
- **A refill that reuses pieces of earlier shapes: left out, by the owner's rule of round 3** (equal to a full refill on every corpus board, or not in the code). It cannot be equal. The only reuse in the code is whole zone-layer results under a key over all their inputs, plus the triangulations keyed by the fill (round 2). That equals the twin with an empty memo on all 159 pour boards (1128 steps, 0 differences). Against a refill of every pour from scratch, 18 of 1128 steps differ, and `024-tokens` gives the same 18: KiCad's after-edit refill (`board_commit.cpp` `propagateDamage`) refills only the damaged pours, and its iterative refill depends on the fills it starts from. A splice of new pieces into an old fill would also change Clipper's output order and start vertices (Decision 1). No splicing code was written.
- **A scenario test for item 6.** Only the whole-corpus sweep shows it today (one board with duplicated uuids). A small fixture with a duplicated pad uuid beside an edge would let the four-board mutation sweep catch `mixed-order-provider-merged`; it needs a test-count line.
- **The first checked move** still runs two whole checks at once (saved and live). Starting both when the agent opens the board would hide them behind the agent's own time; not started.
- Round 2's list still stands for: connectivity carried into the refill, commit without parking in Auto-apply, agents without the app, picture under 50 ms, dropped frames.

## Scratch

`bench-tmp/` in the worktree holds the step files of these runs; it is not committed.
