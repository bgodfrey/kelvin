# The router benchmark

`cargo xtask route-bench` runs Kelvin's autorouter on real boards from nothing, on chosen nets, on small fixture boards, and with a stop or a moved part. KiCad's own design rule check judges the result. Each row writes one JSON record per repeat.

## Running it

| Command | What it runs |
| --- | --- |
| `route-bench whole` | defaults to `small`. Pass `--set NAME` once per set. Choose from `small`, `medium`, `large`, `xl`, `stop` and `nudge` |
| `route-bench partial` | chosen nets on `vme-wren` and `jetson-agx-thor` |
| `route-bench synthetic` | the six fixture boards in `xtask/fixtures/router/` |
| `route-bench check --stage B --from RUN.jsonl` | marks every ledger row green, red or n/a |
| `route-bench record --stage B --from RUN.jsonl` | raises `last_green` for the rows that are green now |
| `route-bench contract > contract.jsonl` | exercises Pic, VME Byte0 and One-Air-Max through MCP. Run `route-bench check --stage B --from contract.jsonl` to score the replies and Stop latency. |
| `route-bench check-ledger --base REV` | fails when `router-targets.tsv` loosens a target against `REV` |
| `route-bench compare A.jsonl B.jsonl` | per row: completion, vias, length ratio, seconds, errors added |

Use `--stage A` to check or record stage A.

`compare` skips a row and its contribution to both totals if any two runs of that row have different input project hashes. A missing hash, as in the original baseline, prints a warning. Those numbers remain visible, but the report cannot establish that both runs started with identical files. Use the same stripped fixture for a controlled comparison.

Options of the three run commands: `--row NAME` (one row of the table in `xtask/src/router_bench/rows.rs`), `--board SUBSTRING`, `--repeat N`, `--timeout SECONDS`, `--args JSON` (merged over the row's router arguments), `--cancel-after S`, `--discard-after S`, `--determinism` (at least two fresh runs, compared), `--threads N` (with `--determinism`, the second run uses N threads), `--keep DIR` (keeps the routed and the designer's board), `--out-dir DIR`, `--no-kicad-drc`, `--require-release`.

Records go to `run.jsonl` and `summary.tsv` in the output folder (default: `router-bench` in the temporary folder). The runs need `KELVIN_REF`, `KICAD_CLI` and `KELVIN_KICAD_CONFIG`, as every `xtask` run does; `router-arena` also needs `KELVIN_ARENA`, a folder for its boards, prepared inputs and runs. A published number comes from an optimised build:

```
cargo run -q --profile perf --bin xtask -- route-bench whole --set small --set medium --repeat 3 --require-release
```

Each row runs in a child process. A run that passes its time limit is cancelled, and 60 seconds later it is abandoned and recorded with `timeout: true`.

## Running the suite

Run the full suite at baseline, stage A sign-off and stage B sign-off. Between these runs, each lane measures only the rows its package claims. A regression found at a sign-off is traced with `route-bench compare` between the kept records.

| Run | Who and when | Machine and build | Command shape | It decides |
| --- | --- | --- | --- | --- |
| Baseline | the lead, once at the start | the Windows PC, `perf` build, clean tree | `whole` on small and medium with `--repeat 3`, large with `--repeat 1`, `xl` once in the background | the "today" column every later column is read against |
| Lane run | the lane, before it reports its package done | the PC seat (`seat-router`); debug build for tests, release only for timing rows the package names, and those are indicative | `cargo test -p xtask router_`; `whole`, `partial` or `synthetic` restricted with `--row` or `--board` to the claimed rows; `--determinism` where the package names it | no red claimed row that was green, determinism of `ecc83` and `sonde`, the package's unit tests |
| Sign-off run | the orchestrator, once per stage on the stage's last merge, with the owner for the human part | the authoritative machine (below), `perf` build, clean tree, quiet machine, `--require-release` | all sets including `large` and `xl`, `--repeat 3`, cross-machine determinism, `router-arena` on `core` and `open` with both routers, `router-arena blind`, then human judgement | the whole ledger for the stage, the head-to-head table, the blind review |

Each row has a 900 s time limit. The `xl` rows have 3,600 s. A timed-out row can still have a checked partial result. An absent `kicad.open_after` means there is no measured completion.

### Which machine

