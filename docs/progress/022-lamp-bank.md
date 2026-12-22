# 022-lamp-bank

Brief: `~/kelvin-build/briefs/022-lamp-bank.md`. Branch `022-lamp-bank` from main at 870e120985. PC seat `seat-router`. Evidence: `~/kelvin-build/022/lamp-bank/`.

## Failure

`tests_build::the_four_lamp_bank_routes_without_a_board_wide_detour_or_moving_an_existing_design` routed 158.5 mm and 4 vias on main; the test wants under 100 mm and under 5 vias. Reproduced on main (`run0-main.log`).

## Bisect (first-parent merges of main, one test per step, seat-router)

| Commit | Result |
| --- | --- |
| 06e8c61730 Merge 022-converge-stage1 | pass (`run1-converge.log`) |
| 35e6439b3e (parent of the next) | pass, 4.78 s (`run3-libs-parent.log`) |
| 84475366b7 Merge 022-drc-oracle-libs | fail, 158.5 mm (`run2-libs.log`) |
| 870e120985 main | fail, 158.5 mm (`run0-main.log`) |

Culprit: 84475366b7 (`crates/engine/src/library/tables.rs:92`, `configured_rows` passes `None` for the stock folder; the lookup that then finds no row is `crates/engine/src/pcb/drc/library_parity.rs:73`). The patch-and-lock, converge-stage1 and scene-narrow merges are not involved.

## Cause

1. 84475366b7 made DRC and ERC read library tables as `kicad-cli` does: only the settings folder's table, no fallback to the stock template. That is correct (it restored `drc-compare` 301 equal). A settings folder without an `fp-lib-table` (the PC seats; a clean CI; a headless user who never ran the first-run wizard) now gives one `lib_footprint_issues` warning per footprint: "The current configuration does not include the footprint library 'LED_SMD'".
2. `kelvin.build` with `finish` tries a shorter placement of free R/C/L/D parts (`shorter`, `connectedMoves`) and keeps it only when the trial passes a clean DRC: `crates/plugins/src/build.js:1721` (line 1718 before the fix) `if (drc.errors || drc.warnings || ...) return false`. The 11 library warnings made every trial fail, so the build kept the first placement.
3. Diagnostic run at 870e120985 (`diag-bad.log`) against 35e6439b3e (`diag-good.log`), same script, after the build:

| | 35e6439b3e (pass) | 870e120985 (fail) |
| --- | --- | --- |
| `finish.repositioned` | 8 | absent |
| DRC rules after the build | none | `lib_footprint_issues` x11 (warning), `starved_thermal` x1 (error) |
| `finish.pour.replaced` | 20 tracks | absent |
| route vias | 0 | 4 |
| copper | 4.2 mm GND + short nets | 158.5 mm |

Not a placement or router regression: the same code runs; the gate refused the better placement because of findings that the placement does not cause.

## Decision

The new DRC result is right (exact port) and the test's bound is right (no board-wide detour is still the purpose, 100 mm is not loosened). The defect is the trial's gate: a library-table finding says nothing about whether a placement is clean. It also hit a real user: 0.2.1 read the stock table (`4a1a8266d7`), 0.2.2 does not, so a headless `kelvin do` or MCP session with no `fp-lib-table` lost the shorter placements.

Fix: `build.js` keeps the clean-DRC gate for everything except `lib_footprint_issues` and `lib_footprint_mismatch`: it subtracts those two rules' counts, by severity, from `drc.errors` and `drc.warnings`. No deviation from KiCad (`kelvin.build` is Kelvin's own).

## Results (seat-router, debug build, 2026-12-21)

- Fix commit: `kelvin.build: the shorter-placement trial no longer refuses a board for library-table findings` (`crates/plugins/src/build.js`, +4 -1: `libraryRules` at line 500, the gate at lines 1720-1721). No Rust line changed.
- Before the fix, same test, same seat: fail, 158.5 mm, 4 vias (`run0-main.log`, `run2-libs.log`, `diag-bad.log`).
- After the fix (`run4-fix.log`): `cargo test -p kelvin-plugins --lib -- tests_build tests_holes tests_layout`: 75 passed, 0 failed, including the lamp-bank test. These are the three test modules that call `kelvin.build` with `finish`.
- The test file is unchanged: its bound (under 100 mm, under 5 vias, no moved existing design on a repeat) is not loosened, and it still proves its purpose. It fails without the fix (three runs above) and passes with it.
- Not run, on purpose: `cargo check --workspace --all-targets` and the `cargo xtask` slop checks. The diff has no Rust line (the brief's rule: a change that touches no Rust code needs no cargo build); the plugin test build above compiled `build.js` in through `include_str!`. `python3 ~/kelvin-build/021-size-check.py`: 0 over.

## Note for the orchestrator

- The lamp-bank test depends on the machine's Kelvin settings folder: with an `fp-lib-table` there (this Mac has `~/Library/Preferences/kelvin/10.0/fp-lib-table`) the library findings should not appear and the test should pass without the fix too (inferred from the code, not run: no cargo on the Mac); on a folder without tables (the PC seats, seen in `diag-bad.log`) it pins the defect. Left as it is (no extra scope). A one-line `kelvin_engine::project::protect_user_settings()` at the top of the test, as `trust_run_tests.rs` does, would make it fail the same way on every machine; not added and not run.
- No new deviation from KiCad.
