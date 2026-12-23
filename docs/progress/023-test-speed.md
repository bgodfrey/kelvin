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

## Left (round 2)

A. `affected`: run only what a change can break. B. Build time (jobs, warm round, fewer test programs). C. Engine crate split study. D. Slowest surviving tests.
