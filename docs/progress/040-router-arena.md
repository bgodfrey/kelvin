# 040 router arena: the judge

Branch `040-router-arena`, box kelvin-c-4. Brief: `~/kelvin-build/briefs/040-router-arena.md`. Code: `xtask/src/router_bench/arena.rs` and `arena/`.

## How a run is judged

1. KiCad opens a copy of the original, fills its zones, saves and checks it. That is the "original" side.
2. The tracks, vias, teardrops and tuning patterns are cut out of KiCad's file as text; KiCad fills and checks again. That is the input. It is kept in `~/arena/prepared/<hash of board, project, rules, variant, KiCad version>`.
3. The router gets a copy of the input and writes a board. Wall time, CPU time and peak memory are those of its whole process, from start to exit.
4. Only the tracks and vias of the router's board are put on the judge's own copy of the input. A router cannot change pads, nets, zones, rules or severities.
5. KiCad fills and checks that board. Errors are compared by kind, severity and the ids of the items, not by count.
6. A board without a result scores 0, it does not drop out.

Severities: a copper fault that the project ignores is raised to KiCad's default. KiCad stops at 499 open connections and 199 errors of one kind: opens over the limit are counted again in parts of the board with fewer nets; a capped error kind is named in the notes.

`router-arena check-judge` runs the counterexamples below through KiCad.

## Review of the old bench (astra-plan-review.md, findings 1 to 7 and 20)

| Finding | Answer |
| --- | --- |
| 1 equal counts hide a new error | Taken. Errors match by identity. Counterexample in `check-judge`: 1 clearance error before, 1 after on other items, reported as 1 new |
| 2 completion 1.0 for 0 to 1 opens; `{}` is a clean report; cap of 499 | Taken. All three in `check-judge`: completion 0; `{}`, a report without its list of opens and a report about another file are refused; 600 opens are counted as 600 by KiCad in parts and by Kelvin's connectivity. Regrouped pads (`{A,B},{C}` to `{A},{B,C}`) count as a broken join |
| 3 lost `.kicad_dru`, cache by name, zones removed with rule areas | Taken. Rules travel with the board, the cache key is the content, no zone is ever removed except teardrops. Counterexample with a custom rule in `check-judge`. Freerouting gets the DSN, the `.kicad_dru`, the `.kicad_pro` and the `.kicad_pcb`, its documented way to read what a DSN lacks; class widths, clearances and vias below the board's minimums are raised to them |
| 4 cap of four threads behind the 16-core claim | Holds: `auto_job.rs` caps a route run at 4 threads. The arena pins a run to its cores and reports wall and CPU seconds; `--repeat-cores 1,4,16` compares the copper. No 16-core claim can be made before core lifts the cap |
| 5 time stops before refill and save | Taken. Time is the router's whole process, input file to saved board. Vias and length come from the judged file |
| 6 looks reward leaving nets out | Taken. `looks.rs`, `return_path.rs`, `pairs.rs`, `liberties.rs` replace the old scorer in the arena. Corners, jogs, planes and detours compare only nets that both closed, original beside result. Straight pieces are merged first (ten pieces score like one, in `check-judge`). Wanted pairs come from the original's copper (half of it side by side), so a dropped leg counts as an open pair with 0 coupling; skew is the longest pin-to-pin path with via depth and die length. The planes are frozen from the input; a track on a plane layer without another plane beside it counts as without a plane |
| 7 blind and sealed | Sealed: taken, see below. Blind pages: taken, `router-arena blind`: original, Freerouting and Kelvin in random order under numbers, one page a board, the key in a separate file. Signs of origin that are not copper (lock marks, teardrops) are taken off all three |
| 20 replay gate passes without the strict comparison | Taken. `xtask/src/pns/mod.rs`: the KiCad 10 replay also needs the strict comparison; 10 of 10 pass it |

## Faults found in the judge itself

