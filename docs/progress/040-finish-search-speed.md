# VME search time, 27 December

Base `4a959bf44c73fcac7bc40416eff05ba0c4cd65b6`. The [earlier search change](040-finish-search.md) already skips forbidden turns and uses direct offsets within a tile. The two and four core VME runs stop at different checkpoints. Compare the same requests before drawing conclusions about speed.

## Replay on kelvin-c-1

Use `~/kelvin-build/box-sh kelvin-c-1 --peek`. Scratch files live in `/tmp/search-speed040`. The lead applies `sed -i -f /tmp/search-speed040/hook.sed crates/engine/src/core/pcb_route_mesh/search.rs` in a disposable source tree and sets `CAP040=1` on VME. The hook records up to twelve successful requests of at least 50,000 expansions under `/dev/shm/search-speed040`. Each file holds the window and two extra cells on each side for the crowd check, rounded out to tiles. The hook skips requests over 24 MB.

In scratch, `bash build b0` builds the replay with rustc 1.99.1 on CPU 14. It uses the original three modules with the Job import adjusted, the lattice addressing functions and the recorded answers to the landing and via checks. Cancellation stays off. The first replay warms storage. Every replay checks the entire returned path and forward expansion count against the capture. Linux thread CPU time covers only Scratch::find. The callback costs differ from production.

## Experiments

The first scratch hook failed to compile because a macro expanded to statements in expression position. The corrected hook compiled. The first one-way sweep borrowed the sheet twice. Passing the scan direction explicitly fixed it. On CPU 14, `./diff` and `./diff2` each compared every cell with the original on 40,960 generated sheets of widths and heights 1 through 64. Both the one-way horizontal pass and its version with separate edge handling matched.

## Result

`8267a6eff66228b0801cab187e46d5b18b209779` cut CPU time by 16.3% on the twelve captured VME searches with 16 codegen units. All 2,474 returned nodes and 860,407 forward expansions per pass matched. The lead's `tally` run produced the captures. All twelve have twelve layers, zero lone penalty, no mate penalty and no doors. Replay keeps the recorded door order if present.

The distance field has no obstacles. A cheapest path takes as many diagonal steps as possible, then straight steps. Horizontal travel to the right can precede any upward steps or follow downward steps in the forward pass. Travel to the left can follow downward steps or accompany upward steps in the reverse pass. Each row therefore needs only one horizontal scan per pass. The two ends use separate checks so the middle has no edge branches. The final version matched every cell on the 40,960 sheets (`./diff3`).

A via landing only needs to know whether the wide or narrow track is legal. Neither crowd nor history changes that answer. The goal exception and layer mask still run first. Heap removal now calls a separate refill function with the original redistribution loop and tie order.

In `/tmp/search-speed040`, `bash prepare` applies `work.patch` to scratch copies and adjusts imports and door iteration for replay. Run `bash compare b0 final` to compare the ordered push requests, popped keys and nodes, backward settlements and forward expansions with costs and incoming directions. Both streams hashed to `6cd579eae702ad9a8b5cd5fdf800bc60aa7636eae556d4e8b87c35f4992d0904`. The capture manifest from `sha256sum /dev/shm/search-speed040/* | sha256sum` was `d1c72936becbe633bd346159e18797ac91aaa36f5f366237b6e7620225a5ba81`.

For 16 codegen units run `taskset -c 14 python3 variants.py && bash build16 old16 && taskset -c 14 python3 variants.py final && bash build16 new16`. With `REPS=12 bash bench new16 old16 old16 new16`, thread CPU seconds were 0.904503, 1.061621, 1.106893 and 0.910190. One codegen unit (`bash build`) saved 17.0% over ten repeats in base-first order and 18.8% over twelve in candidate-first order.

With eight repeats and one codegen unit, the full change took 0.618 and 0.609 s. Removing the heap change took 0.669 s, removing the distance change took 0.649 s and removing the via check took 0.630 s. Base took 0.719 and 0.693 s. Swapping buckets of equal keys gave 0.361 s against 0.363 and 0.371 s over four repeats. Rejecting neighbors by current cost before computing the turn took 0.377 s. Neither experiment stayed.

No new tests. The standalone build used no Cargo. Whole-board CPU, final copper, KiCad findings and the two and four core deadlines still need a production run.
