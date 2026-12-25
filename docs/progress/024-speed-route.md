# 024 speed: autorouter

Branch `024-speed-route`, box kelvin-4. Wrapped up on 24 December 2026: see the last section. Since 24 December 2026 (router program, `~/kelvin-build/briefs/040-router-common.md`) this lane owns only `pcb_route_field*` and the worlds; `040-router-core` owns `pcb_route_auto*` and `pcb_route_connect*` from b0092acef8 on. Boards: corpus demos with every segment, via and arc stripped (`~/kelvin-build/024-speed-route/strip_all.py`), in `~/024/in` on the box. Old binary `~/024/kelvin-base` (d17c5eb54e). Job: `kelvin pcb autoroute <board> --dry-run --json`, `--profile perf`.

## Baseline (all ten boards at once, so wall times are high)

| Board | wall | peak memory |
| --- | --- | --- |
| ecc83 | 1.9 s | 64 MB |
| complex_hierarchy | 12 s | 218 MB |
| pic_programmer | 26 s | 303 MB |
| StickHub | 238 s | 258 MB |
| multichannel | 265 s | 588 MB |
| interf_u | 475 s | 415 MB |
| coldfire | 601 s | 1.9 GB |
| CM5 | 806 s | 1.4 GB |
| video, tiny_tapeout | over 900 s | 1.9 GB |

## Where the time goes

- Path search (A* and the second "widest" flood on failure) is the largest part.
- After the first pass, the route check refuses some connections and everything after the first refused one is laid again (24 to 26 times on multichannel and StickHub). Laying itself is cheap; the searches repeat.
- Zone refill and bisection in the check: 24 s of 147 s on multichannel.
- On 16 cores, waking rayon workers for small jobs costs wall and CPU time.

## Committed: search cache and route thread pool

1. Search cache (`pcb_route_field/memo.rs`): a repeated search whose tiles and via answers are unchanged returns its stored path, and a failed one its stored "widest" result. Keys hold the `Arc` of the plane map and keepouts, so an address cannot be reused while a record lives. Capped at 96 MB.
2. Route runs use their own rayon pool of at most 4 threads (16 MB stacks), one pool per run so two runs cannot steal each other's work.

Wall seconds, one job at a time, on a VM with about 20 % run-to-run noise (medians; every run in parentheses). Board JSON equals the old binary's on pic_programmer, StickHub and multichannel.

| Board | old | cache only | cache + pool (committed) |
| --- | --- | --- | --- |
| pic_programmer | 18.4 (14.8, 19.2, 18.4) | 16.6 (16.7, 15.2, 16.6) | 15.0 (15.0, 14.8, 15.3, 14.6) |
| StickHub | 168 (176, 174, 159, 162) | 139 (152, 136, 139) | 150 (150, 155, 141) |
| multichannel | 144 (141, 144, 157) | 126 (157, 125, 126) | 127 (128, 127, 122) |

- CPU: pic_programmer 25 s to 17 s with the pool; multichannel about 195 s to 150 s.
- Peak memory, multichannel: old 575 MB, cache only 605 MB, cache + pool 510 MB.
- Threads on the old binary (`RAYON_NUM_THREADS`): pic 16 threads 22 to 31 s, 4 threads 16 to 21 s, 1 thread 17 to 19 s; multichannel 1/4/8/16 = 181/170/187/188 s; StickHub 1/4/16 = 167/156/161 s.
- Not settled: on StickHub the pool looks about 8 % slower than the cache alone (3 runs each, inside the noise). The share of the stored "widest" result alone is not measured: one run each, no clear difference.

Checks on the committed code: `cargo check --workspace --all-targets` clean; `comments`, `file-size`, `dup-fn`, `dead-pub`, `swallow`, `test-bar`, `words` 0 problems; `cargo te -- core::route core::pcb_route core::job` 241 passed, 0 failed, 19 ignored; `cargo test -p kelvin-ax autoroute` 5 passed. No new test. The cache has no test of its own: the evidence is the equal output on three boards, none of them held out from tuning.

## Where the time goes now

`perf record -F 199 -e cpu-clock` with frame pointers, self time, share of all samples.