- **KiCad's solder mask check does not repeat.** On one board eight checks gave 11, 11, 11, 11, 11, 12, 15 and 17 bridges: it names whichever track its threads meet first. The openings are the same each time, so a bridge counts once for each opening. Limit: a second bridge at an opening that was already bridged is not seen as new.
- **Two arena runs at once used the same cores** (Freerouting got 79 CPU seconds in 300 s). Each core is now reserved with a lock file in `~/arena/cores`.
- **KiCad names one clash for each track** unless it is asked for all, so an old clash of a locked track could look new when the track was cut elsewhere. The judge now runs with `--all-track-errors`; inputs were prepared again (`arena-2`).
- **A build during a run changed the judge under it.** Judge and router are now copied to `<out>/programs` for the run.
- **Blind pages told which was the original** (lock shadows and teardrops). Removed.
- **Freerouting did not get the zone rules of boards with named copper layers** (26 of the 54 prepared inputs; vme: "applied to 0 of 134 planes"): the DSN carries the user's layer names, as KiCad's does, and Freerouting looks for `F.Cu`. The arena exports with the standard names. Runs before this fix are thrown away.
- **Freerouting saw clashes between pads that KiCad accepts** (thor 339, cm5 40, tinytapeout 17), refused to escape those parts and lost time. Two causes. A DSN from KiCad has no drill sizes, so Freerouting takes 45 % of a pad's width as its hole, also for surface pads, and keeps the board's hole clearance round it; the arena now marks surface pads as undrilled with Freerouting's own `freerouting_drill_diameter`. And a DSN cannot carry a footprint's own clearance; the arena hands it over as a `.kicad_dru` rule (`memberOfFootprint`). After both: thor 0, cm5 0, tinytapeout 4, which are the 4 that KiCad reports too.
- **Our SES import lost the class drill.** A via with the class's own drill is saved with 0.3 mm. That gave Freerouting 5 false drill errors on sonde; the arena writes the class's drill. The product has the same fault: `kelvin do` with `board.import_specctra_session` on the demo pic saves `(size 1.6) (drill 0.3)` where class and session say 0.6. Reported in `requests.md`; the orchestrator fixed it on `024-tokens` (07c2135f7a).
- **More of KiCad's rules reach Freerouting** after its first whole run: KiCad's default minimums when the project names none (qa5102, qa22475 got tracks under 0.2 mm), the wide clearance of a drilled hole without copper (cm5, qa25101, qa5102: its keepout circle is made as wide), and drawn copper with a net (onair: handed over as an obstacle). New errors after that: cm5 34 to 4, qa5102 12 to 1, qa25101 4 to 1. What a DSN still cannot say: solder mask bridges, thermal spokes, track widths by layer (vme's rules), pairs and lengths.
- **A re-judge of a run without routed boards gave zeros.** It is refused now.
- **Two routers were compared on different nets.** `compare` now counts vias and length only on the nets that both runs closed.
- qa8909 had no Kelvin result because the command line could not answer the question about high voltage. `kelvin pcb autoroute` has `--confirm-hv` and `--not-hv`; the arena answers `--not-hv`, so both routers work by the project's rules.
- Design rules that Freerouting cannot read are listed in the record (`rules_unread`) and counted in the notes. It applies a clearance rule wherever it may match, so such a rule can only make it stricter.
- A coil drawn as tracks disappeared without a word. On qa22475 the human drew 5.7 m of track on `/A2_OUT`, `/B1_OUT` and `/G2_OUT`; each router joins the pads with about 7 mm, and KiCad finds nothing open. These nets also have zones, so the comparison by net left them out. The table now names a net whose drawn track is over 100 mm and over ten times the size of the box round its pads, when less than half of it is left (`shapes_lost`). A blind pack leaves such a board out, because the coil gives the human away. The board still counts as finished: no router is told what a coil is. Of the 40 boards of `core` and `open` with copper to compare, it is the only one (found with a wider search, less than a quarter of the length left).

## Board sets

`open` and `sealed` have 20 boards each, 4 to 8 layers, 40 different authors, found by `~/kelvin-build/040/arena/tools/`: `find_boards.py` (1,152 repositories, 691 boards), `fetch_boards.py` (254 fetched, 156 fit), `check_boards.py` (one per author, no copy of a KiCad demo, no two boards with 60 % equal footprints, KiCad's own check), `split_boards.py` (nothing open and at most 10 errors in the original; pairs of similar size, a coin decides). Addresses, commits and licences stand in `boards.json` of each set. Names of `sealed` stand only in `~/kelvin-build/040/arena/sealed/` and on box kelvin-c-4. Whether a person or a router drew an original is not known.

## Freerouting

2.6.0, the newest release, jar with SHA-256 `a2929fe3…` (checked at each run), Java 25, 4 cores, the same time limit as Kelvin. Settings tried on mixer and stickhub, 300 s, 2 cores that other runs shared:

| Settings | mixer open | stickhub open |
| --- | --- | --- |
| defaults | 2 | 5 |
| planes first | 0 | 5 |
| 40 passes without gain, patient optimizer | 2 | 2 |
| both | 2 | 0 |
| planes first, no limit on passes without gain | 1 | 1 |

These runs are older than the fixes of the export above. "Both" is the arena's setting for Freerouting; `-- ARGS` replaces it. The patient optimizer uses up the time limit, so Freerouting's wall time is not its time to route: the notes say after how many seconds it had the fewest open.

## State

Tables in `~/kelvin-build/040/arena/results/`. Limits: `core` 1200 s with 4 cores, `open` 900 s with 2 cores.

| Set | Run | Finished | Nothing open | Mean done | Open | New errors |
| --- | --- | --- | --- | --- | --- | --- |
| core (21) | Kelvin 44464a067b | 1 | 1 | 67.3 % | 7,222 | 8 |
| core (21) | Freerouting 2.6.0, best run of each board | 4 | 8 | 90.5 % | 4,303 | 271 |
| open (20) | Kelvin 44464a067b | 0 | 0 | 72.4 % | 3,290 | 0 |
| open (20) | Freerouting 2.6.0, best run of each board | 3 | 5 | 89.3 % | 1,804 | 391 |

- Kelvin on qa8909 with `--not-hv`: 79.0 %, 62 open.
- Kelvin 44464a067b lays the same copper on 1, 1, 4 and 16 cores on all four `loop` boards. More cores save little: mixer 35, 34, 25, 27 s; stickhub 68, 68, 66, 70 s.
- Freerouting without fan-out: thor 11.8 % (0.5 % with), royalblue 92.5 (90.4), qa22826 81.0 (81.6), vme 24.5 (46.6). The better run of each board counts.
- `router-arena` needs `KELVIN_ARENA`, the folder that holds boards, tools and runs.
- Merge: this branch goes clean into `main`, `040-router` and `040-router-core`. For `024-main` take `040-router-arena-024` (6472578df2), which has the conflicts resolved. Both also bring the router changes of `040-router` up to 44464a067b.
- Blind pack 1: `results/blind/core1/`, 8 boards; its key is in `~/kelvin-build/040/arena/keys/`.

Rehearsals of the new router (no commit is named for 0.2.4 yet), tables in `results/rehearsal-HASH/`:

| Commit | core finished | core done | open finished | open done | New errors, core and open |
| --- | --- | --- | --- | --- | --- |
| d33358375e | 15 of 21 | 95.0 % | 11 of 20 | 93.2 % | 4, 4 |
| 18b7013ac8 | 16 | 95.2 % | 11 | 93.7 % | 1, 0 |
| 28d644b556 | 17 | 99.3 % | 10 | 93.7 % | 13, 4 |

- zynq7035 ends without a board on all three: pair planning and wall building do not look at the clock. vme did on the first two.
- 28d644b556 lays the same copper on 1, 4 and 16 cores on twelve boards that stay far from their limit.

Next: judge the commit that the core lane names in `requests.md` on `core`, `open` and `loop`, then blind pack 2 from that run. The box has `~/arena/tools/judge.sh HASH` for the three runs; the binary must stand at `~/arena/routers/kelvin-HASH`. `sealed` belongs to the orchestrator.

Not checked: `xtask` on Windows.
