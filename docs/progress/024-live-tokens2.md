# 024-live-tokens2: live editing, second hillclimb

Branch `024-live-tokens2` from `024-tokens` (d30cf3cae8), box `kelvin-perf`. Brief `~/kelvin-build/briefs/024-live-tokens2.md`.
Harness `~/kelvin-build/024/live/`: `live.py` (now logs and checks every step of the person), `preflight.py`,
`install-perf.sh`, practice sets `tasks2/` and `tasks3/`, sealed sets `sealed/`. Builds on the box in
`~/tok/bin`: `l2-7` (this branch), `r023` (0.2.3 plus the bench host's person module, from a detached
worktree that is removed).

## Numbers (sonnet-5-6 medium; tokens are the total of all runs unless a line says mean)

### Round 1: practice

`tasks2` (meanwhile-values, sheet-caps, series-pin), 3 runs each:

| Build | Attached | Without the app |
| --- | --- | --- |
| head at start (d30cf3cae8 plus the bench host fix) | 9/9, 708k | 9/9, 1,261k |
| d0cf10de9c | 9/9, 497k | |

`tasks3` (undo-follow, sheet-fields, swap-pins), d0cf10de9c, 3 runs each, mean per run attached / without:
sheet-fields 37k / 35k, swap-pins 36k / 34k, undo-follow 70k / 33k, all 3/3.

### Round 2: sealed set A, first look (the only unseen numbers)

Build 9c3d2c3e4d, 2 runs per task, every step of the person logged on both builds. 0.2.3 ran in the
bridged host (`~/kelvin-build/024/live/r023-bridge.patch`: this branch's `benchmark.rs` and
`benchmark/person.rs` on 0.2.3). Mean tokens per run:

| Task | Attached, new | Attached, 0.2.3 | Without the app, new |
| --- | --- | --- | --- |
| greenhouse-rule | 2/2 214k | 2/2 229k | 2/2 233k |
| harbour-label | 2/2 39k | 2/2 135k | 2/2 46k |
| lift-door-block | 2/2 96k | 2/2 336k | 2/2 53k |
| orchestra-sections | 2/2 101k | 2/2 323k | 2/2 69k |
| snow-plough-nudges | 2/2 218k | 2/2 408k | 2/2 120k |
| all 10 runs | 10/10, 1,334k | 10/10, 2,862k | 10/10, 1,040k |

### Round 3: set A after the fixes (seen, not a first look)

Attached: 10/10, mean per run harbour 43k, lift-door 52k, orchestra 46k, snow-plough 63k (build with
024-tokens merged), greenhouse 104k (with the rules-save fix). Without the app, same build: 10/10,
harbour 59k, lift-door 48k, orchestra 67k, snow-plough 48k, greenhouse 99k. Sums of the means: 308k
attached, 320k without.

New practice set `tasks4` (cap-here, supply-width, label-here), 3 runs each, mean attached / without:
cap-here 348k / 184k, supply-width 57k / 57k, label-here 82k / 68k; 9/9 both.

Regression on 1ae2cdfe92: `tasks4` 9/9 (cap-here 310k, supply-width 57k, label-here 86k), `tasks2`
9/9 (meanwhile 40k, series-pin 105k, sheet-caps 50k). The later merges of 024-tokens were not run
with agents.

Against the aim: no failed run since the task fix of undo-follow; an attached task is level with the
same task without the app on set A, not below it; pointing tasks cost 0.7 of the plain run on set A
(harbour, orchestra), not the half asked for.

## What changed

- A run that goes stale because the person changed something else is run again once by `kelvin mcp`
  (`UNTOUCHED` mark; only when no item of the person's is in the run, never with `if_revision`).
- A reroute after a move or footprint swap deletes the copper it newly leaves dangling.
- One `here:` line per reply (the newest); unused pins left out; a schematic-only value change of the
  person is named.
- Attached instructions: no `open` call before `do`; a plain change on "this" goes on
  `kelvin.selection()` in the first script; "this sheet" with nothing selected is read from `here:`.
- Pours the person's moves left stale are refilled with the agent's edit when that edit damages a pour.
  An edit that damages none leaves every fill as it was; the reply says `old_fills` and the save is not held.
- A DRC rule over KiCad's error limit is compared in full before a save (`check` with `every`), so no
  `accept:["capped"]`.
- A rules-only save works with the person's schematic edit unsaved (the board has to be unchanged).
- A failed `kelvin.build` keeps its spec attached (`retry_build`); the `deliver` refusal names
  `kelvin.export.fab`.
- `kelvin.drc({parts})` and `kelvin.erc({parts})`; the reply shape is in the tool text.
- Bench host: a step of the person waits while an agent script holds the design, is logged, and an
  unknown kind of step is refused.

## Attached against plain (sweep.py, on the build before the last merges)

Refused attached, with the reason: `deliver` (fab files come from saved files; `kelvin.export.fab`
works on the open design), `kelvin.import` (writes a new project at once, nothing to review), opening
another project (the app holds the design). `setup` with unsaved edits applies attached and is refused
plain. Undo replies say more attached.

## Found, not changed here

- **`kelvin.build` renames a net.** `nets:{"/pic_sockets/VCC_PIC":["C8.1","U1.8"]}` on `pic_programmer`
  with `sheet:"pic_sockets"` turns that net (58 tracks, 11 pads) into `VCC_PIC`. All 3 attached runs
  of cap-here hit it on 1ae2cdfe92 and spent most of their tokens undoing it; this is the 310k. Task in
  `~/kelvin-build/024/live/tasks4/cap-here`, transcripts in `runs/l2-7-t4`.
- The app refuses a person's edit while an agent script runs ("a plugin run is in progress"). The
  person is told, the edit is not queued.
- `kelvin.build` replies do not state the connections of the new part, so agents check with a further call.
- `kelvin.rules` has no `severity`; an agent that wanted a warning wrote the `.kicad_dru` text by hand.

## Gates (head dcf905f115)

`cargo test -p kelvin-ax -p kelvin-plugins -p kelvin-cli`: pass. `cargo test -p kelvin-app`: 509 passed,
48 ignored (on 1ae2cdfe92 plus the next merge). `xtask` comments, dead-pub, dup-fn, swallow: 0 problems
(run one merge earlier); file-size, test-bar: 0 problems. `cargo check --workspace --all-targets`: no errors.

## Left

- Only sealed set A existed, so rounds 1 and 3 have no unseen numbers.
- No test added: the refill limit, the full rule comparison and the attached rules save are covered by
  no test.
- On `kelvin-perf` the disk was full at the first build; `~/target/perf/incremental` (19 GB compile cache
  of an earlier lane's build) was deleted.
- A first sealed run started before the logging harness was stopped; its output was not read and was deleted.