| Function | pic_programmer | multichannel |
| --- | --- | --- |
| `pcb_route_field::search_at` (A* loop) | 25.1 % | 22.2 % |
| Clipper (zone fill and check refills) | 3.2 % | 8.7 % |
| `Field::tile` | 3.7 % | 3.2 % |
| `Field::via_allowed` + `via_slack` + `ViaBan::clear` | 5.5 % | 7.9 % |
| `planes::Copper::covers` | 2.9 % | 2.5 % |
| `Open::push` + `Levels::push` and its sort | 5.8 % | 2.9 % |
| `ShapeSegment::collide_seg` | 1.8 % | 1.8 % |
| SipHash (`RandomState::hash_one`, plane-map blocks; tile hashes) | 1.2 % | 2.4 % |
| libc (malloc, memcpy, memset) | 10.8 % | 9.1 % |

The main route thread holds 74 % (pic) and 70 % (multichannel) of samples; the zone-fill threads 9 % and 19 %.

| Count | pic_programmer | multichannel |
| --- | --- | --- |
| Connections / routed | 86 / 86 | 173 / 149 |
| Searches / paths laid / searches with no path | 121 / 93 / 28 | 1100 / 921 / 179 |
| Lay passes (first + again) | 1 + 2 | 1 + 20 |
| Rip-ups | 0 | 0 |
| Check calls / refills | 9 / 22 | 41 / 154 |
| Time in first pass / again / checking | 7.4 / 2.6 / 4.2 s | 13.2 / 82.2 / 26.1 s |
| Search / tile stamp / refill / bisection | 8.6 / 0.8 / 1.7 / 0.9 s | 77.5 / 11.9 / 24.5 / 16.3 s |

## Algorithm lane (commit b0092acef8)

Old binary: `~/024/kelvin-head` (0560e1d877). New: `~/024/kelvin-new` (b0092acef8). Both carry a local, uncommitted patch in `crates/ax/src/autoroute.rs` that turns `KELVIN_ROUTE_TIMING=1` into `timing: true`; it is not in any commit.

### What changed

1. Lay again alone (`pcb_route_auto/relay.rs`). After a check refuses connections, only those log entries are removed; the refused connections and the failed ones after the first of them are laid again. Everything else stays as laid. Pairs, shove, repair runs and entries of more than one connection keep the old truncation.
2. Failure memory (`pcb_route_auto/failures.rs`). A failed connection is not searched again while its limit is the same and no item near its ends, its neck or the tiles its searches read was removed, and no item near its ends or neck was added. Output is equal with and without it on StickHub, multichannel and pic.
3. Quiet first attempt (`field::Scope`). The single-layer attempt that comes before the attempt on every layer no longer widens its window (12 mm only) and skips the widest flood. When the attempt on every layer fails too, it runs again for its neck (`Scope::Near`), replaying its A* from the search cache.
4. The widest flood breaks ties by distance to the goal (A* order inside one bottleneck level). Same bottleneck value; output equal on three boards; widest time 10 to 33 % lower. The level queue is a binary heap because ties now land on the current level.
5. Zone-fill memo on during route runs (`set_fill_memo_enabled(true)` in `route`). Refills on multichannel 20.9 s to 17.7 s, output equal.
6. `ViaBan::clear` tests a contact area's box before the polygon (4 to 5 % of StickHub's samples were point-in-polygon tests there).
7. The stored "widest" result in the search cache is gone (settled, see below).

### Result, old and new side by side on kelvin-4 (each board's two runs at the same time, boards in sequence, written without `--force`)

