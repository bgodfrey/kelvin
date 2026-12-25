# 023-test-speed

Goal: engine and app suites in the least wall time and CPU with the same faults caught. Seats: `seat-app5`, `seat-ax`.

## Measured (PC, 2026-12-23)

- App suite alone: 1,528 tests, 2,144 s user + 354 s kernel CPU. Wall 290 s at 32 threads (50 % other load), 383 s at 12 threads (100 % other load). CPU is the same, so the "summed test time" (8,173 s against 4,332 s) is mostly waiting, not work.
- Mac profile of the app suite (M4 Pro, 1,570 CPU-s): welcome-screen plate drawing 14 %, stock footprint library load 7 %, board painting 16 %.
- Alone on the PC: `closing_the_window_during_the_tour...` 31 s, `forty_calls...` 10 s (136 s in the full suite).

## `full-round`

`PC_SEAT=<seat> ~/kelvin-build/full-round <worktree>`: one `cargo build --workspace --bins --tests`, all 46 test programs side by side (`kelvin-plugins` alone at the end), then 12 source checks and `network-check` from the built `xtask`. Each program gets the environment and folder that `cargo test` gives it. It fails when a test fails or a program reports fewer tests than it lists.

| Round (seat-app5) | Build | List programs | Tests | Total | PC load |
| --- | --- | --- | --- | --- | --- |
| 1 | 553 s | 90 s | 795 s | 1,822 s, of it `agent-text` 330 s in a second engine build | other lanes building, not recorded |
| 2 | 813 s | 39 s | 679 s | 1,597 s | 99 % with other lanes and my own timing run |

Round 2 had one broken engine test and one broken app test: both failed by name (engine 3,387 passed + 1 failed + 174 ignored = 3,562; app 1,527 + 1 + 94 = 1,622), rc 1. `agent-text` with the built binary: 3 s.

## Engine test build

Cold, engine crate only, seat-ax, load 68 % falling to 41 %: `rustc` 451 s, of it type check 84 s, borrow check 111 s, collection 84 s, linking 8 s. Linker and debuginfo settings were not tried: front end time grows with the amount of code.

## Done

- `build-guard.py` on the PC (not in the repository) deleted the `kelvin-launcher` library in the middle of a build once it was 3 hours old, which gave `extern location for kelvin_launcher ... does not exist`. It now keeps those files (copy: `build-guard.py.bak-023-launcher`). Proof on a fake build folder: old script removes them, new one keeps them and still removes an old engine file.
- App tests: waits sleep instead of spinning (effect not measured alone).
- Welcome picture drawn once per test process (test build only); was 14 % of the app suite's CPU.
- Close-during-tour test: 3 cases, not 9. Alone 31 s before, 9.6 s after. Fails with `tour_give_up` removed.
- `kelvin-render` at opt-level 2 in the dev profile: 40 board and layout tests 195 and 201 CPU-s before, 173 and 172 after; rebuild after a render edit 53 s both ways; the switch itself rebuilds render once (226 s). An edit loop after an engine edit was not timed.

## Not done

- Stock footprint library once per process: about 96 CPU-s in the 12 engine library tests, and the app tests could only get it through a new engine feature that every lane would compile twice.
- `picking_in_the_chooser...` and the plugin `resolve_*` pair: branch 023-test-cull deletes them.

## Found, not mine

- `xtask kicad-cli-check` fails on `tools/ax/attach-small/harness.py:23`; `xtask words` reports 4 problems (`rescue.rs:100`, `first_run/scenes.rs:200`, `attach/show_scenes.rs:42`, `viewer3d/look_bar.rs:17`). Both on this branch base (main `8eac33951e`).

## Round 2 (cloud boxes)

`affected` (`~/kelvin-build/affected.py`, outside the repo) picks the tests a change can break. On 8 past fix commits it picked the guarding test 8 of 8 times after two rules were added for the first 2 misses, and 5 of 5 on a holdout. It runs on the PC; it does not run on a box yet.

### A. Full round in less wall time

Scripts in `~/kelvin-build/box/next/`: `full-round.py --shard K/N` runs the tests whose name hashes to K in every program, `--prove` fails unless the shards together ran each listed test exactly once, `box-full <worktree> [box ...]` runs one shard per box. Source checks run on shard 0.

| Round | Boxes | Wall |
| --- | --- | --- |
| Present `box-full` (orchestrator, warm) | 3 | 190 s |
| One box | 1 | 583 s, 212 s of it tests |
| New `box-full`, warm | 2 | 154 s, proof: 5193 tests ran exactly once |

Per box in the 154 s run: build 17 s, tests 105 and 88 s. Programs inside a shard are bounded by the engine (82 s on 10 threads) and the app main program (65 s on 12), which run side by side. 3 boxes were not tried: only kelvin-lane-1 and -3 were mine.

One box builds, others copy: not worth it. The 46 programs and `kelvin`, `xtask` are 9.9 GB, 1.8 GB packed; packing took 11 s and writing to the shared volume 18 s, against a 17 s warm build. It would win only against a cold build (218 to 347 s).

The app main program takes 107 and 152 s alone on a box on this branch against 185 and 213 s on `8eac33951e`, with the same four tests failing on both (merged since).

### B. Build after a one-line engine edit (16-core box)

| Edit | `cargo test -p kelvin-engine --lib --no-run` |
| --- | --- |
| Line changed in place | 31 to 33 s |
| Line added near the top of a file | 58 s |
| Function added at the end | 32 s |
| Line added, no debuginfo | 59 s |

