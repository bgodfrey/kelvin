# 022-drc-oracle-libs

Lane of the 0.2.2 work. Branch `022-drc-oracle-libs`, seat `seat-eng3`. Started 2026-12-21 08:42 (Mac clock).

## Finding

`cargo xtask drc-compare` on `main` (5ca0b1917) against the stored KiCad oracle: boards equal 166, different 135, no oracle 6, errors 0. On 2026-12-07: 301 equal, 0 different. Every difference is a library kind: 188 extra `lib_footprint_mismatch`, 137 missing and 28 extra `lib_footprint_issues`.

## Cause

Not `1ea4b5076` (path variables of `kicad_common.json`). The oracle's `kicad_common.json` has `environment.vars` empty (`C:/kelvin-build/kicad-config/10.0/kicad_common.json`), and `FootprintLibraries::with_settings` already read it before that commit.

The cause is `4a1a8266d7` (2026-12-17, "Refine the editor and expand agent and KiCad API workflows"), in `crates/engine/src/library/tables.rs` `configured_rows`: it changed `TableFiles::find(kind, settings_dir, None, project_dir)` to pass `stock_data_dir()`. `TableFiles::find` then falls back to `<stock>/template/fp-lib-table` (155 libraries) when the settings folder has no table. The settings folder of the oracle (`C:/kelvin-build/kicad-config/10.0`) has no `fp-lib-table`, so:

- `kicad-cli` finds no global table: every footprint library is "not included in the current configuration" (`lib_footprint_issues`);
- Kelvin finds the stock table: the library exists, so it reports `lib_footprint_mismatch` where the board copy differs from the library copy, and `lib_footprint_issues` for the other kinds ("not found in library", not enabled).

KiCad 10.0.8 `LIBRARY_MANAGER::loadTables` (`common/libraries/library_manager.cpp:87-145`) reads the global table from `PATHS::GetUserSettingsPath()` only, `tableFileName(type)`; a missing file logs "No library table found" and leaves the table unset. `kicad-cli` never calls `CreateGlobalTable` (only `startwizard_provider_libraries.cpp:349-360` and the two library table panels do). Between `e02e045bc` (2026-12-08, `configured_rows` passes `None`) and `4a1a8266d7`, Kelvin did the same.

## Which side was wrong

Kelvin. It read a file KiCad does not read in that configuration, and no entry in `docs/deviations.md` allows it (rule 2 of that file: no number in an output may differ because of a deviation, and this one changes DRC and ERC counts).

## Fix

`configured_rows` passes `None` for the stock folder again (exact port of `loadTables`). The first run of Kelvin still writes the global tables the way KiCad's GUI does (`project/start_wizard.rs` `create_global_table`), so a user of the app has tables; only a settings folder that has none (a fresh `KICAD_CONFIG_HOME`, as `kicad-cli` sees it) now gives "no libraries".

Test: `library::tables::tests::a_settings_folder_without_library_tables_gives_the_checks_no_libraries_whatever_the_stock_template_lists`.

## For the orchestrator

- `docs/plans/2026-12-14-ship.md` line 35 speaks of "the new stock-library fallback". If the owner wants that fallback as a product feature for headless use (MCP with no first run), it is a deviation (rule 5 of `docs/deviations.md`): it cannot qualify under rule 2, because it changes counts against `kicad-cli` under the same settings folder. The conservative answer, taken here: exact port.
- `LibraryManager` (`library/manager.rs:103`, the app's library lists) still passes the stock folder to `TableFiles::find`. Not touched: it does not feed ERC or DRC.

## Evidence

All runs on the PC seat `seat-eng3`, debug build, 2026-12-21. Logs on the Mac under `~/kelvin-build/022/drc-oracle-libs/`.

- Reproduction on `qa/data/pcbnew/tracks_arcs_vias.kicad_pcb` before the fix (`repro-before.keep.log`, `cargo xtask drc-compare tracks_arcs_vias`, the harness copies the board to its scratch folder): boards equal 0, different 1. `extra lib_footprint_mismatch "Footprint 'SOP-8_3.76x4.96mm_P1.27mm' does not match copy in library 'Package_SO'"` and `missing lib_footprint_issues "The current configuration does not include the footprint library 'Package_SO'"`.
- Test red and green (`redgreen.log`): with the fix, `cargo te library::tables` 7 passed, 0 failed, and `erc_and_drc_take_libraries_from_a_chained_global_table` 1 passed. With `stock_data_dir()` put back into `configured_rows` (one changed line), the new test fails: `left` holds the 4xxx row of the stock `sym-lib-table`, `right` is empty.
- `cargo xtask drc-compare`, whole corpus, after the fix (`compare-after.log`): boards equal 301, different 0, no oracle 6, errors 0 (before: 166, 135, 6, 0; 2026-12-07: 301, 0). `lib_footprint_issues` 3714 and 3714, `lib_footprint_mismatch` 0 and 0; every other type total equal. The stored oracle (`D:/kelvin/oracle/drc`) is unchanged (files from 2026-11-16).
- Realistic configuration (`realistic.sh`, `realistic.log`): scratch settings folder `C:/kelvin-build/tmp-v02-seat-eng3/lib-real/config/10.0` with the stock `fp-lib-table` and `sym-lib-table` and the private `kicad_common.json`; fresh scratch oracle `.../lib-real/oracle` made with `xtask journey-oracle drc-saved` (the command of `drc-compare`) on copies of 14 boards that differed (issue8909, issue3812, issue6284, tinytapeout-demo, kit-dev-coldfire-xilinx_5213, issue5093, RoyalBlue54L-Feather, issue7004, complex_hierarchy, pic_programmer, issue6260, issue22475, multichannel_mixer-unrouted, tracks_arcs_vias). `KICAD_CONFIG_HOME`, `KICAD_CACHE_HOME` and `KELVIN_ORACLE` pointed at the scratch folders for both sides. Result: boards equal 14, different 0, errors 0; `lib_footprint_issues` 415 and 415, `lib_footprint_mismatch` 754 and 754.
- `sh C:/kelvin-build/user-files-check`: user KiCad settings files unchanged.
- Required checks on the final tree (`final.log`): `cargo check --workspace --all-targets` exit 0, 0 errors; `cargo xtask comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar` each exit 0; `python3 ~/kelvin-build/021-size-check.py` 0 over.
- `cargo xtask erc-compare`, whole corpus, default settings folder, after the fix (ERC takes its libraries from the same `configured_rows`): equal 360, equal apart from KiCad's pointer order 61, different 0, known different 1, kelvin failed 0, oracle unreadable 0, no oracle 0, refused by KiCad as expected 2. No ERC before-run was made: the lane question was DRC.

## Left

Nothing for this finding. Open for the orchestrator: the product question under "For the orchestrator" (a stock-table fallback for a settings folder without tables). Not changed, and a new deviation could not keep counts equal to `kicad-cli`.