| Board | old wall | new wall | speed-up | routed old/new | vias old/new | length mm old/new |
| --- | --- | --- | --- | --- | --- | --- |
| ecc83 | 0.71 | 0.53 | 1.3x | 14/14 | 0/0 | 170.3/170.3 |
| complex_hierarchy | 4.93 | 2.30 | 2.1x | 87/87 | 0/0 | 1249.3/1150.7 |
| pic_programmer | 14.62 | 7.21 | 2.0x | 86/86 | 4/3 | 1779.8/1616.6 |
| StickHub | 139.1 | 49.2 | 2.8x | 100/103 | 33/31 | 310.8/315.4 |
| multichannel | 124.1 | 31.7 | 3.9x | 149/149 | 23/22 | 1284.1/1370.1 |
| interf_u (holdout) | 303.1 | 109.5 | 2.8x | 137/140 | 14/30 | 3186.1/3207.0 |
| coldfire (holdout) | 506.0 | 488.0 | 1.04x | 420/420 | 182/182 | 6268.3/6268.3 |
| CM5 (holdout) | 657.5 | 188.5 | 3.5x | 165/176 | 78/131 | 1480.0/2017.7 |
| video (holdout) | over 3600 (stopped) | 2505.6 | over 1.4x | -/1177 | -/745 | -/25613.9 |
| tiny_tapeout (holdout) | over 3600 (stopped) | 2655.4 | over 1.36x | -/295 | -/173 | -/4517.2 |

Sequential runs, earlier the same day (box quieter): StickHub 143.8 to 44.5 s (3.2x), multichannel 115.2 to 28.0 s (4.1x), pic_programmer 14.3 to 6.7 s (2.1x). The box varies by 20 to 40 % between hours; side by side runs share the load.

- DRC: on every board the save check lists no worse rule but `unconnected_items`, except CM5 where `isolated_copper` (a warning) is new. DRC errors after routing: StickHub 27 to 24, interf_u 29 to 26, CM5 44 to 34, others equal.
- Determinism: pic_programmer, StickHub and multichannel written twice with 4 threads and once with `RAYON_NUM_THREADS=1`: byte-identical boards.
- Quality bar NOT met in sum: the boards that route more connections (StickHub +3, interf_u +3, CM5 +11) carry more vias and length. Per net on interf_u: nets clean in both runs 2541 to 2422 mm, vias 4 to 7; the 7 nets only the new build routes hold 16 vias (one net, /PC-A7, 11). Per net on multichannel: nets clean in both 978 to 1018 mm (one net, C31-Pad1, 72 to 116 mm with one via less), vias 15 to 14. The cause is lay-again-alone: with it disabled interf_u gives the old result exactly (137, 14, 3186.1) at 232 s instead of 110 s.
- Checks on b0092acef8: `cargo check --workspace --all-targets` clean; `comments`, `file-size`, `dup-fn`, `dead-pub`, `swallow`, `test-bar`, `words` 0 problems; `cargo te -- core::route core::pcb_route core::job` 241 passed, 0 failed, 19 ignored; `cargo test -p kelvin-ax autoroute` 5 passed. No new test.

### Settled open points

- Stored "widest" result: no gain. Two rounds, sequential: StickHub 54.8/56.4 and 54.1/54.0 s with/without, multichannel 42.3/37.3 and 35.5/37.7 s, pic 9.6/9.4 and 7.4/7.3 s. Removed.
- Threads: 4 versus 1 on StickHub 54.8/56.4 and 54.1/57.0 s (inside the noise); multichannel 42.3/53.0 s, pic 9.6/9.0 and 7.4/7.8 s. The pool of 4 stays. Output equal at 1 and 4 threads.
- Failure memory: without it StickHub 61.5 and 59.0 s against 54.8 and 54.1 s; multichannel and pic inside the noise. Kept.

### Measured and rejected