The 26 s extra of an added line is not debuginfo. Likely cause, not measured: every panic and `assert!` stores its line number, so each codegen unit with code below the line is built again. With `-Ztime-passes` on that case: 66 s, of which codegen 35 s. `cargo build --workspace --bins --tests` after an added line: 70 s; the app programs start only when the engine library's codegen ends at 42 s. The engine split (C) is the fix that would change these numbers.

### D. Slowest tests that survive the cull (box, after the merge of 023-gate)

4927 tests ran, 1577 s summed at 4 threads; the 30 slowest hold 516 s. Top by CPU, each alone:

| CPU s | Wall s | Test |
| --- | --- | --- |
| 124.5 | 32.5 | `board_only_tests::no_query_or_command_panics_on_a_project_without_a_board_issue_17` |
| 82.3 | 38.6 | the same for a project without a schematic, issue 9 |
| 63.2 | 22.4 | `pcb_route_verify::window::tests::a_window_check_equals_the_full_check_inside_the_window` |
| 52.1 | 43.2 | `pcb_route_field::tests::a_cached_tile_equals_a_fresh_tile_after_any_sequence_of_commits_rips_and_resets` |
| 44.7 | 39.6 | `pcb_teardrops_property_tests::the_t_junction_fillets_after_random_edit_sequences_are_the_bytes_of_a_full_rebuild` |
| 41.4 | 25.5 | `menu_reach_tests::board_only::no_view_split_search_or_action_panics_on_a_project_without_a_schematic_issue_9` |

The two panic sweeps call every query and command with three argument sets. Their time is in a few commands: without a board, `symbol.convert_legacy_footprints` 8.4 s, `symbol.auto_assign_footprints` 5.7 s, `footprint.assignments` 4.2 s of 28.7 s (all read the stock libraries); without a schematic, `board.xray_widen` 7.0 s, `library.search` 4.8 s, `board.export_vrml` 4.5 s of 27.1 s. The next four are sequence or property tests whose cost is the number of cases. None was shrunk: fewer commands or fewer cases would catch less.

### The two flakes seen on the box, located and fixed

Stack overflow abort: `dag_tests::an_inner_pool_thread_has_room_for_the_fills_of_every_zone_thread_nested_on_it`. A worker of the zone fill inner pool that waits in a join runs the next install on its own stack, so installs nest up to one per zone thread. The test asked for 128 levels of a 384 KB array, which a debug build holds twice, on a 16 MB stack; it passed only while the nesting stayed under about 21. It failed 24 of 150 runs alone on an idle box. Now 32 zone threads and 192 KB: 0 of 400 at 16 MB over 8 to 64 rayon threads, 378 of 400 abort when the pool stack is 2 MB. A user's board cannot reach this: nesting is bounded by the zone thread count (the core count), and the old 2 MB stack held about 85 real zone fills, so 16 MB holds several hundred.

Updater crash test: `tidy` closed a version's lock file without unlocking it. A child process in mid-spawn holds a copy of the file until it starts, so the lock stayed held and the next claim in the same or the next cleanup said the version was running. In the field the folder is removed at the next start. With children spawned beside it the test failed 30 of 30; with `Claim` unlocking on drop, 0 of 90. The download slot had the same fault and `a_kill_at_each_step_of_a_download_and_unpack_...` showed it once in 32 rounds: stressed, 30 of 30 failed with "another copy of Kelvin is downloading an update", 0 of 30 with `journal::Held`, which both locks use now. After both fixes 32 rounds of the engine shards had no overflow; the one failure in them was that download test, before its fix.

`update::` 106 tests and the launcher's 27 passed on Linux, and `dup-fn`, `swallow`, `dead-pub`, `comments` and `file-size` pass. The TLC tiers and the Windows run of `verify-update-launch` were not run: no step, lock or file of the model changed.

## C. Splitting the engine crate (study, no code)

Counted from `crate::` references in non-test files. 502,000 of 553,000 code lines are one cycle of 34 folders: `core` 112k, `pcb` 103k, `import` 74k, `sch` 35k, `router` 27k, `sim` 21k, `ax` 15k and 27 smaller ones. So there is no large leaf to lift out today.

| Can leave now | Lines with tests | Note |
| --- | --- | --- |
| `geom` | 40k | No engine dependency; used by 22 folders |
| `zint` | 4k | No engine dependency |
| `sexpr.rs` | 1k | One file |

These three are 45k lines that rarely change, so an edit elsewhere would save their compile: about 7 %.

The guess `fonts`, `plot` and `import` needs cuts first. `font` depends only on `text_eval` (1 reference), which pulls in `libeval` and `plot`. `plot` depends on `sch` (10) and `font` (20). `import` (76k) is the best large cut: it needs `pcb` and `sch`, and only about 24 references into `core`; back into it are about 50, most from `core`.

The split that pays is at the top, not the bottom: `core` + `ax` (169k lines with tests) as their own crate above `pcb`, `sch` and the rest. An edit in `core` would compile that crate and its tests, not 630k lines twice. It needs about 60 references from below into `core` moved down (`import` 24, `pcb` 8, `vcs` 8, `fab` 5, `router` 5, `sim` 3, `project` 2, `parts` 2). Estimate by line share from the 451 s cold `rustc` run: about 120 s for the `core` test program after a cold change, against 451 s now. The estimate assumes compile time grows with lines; it was not measured.