Correctness facts (completion by KiCad's count, new DRC codes, determinism, existing copper, intent scores, contract byte sizes, synthetic rows) are the same on any machine, so the lane run decides them. Speed rows (`seconds`, `lay_ms_per_conn`, `first_copper_s`, engine and MCP Stop latency, window p95, repair time) count only from a quiet machine: a speed row blocks a sign-off only when its quiet median is over the target by more than 15 %. `check` itself stays strict at the bound and prints a speed row from a loaded record as `indicative`, never red. Published numbers (release notes, the stage table) come from the one authoritative machine, the Windows PC with the `perf` build; the Mac numbers taken earlier are the "today" column, re-measured on the PC at the first sign-off so that every column shares a machine. Cross-machine determinism is part of the sign-off run: the same row on both machines must give the same `file_sha256`, because the router is single-threaded and deterministic by design.

### The quiet machine

On the Mac: `echo benchmark > ~/kelvin-build/slots-paused`, wait until `ls ~/kelvin-build/slots` is empty, run, then `rm ~/kelvin-build/slots-paused`. On the PC: no other stream's `cargo` or `kicad-cli` process may be running beside the run (check the process list before starting, and start no seat build while it runs). Every record says so in its `identity`: `quiet` is true only when no lane slot is in use and the one-minute load average is below the CPU count, with `load_average_1m` and `slots_in_use` beside it. On Windows the load average is not available to the harness and reads `0`, so there the slot count and the operator's process check carry the fact. A record with no `quiet` field (taken before it existed) counts as loaded, so its speed rows are indicative.

### What blocks a sign-off

A stage does not sign off while any of these holds in its sign-off run:

1. A ledger row with a `last_green` at this stage or an earlier one is red (`check --close` fails, and an unmeasured stage row or a speed row measured on a loaded machine fails with it).
2. `drc_new > 0` on any row: a KiCad DRC code the stripped baseline did not have.
3. Two runs of `ecc83`, `sonde` or `pic_programmer` differ in `result_hash` or file bytes.
4. `existing_changed > 0` on a run with default arguments, or on a run with keeps.
5. `overclaim > 0`: the router says complete and KiCad still counts a connection open.
6. `intent.false_hard > 0` on any labelled board.
7. A contract byte cap is exceeded, or a schema test fails.
8. A speed row is red on a quiet machine by the 15 % rule above.
9. The ledger loosened since the last signed-off revision: `route-bench check-ledger --base REV` exits non-zero. A tightening, a new row, or a `last_green` raise by `record` passes.
10. `cargo check --workspace --all-targets`, the xtask checks, or a failing test.

These do not block: a row marked stage C, a row of a package that is not yet merged, a head-to-head result (nightly, report only), and the review pack outside the human gate at sign-off.

### Sign-off conditions

Stage A (correct, fast, measured): the stage A rows of the ledger are green; every existing row no worse than today; `ecc83` 100 % in 0.3 s or less; `sonde` at least 96 % in 1.0 s or less with a byte-identical rerun; `StickHub` partial walk at least 3 times faster (20 s or less); `vme.byte0` at least 6 of 9 in 10 s or less; `jetson` 12 nets in 2 s or less; `vme` and `thor` `lay_ms_per_conn` at most 5; cancel at most 200 ms on every row; 0 self-crossings; first copper at most 3 s. MAY claim: a deterministic native router, faster partial routing, `.kicad_dru` area rules honoured, instant cancel with a clean checkpoint. MUST NOT claim: whole-board 4-layer or larger, automatic circuit intent, BGA escape, matched pairs, or a keepable whole-board layout.

Stage B (intent, planes, trust, clean 2-layer): stage A holds and the stage B rows are green, including the quality rows of `T1` (100 % in 5 s or less, 0 DRC, `acute_junctions` 0, bend and courtyard-diagonal values within 1.25 times the designer, `dfm_margin_median` at least 1.35, `via_in_pad` 0, `tombstone_new` 0), `synth_hv_creepage` with 0 errors, plane rows (`zone_pads_unconnected` 0 on `sonde` and `StickHub`), local repair in 2 s or less with 95 % untouched on `pic_programmer` and `sonde`, intent labels at 0.95 precision and recall on the held-out split with `false_hard` 0 (or the report says "labels unreviewed"), the contract rows, and partial rows green with no new DRC code. The stage B review pack passes by its rule. MAY claim: the schematic and board intent engine, zones staying filled, high-voltage spacing, non-destructive trust with keep and local repair, keepable small and medium 2-layer boards, partial routing on any board. MUST NOT claim: whole-board dense 2-layer (`StickHub`, `multichannel_mixer`), whole-board 4-layer to 12-layer, BGA escape, matched high-speed pairs or DDR4.

Stage C is a later version: all rows, the eight-board blind gate, and the Freerouting head to head. It is not part of this release.

### Merge-time order of the router packages

R1-S2a, then R0a, R0b (R0 lands before R1's engine packages), R1-S2b, R1-S2c, R1-S1d, R1-S1a, R1-S1b, R1-S1c, R1-S3a, R1-S3b, R1-S3c, R1-X1, R1-S2d; stage A sign-off; R0e, R0c, R1-S4a, R1-S4b, R1-S5a, R1-S5b, R1-S9a, R1-S9b, R1-S10a, R1-S10b, R1-S10c, R1-S11a, R1-S11b; stage B sign-off. Packages with no file in common may run in parallel lanes (R1-S1d with R1-S2b; R1-S4b with R1-S5a after R1-S4a; R1-S9a with R1-S10a).

## A whole-board run

1. The designer's board is checked once with `kicad-cli pcb drc --refill-zones` and the report is kept.
2. Every track, arc and via is deleted, the zones are filled again, and KiCad counts the open connections: `open_before`.
3. The router runs on the app's own path: `Engine::autoroute_input`, then `AutorouteInput::run` on a worker thread with the app's stack size, then `board.merge_autorouted` and a zone fill.
4. KiCad checks the result: `open_after` and the new violations.

A partial run deletes only the tracks and vias of its nets. A nudge run moves one footprint by 2 mm first and then routes the whole board again; it records the "today" repair value until local repair exists.

## What a record holds

| Field | Meaning |
| --- | --- |
| `identity` | schema, row, board, set, commit, `dirty`, build (`optimised` or `debug`), machine (OS, architecture, CPUs, RAM; no names), `quiet` with `load_average_1m` and `slots_in_use`, `kicad-cli` version, router arguments, repeat |
| `input` | board counts; the designer's tracks, vias, length and KiCad DRC counts; `open_before` (KiCad); `connections` (Kelvin, with skipped ones) |
| `kelvin` | the router's own report, as it is |
| `failures_by_reason` | failure texts with numbers, pads and net names replaced, counted |
| `kicad` | `open_after`; errors and warnings by type; `added_vs_designer`; `errors_added` (sum of increases in error counts by type over the stripped board), `drc_new` (same calculation with errors and warnings combined) |
| `completion` | `1 - open_after / open_before`, KiCad's counts; 1 when nothing was open |
| `completion_kelvin` | `routed / connections`, the router's claim |
| `overclaim`, `underclaim` | the router's `routed` minus what KiCad saw close; a run with `overclaim` over 0 fails every ledger row |
| `vias`, `length` | placed and designer vias; routed length against the designer's and against the straight-line floor |
| `worst_net_ratio` | the longest net against the designer's, among nets that KiCad sees complete |
| `time` | seconds of the router call, search time (field stamp and search), check time (the rest of the call except laying), per connection, peak live bytes of the call, bytes allocated, laying time per laid connection |
| `first_copper_s` | time to the first connection that the router reports done |
| `repeat` | `result_hash` (geometry), `file_sha256` (the saved board), `deterministic`, `threads_equal` |
| `stop` | after `--cancel-after`: the latency until the router returned, whether copper was kept, KiCad's new violations in it; after `--discard-after`: the latency |
| `existing` | kept copper that changed during the run |
| `nudge` | repair seconds and the share of copper on unrelated nets that changed |
| `timeout`, `error` | why a run has no result |

## The ledger and the stages

`xtask/checks/router-targets.tsv` holds one line per row and metric: today's value, the stage A and stage B targets, the designer's value, the last green value with its machine, and `stage_c` targets that nothing checks. `check --stage B` uses the stage B value, or the stage A value where B has none. It fails when a row with a `last_green` is red, when any row is overclaimed, and, with `--close`, when any row of the stage is red or not measured. `record` only ratchets forward. A speed row (`seconds`, `lay_ms_per_conn`, `first_copper_s`, `cancel_latency_ms`, `repair_s`) measured on a loaded machine is printed as `indicative` and is never red, but `--close` fails on it; a record without a `quiet` field counts as loaded. `route-bench check-ledger --base REV` prints every changed target, stage, `op` and removed row against `REV`, and exits non-zero when a bound moved the easy way, a row moved from `stage_b` to `stage_c`, a row was removed, or a `last_green` fell. A tightening, a new row, and a `last_green` raise pass.

## Compare the records

The [baseline](../release/router-bench-baseline.jsonl) contains 39 records from the Windows x86-64 test PC with 32 logical CPUs, 64 GB of RAM and KiCad 10.0.8. The optimised build used `bc401fa48` for the whole-board, stop and nudge rows and `f465bd633` for the three partial rows. Other builds shared the PC, so use these times only for diagnosis.

Keep the stage B sign-off as `docs/release/router-bench-0.2.0.jsonl`. Compare it with the baseline from the repository root.

```sh
cargo xtask route-bench compare docs/release/router-bench-baseline.jsonl docs/release/router-bench-0.2.0.jsonl
```

The comparison groups records by `identity.row`. Check the input scope and arguments before comparing medians. Use `check` to enforce targets. The comparison only prints differences. For a Freerouting comparison, export the same stripped board as DSN, import the routed SES into a copy, refill zones and run the same KiCad checks. Keep the two routers’ records separate.

## Which numbers count

Numbers from a debug build, a dirty tree or a run with `overclaim` are not published. Times are only meaningful from a quiet machine (`identity.quiet`); `check` prints the speed rows of a loaded record as `indicative`, never red. Check `identity.machine` before publishing figures from the Windows PC `perf` build.