- Lay-again-alone that falls back to truncation when a refused connection fails again: StickHub 168 s (more passes than the old 144 s).
- Bisection that starts above the prefix the previous check proved clean: multichannel routed 149 to 143. The cut test is not monotone (a net's own later tracks reconnect an island).
- Retrying failed connections once, when a check is clean, instead of after each refusal: interf_u 111 to 61 s, but StickHub routed 103 to 97.
- Letting the quiet attempt widen again without the widest flood: interf_u unchanged, pic 10.0 to 16.2 s and 1617 to 1831 mm.
- Removing later entries near a refused connection with it (local truncation, 1, 3 and 8 mm): interf_u 203 to 318 s with 21 to 26 vias; StickHub slower with more vias.

### Not done

- coldfire: equal output, 4 % faster. New binary with timing: one routing pass of 439 s, no route-again pass, checking 83 s (27 check calls, refills 7 s, checkpoints 9 s; the rest of the 83 s is not split). Search is 400 s: 992 searches, 432 with a path, 1.38 billion cells expanded, so the failed searches run to their cell budgets (3 M, then 30 M). Nothing in this lane touches that. Next step: detect an unreachable target before the A* (a coarse reachability or distance map, idea 2 of the brief), or a cheaper search order; not tried.
- Checkpoints during a CLI run: 0.9 to 1.4 s on multichannel and StickHub. Not removed.
- Finding several culprits per check, or bisection without refills: not tried; bisection is 13 to 18 s on multichannel.

## Single search (after the 040 split)

### Sealed ends (commit 7832b30ee2)

coldfire's search time was a few searches that ran to their budgets: on the traced run, 17 searches at 30 M cells (greed 12) took 137 s and 24 at 3 M took 23.5 s, of 234 s traced. Before each A* a breadth-first flood (`pcb_route_field/reach.rs`) now runs from both ends at once, always from the smaller front, over the moves the A* may take but without its turn, length and plane limits. When one side runs out before the two meet, no path exists in that window and the A* is skipped. The result keeps the flood's tiles as its reads, so the search memo and the failure footprint stay sound. Before the last effort the flood stops after 65,536 cells. If no start cell is free, the A* runs as before, so the "start has no room" reason is unchanged.

Two designs compared on coldfire (both runs at the same time, traced build):

| Design | routing s | search s | cells expanded | result |
| --- | --- | --- | --- | --- |
| no flood (b0092acef8) | 438.9 | 399.6 | 1,375 M | 420 routed, 182 vias, 6268.3 mm |
| forward flood, last effort only | 351.1 | 301.9 | 854 M | equal |
| flood from both ends, last effort only | 269.5 | 221.2 | 565 M | equal |
| both ends, every effort (capped before the last) | 159.5 | 118.8 | 196 M | equal, failure list equal |

The forward flood must walk the whole start side (3.9 M cells for each sealed case); the end side is usually a pocket of about 300 cells. The flood itself costs 3.1 s of the 118.8 s.

Identity against b0092acef8 (side by side): ecc83, complex_hierarchy, pic_programmer boards byte-identical; multichannel and CM5 JSON equal; StickHub and interf_u equal but for the reason text of one failure each (the proof says the window was cut, so the window widens to 24 or 48 mm; the result of the connection is the same). Checks on 7832b30ee2: `cargo check --workspace --all-targets` no errors; the seven source checks 0 problems; `cargo te -- core::route core::pcb_route core::job` 241 passed, 0 failed, 19 ignored; `cargo test -p kelvin-ax autoroute` 5 passed. No new test.

The tuning boards gain little from this: StickHub expands 20 M cells in all, multichannel 17 M. Their search time is mostly the widest flood (StickHub: widest 15.9 s of 19.7 s search, on the b0092acef8 timing run).

### Widest flood queue (commit d1d2539c56)

The widest flood pops by (worst slack, steps plus distance, cell), and a push never goes below the key just popped (the worst only grows; the Chebyshev distance moves by at most one per step). One heap of the current (worst, rank) and plain lists for later ranks and levels pop in exactly the binary heap's order. The neighbour step also reads its own tile without the grid, as the A* does. Side by side with the merged head: search StickHub 20.0 to 17.0 s, multichannel 6.9 to 6.3 s, pic 3.5 to 3.3 s, coldfire 114.4 to 93.8 s (wall 219.8 to 209.3 s). Boards of ecc83, complex_hierarchy and pic byte-identical, JSON of StickHub, multichannel and coldfire equal. Checks on d1d2539c56: no build errors, the seven source checks 0 problems, route and job tests 241 passed, 0 failed, 19 ignored, ax autoroute 5 passed.

### Where StickHub's time goes now (frame-pointer profile, d1d2539c56)

Lay 42.5 % of samples; inside it the field search 22.6 %: via tests 8.6 % (`via_allowed` 4.4 %, of it 3.4 % in `ViaBan::clear`; `via_slack` 4.2 %, mostly rasterising via tiles), track tiles 2.8 %, the widest queue 3.9 %, the search loops 4.7 %, the sealed-end flood 0.7 %. Outside the search: PNS `move_to` 16.9 % (6.3 % of it from `on_track_via_size_changed` in `try_connection`, written to the core lane in `~/kelvin-build/040/requests.md`), zone fill 15.0 %, checks 7.8 %, `Worlds::rebuild` 0.7 %.

### Refuted

- Connector courtyards in `ViaBan::clear` answered from a lazily filled 250 µm grid (a square whose centre is farther than half its diagonal plus the accuracy from every edge has one answer): StickHub search 17.4 to 17.9 s, CM5 27.1 to 27.5 s, interf_u 37.5 to 37.5 s, JSON equal. The polygon cost under `ViaBan::clear` is the pad test (`Soldered::under`, inlined), not the courtyards. Reverted.

### Cap of the flood before the last effort

coldfire, four runs at once (kelvin-C, same build with the cap from the environment): cap 2^14, 2^16, 2^18, 2^20 gave search 78.2, 78.5, 78.1, 77.2 s and 196.6, 196.0, 194.4, 194.4 M cells; routed, vias and length equal. The cap does not matter; 2^16 stays.

### Final side by side, 0560e1d877 against d1d2539c56 (`~/024/kelvin-head` against `~/024/kelvin-L`, both runs of a board at once, boards in sequence, 08:40 to 09:12 box time)

| Board | old s | new s | speed-up | routed old/new | vias old/new | length mm old/new |
| --- | --- | --- | --- | --- | --- | --- |
| ecc83 | 1.54 | 1.54 | 1.0x | 14/14 | 0/0 | 170.3/170.3 |
| complex_hierarchy | 6.49 | 4.53 | 1.4x | 87/87 | 0/0 | 1249.3/1150.7 |
| pic_programmer | 16.77 | 9.50 | 1.77x | 86/86 | 4/3 | 1779.8/1616.6 |
| StickHub | 145.98 | 49.71 | 2.94x | 100/103 | 33/31 | 310.8/315.4 |
| multichannel | 134.91 | 34.49 | 3.9x | 149/149 | 23/22 | 1284.1/1370.1 |
| interf_u (holdout) | 312.47 | 96.42 | 3.24x | 137/140 | 14/30 | 3186.1/3207.0 |
| coldfire (holdout) | 553.33 | 235.16 | 2.35x | 420/420 | 182/182 | 6268.3/6268.3 |
| CM5 (holdout) | 757.03 | 198.10 | 3.8x | 165/176 | 78/131 | 1480.0/2017.7 |

Peak memory: coldfire 1865 to 1009 MB, multichannel 526 to 386 MB, StickHub 227 to 205 MB. pic_programmer one at a time, three times each, right after: old 18.3, 17.6, 21.2 s, new 10.0, 11.7, 13.2 s (1.6x); in the same hour b0092acef8 and d1d2539c56 give the same time (11.2/10.5 and 11.5/10.5 s), so the ratio moved with the box (this morning: 14.3 to 6.7 s, 2.1x), not with the later commits. The pic goal of 2x holds on a quiet box only.

### Advice in `~/kelvin-build/040/advice/`, answered where it touches the search

- astra-diagnosis, "each miss fans out" (3 M then 30 M cells, the widest flood after it): answered by the sealed-end proof (coldfire cells 1,375 M to 196 M) and the widest queue.
- astra-diagnosis, "false start rejection and false proof scope" (one probe poisons a start tile, a small disk between probes is missed; a wall beyond 12 mm): true for `allowed_on`, which samples five points of a tile. Not changed: a fix changes which cells are free, so the arena must judge it; left for the next step.
- astra-diagnosis, "one label loses the better path" (cost per cell, not per heading): true; a label per heading multiplies the state by 8. Not tried.
- astra-diagnosis, "misleading accounting" (a memo hit charges the old cell count): true; `Work.expanded` is a statistic only, no decision reads it. Not changed.
- astra-plan-review, "don't certify a search failure": the sealed proof certifies only what the A* would conclude on the same lattice and window, and it is not exported as a board cut; the reason text stays the A*'s ("no path within N mm").
- neon-core S2 (2-byte slack tiles, per-worker scratch): on StickHub track tiles are 2.8 % of samples and their copies from the store are not visible; tile memory is not the cost. Not tried.

### Arena

`040-router-arena` merged (2d4f914678). `router-arena --set loop --limit 40` on kelvin-4 with the merged build: mixer 89.0 %, StickHub 76.5 % (stopped by the 40 s limit), pic 98.8 %, sonde 100 %; 0 new errors.

`router-arena --set core --limit 1200 --kelvin ~/024/kelvin-L` (d1d2539c56), against the baseline of `040-router` 44464a067b (same judge, 1200 s): mean done 67.3 to 71.8 %, open 7222 to 6723, new errors 8 to 8 (qa14559 in both), 1 of 21 finished in both. Changes are on the boards that hit the limit: video 63.6 to 86.2 % (now finishes, 1139 s), tinytapeout 9.0 to 80.3 %, royalblue 60.2 to 63.0 % (finishes, 990 s), thor 18.2 to 15.6 % (both stopped by the limit; the baseline box ran other jobs beside it), vme 0.3 to 0.3 %. Equal done on the others, faster: coldfire 734 to 243 s, onair 474 to 304 s, cm5 250 to 126 s, qa22475 119 to 56 s. Run in `~/arena/runs/1798104436` on kelvin-4. Pictures judged: tinytapeout's opens bunch round the central QFN (an escape problem, not search speed); thor is mostly open at the limit.

## Where lay-again-alone's vias come from (24 December, after the merge request)

Same build (d1d2539c56 with a switch), alone on and off, both runs of a board at once:

| Board | build | wall s | routed | vias | length mm |
| --- | --- | --- | --- | --- | --- |
| interf_u | old 0560e1d877 | 321.5 | 137 | 14 | 3186.1 |
| interf_u | alone off | 260.8 | 137 | 14 | 3186.1 |
| interf_u | alone on | 83.8 | 140 | 30 | 3207.0 |
| CM5 | old 0560e1d877 | 714.2 | 165 | 78 | 1480.0 |
| CM5 | alone off | 517.8 | 165 | 78 | 1480.0 |
| CM5 | alone on | 164.2 | 176 | 131 | 2017.7 |

With alone off, both boards equal the old router exactly. Connection by connection (the route log at the end of the loop, alone off against alone on):

| Board | connections routed by both: vias, length mm | only off | only on |
| --- | --- | --- | --- |
| interf_u | 132: 10 to 15, 2823.7 to 2684.5 | 5: 4 vias, 368.2 mm | 8: 15 vias, 527.7 mm |
| CM5 | 161: 71 to 87, 1424.3 to 1431.8 | 4: 7 vias, 59.9 mm | 15: 44 vias, 590.6 mm |

So the extra vias do not come only from the extra connections: on CM5, 8 connections that both builds route carry 2 vias more each (16 in all, length nearly equal). A trace of every pass shows the cause: the first pass is the same in both builds and gives those 8 connections their 2 or 3 vias around connections 41 and 119; the old loop lays them again after each truncation (passes 9 to 14), where they drop to 0 or 1 via. Alone never lays them again, so they keep the detour of the first pass, also after 41 and 119 are refused and removed. The extra connections are hard ones: 3 vias and 39 mm each on CM5.

### Polish after the loop: measured, reverted

Tried on the bar of "keep a laying only when no worse": when the loop is clean, each connection with vias that was laid after the first refused one is laid again on the finished board, and the new laying is kept only with fewer vias (or as many and shorter); a kept laying that the next check refuses goes back, with every kept laying whose copper comes within 0.5 mm of the restored copper; up to three rounds.

| Board | vias before | vias after | length mm | polish time |
| --- | --- | --- | --- | --- |
| interf_u | 30 | 26 | 3207.0 to 3197.0 | 1.1 s |
| CM5 | 131 | 123 | 2017.7 to 2016.3 | 6.4 s |

It does not reach the bar: CM5's 8 detoured connections are not among the kept ones, because on the finished board later connections hold the room that their straight path needs; only laying those later connections again too (the truncation) frees it. Most kept layings were extra connections (CM5 109, 179 to 195), and a third of them cut the GND pour (PlaneSplit) and went back. Two faults found on the way: a reverted laying made the later kept layings, laid around its new copper, short against its old copper (fixed by the 0.5 mm rule above); per candidate the world must be rebuilt, a fresh world and a fresh field store gave the same result, so the tile store is sound. Laying a candidate again together with up to 6 later connections near its copper or its straight line (kept only when the group's vias, then length, drop): CM5 131 vias, interf_u 28, every kept group went back after a check. Code reverted, nothing committed.

## Wrap-up for 0.2.4 (orchestrator, 24 December: the mesh router replaces this search for whole-board runs)

Kept only what changes no board output and helps every field search, also a single connection: the search cache and the four-thread pool (both before 0560e1d877), the sealed-end proof (7832b30ee2), the widest flood's tie-break toward the goal and its bucket queue (part of b0092acef8, d1d2539c56), the box test before the courtyard polygon in `ViaBan::clear` and the removal of the stored widest result (part of b0092acef8). Taken out: lay-again-alone, the failure memory, the quiet first attempt (`field::Scope`) and the zone-fill memo switch in `route` (all from b0092acef8). "Setting sizes before the first move" is not on any branch: it is the request to the core lane in `~/kelvin-build/040/requests.md`, never written.

### Side by side, 0560e1d877 against d234acf442 (`~/024/kelvin-head` against `~/024/kelvin-T`, both runs of a board at once, boards in sequence, written without `--force`)

| Board | old s | new s | speed-up | peak MB old/new | routed, vias, length mm (both) |
| --- | --- | --- | --- | --- | --- |
| ecc83 | 1.16 | 1.19 | 1.0x | 64/68 | 14, 0, 170.3 |
| complex_hierarchy | 7.15 | 6.45 | 1.11x | 209/208 | 87, 0, 1249.3 |
| pic_programmer | 22.13 | 21.89 | 1.01x | 282/283 | 86, 4, 1779.8 |
| StickHub | 168.57 | 135.99 | 1.24x | 228/216 | 100, 33, 310.8 |
| multichannel | 151.72 | 133.80 | 1.13x | 494/471 | 149, 23, 1284.1 |
| interf_u | 313.16 | 257.21 | 1.22x | 396/366 | 137, 14, 3186.1 |
| coldfire | 526.94 | 218.23 | 2.41x | 1870/986 | 420, 182, 6268.3 |
| CM5 | 755.29 | 592.98 | 1.27x | 1093/1004 | 165, 78, 1480.0 |
| sum | 1946.1 | 1367.7 | 1.42x | | |

- Output: the boards that the save writes (ecc83, complex_hierarchy, pic_programmer) are byte-identical; on the other five, routed, vias, length, the open count and the DRC counts are equal, and the failure lists name the same connections with the same kinds. The reason text differs on 21 of 266 failures (StickHub 1, interf_u 7, coldfire 13): the point where the widest flood reports the neck moves by 0.05 to 0.14 mm to another point of the same width (the tie-break toward the goal), or the sealed proof widens the window before it gives up.
- Checks on d234acf442: `cargo check --workspace --all-targets` no errors and no warning in Kelvin's own crates; `comments`, `file-size`, `dup-fn`, `dead-pub`, `swallow`, `test-bar`, `words` 0 problems; `cargo te -- core::route core::pcb_route core::job` 241 passed, 0 failed, 19 ignored; `cargo test -p kelvin-ax autoroute` 5 passed. No new test.
- Merge: `git merge-tree` of d234acf442 into `040-router` (44464a067b) is clean. Into `040-router-core` it conflicts in `pcb_route_auto.rs`: the core lane's mesh path builds `Laid` with the `failures` field and keeps `mod relay`.

### Left

- pic_programmer's remaining time is checks and refills (core's files).
- The PNS size replay in `try_connection` (6.3 % of StickHub's samples) stays a request to the core lane.
- In the search: `allowed_on`'s five-probe tiles (Astra), a label per heading, sharing via answers between the efforts of one search (about 2 % of StickHub), and the widest flood after a sealed failure (about 0.3 s each, 133 on coldfire), which must keep its tie order to keep the output.
