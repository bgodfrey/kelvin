# Deviations from KiCad 10.0.8

Kelvin is an exact port. This file lists each place where Kelvin does, on purpose, something other than KiCad 10.0.8. A place that is not in this file must behave as KiCad does.

## The rule

The relay's ruling of 2026-11-22 05:40, under the user's order of 2026-11-21 to decide for the user of Kelvin.

1. A deviation is allowed only where KiCad's behaviour does one of these:
   - it loses or corrupts the user's work;
   - it crashes;
   - it cannot exist outside KiCad's own program.
2. No file that Kelvin writes may differ because of a deviation. No number and no order in an output may differ because of it.
3. Everything else stays an exact port, with KiCad's faults.
4. Each deviation has one entry here, in the form below. The entry is written in the same commit as the code.
5. The orchestrator decides a new deviation. A lane that finds a case writes it under `## For the orchestrator` in its progress file and keeps the exact port until the answer.

## The form of an entry

```
### <short name>

- Lane: <owner>
- Reason class: <loses or corrupts work | crashes | cannot exist outside KiCad>
- KiCad source: <file and lines>
- KiCad does: <what>
- Kelvin does: <what, with the file and the function>
- Why: <the harm that the exact port would do>
- Test: <the test that pins Kelvin's behaviour>
- Outputs: <which files, numbers and orders stay equal to KiCad's>
- Decided: <date, by whom>
```

Each lane edits only its own section, so that merges stay clean.

## Lane board

### `pcb upgrade` of a board that does not load

- Lane: board (streams pcb-io and pcb-edit; the job handler is `crates/engine/src/jobs/upgrade.rs`)
- Reason class: crashes
- KiCad source: `pcbnew/pcbnew_jobs_handler.cpp`, `JobUpgrade` lines 2684 and 2685 (`BOARD* brd = getBoard( job->m_filename ); if( brd->GetFileFormatVersionAtLoad() < ... )`); `getBoard` lines 419 to 463 (it reports `Failed to load board` and returns `nullptr`)
- KiCad does: `JobUpgrade` calls a member of the null board and the process ends with the exit code 0xC0000005 (-1073741819). The check of `job == nullptr` on line 2676 is for the job, not for the board. Measured with `kicad-cli` 10.0.8 on the three boards of the corpus that Kelvin's parser refuses (`pcb-roundtrip`, `rejected by both 3`).
- Kelvin does: `pcb_upgrade` (`crates/engine/src/jobs/upgrade.rs`) takes the `None` of `get_board`, which has reported `Failed to load board: <reason>`, and returns `ERR_INVALID_INPUT_FILE` (3), the code that every other job of KiCad returns for the same report. The file is not touched.
- Why: a crash of the program loses the report and leaves a caller with no exit code that it can read.
- Test: `upgrading_a_board_that_does_not_load_reports_the_failure_and_ends_with_the_invalid_input_code` (`crates/engine/src/jobs/upgrade.rs`). The gate side is `crashes_like_kicad_on_a_board_that_does_not_load` (`xtask/src/pcb.rs`): `pcb-roundtrip` counts a board as refused by both only when KiCad ends with 0xC0000005 and Kelvin's parser refuses it, and names every other end as a failure.
- Outputs: a board that loads is upgraded as in KiCad, byte for byte. No file that Kelvin writes differs. Only the exit code and the report of a board that does not load differ.
- Decided: 2026-11-22 06:15, the orchestrator.

### `kicad-cli pcb drc` ends with 0xC0000005 on `issue24853` after some edits

- Lane: board (stream pcb-edit; the gate is `cargo xtask pcb-edit-oracle`, the list is `KNOWN_DRC_CRASHES` in `xtask/src/pcb_edit.rs`)
- Reason class: crashes
- KiCad source: cause not found; `kicad-cli pcb drc` ends with 0xC0000005 in 3 of 3 runs after the edits of sequence 272 of seed 1
- KiCad does: after those edits, `kicad-cli pcb drc` on the saved board of `qa/data/pcbnew/issue24853` crashes. The unedited board does not crash. The crash is not tied to one command and repeats at each run.
- Kelvin does: the DRC of the engine runs on the same board and ends with a report. The gate does not compare it with KiCad's, because KiCad gives none. `known_crash` (`xtask/src/pcb_edit.rs`) names the case only when the board is `issue24853`, the failing command is `kicad-cli pcb drc`, and the exit code is 0xC0000005; every other failure of KiCad fails the gate.
- Why: a crash of the program loses the report. A port that copied the crash would give the user no DRC result for a board that has one.
- Test: `a_known_case_needs_its_board_and_its_edit_and_a_crash_needs_the_exit_code_of_the_crash` (`xtask/src/pcb_edit.rs`).
- Outputs: every board that KiCad checks gives the same DRC report as in KiCad. No file that Kelvin writes differs. Only the case of this board after those edits has no KiCad report to equal.
- Decided: 2026-11-22 06:15, the orchestrator (cause not searched for, by order).

### `board.place_footprint` with a reference the board already has

- Lane: release A8b (agent surface)
- Reason class: corrupts work
- KiCad source: `pcbnew/tools/board_editor_control.cpp`, `BOARD_EDITOR_CONTROL::PlaceFootprint` (line 1317)
- KiCad does: the interactive tool places the picked library footprint at the cursor with the reference the library carries (such as `REF**`); annotation assigns numbers later and DRC reports duplicates. No check compares the reference with the board.
- Kelvin does: `place_footprint` (`crates/engine/src/core/pcb_create.rs`) refuses a placement whose effective reference (the `reference` argument, else the library's) is numbered (ends in a digit) and a footprint on the board already has it, naming the existing part's position: `argument \`reference\`: <ref> is already on the board at (<x>, <y>) mm; item.move moves it, or give another reference`. Unnumbered references (`REF**`, `G***`, `R?`) stay allowed, as KiCad allows them.
- Why: an agent call retried after a timeout placed a second copy of the part with no sign; two footprints with one reference corrupt the board against the schematic parity that a save relies on.
- Test: `a_second_place_with_the_same_reference_is_refused_and_names_the_first` (`crates/engine/src/core/pcb_create_tests.rs`); its two `R?` placements and the two `REF**` placements of `place_footprint_from_library` pin the exemption.
- Outputs: a placement that Kelvin accepts writes the same file as KiCad's tool for the same footprint and position. Only the refused placement differs: Kelvin writes nothing where KiCad adds a duplicate.
- Decided: 2026-12-10, the orchestrator (rule 37): approved. Only a numbered reference that the board already has is refused; every accepted placement writes what KiCad's tool writes.

## Lane schematic

### Symbol Checker: a power symbol without pins

- Lane: schematic
- Reason class: crashes
- KiCad source: `eeschema/symbol_checker.cpp`, lines 257 to 285 (`CheckLibSymbol`, the power symbol block; `pinList[0]` at line 271)
- KiCad does: after the message "A Power Symbol should have only one pin" it reads `pinList[0]` and tests `pin->GetType()` and `pin->IsVisible()`. With no pin in the list the vector access is out of bounds (undefined behaviour, in practice a crash of the program).
- Kelvin does: `check_lib_symbol` (`crates/engine/src/sch/symbol_editor/checker.rs`) takes `pin_list.first()` and runs the two pin tests only when a pin exists.
- Why: the exact port would read memory that it does not own, in a checker that a person runs on a symbol that is half drawn.
- Test: `a_power_symbol_without_pins_reports_the_pin_count_and_does_not_read_a_missing_pin` (`crates/engine/src/sch/symbol_editor/tests.rs`).
- Outputs: the messages for every symbol that has a pin are the messages of KiCad, in KiCad's order. For a power symbol without pins the output is the messages before the read, which is what KiCad prints before it fails.
- Decided: 2026-11-22 06:05, the orchestrator.

### Simulator: Save Plot Data with traces of unequal length

- Lane: schematic
- Reason class: crashes
- KiCad source: `eeschema/tools/simulator_control.cpp`, lines 312 to 336 (`SIMULATOR_CONTROL::ExportPlotAsCSV`: `rowCount` from the first trace, then `GetDataY().at( curRow )` for every trace)
- KiCad does: the row count is the length of the first trace. A trace with fewer values makes `std::vector::at` throw `std::out_of_range`, which nothing catches, so the program ends and the file is half written.
- Kelvin does: `export_csv` (`crates/engine/src/sim/simulator/plot_tab.rs`) writes `nan` (the output of `%g`) for the missing value.
- Why: the exact port would end the program and leave a part of the file.
- Test: `the_csv_export_writes_nan_for_a_trace_with_fewer_rows_than_the_first` (`crates/engine/src/sim/simulator/tests.rs`).
- Outputs: every plot whose traces have equal length gives the file of KiCad (separator `;`, line end `\r\n`, `%g` numbers). The corpus has no plot with unequal traces.
- Decided: 2026-11-22 06:05, the orchestrator.

### Edit Table: the text of a covered cell

- Lane: schematic
- Reason class: corrupts work, cannot exist outside KiCad
- KiCad source: `eeschema/dialogs/dialog_table_properties.cpp`, lines 136 to 152 (the dialog fills each covered cell of the grid with `coveredColor.GetAsString()`, the button face colour of the desktop theme) and lines 322 to 345 (`TransferDataFromWindow` writes `m_grid->GetCellValue( row, col )` of every cell, covered or not, into `tableCell->SetText( txt )`). The reference for the behaviour is KiCad's own board dialog, `pcbnew/dialogs/dialog_table_properties.cpp`, lines 363 to 365 ("Don't insert grey colour value back in to table cell"): it sets the text to empty for a cell with a column span or a row span of 0.
- KiCad does: when the schematic dialog closes with OK, each cell that a merged cell covers (column span or row span 0) gets the colour string of the grid, for example `rgb(240,240,240)`, as its text. The string depends on the theme of the machine and on the dark mode of the desktop.
- Kelvin does: `table.edit` (`crates/engine/src/core/sch_table_edit.rs`, `edit_table`) writes the empty text into each covered cell, as the board dialog of KiCad does. The covered cell does not keep its old text and gets no colour text.
- Why: the exact port would write a text that no person typed into a cell that no person can see, and the text would change from one machine to the next. KiCad has no such value outside its own window system (`wxSystemSettings`).
- Test: `a_covered_cell_that_holds_text_is_empty_in_the_saved_file_after_table_edit` (`crates/engine/src/core/sch_table_cells_tests.rs`): a table with a merged cell whose covered cell holds text is edited with `table.edit`, saved, and read; the covered cell is empty.
- Outputs: a covered cell (span 0 in a column or a row) of an edited schematic table holds the empty text where the file of KiCad holds the colour text. Nothing else differs: the texts of the cells that are shown, the lines, the widths and the order of the cells are those of KiCad.
- Decided: 2026-11-22 11:03, the relay

### Symbol fields table: a copied cell with a tab or a line break

- Lane: schematic
- Reason class: loses or corrupts work
- KiCad source: `common/grid_tricks.cpp` (`cutcopy`, `paste_text`)
- KiCad does: the copy joins the raw cell texts with tabs and line breaks, and the paste splits at every one of them. A cell that holds a line break becomes two rows, so the paste writes the rest of it into the next symbol.
- Kelvin does: `FieldsTable::range_text` and `lines_of` (`crates/app/src/fields_table/range.rs`) quote and read such cells as spreadsheets do: a cell that holds a tab or a line break, or starts with a quote, is wrapped in quotes and its quotes are doubled.
- Why: a copy and a paste inside one table would overwrite the fields of other symbols.
- Test: `cell_edits_a_pasted_range_and_the_cost_of_the_boards_reach_only_their_rows` (`crates/app/src/shell/fields_table_tests.rs`).
- Outputs: no output changes. Only the clipboard text of a cell that holds a tab or a line break, or starts with a quote, differs from KiCad's.
- Decided: 2026-12-30, the orchestrator.

## Lane checks

### DRC rule editor: an unsaved edit survives a change of the selected rule

- Lane: checks
- Reason class: loses work (the person loses what they typed when they click another rule)
- KiCad source: `pcbnew/drc/rule_editor/dialog_drc_rule_editor.cpp`, `RuleTreeItemSelectionChanged`, lines 369 to 420 and its three calls of `SetControlsEnabled( true )` (lines 607, 927, 934); `common/dialogs/rule_editor_dialog_base.cpp`, `onRuleTreeItemSelectionChanged` (lines 604 to 631), `SetContentPanel` (lines 388 to 397), `SetControlsEnabled` (lines 459 to 480); `pcbnew/drc/rule_editor/panel_drc_rule_editor.cpp`, `~PANEL_DRC_RULE_EDITOR` (lines 242 to 248)
- KiCad does: each change of the selected tree item builds a new `PANEL_DRC_RULE_EDITOR` and fills it from the stored rule data (`SetContentPanel`, `TransferDataToWindow`). The handler has no veto and no prompt. `SetControlsEnabled( false )`, which would disable the tree and the filter, has no caller in the dialog (the only three calls pass `true`), so the tree stays enabled while a rule has an unsaved edit. `SetContentPanel` destroys the old panel and the destructor stores nothing. The only marks are the " *" that `SetModified` appends to the text of the tree item and the enabled Save button. The values that were typed into the panel before the change and not saved are gone.
- Kelvin does: `select_rule_target` (`crates/app/src/setup/rule_editor/mod.rs`) keeps one draft per rule in `RuleEditor::drafts` until Save or Close. The tree marks a rule with an unsaved draft with an accent dot. Close asks about the rules with drafts ("Save Changes?"), and Yes applies the drafts.
- Why: the person who edits three rules in a row and saves at the end would lose the first two edits in the exact port, with no warning.
- Test: `an_unsaved_edit_of_a_rule_survives_a_change_of_the_selected_rule` (`crates/app/src/setup/rule_editor/tests.rs`).
- Outputs: the rule file that Save writes holds what the person saved, as in KiCad. No other file, number or order depends on the drafts.
- Decided: 2026-11-22 06:05, the orchestrator, on the condition that KiCad has no guard; lane checks read the path on 2026-11-22 and found none (lines above).

## Lane output

### Render PCB Job Options: the size of an unset job

- Lane: output
- Reason class: cannot exist outside KiCad (the toolkit of Kelvin has no query for the display size)
- KiCad source: `pcbnew/dialogs/dialog_render_job.cpp`, lines 212 to 220
- KiCad does: a job with no width and height shows the size of the display that holds the dialog (`wxDisplay::GetFromWindow`, `GetGeometry`).
- Kelvin does: the fields start at 1920 by 1080 (`DEFAULT_SIZE` in `crates/app/src/render_job/mod.rs`, with the note `Forced by Rune`). The job keeps its size unset (0 by 0) until the person changes a field. A field that the person types is written as typed.
- Why: Rune at the pinned revision gives an `AppSpec` app no display query. `on_window` gives a `WindowHandle` with `placement()` and `with_raw_handle` only. The app has no `winit` dependency, and the `windows` crate is a dev-dependency only. A query of the display size needs a new dependency or a Rune patch, and both are barred.
- Test: `crates/app/src/render_job/tests.rs` (the shown width and height of an unset job are 1920 and 1080; OK without a change leaves the job at 0 by 0; a changed field is written and the other stays unset).
- Outputs: a job with a set size is written and rendered as in KiCad. An unset job that the person saves without a change of the size is written unset, as in KiCad before the dialog. Edge: if the person types exactly 1920 or 1080 in a field of an unset job, that field stays unset.
- Decided: 2026-11-21, lane output proposed it (`docs/progress/project-manager.md`), accepted with the row. Ruling of 2026-11-22 05:46: use winit's current monitor if it needs no dependency and no Rune patch; else leave the size unset. Kelvin took the second way.

## Lane shell

### A malformed measurement must leave the drawing alone

- **Lane** shell, editor workflow
- **Reason class** loses or corrupts work
- **KiCad source** `common/widgets/unit_binder.cpp`, lines 633 to 657 and 682 to 709, `common/eda_units.cpp`, lines 603 to 705, and `common/libeval/numeric_evaluator.cpp`, lines 449 to 533.
- **KiCad behavior** When evaluation fails, the unit binder passes the original text to the converter. The converter reads a leading number and the beginning of a unit name. An unsupported unit can also have a conversion factor of zero.
- **Kelvin behavior** `NumericEvaluator::checked_value` checks the tokens, unit factors and finite result only for interactive entry. `crates/app/src/measurement.rs` accepts an explicit literal only when the entire number and suffix are valid. The Inspector retains the draft and focus on error. Length and delay entry use the same check. Setup ratios use the evaluated value. For combined paste clearances Kelvin evaluates each signed length and percentage and refuses the whole field if one term is incomplete. KiCad's `common/widgets/margin_offset_binder.cpp`, lines 354 to 383, validates a distance expression but converts the original term and skips a term it cannot parse.
- **Why** In a disposable pic_programmer project, typing `4x#` in Position X and then opening Checks moved C1 from 110.49 mm to 4 mm. Typing `35ps` set the coordinate to zero. Both moves reached the saved board.
- **Test** The extended `a_coordinate_shows_and_takes_values_relative_to_the_display_origin_with_inverted_axes` failed on `4x#` before the change. The [input replay](progress/feel033.md#measurement-entry) checks saved designs. In Board Setup, `1/4 + 5%` saved 1 mm plus 5% and `0.1+` saved 0.1 mm. The [setup replay](progress/feel033-settings.md) covers both, along with `12+1/2` which the extended field test measured as zero before the fix.
- **Outputs** No change to the file parsers, writers, units used by jobs, geometry or plot formats. A refused entry issues no command. Accepted edits go through the existing property conversion and engine transaction.
- **Decided** 30 December 2026 by the orchestrator.

### Import of a PADS Logic schematic with the extension `.asc`

- Lane: shell (the detection is in `crates/engine/src/import/schematic_format.rs`; the routing is in the app; lane interchange owns the importers)
- Reason class: loses work (the person cannot import the file by its type)
- KiCad source: `eeschema/sch_io/sch_io_mgr.cpp`, `SCH_IO_MGR::GuessPluginTypeFromSchPath` (lines 194 to 218); `eeschema/sch_io/sch_io.cpp` line 45 (`SCH_IO::CanReadSchematicFile` checks the extension only); `eeschema/sch_io/ltspice/sch_io_ltspice.h` line 48 and `eeschema/sch_io/pads/sch_io_pads.h` line 49 (both plugins take the extension `asc`)
- KiCad does: the search asks the LTspice plugin before the PADS plugin, and the LTspice plugin accepts every `.asc` file by its extension. A PADS Logic file with that extension goes to the LTspice reader.
- Kelvin does: `guess_schematic_file_type` keeps KiCad's order and answers LTspice for such a file. `import_file` (`crates/app/src/shell/import.rs`, the line that sets `kind`) then asks the PADS reader's own content check (`pads_can_read`) and, when it accepts the file, imports it as PADS Logic.
- Why: with the exact port a PADS Logic schematic named `.asc` does not import, and the person has no other way to name its type.
- Test: `a_pads_logic_file_with_the_asc_extension_imports_as_pads_logic_and_not_as_ltspice` (`crates/app/src/shell/dialog_tests.rs`): the guess stays LTspice, the import of the PADS file succeeds, the import of an LTspice file takes the LTspice route.
- Outputs: an LTspice file and a PADS file with another extension take the same reader as in KiCad. The project that the import writes is what the PADS reader writes for the file. No settings file differs.
- Decided: 2026-11-19, the orchestrator (`docs/handoff.md`).

### Settings folder: Kelvin's own folder, and KiCad's folders as a source of the first-run import

- Lane: shell (MacBook, 2026-12-03)
- Reason class: cannot exist outside KiCad's own program, and loses the user's work.
- KiCad source: `common/settings/settings_manager.cpp` (`SETTINGS_MANAGER::calculateUserSettingsPath`, `GetPreviousVersionPaths`), `common/paths.cpp` (`PATHS::GetUserSettingsPath`), `common/startwizard/startwizard_provider_settings.cpp`.
- KiCad does: the settings are in `<config root>/kicad/<version>`. The first-run wizard offers the folders of earlier versions under that root, never the folder of the running version.
- Kelvin does: the settings are in `<config root>/kelvin/<version>` (`KELVIN_CONFIG_DIR`). `KICAD_CONFIG_HOME` overrides the root as before. The first-run wizard lists KiCad's folder of the same version first, then the earlier versions of Kelvin and of KiCad (`start_wizard::previous_version_paths`), and selects the import when a KiCad folder is found. The import (`project::carry_over::bring_over`) takes the files that KiCad's migration takes (`settings_manager::migrated_files`), part by part, goes on after a file that fails and names it, keeps a copy of what it replaces, and writes nothing into a folder of KiCad.
- Why: KiCad's folder belongs to the user's KiCad. With one shared folder, each of the two programs rewrites `kicad_common.json`, the application settings and the library tables of the other at every exit, and a first run of Kelvin can never be told from a run of KiCad. The user's order of 2026-12-03: "by default make it use own folder", "as part of onboarding it should say, do you want to bring in your kicad settings".
- Test: `settings_manager::tests::user_settings_path_follows_the_platform`; `start_wizard::tests::a_kicad_folder_of_this_version_is_imported_and_its_recent_projects_are_offered` (app).
- Outputs: none. The content of each settings file is as before; only the folder differs.
- Decided: 2026-12-03, the user.

### Settings migration: the user's own keys come over with the import

- Lane: first run (release 0.2.0, O1)
- Reason class: loses the user's work.
- KiCad source: `common/settings/settings_manager.cpp`, `MIGRATION_TRAVERSER::OnFile`.
- KiCad does: it skips `*.hotkeys` when it migrates an older settings folder, because it has no migration handler for them and cannot resolve conflicts between versions.
- Kelvin does: when the Keys part is chosen, `bring_over` also copies `user.hotkeys` byte for byte into Kelvin's folder, and keeps a copy of a file it replaces. The older `eeschema.hotkeys` and `pcbnew.hotkeys` are still skipped.
- Why: the user's own keys are their work. Kelvin's folder is new, so KiCad's reason (a conflict with a newer file) cannot arise.
- Test: `project::carry_over_tests::all_four_parts_write_what_kicads_migration_takes_plus_user_hotkeys`.
- Outputs: no file that Kelvin writes for a design differs.
- Decided: pending the orchestrator's ruling (rule 37).

### Help and Getting Started: the page opens online with no local file search

- Lane: shell
- Reason class: cannot exist outside KiCad (the help files are part of KiCad's installation; Kelvin has none, and Rune at the pinned revision gives no locale name)
- KiCad source: `common/tool/common_control.cpp`, `COMMON_CONTROL::ShowHelp` (lines 294 to 364)
- KiCad does: it searches the installation for the local help file (`SearchHelpFileFullPath`) and opens it; when it finds none, it asks in a dialog whether to open `https://go.kicad.org/docs/<version>/<language>/<name>/`, with the language from the locale of the program.
- Kelvin does: `address` and `open_help` (`crates/app/src/shell/web_help.rs`) open the online page of the open editor at once, with the language `en`. The version is `10.0`.
- Why: a local file search finds nothing, because Kelvin ships no documentation, and a question whose only useful answer is yes only delays the page. The language `en` is the one language that every page of the site has.
- Test: `help_and_getting_started_open_the_documentation_page_of_the_open_editor_and_the_help_menu_runs_them` (`crates/app/src/shell/view_action_tests.rs`).
- Outputs: no file, number or order. The page is the one that KiCad opens for an installation without local help and the English locale.
- Decided: 2026-11-22 06:15, the orchestrator. Condition: no test and no scene opens the page (rule 30).

## Lane views

### Migrate Buses: the proposed new label

- Lane: views
- Reason class: loses work (a person who accepts the proposal loses the width of the bus)
- KiCad source: `eeschema/dialogs/dialog_migrate_buses.cpp`, lines 135 to 171 (`getProposedLabels`); `eeschema/sch_connection.cpp`, lines 140 to 173 (`ConfigureFromLabel`)
- KiCad does: `getProposedLabels` reads `VectorStart()` and `VectorEnd()` of a connection that `ConfigureFromLabel` configured. `ConfigureFromLabel` never sets the two fields, so both are 0 and the proposal is `<prefix>[0..0]` for every bus.
- Kelvin does: `proposals` (`crates/engine/src/core/sch_bus_migration.rs`) takes the lowest start and the highest end of the real vectors of the labels and writes `<prefix>[<highest end>..<lowest start>]`, KiCad's own format string. For `DATA[0..7]` and `ADR[0..7]` the proposals are `DATA[7..0]` and `ADR[7..0]`.
- Why: the range `[0..0]` makes a bus of one member. KiCad's code shows what it means to compute.
- Test: `a_bus_with_labels_of_different_texts_is_listed_for_migration_with_the_widest_range_and_accepting_a_name_sets_every_label` (`crates/engine/src/core/sch_text_tests.rs`: the labels `DATA[0..7]` and `ADR[11..4]` get the proposals `DATA[11..0]` and `ADR[11..0]`).
- Outputs: the text is a proposal in a dialog. A label that the person accepts is written as any label is.
- Decided: 2026-11-22, the orchestrator; accepted by the relay at 05:40.

### Ray traced picture of 36 pixels or less: KiCad never ends

- Lane: views
- Reason class: crashes (the program never ends and the memory grows)
- KiCad source: `3d-viewer/3d_rendering/raytracing/render_3d_raytrace_base.cpp`, lines 1668 to 1702 (`RENDER_3D_RAYTRACE_BASE::initializeBlockPositions`); `3d-viewer/3d_rendering/raytracing/raypacket.h`, line 32 (`RAYPACKET_DIM` is 8)
- KiCad does: the loop `while(1)` leaves only when `blockPos.x >= (unsigned int) m_windowSize.x - ( 4 * RAYPACKET_DIM + 4 )` and the same for y. For a window of 36 pixels or less the unsigned subtraction wraps to a number near 4 billion, no block position reaches it, and each pass pushes one more position into `m_blockPositionsFast`. Measured on 2026-11-22 with the wrapper of the command line program on a copy of `qa/data/pcbnew/custom_pads.kicad_pcb` in the scratch folder of the lane: `pcb render --quality basic --width 32 --height 32` was stopped at the time limit of 60 s in two runs (exit code 124 after 78 s and after 75 s, no output file); the same board at 200 by 200 pixels ended with exit code 0 and wrote its picture. The program has no message for this case. The user files of KiCad were unchanged after the runs (`user-files-check`).
- Kelvin does: `real_buffer` (`crates/render/src/model3d/raytrace_buffer.rs`) returns no value when a side of the window is not above 36 pixels. `job_export_render` (`crates/cli/src/cli/pcb_render.rs`) then reports `Invalid image dimensions` and ends with the code for wrong arguments, as KiCad does for a width or height of 0 or less. The Export Image command of the 3D viewer (`crates/app/src/viewer3d/export.rs`, `capture_3d`) divides the size by 4 for the ray tracer window and refuses a picture under 148 by 148 pixels with the message `The ray traced picture needs at least 148 by 148 pixels.`.
- Why: the exact port is a program that never ends. A person loses the session to a command that cannot finish.
- Test: `a_picture_of_36_pixels_or_less_is_refused_where_kicad_never_ends_and_one_of_37_pixels_gets_past_the_size_check` (`crates/cli/src/cli/pcb_render.rs`) and the assertion for a size of 100 by 100 in the test of `capture_3d` (`crates/app/src/viewer3d/export.rs`).
- Outputs: no file differs. Every size above the limit gives the picture that KiCad gives. For the sizes below, KiCad gives no file at all.
- Decided: 2026-11-22 16:11, the orchestrator, with the proof read (two timed runs and the source lines).

## Lane interchange

### EasyEDA and JLCEDA footprint libraries: a footprint on the back side is saved on the front side

- Lane: interchange
- Reason class: crashes
- KiCad source: `pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp`, lines 3516 to 3525 (`FootprintSave`: `footprint->Flip(...)` of a footprint that is not on `F_Cu`); `pcbnew/pad.cpp`, lines 1551 and 1557 (`PAD::Flip` calls `GetBoard()->FlipLayer`); `pcbnew/pcb_io/pcb_io_mgr.cpp`, lines 201 to 240 (`ConvertLibrary`, the path of `kicad-cli fp upgrade`)
- KiCad does: the footprint that the EasyEDA reader returns has no parent board, and a back-side footprint reaches `PAD::Flip`, where `GetBoard()` is null. The program ends with exit code -1073741819 (0xC0000005) on 4 libraries of the corpus: the `BackupProjects` zip of `easyedajlcedapro` and 3 files of `easyedajlcedastd` (`BackupProjects` zip, `PCB_PCB_ESP32-PICO-D4 smart watch_2023-09-02.json.fp`, `PCB_USBMETER-PD QC修改版_2023-09-02.json.fp`). A Python call of `FootprintSave` on the same footprint ends the process too (exit status 139).
- Kelvin does: `saved_footprint` (`crates/engine/src/import/common/pcbnew_jobs_handler.rs`) flips a back-side footprint about its position with the flip context of an empty board (the layer map of a board with two copper layers), as `FOOTPRINT::Flip` would with a board. `convert_library` writes the result like any other footprint.
- Why: the exact port is a process that ends without a message and without the library. The person loses the whole conversion, also the footprints of the front side.
- Test: `a_footprint_on_the_back_side_is_saved_on_the_front_side_where_kicad_crashes_in_the_flip` (`crates/engine/src/import/common/pcbnew_jobs_handler_tests.rs`). The gate `import-compare` names the 4 crashes in the constant `KICAD_CRASHES` (`xtask/src/import_compare.rs`) and fails on a crash outside the list.
- Outputs: a front-side footprint is equal to KiCad's (Python route of rule 28 (b): 22 of 22, 22 of 22 and 18 of 18 files equal on the three libraries that KiCad's Python can enumerate). A back-side footprint has no KiCad output to differ from: KiCad writes no file for these 4 libraries, so no file can differ. A library that KiCad converts without a crash is equal as before.
- Decided: 2026-11-22 11:41, the orchestrator.

### Local history: the swap of the trimmed history folder

- Lane: interchange (the history code is the vcs slice of this lane)
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp`, lines 2092 to 2094 (`EnforceSizeLimit`: `wxRenameFile( hist, backupOld ); wxRenameFile( trimPath, hist ); wxFileName::Rmdir( backupOld, ... )`)
- KiCad does: the result of both `wxRenameFile` calls is ignored. When the second call fails after the first succeeded, the project has no `.history` folder and the next call removes `.history_old`, which holds the whole history. When the first call fails (a file of the folder is open, a common case on Windows), the second call and the removal run anyway.
- Kelvin does: `enforce_size_limit` (`crates/engine/src/vcs/history_limit.rs`) stops with `false` when the first rename fails and removes only the trim folder. When the second rename fails it renames the old folder back, then removes the trim folder. `recover_interrupted_swap` runs at the start of each call: a missing `.history` with a present `.history_old` is restored, and leftovers are removed only when `.history` exists.
- Why: with the exact port a failed rename in the swap can delete the history that the size limit was meant to keep small. The history is the person's only copy of earlier saves.
- Test: `a_leftover_old_folder_that_cannot_be_removed_leaves_the_history_whole_and_the_next_call_removes_it` and `an_interrupted_swap_that_lost_the_history_folder_is_restored_from_the_old_one` (`crates/engine/src/vcs/tests_savers.rs`). The rollback after a failed second rename has no test: the trim folder exists only inside `enforce_size_limit`, between `rebuild` and the second `rename`, so a test cannot make only that rename fail without a new abstraction (a hook between the two renames), which the code rules refuse for one test.
- Outputs: when the swap succeeds, the trimmed history is the one that KiCad writes (`cargo xtask vcs` 21 of 21 against real `git`). No other file differs.
- Decided: 2026-11-22 11:41, the orchestrator; the `Test:` line says why the rollback has no test.

### Local history: a lock whose holder is alive is not stale

- Lane: 022-suspect-bugs
- Reason class: loses or corrupts work
- KiCad source: `common/history_lock.cpp`, `HISTORY_LOCK_MANAGER::IsLockStale` and `BreakStaleLock` (lines 244 to 300), called from `acquireFileLock`
- KiCad does: removes `.repo.lock` when its modification time is more than `HistoryLockStaleTimeout` (300 s) old, whoever holds it. The file is written once, so a restore that runs longer than 300 s (the pre-restore backup commit, the extraction and the copy of each file all run under the lock) loses the lock to the next process, and two processes then rewrite the project and the history at once.
- Kelvin does: on macOS and Linux, `HistoryLock::hold` (`crates/engine/src/vcs/local_history.rs`) takes an exclusive `flock` on the lock file, and `break_stale_lock` removes an old file only when it can take that `flock` itself. The operating system drops the `flock` when the holder dies, so a lock left by a crashed holder is still broken after 300 s, and a lock of a running holder never is. On Windows nothing changes: the holder keeps the file open without delete sharing, so the removal of a live lock already fails. On a file system without `flock` the age rule stands alone, as in KiCad. A process that locks a file it opened checks that its file is still the one at the path (same device and inode), and starts again when it is not; a lock that `hold` finds locked by another process is refused ("History repository is locked"); the path is removed only while the flock is held. Without these checks two processes that find the same dead holder's lock in the same few milliseconds could both end up holding a lock (`docs/formal/save-recovery/HistoryLock.tla`).
- Why: with the exact port a long restore can have its lock taken while it still rewrites the project files.
- Test: `a_history_lock_that_a_live_holder_has_kept_past_the_stale_limit_is_not_taken_by_a_second_process` (macOS and Linux) and `a_history_lock_left_by_a_holder_that_died_is_broken_after_the_stale_limit` (`crates/engine/src/vcs/tests_history.rs`).
- Outputs: no file differs. A lock that is held makes the second process stop with "History repository is locked", the outcome of a fresh lock.
- Decided: 2026-12-21, asked for by the orchestrator in the brief of lane 022-suspect-bugs.

### Local history restore: the pre-restore backup commit moves HEAD only after the files are restored

- Lane: 022-fv-save
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp`, `LOCAL_HISTORY::RestoreCommit` (the `commitSnapshotWithLock` call with the title "Pre-restore backup", lines 2423 to 2445)
- KiCad does: commits the files as they are on disk ("Pre-restore backup") and moves HEAD to that commit, then copies the files of the chosen commit over the project. When the copy stops (a file changed under it, a copy fails) or the program dies, HEAD stays on the backup commit.
- Kelvin does: `restore_locked` (`crates/engine/src/vcs/local_history.rs`) builds the same commit on a scratch copy of the index, with the same files, message, author and parent, and leaves HEAD where it was. When the copy has succeeded, the "Restored from" commit is built on the backup commit, on the same scratch index, and HEAD moves once, to it; the scratch index becomes the index. When the copy fails, nothing moved. A kill before that one move leaves HEAD on the draft; a kill after it leaves HEAD on the restored state, so no offer asks to put the old files back.
- Why: Kelvin offers the newest draft of unsaved work from the commit at HEAD. A backup commit that holds the disk as it is, on top of that draft, makes the history say "nothing newer" and the draft is never offered again; the dialog text tells the user to reopen the project, which does not bring it back.
- Test: `a_restore_that_fails_after_its_backup_commit_leaves_the_draft_offered` and `a_restore_killed_before_its_commit_does_not_offer_the_old_files_back_without_naming_the_restored_one` (`crates/engine/src/vcs/tests_history.rs`).
- Outputs: no commit, message, author, parent or tag differs. After a restore that finishes the history is the same objects in the same order; only the reflog of HEAD has one line for the two commits. Only a restore that stops leaves the history without the backup commit; its files are still in the `_restore_backup_*` folder.
- Decided: 2026-12-21, approved by the orchestrator for lane 022-fv-save.

### IPC API `InteractiveMoveItems`: a cancelled move

- Lane: interchange
- Reason class: corrupts the user's work
- KiCad source: `pcbnew/tools/edit_tool_move_fct.cpp` (`EDIT_TOOL::doMoveSelection`: on cancel it does not revert a commit that an API client owns); `api/proto/board/board_commands.proto` (the comment of `InteractiveMoveItems` says that the tool rolls the commit back)
- KiCad does: the user cancels the move, and the items stay at the place where the cursor left them, with no undo entry.
- Kelvin does: the items go back to their start place and nothing is staged in the client's commit, as the comment in the proto file says.
- Why: a cancel that moves items changes the board against the user's order, and no undo entry takes it back. No file differs after a move that the user accepts.
- Test: the `kelvin-api` test of the commit and history of `InteractiveMoveItems` and the `kelvin-app` test that drives the move tool over the socket.
- Decided: 2026-11-24, the orchestrator.

### Schematic import: a sheet that already has the project's name

- Lane: interchange
- Reason class: loses or corrupts work
- KiCad source: `eeschema/files-io.cpp`, `SCH_EDIT_FRAME::importFile`
- KiCad does: for every format it sets the file name of the first top-level sheet and of the root screen to `<project>.kicad_sch`. When another sheet already has that name, two sheets have one file name and the second save replaces the first.
- Kelvin does: `import_schematic` (`crates/engine/src/core/project_import_sch.rs`) does not give the root this name when another screen's file is already `<project>.kicad_sch`, compared without case. If the loader has already given the root this name, the root takes the name of the source file. Otherwise it renames as KiCad does.
- Why: with the exact port one sheet of the design is lost without a message.
- Test: `an_altium_design_keeps_its_nets_links_and_parameters_through_import`, cases `a_second_sheet_that_has_the_project_s_name_is_not_overwritten` and `a_child_sheet_that_has_the_project_s_name_does_not_replace_the_root_sheet` (`crates/engine/src/core/import_altium_tests.rs`).
- Outputs: a project without such a sheet gets KiCad's file names. In the other case both sheets keep their own names, so no `<project>.kicad_sch` is written.
- Decided on 1 January 2027 after reviewing #351.

### Altium sheets used more than once

KiCad 10.0.8 looks up a child sheet by its source path in `SCH_IO_ALTIUM::ParseAltiumSch`. Once a screen has its KiCad output name, loading the same source again can create another screen that overwrites the first. Kelvin indexes screens by source path so one child file keeps both instance paths. For a project import, the root screen also takes the UUID used by the project and its instance paths. Otherwise a standalone netlist export can lose one reference. The repeated sheet case in `an_altium_design_keeps_its_nets_links_and_parameters_through_import` guards #349. When a named sheet cannot be read, Kelvin identifies that file so the user can recover the missing design data (#350).

## Lane plugins

### Python line readers, FILE_OUTPUTFORMATTER, SafeReadFile, GAL_SET and PLOT_PARAMS: calls that end the process or open an assert dialog

- Lane: plugins
- Reason class: crashes
- KiCad source: `common/richio.cpp` (`FILE_LINE_READER::FILE_LINE_READER`, `FILE_OUTPUTFORMATTER::FILE_OUTPUTFORMATTER`, `SafeReadFile`: `THROW_IO_ERROR`; `LINE_READER` limits: `THROW_IO_ERROR`)
- KiCad does: the SWIG wrapper of pcbnew has no handler for the `IO_ERROR` of these constructors and of `ReadLine`. The Python process of KiCad ends at once (exit code 127 in the oracle) for a missing file, a directory, an empty name or a line over the limit; `SafeReadFile` does the same for a missing file, a directory and an empty file. The same happens for a `GAL_SET` position outside the bitset (`std::out_of_range` in `set` and `Contains`). `PLOT_PARAMS.GetDXFPlotMode` runs `wxFAIL` and stops on an assert dialog in a debug build.
- Kelvin does: `FILE_LINE_READER`, `FILE_OUTPUTFORMATTER`, `SafeReadFile` and the line-length limits of `ReadLine` raise `RuntimeError` with KiCad's message. `GAL_SET.set` and `GAL_SET.Contains` raise `IndexError` for a position outside the bitset. `PLOT_PARAMS.GetDXFPlotMode` returns FILLED, the value of KiCad's release build.
- Why: a script that opens a missing file would end the whole interpreter and lose the script's unsaved state. No file differs: every call that KiCad survives gives the same result.
- Test: `cargo xtask pcbnew-compare` holds every call of these classes that the oracle survives (`LINE_READER.*`, `FILE_OUTPUTFORMATTER.*`, `GAL_SET.*`, `PLOT_PARAMS.*`); the crash cases cannot run in the oracle.
- Decided: 2026-11-23, lane plugins (proposed; the orchestrator confirms).

### Python LSET: addLayer and removeLayer with a negative position

- Lane: plugins
- Reason class: crashes
- KiCad source: `include/base_set.h` (`BASE_SET::set`, `BASE_SET::reset`: `pos >= size()` with a negative `size_t` resizes the bit set to a huge size)
- KiCad does: `LSET.addLayer(-1)` and `LSET.removeLayer(-1)` end the Python process of KiCad (the resize of the bit set fails).
- Kelvin does: both raise `MemoryError`.
- Why: a script that passes an unset layer would end the whole interpreter. No file differs: every call that KiCad survives gives the same result.
- Test: `cargo xtask pcbnew-compare` holds every `LSET` call that the oracle survives (`lset.*`); the crash cases cannot run in the oracle.
- Decided: 2026-11-23, lane plugins (proposed; the orchestrator confirms).

## Lane shell

### Python UTILS_STEP_MODEL: the box and the file of a STEP model without OpenCascade

- Lane: shell (finish)
- Reason class: cannot exist outside KiCad's own program (also: crashes)
- KiCad source: `pcbnew/python/scripting/pcbnew_utils_3d.cpp` (`UTILS_STEP_MODEL::GetBoundingBox` with `BRepBndLib::Add`, `Translate` and `Scale` with `transformDoc` (`BRepBuilderAPI_GTransform`, `ShapeCustom::ScaleShape`), `SaveSTEP` with `STEPCAFControl_Writer`)
- KiCad does: the box is OpenCascade's box of the exact surfaces. `Translate` and `Scale` rebuild each shape through `BRepBuilderAPI_GTransform`, which turns every surface into a B-spline, so the box of a model with curved faces follows the control points: after `Translate(0,0,0)` the box of KiCad's own library models grows by up to 12.8 mm (133 of 299 models), after `Scale` on 28 of 299. `SaveSTEP` writes the exact surfaces and closes the documents, so every call on the model after it ends the process. A script that gives a number that is not a double to `Translate` or `Scale` gets a `TypeError`; `Scale(0)`, `Scale(inf)` and `Scale(1e300)` end the process.
- Kelvin does: the box is the box of the triangles of Kelvin's STEP loader and of the extreme points of its edge curves, widened by 1e-7 times the scale (KiCad's shape tolerance). `Translate` and `Scale` keep an exact scale and offset, so the box moves exactly. `SaveSTEP` writes triangular planar faces (one solid for each colour group, the colour as a styled item), and the model stays usable after it. The file is larger than KiCad's (up to 16 MB for a library model). `Scale(0)`, `Scale(inf)` and a `NaN` give the same `SaveSTEP` result `False` as an unwritable file, and a box that follows the arithmetic.
- Why: the user decided on 2026-11-24 that Kelvin does not link OpenCascade. The box of KiCad depends on its surface classes and cannot be the same in any other program.
- Test: `cargo xtask pcbnew-compare --step` (13 stock models, 10 moves each, saved and reloaded: 333 of 333 calls equal on `interf_u`; the gate compares the box of Kelvin with the untouched box of KiCad moved exactly, with Kelvin's box inside KiCad's to 1e-6 and KiCad's box larger by at most 20 % of the longest side; measured on 299 stock models: Kelvin's box is never larger than KiCad's, KiCad's is larger on 44 by at most 17.8 %; the gate prints how often the box of KiCad differs from that); engine tests `the_box_of_a_cube_in_inches_is_its_corners_in_millimetres` and `a_saved_cube_loads_again_with_its_box_scaled_and_moved_and_keeps_its_red_top`.
- Outputs: a file from `SaveSTEP` loads again in Kelvin and in KiCad's Python (40 of 40, the two boxes equal to 3e-13). The file differs from KiCad's file by its faces, as its geometry has no exact surfaces.
- Decided: 2026-11-24, the user (no OpenCascade); the orchestrator confirms the entry.

## Polish wave 2

### Annotate that changes no reference: no modified flag and no undo entry

- Lane: polish/words (agent PB)
- Reason class: none of the three. The polish brief (`docs/polish/ranked.md` wave 2, item 7, finding F8 of `docs/polish/audit.md`) orders it: "annotate on an annotated design reports nothing changed and does not mark the file edited. Keep KiCad's file result."
- KiCad source: `eeschema/annotate.cpp` `SCH_EDIT_FRAME::AnnotateSymbols` (`aCommit->Modify` for every symbol of the scope, then `OnModify()`)
- KiCad does: records every symbol of the scope in the commit, so an annotation that changes nothing still makes an undo entry and marks the schematic modified.
- Kelvin does: `modify_symbol` in `crates/engine/src/core/sch_annotate.rs` records a symbol through `Commit::modify_changed`, so only symbols whose reference changes are recorded. The same function serves Clear Annotation and the increment, so a clear of a cleared schematic records nothing too. An annotation that changes nothing has an empty diff; the app says "Nothing changed: the design was already up to date." (`crates/app/src/shell/words.rs`, `REPORTS_NO_OP`).
- Why: an edited flag and an Undo for nothing tell the user that the design changed, and a save then rewrites an equal file.
- Test: engine test `annotation_records_every_symbol_as_kicad_and_counts_the_changed_ones` (`core/sch_annotate/tests.rs`, now: an annotation that changes nothing records nothing and leaves the schematic unmodified); app picture `D:/kelvin/polish/words/after/t04-annotate-erc__04-click-annotate.png`.
- Outputs: the messages, the `changed` count and the saved file are KiCad's. A symbol whose reference changes is recorded as before.
- Decided: the polish brief of the orchestrator, 2026-12-01.

## Polish wave 5

### Symbol and footprint choosers: ranking and loading

- Lane: polish find (agent PD)
- Reason class: none of the three; the orchestrator's polish brief of 2026-12-01 (Wave 5, pains 8 and 21) orders it. The orchestrator confirms the entry.
- KiCad source: `common/lib_tree_model.cpp` (`LIB_TREE_NODE::AssignIntrinsicRanks`, `SortNodes`, `UpdateScore`), `common/lib_tree_model_adapter.cpp` (`UpdateSearchString`)
- KiCad does: the chooser loads every library before it opens, scores each item by KiCad's matchers and sorts by score, then by name. A plain query such as "cap", "capacitor" or "0603" puts a part whose description or a longer name matches before the basic device.
- Kelvin does: the chooser opens at once and lists what is loaded; the libraries load in the background and the list completes when they are loaded (`chooser_search` in `crates/engine/src/library/search.rs`). Items pass KiCad's matcher filter, then rank by the worst level of the typed words: the whole query is the name, a word is the name, a whole word in the name, a whole word in the keywords, a name prefix, a part of the name, a whole word in the description, anything else; then by the shorter name, KiCad's score, and KiCad's name order. The matched letters of the name are marked. KiCad's `search` stays as it was for every other caller.
- Why: the user of a chooser types the basic part ("r", "cap", "led", "0603") and expects it first; the old chooser blocked the window for up to 0.8 s at the first key.
- Test: `chooser_search_tests::the_choosers_put_the_exact_and_the_whole_word_match_first_and_the_basic_part_for_a_plain_query` (40 queries), `chooser_search_tests::a_chooser_row_marks_each_typed_word_in_the_name`.
- Outputs: none. No file and no command output changes; only the order of the chooser's list on screen.
- Decided: 2026-12-01, the orchestrator's polish brief.

## Polish wave 6b

### Context menu of the board and schematic canvas: opens on the press when the right button drag is "none"

- Lane: polish/feel-chrome-2 (agent PL)
- Reason class: none of the three; the orchestrator's brief for wave 6b (item 6) orders it.
- KiCad source: `common/tool/tool_dispatcher.cpp` (`TOOL_DISPATCHER::DispatchWxEvent`, the right button up with no drag opens the context menu), `common/tool/action_menu.cpp`
- KiCad does: opens the context menu when the right button comes up and the pointer did not drag.
- Kelvin does: when the Mouse setting of the right button drag is "none" (`input_mouse_right` 0), the menu opens when the right button goes down (`El::secondary_on_down`, `menu_on_press` in `crates/app/src/shell/stage.rs`). A release more than 6 points from the press chooses the item under the pointer; a release that did not move leaves the menu open. With pan or zoom set, the menu opens on the release as in KiCad.
- Why: a press, drag and release over an item is the quick way to choose from a context menu on Windows and macOS, and no drag means nothing else with this setting.
- Test: `chrome_feel_tests::a_right_press_opens_the_menu_at_once_and_a_release_over_an_item_after_a_drag_chooses_it`, `a_plain_right_click_with_the_setting_none_opens_the_menu_on_the_press_and_leaves_it_open`, `with_the_pan_setting_the_menu_still_opens_on_the_release`.
- Outputs: none. No file and no command output changes.
- Decided: the brief of wave 6b, 2026-12-01.

## Lane router

### The router's time limits inside `board.autoroute` count work, not time

- Lane: pf-router
- Reason class: none of the three; `board.autoroute` is Kelvin's own command (KiCad has no autorouter). The entry exists because the same code serves the interactive router, where KiCad's behaviour is a wall-clock limit.
- KiCad source: `pcbnew/router/time_limit.cpp`; `pns_shove.cpp` (shove time limit, 1000 ms), `pns_walkaround.cpp` (cluster, 100 ms), `pns_topology.cpp` and `pns_diff_pair` topology (branch following, 500 ms)
- KiCad does: ends a step of the router when the wall clock passes the limit.
- Kelvin does: the same in the interactive router. Inside `board.autoroute` only (`time_limit::deterministic()`, set in `route` of `crates/engine/src/core/pcb_route_auto.rs` and nowhere else; the flag is per thread and restored on return), a limit of N ms is N times 500 collision pairs (`router/time_limit.rs`).
- Why: with a wall clock, the same call on a loaded machine gives other copper.
- Test: `the_same_autoroute_after_an_undo_gives_the_same_copper` (`core/route_safety_tests.rs`); `pns-regressions` and `route-oracle` run the interactive path with the flag off.
- Outputs: no output of the interactive router changes. The copper of `board.autoroute` has no KiCad counterpart.
- Decided: 2026-12-08, the orchestrator.

## Results that KiCad itself does not repeat

These are not choices of Kelvin. KiCad orders some results by the heap addresses of its objects, so two runs of KiCad can give different results, and no program outside KiCad can give the same order. Kelvin uses a fixed order. A gate may take such a result as equal apart from order only with the proof of rule 28 (f) of `docs/briefs/lanes.md`: two runs of KiCad that differ on the same input. This part of the file is the one place where an order in an output can differ; each entry names the proof.

| Result | KiCad source | What differs | Proof and gate |
| --- | --- | --- | --- |
| ERC markers of the pointer-order types: `different_unit_net`, `no_connect_connected`, `pin_not_connected`, `net_not_bus_member`, `multiple_net_names`, `power_pin_not_driven`, `wire_dangling` (`POINTER_ORDER_TYPES` in `xtask/src/erc.rs`) | `eeschema/connection_graph.h` line 267 (`std::set<SCH_ITEM*> m_drivers`) and line 309 (`std::set<SCH_ITEM*> m_items`) | which item of a net or subgraph a marker names, the count of `net_not_bus_member` and `pin_not_connected` on a few files, and the order of markers. Kelvin walks these sets in the order of the file and, where KiCad walks an R-tree, in R-tree order (`geom/rtree.rs`, `Cursor`). | `cargo xtask erc-proof <file> <runs>` runs the KiCad program several times on a private copy and keeps the runs in `D:/kelvin/oracle/erc-work/pointer-proof/<file>/`. A type is proven by a file whose runs differ among themselves in it: `different_unit_net` (`io_driver_8x`), `no_connect_connected` (`vme-wren`), `pin_not_connected` (`issue6588`, `issue17870` 16 runs, `netlists/video/graphic` 4 runs, `rams` 16 runs), `net_not_bus_member` (`issue25406`, `cm5_minima/USB`), `multiple_net_names` (`issue22694`), `power_pin_not_driven` (`bus_junctions`, `io_driver_8x`), `wire_dangling` (`erc_wire_endpoints`, `issue17870`). Gate `erc-compare` (`equals_a_proof_run`): a file is "equal apart from KiCad's pointer order" when each type equals that type in one kept run; gate 12 of 2026-11-19: equal 360, pointer order 61, different 1, no oracle 2 |
| ERC markers of the type `multiple_net_names` in `sch erc` of the jobset and of `cli-jobs-compare` (`One-Air-Max`, 2 cases) | `eeschema/connection_graph.h` line 267 | the item that the second `[multiple_net_names]` marker names (`#PWR066` in KiCad, `#PWR091` in Kelvin) | `cargo xtask erc-proof One-Air-Max 3` (2026-11-22): the 3 runs of KiCad on `demos/openair-max/One-Air-Max.kicad_sch` differ among themselves in `multiple_net_names` and in no other type. `cli-jobs-compare "sch erc"` compares a report apart from the items of the pointer-order types: 4 equal, 2 equal apart from order, 0 different |
| DRC reports of `kicad-cli pcb drc` and of a jobset: the order of the markers of the providers that KiCad runs on its thread pool (copper clearance, hole clearance, solder mask, zone connections) | `pcbnew/drc/drc_test_provider_copper_clearance.cpp` lines 704 to 706, 944 to 998, 1011 and 1237 (`GetKiCadThreadPool`, `submit_loop`); `drc_test_provider_solder_mask.cpp` lines 758 to 760; `drc_test_provider_zone_connections.cpp` lines 346 to 347 | the order of the markers in a report, and which markers fill an error limit when both reports hold the limit. Kelvin runs each provider on one thread and reports in board order. | three runs of the KiCad program on `microwave` (runs 1 and 3 agree, run 2 swaps two markers; `D:/kelvin/tmp/checks-mw`). Gates: `reorderable` (`xtask/src/cli_jobs.rs`, paths of `pcb drc` and of `out/drc/` and `out/erc.rpt`) compares the same violations in another order as "equal apart from the violation order"; `cargo xtask drc-compare` compares markers as multisets; a type that both reports hold at the error limit is compared by count (`xtask/src/drc.rs`) |
| DRC marker items of `solder_mask_bridge` and `creepage` (`RACE_CHOSEN_ITEMS` in `xtask/src/drc.rs`) | `pcbnew/drc/drc_test_provider_solder_mask.cpp` lines 758 to 760 (thread pool); `drc_test_provider_creepage.cpp` and `drc_creepage_utils.cpp` (graph built on the pool, connections ordered by pointer) | which items a marker names | `solder_mask_bridge`: three runs of the KiCad program on each of seven boards (2026-11-18, `D:/kelvin/tmp/maskrace`) named different items in the same markers, and one-thread runs (`MaximumThreads=1`) equal Kelvin on all seven. `creepage`: `cargo xtask drc-proof qa/data/pcbnew/issue20480 4` (2026-11-22): the 4 runs of KiCad differ among themselves in the type `creepage` and in no other; the runs are in `D:/kelvin/oracle/drc-runs/qa/data/pcbnew/issue20480/issue20480/proof0.json` to `proof3.json`. The gate compares both types by item count
| DRC marker items of `length_out_of_range`, `skew_out_of_range`, `diff_pair_uncoupled_length_too_long` and `too_many_vias` (`POINTER_ORDERED_ITEMS` in `xtask/src/drc.rs`) | `pcbnew/drc/drc_test_provider_matched_length.cpp` lines 338 and 382 (`std::set<BOARD_CONNECTED_ITEM*>`; `checkViaCounts` names the last item of that set); `drc_test_provider_diff_pair_coupling.cpp` lines 272 and 584 | which item a marker names first. Kelvin orders these sets by the order of the file. | `cargo xtask drc-proof <board> <runs>` (2026-11-22; it names the types whose markers differ between runs, the item names and positions included): `skew_out_of_range`: `skew_group_matched_drc`, `skew_within_diff_pairs_drc` and `issue18045/test_proj`, 6 runs each, the type differs in each; `length_out_of_range` and `diff_pair_uncoupled_length_too_long`: three runs on `demos/vme-wren` (`proof0.json` to `proof2.json` in `D:/kelvin/oracle/drc-runs/demos/vme-wren/vme-wren/`) have the same count of markers (34 and 6) and different items in both types (the type `connection_width` differs too, which the gate already masks). The gate compares these three types by item count. `too_many_vias` (2026-11-24): four runs of the KiCad program on each of the fixtures `via-count` (board `qa/data/pcbnew/issue5830`) and `geometry` (board `qa/data/pcbnew/issue23550`) name different items in the same markers (`via-count`: the `GND` marker names the via `a4a27297`, `fd1d9652` or `bbbf73cd`, and a run of 2026-11-20 named a track for each `too few` marker where the runs of 2026-11-24 name a pad; `geometry`: runs 1, 3 and 4 name the vias `bd4fe635` and `dbcfe91a`, run 2 names the tracks `dfb8c4b4` and `17bcac06`); the runs are in `D:/kelvin/oracle/drc-runs/fixtures/drc-rules/<fixture>/proof0.json` to `proof3.json`. The gate compares the type by item count |
| The length of a `fromTo()` rule (`# path-chosen: <rule>` in the fixture header of `drc-rules`) | `pcbnew/connectivity/from_to_cache.cpp` lines 76 to 206 (`uniquePathBetweenNodes` takes the first path in `CN_ITEM::m_connected` order); `connectivity_items.h` line 243 (`std::lower_bound` on `CN_ITEM*`) | the path, and so the length in the message of the marker. Kelvin keeps the connected items in the order of creation. | three runs of the KiCad program on `demos/vme-wren` (2026-11-18) gave 16.2388, 16.2388 and 16.2074 mm for `length_DDR_CMD_IC13_To_IC5` and 17.5883, 17.5883 and 17.6196 mm for a second net; the fixture `nets` gave 25.2856 to 25.3813 mm over its runs. The gate masks `actual N mm` of the listed rules in both reports and compares the rule, the items and the count; `pair_run_variance` (`xtask/src/drc.rs`) pairs an extra marker with a missing one through the runs in `D:/kelvin/oracle/drc-runs/` |
| The crossing marker of `TestBoardOutlinesGraphicItems` (open Edge.Cuts shapes) | `pcbnew/convert_shape_list_to_polygon.cpp` line 1217 (`std::set<PCB_SHAPE*> openShapes`) and line 693 | which shape of the chain a crossing marker names, and the gap in its message. Kelvin takes the shape that comes first in the file. | three runs of the KiCad program on `qa/data/pcbnew/issue24078` (2026-11-18, `D:/kelvin/tmp/outline24078`) named each of the three curves once (`4f2a43e9` with a gap, `78b64bdc` and `95a055db` without); stored in `D:/kelvin/oracle/drc-runs/qa/data/pcbnew/issue24078/issue24078/`; `pair_run_variance` pairs the markers |
| The switchers of the layer presets and of the 3D viewports (Ctrl+Tab in the board view and in the 3D viewer, Alt+Tab in the 3D viewer) | `common/dialogs/eda_view_switcher.cpp` (the popup ends when the held key is released, `wxGetKeyState`); `3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp` `TryBefore` | how the popup ends. Rune reports a key and its modifiers and no key release, and Windows takes Alt+Tab, so the popup stays open: Tab or Down and Shift+Tab or Up move the choice, Enter or a click applies it, Escape closes it. Ctrl+Shift+Tab also opens the viewport switcher. The list, its order of use and the applied result are KiCad's. | tests `ctrl_tab_opens_the_switcher_on_the_last_used_preset_tab_walks_the_list_and_enter_applies_it` and `ctrl_tab_in_the_3d_viewer_lists_the_layer_presets_in_the_order_of_use_and_enter_applies_the_chosen_one` (2026-11-23); no file differs. |
| ERC marker of the type `bus_to_net_conflict` in `qa/data/eeschema/erc_test_dynamic_power_symbol_subsheet.kicad_sch` (1 case, 2 differences) | `eeschema/connection_graph.h` line 267 (`CONNECTION_SUBGRAPH::m_items`, a `std::set<SCH_ITEM*>`); `eeschema/connection_graph.cpp` | the item that the marker names: KiCad names the label `REF_NODE`, Kelvin names the wire `79105409`. The first item of the set is the one with the lowest heap address, and no program outside KiCad can compute that. | `cargo xtask erc-proof erc_test_dynamic_power_symbol_subsheet 10` (2026-11-22): 10 runs of KiCad agree with each other, so the type is not proven unstable on this machine; the order still depends on heap addresses. `cargo xtask erc-compare` lists the case under `KNOWN_DIFFERENT`. Decided: 2026-11-23 12:59, the orchestrator (rule 37). Kelvin keeps its stable order. |
| Repeat Last Item (Insert) on a group of the schematic | `eeschema/tools/sch_edit_tool.cpp` `RepeatDrawItem`; `eeschema/sch_item.cpp` `SCH_ITEM::Duplicate`; `eeschema/sch_group.cpp` `SCH_GROUP::Clone` | KiCad's copy of a group holds the member pointers of the source, so the copy lists the same members and a saved file would hold two groups over the same member uuids (the user's grouping is corrupted). Kelvin copies each member (new uuid, moved by the offset) and puts them in a new group. | engine test `a_repeated_group_copies_its_members_into_a_new_group` (`core/sch_repeat/tests.rs`). Accepted by the orchestrator, 2026-11-23. |
| Update Schematic from PCB: the clean-up after a pin swap | `eeschema/tools/backannotate.cpp` `applyPinSwaps` (`m_frame->Schematic().CleanUp( aCommit )`); `eeschema/schematic.cpp` `SCHEMATIC::CleanUp` | KiCad cleans the screen of the sheet that the editor shows (`GetCurrentScreen()`), not the screen of the symbol; a pin swap in a symbol of another sheet leaves its own wires untidy and merges wires of the sheet on view. A command has no sheet on view. Kelvin cleans the screen of the symbol. KiCad adds no junction here (a pin has no connection point, so `TrimOverLappingWires` and `AddJunctionsIfNeeded` on the swapped pins do nothing), and Kelvin adds none. | engine tests `a_pin_swap_on_the_board_moves_the_pins_of_the_symbol_when_the_preference_allows_it` and `a_pin_swap_adds_no_junction_and_merges_the_wires_of_its_own_sheet` (`core/sch_back_annotate_swaps_tests.rs`, root sheet only). Decision of lane schematic, 2026-11-23; corrected 2026-11-24; the orchestrator may reverse it. |
| Custom rules editor (Setup, Board Setup, Custom Rules): two rules of one name, one condition and one layer source | `pcbnew/drc/rule_editor/drc_rule_saver.cpp` `GenerateRulesText` (groups the entries by rule name, condition and layer source and writes each group as one rule); `drc_rule_loader.cpp` `LoadFromString` | KiCad rewrites two rules with the same name and condition as one rule with both constraints, so a saved file differs in structure from the loaded one (`qa/data/pcbnew/issue20480`: two `mains1` rules). Kelvin keeps the index of the source rule on each loaded entry (`source_rule`) and groups by it too, so the two rules save as two rules; the footer notice of a merge does not appear for them. The mode `Mode::KiCad` of the engine keeps KiCad's grouping. | engine test `kelvin_mode_saves_two_rules_of_one_name_and_condition_as_two_rules` (`pcb/drc/rule_editor/tests.rs`); `cargo xtask rule-editor` (2026-11-23): Kelvin as loaded 54 same, 0 different (was 53, 1). Order of the orchestrator, 2026-11-23 09:52. |
| PNS regression player (`xtask/src/pns/pns_log_file.rs`): the `net` field of a logged item | `qa/tools/pns/pns_log_file.cpp` `parseCommonPnsProps`; `pcbnew/router/pns_item.cpp` `ITEM::Format` | KiCad 10 writes `net NAME` and reads the field with `wxAtoi`, so each net of a log that 10.0.8 wrote becomes 0 in KiCad's own player and no logged item equals a routed item. The Kelvin player takes the name (also with spaces) first and the number as a fallback for old logs. | `cargo xtask pns-regressions`: `STRICT SUMMARY: 9/10` on the logs of `xtask/fixtures/pns/`; no file of the user and no output of Kelvin changes (a test tool). Decision of lane checks, 2026-11-23; the orchestrator may reverse it. |
| Sheets of a file that Import Sheet or Draw Sheet from File brings in: the file names of its sub-sheets | `eeschema/sheet.cpp` `SCH_EDIT_FRAME::LoadSheetFromFile` (the loop over `loadedSheets` that makes names relative to `Prj().GetProjectPath()`) | KiCad writes the name of each first-level sub-sheet relative to the project folder, also when the sheet that holds it lies in another folder, where the name then points to a wrong file. Kelvin writes it relative to the folder of the screen that holds the sheet (the copy in the project folder for Draw Sheet from File, the current sheet's file for Import Sheet). The two are equal when that screen lies in the project folder. | engine tests `a_sheet_drawn_from_a_file_of_another_folder_takes_its_sub_sheets_from_there_with_a_relative_file_name_and_new_page_numbers` and `an_imported_sheet_with_sub_sheets_adds_the_sheet_and_loads_its_file_where_the_source_keeps_it` (`core/sch_import_tests.rs`). Lane schematic, 2026-11-24. |
| Tuning path assembly from a via (`find_lines_from_via`): the order of the colliding segments and arcs | `pcbnew/router/pns_topology.cpp` `TOPOLOGY::findLinesFromVia` over `NODE::QueryColliding`, `pcbnew/router/pns_node.h` `NODE::OBSTACLES` (`std::set<OBSTACLE>`) | KiCad walks the obstacles in the order of the heap addresses of the items, which no file stores and which changes between runs. The order decides the orientation of the assembled line that holds an arc, and with it the arc re-polygonization of the via clip (`clipLineToVia`): `drc_skew` pattern `8dbb7323` has a start point 166 nm off and a saved skew of +13 nm in KiCad against -18 nm. Kelvin visits the arcs first, then the segments, each in item order. This order gives the saved result of the KiCad 10.0.8 GUI on `drc_skew` (3 of 3 patterns equal) and the same result as before on `jetson` (167 of 167), `vme-wren-qa` and `vme-wren-demo` (89 of 89 each) and the other oracle boards. | engine test `topology_assemble_tuning_path_from_a_fanout_via_starts_with_the_arc` (`router/tests/tuning_path.rs`); `cargo xtask generators-gui`. Lane checks, 2026-11-25. |
| Canvas navigation in the Kelvin preset | `common/view/wx_view_controls.cpp` `WX_VIEW_CONTROLS::onWheel` and `common/view/zoom_controller.cpp` | On macOS, precise two-finger scroll pans and Command-scroll zooms under the default mouse bindings. Steady zoom uses 1.2× per wheel step at automatic speed, preserves fractional deltas and ignores acceleration. A change in gesture stops momentum. Native pinch keeps its own gain. The KiCad preset retains its wheel controller. This changes the viewport only. | `crates/app/src/canvas/wheel.rs`, `canvas/physics_tests.rs` and `shell/mouse_drag_tests.rs` cover modifiers, event grouping, reverse steps and anchoring. Editor UX decision, 17 December 2026. |
| Trackpad gestures and framing in Kelvin | `3d-viewer/3d_canvas/eda_3d_canvas.cpp`, `common/gal/hidpi_gl_3D_canvas.cpp` and `common/view/wx_view_controls.cpp` | In 3D and footprint previews, precise scroll pans by fractional pixels. On Mac, Command-scroll zooms around the pointer at the board rate and Option-scroll orbits. A change of gesture drops momentum. A two-finger double tap fits the current editor, board or preview immediately. Opening and fitting the 3D board leave room for the palette. Mouse detents keep the 1.1× step in 3D. No design data changes. | `crates/app/src/viewer3d/navigation.rs`, `viewer3d/stage.rs`, `viewer3d/studio.rs` and `shell/mouse_drag_tests.rs`. Replayed on the Mac build on 17 December 2026. |

The owner lanes complete this table (source lines, the name of each proof) in their ledger slice for this file.

## Polish wave 6b

### Canvas feel: hover look, cursor shapes, handle look

- Lane: polish feel canvas (agent PK)
- Reason class: none of the three; the orchestrator's polish brief of 2026-12-01 (Wave 6b, the feel of the canvas) orders it. The orchestrator confirms the entry.
- KiCad source: `common/tool/selection_tool.cpp` (no hover look in the select tool), `common/tool/actions.cpp` and `common/tool/tool_manager.cpp` (`SetCurrentCursor`: the select tool shows KiCad's own cross-hair or the arrow by the setting, the draw tools show the pencil cursor, the move shows the moving cursor), `pcbnew/tools/pcb_point_editor.cpp` and `eeschema/tools/sch_point_editor.cpp` (square handles with no hover or pressed look).
- KiCad does: the item under the pointer shows nothing until it is clicked; the cursor of the canvas is the same for every state of the select tool; a handle looks the same at rest, under the pointer and while it is dragged.
- Kelvin does: the select tool draws a quiet outline (the box of a footprint, a pad, a text, a schematic item; a halo along a straight track) round the item that a click would pick (`crates/app/src/shell/tools/hover.rs`); the cursor is the arrow in the select tool, the move cross while a move or a footprint placement runs, the text bar in the text tools, the magnifier in Zoom to Area, the grabbing hand during a pan, the cross everywhere else, and the resize arrows over the handles of a rectangle (`crates/app/src/shell/tools/cursors.rs`); a handle grows by one point under the pointer and fills with the accent colour while it is dragged (`point_edit::overlay`).
- Why: the polish brief orders the answer of the item under the pointer within one frame and a distinct cursor for every tool; none of this changes what a click selects or what a tool does.
- Test: `select::tests::the_pointer_over_an_item_hovers_it_in_both_editors_and_leaving_it_clears_the_hover`, `cursors::tests::each_tool_has_its_cursor_and_the_select_tool_has_the_arrow`, `cursors::tests::a_pan_shows_the_grabbing_hand_and_the_arrow_comes_back_after_it`.
- Outputs: none. No file and no command output changes; the pictures on screen and the pointer shape differ.
- Decided: 2026-12-01, the orchestrator's polish brief.

### Keys jump and the pointer glides to a violation

- Lane: polish feel canvas (agent PK)
- Reason class: none of the three; the polish brief of 2026-12-01 (Wave 6b, item 7) orders it.
- KiCad source: `pcbnew/drc/drc_tool.cpp` and `eeschema/tools/erc_tool.cpp` (the view centres on the marker at once; KiCad has no animation).
- KiCad does: the view jumps to the violation.
- Kelvin does: a violation chosen with the pointer glides to its place in about 0.18 s; one chosen with a key (Enter in the list, the next-marker keys, a keystroke in the rule editor) jumps (`State::click_violation`, `travel_to_violation_scrolling`).
- Why: motion explains a change only when the pointer causes it; a key never animates.
- Test: `checks::run_tests::a_jump_to_a_violation_started_by_a_key_jumps_and_one_started_by_the_pointer_glides`.
- Outputs: none.
- Decided: 2026-12-01, the orchestrator's polish brief.

## Lane ship (v0.2)

### Restoring an auto-save copy is atomic

- Lane: ship
- Reason class: loses or corrupts work.
- KiCad source: `common/eda_base_frame.cpp` (`doAutoSaveRecovery`, `wxCopyFile` onto the user's file).
- KiCad does: copies the auto-save file over the board or schematic in place. A process that dies during the copy leaves a truncated file with a newer time than the copy, so the recovery is not offered again.
- Kelvin does: writes the copy to a sibling temporary file, flushes it and renames it over the file (`crates/app/src/autosave.rs` `restore` and `keep_both`, `kelvin_engine::atomic_file::copy`).
- Why: the truncated file is the user's only board.
- Test: `kill_mid_save::a_process_killed_during_autosave_save_or_restore_leaves_whole_files`.
- Outputs: the restored bytes equal the auto-save file.
- Decided: 2026-12-04, the v0.2 ship brief.

### Every write of a user file is atomic

- Lane: ship
- Reason class: loses or corrupts work.
- KiCad source: the writers that call `wxFFile`, `std::ofstream` or `FILE_OUTPUTFORMATTER` on the target (the rule editor, the hotkeys file, the project archive, the legacy library writers, auto-save files, the regulator and simulator files, the plot, drill, netlist, position and export writers: `crates/engine/src/richio.rs` `write_text` and the direct `fs::write` export sites under `crates/engine/src/pcb/export`, `crates/engine/src/pcb/plot`, `crates/engine/src/sch/plot` and `crates/engine/src/jobs`).
- KiCad does: truncates the file and writes it in place in several of these places.
- Kelvin does: routes them through the port of `KIPLATFORM::IO::AtomicWriteFile` (`crates/engine/src/atomic_file.rs`), which also keeps symbolic links and permissions. `pcb stitch` writes through it too.
- Why: `kill -9` during `kelvin pcb upgrade --force` of `jetson-agx-thor-baseboard` left an empty board in 4 of 8 trials before the change.
- Test: `atomic_file::tests`, `kill_mid_save`.
- Outputs: the same bytes as before.
- Decided: 2026-12-04, the v0.2 ship brief.

### No writer replaces a read-only file

- Lane: ship
- Reason class: loses or corrupts work.
- KiCad source: `libs/kiplatform/os/common/io.cpp` (`CommitTempFile`, lines 180 to 260); the editors test first (`pcbnew/files.cpp` line 982 `IsWritable`, `eeschema/files-io.cpp` line 844 `IsFileWritable`).
- KiCad does: the editors refuse to save a read-only file. The writer under them does not: it renames the new file over the old one (POSIX needs only a writable folder; on Windows it clears the read-only bit first), so `kicad-cli` replaces a read-only file. Measured with `kicad-cli` 10.0.8 on Windows, 2026-12-04: `pcb upgrade --force` and `sch upgrade --force` on files with the read-only attribute both ended with exit code 0 and changed the files; the attribute stayed.
- Kelvin does: `kelvin_engine::atomic_file::write` refuses a target that this user may not write (`access(W_OK)`, the read-only attribute on Windows), after it resolved a symbolic link. Every writer of Kelvin goes through it, the command line too: the upgrade jobs end with their save error.
- Why: a read-only file is the user's statement that it must not change; Kelvin refused it on the command line before it made its writes atomic.
- Test: `atomic_file::tests::a_read_only_file_is_refused_with_the_error_of_the_system_also_behind_a_link`, `jobs::upgrade::tests::a_forced_upgrade_of_a_read_only_file_is_refused_and_leaves_the_file`.
- Outputs: a writable file gets the same bytes. A read-only file is left as it was.
- Decided: 2026-12-04, the v0.2 ship brief and its critic.

### The first save of a project backs it up

- Lane: ship
- Reason class: loses or corrupts work.
- KiCad source: `common/settings/settings_manager.cpp` (`GetBackupRootForProject`, `BackupProject`, `TriggerBackupIfNeeded`), `common/settings/common_settings.cpp` (`auto_backup.*`).
- KiCad does: makes no copy of the files as they were before this program first changed them. It backs up after a save: with the incremental format (the default) into the local history, with the zip format into the backup folder.
- Kelvin does: when a project opens, a background thread keeps the files as they are, once per project, and a save that comes first waits for it and says so. It follows KiCad's settings: off with `auto_backup.enabled`; with the incremental format a commit of the local history, tagged `Save_before-kelvin_1`, which KiCad's size limit keeps, in the folder that `auto_backup.location` names; with the zip format `<name>-before-kelvin-<time>.zip` in KiCad's backup folder for that location, a name that KiCad's retention does not count. Where the history cannot hold the files (a linked project file, no `git`, a history that stays locked for 10 s) the zip is written instead (`crates/engine/src/project/first_save.rs`).
- Why: an engineer who opens an only copy in a new program can return to it.
- Test: `project::first_save::tests`, `shell::saving::tests::a_save_that_finds_the_backup_still_running_says_so_and_saves_when_it_is_ready`.
- Outputs: no file that KiCad writes changes. The local history holds one more commit, or the backup folder one more zip.
- Decided: 2026-12-04, the v0.2 spec, Pillar 5, and its critic.

### A recovery is offered only for work that the files do not have

- Lane: ship
- Reason class: loses or corrupts work.
- KiCad source: `common/local_history.cpp` (`HeadNewerThanLastSave`, line 1374), `kicad/kicad_manager_frame.cpp` (lines 987 to 1013).
- KiCad does: offers the head of the local history whenever it is newer than every `Last_Save_*` tag, also when there is no tag at all, and makes Restore the default. It never looks at the files on disk. A history whose saves were never tagged (Kelvin 0.1 wrote such histories) or files that changed since (another program, `git pull`) are replaced by older ones on Enter.
- Kelvin does: `LocalHistory::recovery_offer` (`crates/engine/src/vcs/recovery_offer.rs`) offers only when a commit before the head carries a save mark, the head holds something that the files do not have, and not every file of that unsaved work was written over after the auto-save. Written over means that its bytes are no longer those that were on disk when the auto-save was made, which each auto-save records in `kelvin-disk-under-autosave` in the history folder (`<project>/.history`, or under the user's settings folder when the history is kept there); where there is no record for the head, the work is offered. No file time takes part in either decision; the time that the dialog names as the last save of the project files is the newest write of a project file that the session did not write itself, is not view state and is not later than the auto-save, else the time of the last marked save. When restoring would also replace a file whose bytes are neither those of the auto-save nor those of the last marked save, the dialog names the files and both times, and Keep Current Files is the default. The `.kicad_prl` file, which holds only view state, is never named as changed. A file that was on disk as the project opened and is gone counts as such a file too, and the dialog says that it was deleted; the dialog names every such file. KiCad's history never drops a deleted file and KiCad's restore writes all of them again. Kelvin's recovery leaves alone each file that was not on disk as the project opened and of which the auto-save holds the same contents as the last marked save: it is neither named nor written, so an old deletion or rename stays and does not move the default. The commit keeps it, and the restore from the history list writes it, as KiCad does. Each auto-save records the files that the project opened with; where there is no record for the head, every file counts as opened. The schematics and boards of the open project are written to the history store as the project opened them (memory holds only their ids), and the first history commit of a session, from an auto-save or a save, marks those contents as saved. Every other file of the project folder, also a document of another project in it, is marked as it is on disk at that commit, so a change to it between the open and that commit counts as saved. A held document that a recorded save has written since, and that this session did not edit, is marked as that save left it. A save records the schematics and boards that it wrote; the others keep their last saved bytes. Every save marks the history with what it wrote in the project folder. A save of only the project file, the rules file, a library table or a library of the project is a project save, and the edits that it did not write are auto-saved again after it. A save from the editor also notes each file that it writes, and the hash of its contents, in `kelvin-save-journal` in the history folder, and removes the note after its history commit. When a crash or an error stops a save, the files on disk that match the note from its start are the session's own: they are not named as changed, and a restore leaves alone each of them of which the auto-save holds nothing newer than what it held when the save started.
- Why: the default answer of KiCad's dialog replaced newer saved files with older auto-saved ones.
- Test: `autosave::tests::a_history_of_version_01_that_never_marked_a_save_is_not_offered_over_the_work_saved_since`, `autosave::tests::a_crash_between_the_writes_of_a_save_keeps_what_was_written_and_offers_the_rest`, the tests beside them, and `shell::attach::tests::a_save_by_an_agent_is_a_saved_state_and_not_a_change_from_outside`.
- Outputs: no design file differs. The history folder holds `kelvin-disk-under-autosave`, during a save `kelvin-save-journal`, and in its store the documents as opened. The local history holds a commit "Saved files" where the files or the documents as opened differed from its head. A save commit holds the last saved contents of each document that the save did not write, and a save that wrote no schematic and no board is a "Project Save" commit.
- Decided: 2026-12-04, the v0.2 ship brief and its critic.

### Auto-saved files default to Keep Current

- Lane: 0.2.1 autosave
- Reason class: loses or corrupts work.
- KiCad source: `common/eda_base_frame.cpp` (`doAutoSaveRecovery`, the "Restore Auto-saved" prompt), and the Backplane fork's PR 53 (`kicad/kicad_manager_frame.cpp`, `common/local_history.cpp` `HeadNewerThanProjectFiles`).
- KiCad does: makes Restore the default button of the prompt for auto-save files that are newer than the saved files, so one Enter replaces the project files. For the local history it offers the head whenever it is newer than the last save tag, without looking at the files on disk.
- Kelvin does: `check_autosave_files` (`crates/app/src/autosave.rs`) makes Keep Current the default, and Restore Auto-saved stays a button. `LocalHistory::checked_recovery_offer` (`crates/engine/src/vcs/recovery_offer.rs`) never names a last-save time that is later than the auto-save or that comes from the `.kicad_prl` view state, so the plain dialog cannot say that an older auto-save is newer than the saved files; a project file whose bytes changed after the auto-save keeps the warning form with Keep Current Files as default, and a file whose time alone moved (a sync, a `git pull` of the same bytes) does not hide the work. The plain dialog (nothing changed since) keeps Restore as default, because Restore there keeps a copy of the current files in the local history and replaces no file that changed after the auto-save.
- Why: Enter must never overwrite files that are newer than the copy. Backplane's report: headless saves never reach the history, so every later open offered a stale auto-save. Kelvin does not hide the offer on file times as the fork does: a sync tool that only touches times would then hide real unsaved work (pinned by `files_whose_times_alone_moved_after_the_autosave_still_leave_the_work_offered`).
- Cost: after a crash, Enter on the auto-saved files dialog keeps the saved files, and the user presses Restore to recover.
- Test: `enter_on_the_auto_saved_files_dialog_keeps_the_current_files` (`crates/app/src/autosave/tests.rs`), `a_project_file_that_only_moved_in_time_after_the_autosave_stays_offered_without_a_later_saved_time`, `a_view_state_file_rewritten_at_close_does_not_date_the_last_save_of_the_project_files` and `an_autosave_is_offered_after_a_crash_and_with_a_warning_after_a_save_outside_but_not_when_the_files_match_it` (`crates/engine/src/vcs/tests_history.rs`).
- Outputs: no file format, number or order differs.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### The update check of Kelvin has its own switch

- Lane: ship
- Reason class: loses or corrupts work (the user's setting for KiCad).
- KiCad source: `common/startwizard/startwizard_provider_privacy.cpp` (`NeedsUserInput`, `Finish`), `common/settings/kicad_settings.cpp` (`system.check_for_kicad_updates`).
- KiCad does: its setup wizard writes `system.check_for_kicad_updates` and `pcm.check_for_updates` to `kicad.json` and the two `do_not_show_again` prompts to `kicad_common.json`; the preference page writes the same keys.
- Kelvin does: Kelvin shares KiCad's settings folder, so its own switch is `update.enabled` in `kelvin.json`. The wizard asks while that key is absent, and no request goes out before it is `true`. Neither the wizard nor Preferences writes `check_for_kicad_updates` or the two prompts, so KiCad still asks its own questions. `pcm.check_for_updates` stays KiCad's key, written by the wizard and by Preferences as KiCad does: it is the setting of the shared Plugin and Content Manager.
- Why: unticking Kelvin's box switched off KiCad's update check, and the request to GitHub went out before the question was asked.
- Test: `update_notice::tests::no_request_goes_out_before_the_question_of_the_first_run_is_answered_with_yes`, `preferences::program_tests::the_kelvin_update_check_is_kelvins_own_switch_and_never_the_setting_of_kicad`.
- Outputs: `kicad.json` and `kicad_common.json` keep their values for these keys.
- Decided: 2026-12-04, the v0.2 ship brief and its critic.

### Kelvin installs its own updates

- Lane: updater (0.2.1)
- Reason class: cannot exist outside KiCad's own program (KiCad leaves updating to its installers and to the package managers of each system; Kelvin ships archives, with no installer).
- KiCad source: `common/dialogs/dialog_update_check.cpp`, `common/update_manager.cpp` (the check reads the version list and opens the download page; nothing is downloaded or installed).
- KiCad does: shows that a newer version exists and opens its download page.
- Kelvin does: when `update.enabled` is on, it also downloads the package of this platform in the background (8 MiB `Range` requests, resumed after a failure, HTTPS to GitHub's download hosts only, at every redirect, at most 2 GiB) and checks that `SHA256SUMS` carries a valid Ed25519 signature (`SHA256SUMS.sig`) of the update key compiled into Kelvin, that the package matches its line and says it is the release's version, and unpacks it. On Windows and Linux an install is a folder of versions (`app-<version>`) behind a small launcher; the new version is unpacked into its own folder, moved into place with one rename, and started by the launcher under watch (a desktop start that wrote its window mark and ended without drawing its first frame, or that crashed, is marked bad and the one before it runs; a start that is not a desktop start, one that is handed to a copy that is already open, and one that cannot be started are not judged). Nothing of a running version is replaced, and an old version is deleted only after a newer one opened, when no copy of it runs (it is moved to its own `retired-<id>` folder under the exclusive presence lock, checked against its file list there, and deleted only when nothing differs, otherwise put back). On macOS the helper copies the verified image beside the bundle, checks the signature and team of the staged bundle, and exchanges the two bundles with one atomic exchange while no Kelvin process of any user is open; the old bundle moves to `~/Library/Application Support/Kelvin/previous` and stays until the next update, which deletes it only when `codesign --verify --deep --strict` still passes on it. Nothing starts the old one again by itself on macOS (the Sparkle model). "Restart now" goes through the normal quit path (unsaved changes in any tab get the usual save prompt, and Cancel stops the update; an edit made after a tab was answered asks again) and installs the release that was on the card when the button was pressed; a plain quit also installs when the install switch is on or the user pressed "Download update", and never on a forced shutdown while any tab holds unsaved work that was not saved or discarded. A settings file that cannot be read is no consent, and a withdrawn consent is honoured at once even when the setting could not be written. The details, the folder layout and the limits are in `docs/release/updates.md`.
- Why: the owner's order of 2026-12-18, "make sure that there is auto updates, not just checks".
- Test: `update::tests::*`, `update::side::tests::*`, `update::bundle::tests::*`, `update::fetch::tests::*`, `update::swap::tests::*`, `update::journal::tests::*`, `update::unpack::tests::*`, `update::target::tests::*`, `kelvin-launcher` (`layout`, `launch`), `update_notice::tests::*`, the interactive `desktop_ack` test of `kelvin-app`, `shell::leaving::tests::*`, `shell::workspace::recheck_tests::*`, `shell::launch::tests::*`; end to end in `docs/progress/021-updater.md`.
- Outputs: no design file differs. Kelvin writes under `state/` inside its install folder (Windows and Linux), under `~/Library/Caches/kelvin/updates/`, `~/Library/Application Support/Kelvin/previous` and two hidden files and folders beside the bundle (macOS), and nothing in a project.
- Decided: 2026-12-18, the owner; the layout of 2026-12-19, the orchestrator.

### A history restore refuses a lock file of another user

- Lane: ship
- Reason class: loses or corrupts work.
- KiCad source: `common/local_history.cpp` (`checkForLockedFiles`, lines 2126 to 2171; `RestoreCommit`).
- KiCad does: counts a lock file only when `LOCKFILE( originalFile ).Valid()` holds, and `Valid()` is false for a lock file that exists already, so a restore writes over files that another user holds open.
- Kelvin does: refuses the restore for a lock file of another user or of an unknown owner, and ignores the locks of this user on this host, which Kelvin holds while it offers the recovery (`crates/engine/src/vcs/local_history.rs` `locked_files`).
- Why: the other user's open files change under them and their next save loses the restore or the restore loses their work.
- Test: `vcs::tests_history::a_restore_refuses_a_lock_file_and_an_unknown_commit`.
- Outputs: none.
- Decided: 2026-12-04, the v0.2 ship brief.

## Lane smooth (v0.2)

### Pointer moves that the router has not taken yet are coalesced to the latest

- Lane: smooth (`crates/app/src/shell/tools/route/loan.rs`, `send_move`)
- Reason class: event delivery, not router behaviour (the orchestrator's ruling I4 of round 4, 2026-12-04: "pointer coalescing under the real clock is event delivery"). The router, its steps and its outputs stay an exact port.
- KiCad source: `pcbnew/router/pns_line_placer.cpp` line 1555 (`LINE_PLACER::Move` feeds `MOUSE_TRAIL_TRACER::AddTrailPoint`); `pcbnew/router/router_tool.cpp` `performRouting` (one `Move` per motion event that wx delivers).
- KiCad does: it runs the router once for each motion event that reaches it. The OS already merges motion events while the program is busy: macOS keeps only the latest mouse-moved event, and Windows synthesizes `WM_MOUSEMOVE`. So the moves that KiCad's router sees already depend on how long each `Move` takes.
- Kelvin does: in a window with the real clock, a route move runs on the router thread. While it runs, the newer pointer positions wait as one, the latest, and that one runs next. Scripted runs (`--script`, `--scene`, headless) and the command and MCP API run every move in order (`s.loads_wait`).
- Why: a move that waits for every earlier move queues the head ever further behind the pointer on a large board (jetson: a move takes tens to hundreds of ms under load), which is the frozen route that the lane removes. KiCad's own input is merged in the same way, by the OS.
- Evidence (the second critic's review of 2026-12-04, `critic/smooth-2.md` I4): the committed track depends on the trail. On jetson, from the same start pad to the same final pointer (double click at 796,466), scripted runs give different first segments for three paths: `dense` (120 moves) `126,101 → 129,104 → 133.417,104 → 135.892,101.525`; `single` (one move) `126,101 → 127.175,102.175 → 134.355,102.175 → 135.005,101.525`; `detour` `126,101 → 129.4,104.4 → 133.017,104.4 → 135.892,101.525`. The last four segments are equal. Real-clock runs, 3 of 3: the router took 97 to 98 of the 120 moves and committed the same track as `dense`. On a slow board the posture of the first segment can still differ from what KiCad would show for the same hand motion, because Kelvin's move takes longer than KiCad's.
- Test: `pointer_moves_on_the_router_thread_coalesce_to_the_latest_and_show_what_the_ui_thread_shows` (`crates/app/src/shell/tools/route/worker_tests.rs`): the coalesced head equals the head of a direct route over the first and the latest move.
- Outputs: for a given sequence of moves no file, number or order differs. Scripts and the API take every move.
- Decided: 2026-12-04, the orchestrator (round 4 of lane smooth, item 5).

## Lane drccrash

### Expression chains longer than KiCad's stack

- Lane: drccrash
- Reason class: crashes (KiCad's own process dies).
- KiCad source: `common/text_eval/text_eval_parser.cpp` (`EVAL_VISITOR::operator()`, which calls `Accept` on both operands, and the `std::unique_ptr<NODE>` destructors), `common/libeval_compiler/libeval_compiler.cpp` (`COMPILER::prepareTree`).
- KiCad does: walks the expression tree recursively. The Lemon parsers bound the nesting of parentheses, prefix operators and right operands, but a left-associative chain such as `1+1+…+1` in a board text or `c || c || …` in a rule condition reduces as it goes and builds a tree as deep as the chain is long. `kicad-cli` 10.0.8 dies on such input: `pcb drc` and `pcb export svg` on `pic_programmer` with a board text `@{1+1+…+1}` of 5,000 or 50,000 terms, and `pcb drc` with a rule condition of 100,000 `1 > 2 ||` terms, end with exit 127 and no output (measured on the PC on 2026-12-04).
- Kelvin does: evaluates the left spine of a text expression in a loop (`EvalVisitor::evaluate`, `crates/engine/src/text_eval/visitor.rs`), drops it in a loop (`Drop for Node`, `crates/engine/src/text_eval/parser.rs`), and clears the rule tree's visit marks in a loop (`prepare_tree`, `crates/engine/src/libeval/codegen.rs`). The order of evaluation and of error returns is KiCad's, so the result is the one KiCad's recursion computes when its stack is large enough.
- Why: the recursion aborted Kelvin's DRC and plots on such a board too (exit 134, "has overflowed its stack", macOS).
- Test: `text_eval::tests::a_text_expression_chain_that_overflows_kicads_stack_evaluates`, `libeval::tests::a_condition_chain_that_overflows_kicads_stack_evaluates`.
- Outputs: none differ on input that KiCad finishes; on the input above KiCad writes nothing.
- Decided: proposed by lane drccrash on 2026-12-04 for the orchestrator (rule 37); listed in `docs/progress/v02-drccrash.md`.

## Lane bugs (v0.2): unbounded nesting in user files

KiCad has no bound in these four readers; it crashes or does not answer. The orchestrator confirms the entries; they are one commit.

### Nested text markup

- Lane: bugs
- Reason class: crashes
- KiCad source: `include/markup_parser.h`, `common/markup_parser.cpp`
- KiCad does: the PEGTL grammar parses the inside of each markup twice for each level, so about 40 levels of `~{` never finish, and deeper nesting runs out of stack.
- Kelvin does: `crates/engine/src/font/markup.rs` remembers where each markup ends, and reads a markup below level 100 as text.
- Why: one text item in a file would stop the program.
- Test: `libeval::tests_nesting::nested_markup_parses_in_the_time_of_its_length_and_keeps_its_stack`
- Outputs: every text of 100 levels or fewer gives the same nodes as KiCad.

### Nested lists in an s-expression file

- Lane: bugs
- Reason class: crashes
- KiCad source: `common/dsnlexer.cpp` and the parsers that read it, which recurse on the grammar of each format
- KiCad does: no file format of KiCad nests past a few tens of lists; a parser that skips an unknown section reads any depth.
- Kelvin does: `crates/engine/src/sexpr.rs` `parse` refuses a file with more than 1,000 open lists (`TooDeep`), because it builds the whole tree and dropping a tree of 200,000 levels overflows the stack.
- Why: a damaged or hostile file would end the process and the unsaved work in it.
- Test: `libeval::tests_nesting::a_file_of_nested_lists_is_refused_without_a_stack_overflow`
- Outputs: no file that KiCad writes nests that deep.

### Nested VRML nodes

- Lane: bugs
- Reason class: crashes
- KiCad source: `plugins/3d/vrml/v2/vrml2_base.cpp` and `vrml2_transform.cpp` (each node reads its children by recursion)
- KiCad does: the 3D model reader runs out of stack.
- Kelvin does: `crates/engine/src/pcb/model3d/vrml/v2.rs` `read_node` fails the model below 256 levels.
- Why: opening the 3D view of a board with such a model would end the process.
- Test: `libeval::tests_nesting::a_vrml_model_of_nested_groups_is_refused_without_a_stack_overflow`
- Outputs: none.

### A SPICE library that includes itself

- Lane: bugs
- Reason class: crashes
- KiCad source: `eeschema/sim/spice_library_parser.cpp` `SPICE_LIBRARY_PARSER::parseFile`
- KiCad does: follows `.include` with no memory of the files it is inside, until the stack ends.
- Kelvin does: `crates/engine/src/sim/library.rs` `parse_file` reports an include of a file that is being read and goes on with the next line.
- Why: one wrong line in a library would end the process.
- Test: `libeval::tests_nesting::a_spice_library_that_includes_itself_reports_it_and_keeps_its_models`
- Outputs: a library without a cycle gives the same models in the same order.

## Lane parity

### A schematic opened without a project file: the save names the bus aliases it drops

- Lane: parity
- Reason class: loses or corrupts work
- KiCad source: `eeschema/files-io.cpp` 207-210 (`SCH_EDIT_FRAME::OpenProjectFiles`, the comment "Do not allow saving a project if one doesn't exist": `if( !pro.Exists() && !legacyPro.Exists() && !( aCtl & KICTL_CREATE ) ) Prj().SetReadOnly();`), `common/settings/settings_manager.cpp` 1242-1243 (`SaveProject` returns false for a read-only project), `eeschema/schematic.cpp` (`AddBusAlias` keeps the aliases in memory, `updateProjectBusAliases` writes them only into the project), `eeschema/files-io.cpp` 1451-1455 (only Save As with "Create a new project for this schematic" creates the project: `Prj().SetReadOnly( !createNewProject ); SaveProjectAs(...)`).
- KiCad does: a KiCad 9 schematic opened without `<name>.kicad_pro` or `<name>.pro` gets a read-only project; the save writes the sheets in the KiCad 10 format, which keeps bus aliases only in the project file, and writes no project file. The aliases are gone from disk without a message. A schematic beside a legacy `<name>.pro` is not affected: its project is writable, and the save writes the migrated `.kicad_pro` with the aliases (Kelvin does the same, see `core/sch_project.rs`).
- Kelvin does: the files stay as KiCad writes them, and the loss is no longer silent.
  - App: Save, Save All and the save of "Save changes before closing?" of such a schematic first show "Save without a project file?", which names the number and the names of the aliases; "Create project file" (the default) runs the engine command `project.create`, which writes `<name>.kicad_pro` and `<name>.kicad_prl` as KiCad's Save As with "Create a new project for this schematic" writes them and opens the project, then saves; "Save without them" saves as KiCad does; "Cancel" writes nothing and keeps the editor open.
  - Agents (MCP `save` on the default surface and on `--full-tools`, attached agents through the same `save`): the save writes as KiCad does; each save that writes a sheet while the aliases have no project file to go to (KiCad rewrites every sheet of a KiCad 9 schematic on each save) carries a warning with their names and, on the default surface, a `next` hint that runs `edit` with `project.create`. The command is listed by `search` and run by `edit`; it adds no tool.
- Why: the exact port silently deletes bus aliases, which changes the netlist of the design (on the jetson demo, 7505 netlist lines).
- Test: `core::bus_aliases_tests::a_save_without_a_project_drops_the_bus_aliases_as_kicad_does_and_its_warning_names_them_and_the_recovery_call`, `core::bus_aliases_tests::project_create_writes_the_project_file_with_the_bus_aliases_and_the_sheets_and_the_save_after_it_keeps_them`, `mcp::a_save_of_a_schematic_without_a_project_warns_of_its_bus_aliases_and_project_create_keeps_them`, `ax::tests::a_save_that_drops_bus_aliases_warns_and_its_hint_runs_project_create_so_the_next_save_keeps_them`, `shell::project_less_save_tests` (Save, "Save without them", and the close prompt).
- Outputs: every file Kelvin writes equals KiCad's: "Save without them" and the agent `save` write the same sheets as KiCad's save and no project file. The project file of `project.create` is a port of KiCad's Save As; its bytes are `unverified: ` against KiCad (Save As runs only in KiCad's GUI, and no agent machine runs it).
- Decided: 2026-12-04, the orchestrator ("a deviation is allowed, but no file Kelvin writes may differ from KiCad's").

### Schematic formatting lengths outside their limits

- Lane: bench
- Reason class: loses or corrupts work
- KiCad source: eeschema/dialogs/panel_setup_formatting.cpp (TransferDataFromWindow), eeschema/schematic_settings.cpp (the PARAM_SCALED limits of drawing.default_text_size, drawing.default_line_thickness, drawing.pin_symbol_size)
- KiCad does: the Formatting page validates only the connection grid; a default text size, line width or pin symbol size outside its PARAM_SCALED limits is stored, and the next load of the project drops it for the default.
- Kelvin does: `schematic_formatting.set` refuses such a value with its range in mil and mm (`check_length` in `crates/engine/src/core/setup/sch_formatting.rs`).
- Why: the stored value is lost without a word at the next load, and the setup page already reads the default back, so the command would answer "applied" for a change that does not exist.
- Test: `schematic_formatting_writes_the_drawing_keys_and_the_design_reads_them` in `crates/engine/src/core/setup/tests.rs`.
- Outputs: every accepted value is stored as KiCad stores it; a refused call writes nothing.

## Lane p003

### A request body is not resent to another server on a redirect

- Lane: p003
- Reason class: none of the three. The harm is that a secret reaches a server the user did not name; the orchestrator ruled it a deviation.
- KiCad source: `common/remote_provider_client.cpp` (`defaultHttpHandler`, the POST of the token, revocation and session bootstrap requests), `common/kicad_curl/kicad_curl_easy.cpp` 316 (`CURLOPT_FOLLOWLOCATION`)
- KiCad does: libcurl follows a 307 or 308 to any scheme, host and port and sends the body again (measured with libcurl 8.7.1; KiCad ships 8.18.0). The body holds the refresh token, the access token, or the authorization code with its verifier.
- Kelvin does: `crates/engine/src/http_lib/transport.rs` `request` ends such a redirect before it connects to the other server, for every request with a body (the remote provider's requests and the JLC part search of `parts/fetch.rs`). The user sees `refused to resend the request body from <scheme://host:port> to <scheme://host:port>`.
- Why: one redirect from a provider, or from anyone who answers an `http` request on the way, would hand the account's tokens to another server.
- Test: `http_lib::transport::tests::a_body_is_never_resent_to_another_server`
- Outputs: no file that Kelvin writes differs. A redirect that stays on the same server is followed as before.
- Decided: 2026-12-05, the orchestrator.

## Lane pf-fill

### A split-owner cycle in the polygon union ends instead of overflowing the stack

- Lane: pf-fill
- Reason class: crashes
- KiCad source: `thirdparty/clipper2/Clipper2Lib/src/clipper.engine.cpp` 3115 to 3160 (`ClipperBase::CheckSplitOwner`, called from `DeepCheckOwner`), reached through `Clipper64::Execute` into a `PolyTree64`
- KiCad does: `CheckSplitOwner` recurses into `split->splits` with no visited set. When the split lists of two or more outrecs refer to each other, the recursion never ends and the process dies on a stack overflow (a KiCad build with clang and `-O1` exits with signal 11 inside `CheckSplitOwner`; the Rust port aborts the same way). Input that does it: a `Xor` with `NonZero` fill and `PreserveCollinear(false)` over subject paths `(36,27) (63,27) (63,45) (72,45)`, `(27,18) (27,45) (63,45)`, `(27,45) (54,45) (54,36) (54,45) (18,45) (45,45) (45,36)` and clip path `(27,45) (72,45) (9,45) (9,36)`. About 9 in 5 million lattice-scale random cases do it; the corpus does not.
- Kelvin does: `Clipper64::check_split_owner` in `crates/engine/src/geom/clipper/build.rs` keeps a stack of `(splits_owner, recursive_split_sets)` pairs, where the counter grows each time the scan marks an outrec. A call that finds its own pair on the stack runs the same scan over the same lists with the same marks, so it would never end; the call returns `false` (no owner found through this branch) and the caller goes on with the next split. The pair holds the whole state of a scan: within one recursion `outrec` is fixed, the split lists are not changed, and the only state that changes is the set of `recursive_split` marks, which only grows, so its size says which marks are set; a repeated pair is therefore the same scan again, and an input that ends in KiCad never repeats a pair.
- Why: a cycle in the split lists ends a fill, a DRC run or a plot in a crash of the whole program, and the user loses the open board.
- Test: `geom::clipper::tests::split_owner_cycles_end_instead_of_overflowing_the_stack` (runs the minimal input above and the nine inputs of the fuzz run that overflow KiCad's C++ build, each on a thread with a 512 KiB stack).
- Outputs: a call whose pair is not on the stack runs the exact scan of KiCad, so every input that does not crash KiCad gives the same tree, the same owners and the same order. Only an input that overflows KiCad's stack reaches the new branch; for it the exact port has no output. `unverified: ` that no corpus board reaches the branch, until `zones-compare` and `drc-compare` ran on the head build with a count of 0 guard hits on the whole corpus.
- Decided: 2026-12-06, the orchestrator.

## Lane pf-ux

### One test of the connection type of a remote address

- Lane: pf-ux
- Reason class: none of the three. Kelvin drives the `git` program where KiCad calls libgit2, the type decides which credentials are offered, and KiCad's own two tests disagree, which makes it ignore a chosen SSH key; the orchestrator ruled it a deviation.
- KiCad source: `common/git/kicad_git_common.cpp` 800-821 (`KIGIT_COMMON::GetConnType`: prefix tests, and "ends with .git" means SSH), `common/dialogs/git/dialog_git_repository.cpp` 178-205 and 245-301 (`isValidHTTPS`, `isValidSSH`, `updateURLData`: "contains" tests, then a colon before the first slash means SSH; a failed match leaves the choice as it was, which starts at HTTPS).
- KiCad does: the first test serves the stored remote and its credentials, the second the selection of the repository dialog.
- Kelvin does: `address_conn_type` (`crates/engine/src/vcs/remote.rs`) serves both: the trimmed address, by its scheme (`https`, `http`: HTTPS; `ssh`, `git+ssh`: SSH; any other: Local); without a scheme, on Windows only, Local for an address that git reads as a drive path there (any one character, then `:`, and every part between `/` and `\` a name Windows accepts: no `: < > " | ? *` or control character, no trailing space or `.` except `.` and `..`, no device name `AUX`, `CON`, `CONIN$`, `CONOUT$`, `NUL`, `PRN`, `COM1` to `COM9`, `LPT0` to `LPT9`, also with spaces, an extension or a stream after it), as git's `url_is_local_not_ssh` does with `core.protectNTFS` at its default; else SSH for `git@` or a colon before the first slash, else Local.
- Why: with two tests a key chosen in the dialog is stored and then not used, and the one test that was ported alone sent a local folder `/home/ada/board.git` to `ssh://`.
- Test: `vcs::tests_remote::connection_types_and_remote_addresses_follow_kicad` (every row of the table), `vcs::tests_remote::the_clone_command_returns_the_name_and_the_projects_of_the_repository`
- Outputs: no file that Kelvin writes differs. A clone passes the typed address on as KiCad does, except where a user name is typed for SSH or HTTPS (as before this entry).
- Decided: 2026-12-07, the orchestrator.

| Address | KiCad `GetConnType` | KiCad dialog | Kelvin | Where Kelvin differs, and what the user sees |
| --- | --- | --- | --- | --- |
| `/home/ada/board` | Local | unchanged (HTTPS at first) | Local | the dialog shows Local, with no user, password or key fields |
| `/home/ada/board.git` | SSH | unchanged (HTTPS at first) | Local | the dialog and the panel show Local; no key is offered for a folder |
| `D:/remotes/board` | Local | SSH | Windows: Local. macOS, Linux: SSH | Windows: the dialog shows Local; no key is offered for a folder. Elsewhere `git` reads `D` as a host name |
| `D:\remotes\board` | Local | SSH | Windows: Local. macOS, Linux: see the row above | as the row above |
| `d:board` | Local | SSH | Windows: Local. macOS, Linux: SSH | Windows: a path on drive D, as `git` reads it |
| `d:con`, `d:a:b`, `d:trailing.` | Local | SSH | SSH | on every platform host `d`, as `git` reads it |
| `ada@host:repo` | Local | SSH | SSH | the chosen key is used (KiCad stores it and does not use it) |
| `ada@host:repo.git` | SSH | SSH | SSH | none |
| `git@host:repo` | SSH | unchanged (HTTPS at first) | SSH | the dialog shows SSH and the key fields |
| `ssh://host/repo` | SSH | unchanged without `user@` | SSH | the dialog shows SSH |
| `git+ssh://host/repo` | SSH | unchanged without `user@` | SSH | the dialog shows SSH |
| `https://host/repo` | HTTPS | HTTPS | HTTPS | none |
| `git+https://host/repo` | Local | HTTPS | Local | no password fields; the address reaches `git` unchanged, which has no such transport and says so |
| `file:///home/ada/board` | Local | SSH | Local | the dialog shows Local |
| ` https://host/repo` (leading space) | Local | HTTPS | HTTPS | the space is removed and the stored password is used |

## Release 0.2.0, group S-1

### A save refuses a design file that another program changed after Kelvin read it

- Lane: S-1 (package S1a; it replaces the entry of lane pf-ax for the agent's checked save)
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/files.cpp`, `PCB_EDIT_FRAME::SavePcbFile`; `eeschema/files-io.cpp`, `SCH_EDIT_FRAME::SaveProject`
- KiCad does: it writes its own copy over the file, whatever the file on disk holds by then.
- Kelvin does: every save (the window, `kelvin mcp`, `plugin run`, `pcb update`, `pcb stitch`, `api serve`) writes nothing when the size or write time of a file that it would write differs from what Kelvin read at open or wrote at its last save, and names the files (`check_disk` in `crates/engine/src/core/save.rs`, `crates/engine/src/core/disk_stamps.rs`). `Engine::accept_disk_changes` is the one override.
- Why: the other program's work is lost without a word.
- Test: `core::save_tests::a_save_refuses_a_design_file_that_changed_on_disk_and_writes_nothing`, `attack3_a_track_added_on_disk_by_another_program_is_not_overwritten` (`crates/cli/src/replay.rs`).
- Outputs: no file that Kelvin writes differs. The save either writes what the exact port writes or writes nothing.
- Decided: the orchestrator, 2026-12-10: approved (the class "loses the user's work"; no file Kelvin writes differs).

### A lock of this user that a live process holds is not overridden

- Lane: S-1 (package S1a)
- Reason class: loses or corrupts work
- KiCad source: `include/lockfile.h`, `LOCKFILE`; its callers override a lock of their own user and host as stale.
- KiCad does: a second program of the same user takes the lock over while the first one still edits, and each save drops the other's work.
- Kelvin does: the holder keeps a shared OS lock on the lock file (`crates/engine/src/project/lockfile.rs`, file content unchanged). A second Kelvin process finds it held: the window shows the "already open" question, and `kelvin mcp` and the writing CLI commands refuse (`crates/ax/src/claim.rs`). A lock that no process holds is taken over as KiCad does, except that the CLI and `kelvin mcp` do not take over another user's or host's lock. On a volume without OS locks KiCad's rule applies. The takeover of a lock that no process holds is one step that only one process can win (`Lockfile::reclaim`): it locks the dead owner's file exclusively, removes it, creates a new one, and takes the shared lock on the handle that created it, and a process that creates a lock file does the same at once and gives it up when another process got there first. A process whose write into its new lock file fails (Windows refuses a write while another process probes the file) removes the file only when it holds the exclusive lock on it and the path still names it; KiCad removes whatever file is at the path, which can be a live process's new lock. KiCad overrides a lock of its own user only when no other KiCad runs (`Pgm().SingleInstance()->IsAnotherRunning()` in `common/eda_draw_frame.cpp` `LockFile`), so two KiCads cannot both take it; Kelvin runs several processes at once, so the lock file decides. "Open anyway" takes the lock beside a live holder and leaves the holder's lock file as it is, where KiCad's `OverrideLock` writes over it and then removes it at close under the holder. While another Kelvin process holds a lock in the project folder, a project that opens offers no recovery of its unsaved work, and a window that closes marks nothing as saved in the local history (`crates/app/src/autosave.rs`), because the newest draft can belong to the other process. A close asks for this anew (`Lockfile::shared_with_another_process`), so a window that is alone by then settles its drafts as usual. An edit that was discarded while the other process was still open stays in the history, and Kelvin can offer it if that process then dies.
- Why: two writers of one design lose work. Without the single step, processes that started together both took a dead owner's lock (627 and 677 of 1500 test rounds, 20 and 27 of them from no lock file at all).
- Test: `autosave::tests::a_session_that_ends_without_asking_leaves_the_unsaved_work_to_be_offered`, `project::manager_tests::a_lock_held_by_a_live_handle_is_reported_and_a_dead_one_is_not`, `claim::tests::kelvin_ax_claim_refuses_a_project_whose_lock_a_live_process_holds_and_names_attach`, `project::lock_race_tests::two_claimants_that_both_passed_the_probe_do_not_both_take_a_dead_owners_lock`, `project::lock_race_tests::processes_that_claim_one_project_lock_at_the_same_instant_never_both_own_it`.
- Outputs: the lock file holds the same bytes. The model is `docs/formal/project-lock/`.
- Decided: the orchestrator, 2026-12-10: approved (the class "loses the user's work"; no file Kelvin writes differs).

## Lane pf-exports

### A sheet file that did not load completely is never written over

- Lane: pf-exports
- Reason class: loses or corrupts work
- KiCad source: `eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr.cpp`, `SCH_IO_KICAD_SEXPR::loadHierarchy` (the `catch( const IO_ERROR& ioe )` of a sub-sheet: the message is queued and loading goes on); `eeschema/files-io.cpp`, `SCH_EDIT_FRAME::SaveProject` and `saveSchematicFile`.
- KiCad does: a sub-sheet with an error holds the items read before the error (none, for a file that cannot be read at all). The next save writes that screen over the file, so everything behind the error is gone.
- Kelvin does: the load is KiCad's. The file is not written by any save: the user's save and Save All, the agent `save` and `do` with `save: true`, the attached agent's save, a plugin run of the CLI, the autosave copy (a recovery would copy the partial sheet over the file), Save As onto the same file, and Save Current Sheet Copy As onto it (`Schematic::kept_from_writing` in `crates/engine/src/sch/hierarchy.rs`). Every other file is written. The reply and the app name the file with its load error. An edit of such a sheet stays unsaved. Save As to a new name writes what was loaded; after the user repairs the file and opens it again, it saves as usual. A sub-sheet whose file is missing is created, as in KiCad. `sch upgrade` refuses a sheet with an error.
- Why: one bad item (one picture that cannot be read is enough) makes the next Save delete the rest of the user's sheet without a question.
- Test: `core::incomplete_sheet_tests` (all), `ax::tests::an_agent_save_names_the_half_loaded_sheet_and_leaves_its_file`, `autosave::tests::a_half_loaded_sheet_gets_no_recovery_copy_and_the_app_save_leaves_its_file_and_says_so`.
- Outputs: every file that Kelvin writes equals KiCad's. Only the one sheet is not written.
- Decided: 2026-12-08, the orchestrator.

## Lane rv-fix

### A hatched zone whose hole grid does not end is not filled

- Lane: rv-fix
- Reason class: crashes
- KiCad source: `pcbnew/zone_filler.cpp`, `ZONE_FILLER::addHatchFillTypeOnZone`, lines 3892 to 3897 and 3992 to 4012.
- KiCad does: `gridsize = thickness + aZone->GetHatchGap()` is a divisor and the step of two `int` loops, with no check. KiCad's dialog does not make a pitch of zero or less; a file can hold one. Measured with `kicad-cli` 10.0.8 on Windows, 2026-12-08, `pcb drc --refill-zones`, an 8 or 10 mm zone: pitch 0 does not finish (stopped at 90 s). A negative pitch walks away from the end of the loop until the counter wraps: -20 mm gives a fill in 0.5 s, -5 mm (186 thousand holes) in 4 s, -3 mm (515 thousand) in 16 s, -2 mm (1.16 million) in 63 s, -0.7 mm (9.4 million) is not done at 90 s.
- Kelvin does: the same loops with the same wrap, so a negative pitch gives KiCad's fill. It does not fill a zone whose pitch is zero, or whose negative pitch makes more than 2,000,000 holes: that zone keeps its previous fill, the other zones are filled, and the zone is named in the reply of the fill and stitch commands, in the report of the plot, export and DRC jobs, in the fab bundle and panel reports, and in the app (`add_hatch_fill_type_on_zone`, `MAX_WRAPPED_HOLES` in `crates/engine/src/pcb/zone_fill/hatch.rs`).
- Why: the fill takes the memory of the machine, or never returns, and the unsaved work goes with the program. A large grid cannot be stopped once it runs: the commands and the command line have no cancel and no time limit, and the cancel of Fill All Zones and of a DRC with refill is read between the stages of a fill, never inside the hatch routine (measured 2026-12-08: a cancel at 200 ms, the fill of the -3 mm grid returned after 16 s). The orchestrator's order is to refuse only pitch 0 on each path that can cancel and restore the previous fill; no path can, so the bound holds on all of them.
- Test: `a_hatched_zone_whose_hole_grid_does_not_end_keeps_its_fill_and_the_other_zones_are_filled`, `a_negative_hatch_pitch_that_kicad_finishes_gives_the_fill_of_kicad` (`crates/engine/src/pcb/drc/tests_zone_filler.rs`).
- Outputs: no change for any file for which KiCad's fill ends in a few minutes. The bound lies between the grid KiCad finished in 63 s (1.16 million holes) and the one it had not finished at 90 s (9.4 million): a grid just over 2,000,000 holes, which KiCad would still finish after some minutes, is refused.
- Decided: 2026-12-08, the orchestrator (release review rv-astra, B5 and its follow-up).

## Lane rv-fix3

### A relative library URI starts at the project folder, in the commands too

- Lane: rv-fix3
- Reason class: cannot exist outside KiCad
- KiCad source: `common/libraries/library_manager.cpp`, `LIBRARY_MANAGER::ExpandURI` (line 991) and `loadNestedTables`; `common/settings/settings_manager.cpp`, `SETTINGS_MANAGER::LoadProject` (`wxSetWorkingDirectory` when `wxTheApp->IsGUI()`).
- KiCad does: a relative URI of a row, in the global, project or a nested table, is made absolute against the working directory of the process. A `Table` row too: `ExpandURI` returns an absolute path, so the later `MakeAbsolute` against the parent table's folder changes nothing. In the GUI the working directory is the folder of the open project. `kicad-cli` leaves it where the caller stood, and with no project open it is the folder the program was started from (on Windows the user settings folder after a project closes).
- Kelvin does: `LibraryTableRow::resolved_uri` (`crates/engine/src/project/library_table.rs`) starts at the project folder (`KIPRJMOD`) in the app and in the commands, as KiCad's GUI does. With no project open it starts at the folder of the table. Kelvin does not change its working directory.
- Why: the two other answers depend on where a program was started, not on any file of the user. One engine serves many projects in one process, so it has no one working directory.
- Test: `library::tables::tests::a_relative_uri_of_a_global_or_nested_table_starts_at_the_project_folder`.
- Outputs: equal to KiCad's GUI for every project. They differ from `kicad-cli` only when a table holds a relative URI and `kicad-cli` is started outside the project folder, where it does not find the library.

## Lane weird

### A bus alias that reaches itself does not recurse for ever

- Lane: weird
- Reason class: crashes
- KiCad source: `eeschema/sch_connection.cpp`, `SCH_CONNECTION::ConfigureFromLabel` (lines 183 to 205)
- KiCad does: it expands each alias in a bus group, also an alias that is already being expanded, until the stack overflows (`sch erc`, `sch export netlist`, `bom`, `svg`, `pdf`).
- Kelvin does: a member that names an alias already on the expansion path expands to nothing; every other member expands as in KiCad (`configure_expanding` in `crates/engine/src/sch/connectivity/connection.rs`). No message: this code has no reporter.
- Why: the exact port ends the program, and the user cannot open the schematic.
- Test: `a_bus_alias_that_reaches_itself_expands_the_rest_of_its_members` (`crates/engine/tests/cases/weird_bus_alias.rs`).
- Outputs: no change for any file KiCad can process.
- Decided: 2026-12-08, the orchestrator.

### A byte that is not UTF-8 in a board or footprint is read as Latin-1

- Lane: weird
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp` (`FROMUTF8()` on the token text)
- KiCad does: it loads the file, turns a string that holds such a byte into the empty string without a message, and the next save writes `""`.
- Kelvin does: each byte that is not part of a UTF-8 sequence is read as the Latin-1 character of that value, and the save writes it as UTF-8 (`latin1_where_not_utf8` in `crates/engine/src/richio.rs`). A file that is valid UTF-8 loads exactly as before.
- Why: the exact port deletes the user's text.
- Test: `a_board_byte_that_is_not_utf8_is_read_as_latin1_and_saved_as_utf8` (`crates/engine/src/jobs/upgrade.rs`), `utf8_text_borrows_valid_bytes_and_reads_the_others_as_latin1` (`crates/engine/src/richio.rs`).
- Outputs: they differ from KiCad only for a file with such a byte.
- Decided: 2026-12-08, the orchestrator.

## Lane rv-fix4

### A board with more than 64 copper layers is refused, not crashed on

- Lane: rv-fix4
- Reason class: crashes
- KiCad source: `pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp`, `PCB_IO_KICAD_SEXPR_PARSER::parseLayers` lines 2303 to 2343: a copper layer that `LSET::NameToLayer` does not name gets `( i + 1 ) * 2` as its id, with no limit against `PCB_LAYER_ID_COUNT` (128).
- KiCad does: `kicad-cli` 10.0.8 `pcb export gerbers` on a board with 66 copper layers ends with `Unhandled exception class: class std::bad_alloc` (measured 2026-12-08). With 64 copper layers it plots the board.
- Kelvin does: the load fails with `Layer '<name>' is past the 128 layers of a board` (`Parser::parse_layers`, `crates/engine/src/pcb/board.rs`).
- Why: the exact port would index past the layer table and end the program.
- Test: `a_layer_number_past_the_layer_set_is_a_load_error_not_a_panic` (`crates/engine/src/pcb/layer.rs`).
- Outputs: every board that KiCad loads loads here; no file differs. An `In<N>.Cu` of 63 or more is no deviation: `kicad-cli` reports `Failed to load board` for `In63.Cu`, `In64.Cu` and `In100.Cu`, and loads `In62.Cu`. After that message `pcb upgrade` on `In63.Cu` or `In100.Cu` does not end within 120 s, and neither does `pcb drc` on `In63.Cu`; the file is not changed.
- Decided: open, for the orchestrator.

## Lane userdata (v0.2): a failure is reported instead of losing the user's data in silence

### A restore whose rollback fails keeps the replaced files

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp`, `LOCAL_HISTORY::RestoreCommit` ("Overlay failed, rolling back from backup").
- KiCad does: it ignores the result of the rollback `overlaySnapshotFiles`, removes `_restore_backup_*` and returns false with a trace message only.
- Kelvin does: `restore_commit_leaving` (`crates/engine/src/vcs/local_history.rs`) removes the backup only when the rollback succeeded. Otherwise the folder stays and the error says that the rollback failed and names the folder.
- Why: the rollback runs right after a write failed, so it can fail for the same reason, and the folder is then the copy of the files as they were.
- Test: `vcs::tests_history::a_restore_whose_rollback_fails_keeps_the_originals_and_names_their_folder`.
- Outputs: a restore that succeeds, or that rolls back, writes what KiCad writes.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A history snapshot with a file that could not be written or added is not committed

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp`, `LOCAL_HISTORY::commitInBackground` (`fp.Write`, `wxCopyFile` and `git_index_add_bypath` are not checked) and its caller `RunRegisteredSaversAndCommit` (the save tag follows in every case).
- KiCad does: it commits what the history folder holds, so the snapshot has the old bytes of the failed file under the title of the new save, and tags it `Last_Save_*`.
- Kelvin does: `commit_in_background` (`crates/engine/src/vcs/history_savers.rs`) returns the first failure. Nothing is committed or tagged; `wait_for_pending_save` and a tagged `run_registered_savers_and_commit` return false, the message goes to stderr, and a failed autosave shows the app's "Autosave failed" message.
- Why: a later restore of that snapshot would put old work over new work, with a date and a title that say it is the new work.
- Test: `vcs::tests_savers::a_history_write_or_add_that_fails_makes_no_commit_no_save_mark_and_says_so`.
- Outputs: when every write and add succeeds, the commits and tags are as before.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A schematic whose embedded files do not read is reported and not written over

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp`, `ParseSchematic`, `case T_embedded_files` (`m_parseWarnings.push_back`); `GetParseWarnings` is read only for symbol libraries and boards, not for a schematic.
- KiCad does: the warning is never shown. The next save writes the schematic without the files that did not read.
- Kelvin does: the load goes on (`read_into`, `crates/engine/src/sch/sch_read.rs`), the sheet gets the load error of "A sheet file that did not load completely is never written over" above, for a root sheet too, and `parse_schematic` (`sch upgrade`, sheet import, paste) refuses the text.
- Why: embedded fonts, worksheets and datasheets are deleted by a save, with no message.
- Test: `core::incomplete_sheet_tests::an_embedded_files_block_that_does_not_read_is_reported_and_its_sheet_is_never_written_over`.
- Outputs: a schematic that reads is written as before. Only the sheet with the error is not written.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A footprint that a library conversion cannot save is named

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/pcb_io/pcb_io_mgr.cpp`, `PCB_IO_MGR::ConvertLibrary` (the warning `Footprint "%s" can't be saved. Skipped`); `pcbnew/pcbnew_jobs_handler.cpp`, `JobExportFpUpgrade` passes `nullptr` as the reporter.
- KiCad does: `kicad-cli fp upgrade` skips the footprint, prints nothing and ends with 0 (measured with 10.0.8 on a name of 300 characters).
- Kelvin does: `convert_library` (`crates/engine/src/import/common/pcbnew_jobs_handler.rs`) gives KiCad's own warning to the job's reporter. The exit code stays 0.
- Why: the new library lacks a footprint and nothing says so.
- Test: `import::common::pcbnew_jobs_handler::tests::a_footprint_that_a_library_conversion_cannot_save_is_named`.
- Outputs: the library files and the exit code are KiCad's. One warning line is added for each skipped footprint.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A global library table that the setup cannot write is named

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `common/startwizard/startwizard_provider_libraries.cpp`, `STARTWIZARD_PROVIDER_LIBRARIES::Finish` and `ApplyDefaults` (the results of `table.Save()` and `CreateGlobalTable` are ignored).
- KiCad does: the setup ends as if the tables were written.
- Kelvin does: `finish_libraries` and `apply_library_defaults` (`crates/engine/src/project/start_wizard.rs`) return the tables that were not written, and the app shows them ("Library tables not written").
- Why: the user believes that the libraries are set up or migrated.
- Test: `project::start_wizard_tests::a_library_table_that_the_wizard_cannot_write_is_named`.
- Outputs: the tables are written as before.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A project backup that fails or leaves a file out is reported

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/files.cpp` and `eeschema/files-io.cpp`, the calls of `TriggerBackupIfNeeded` with a `WX_STRING_REPORTER` that nothing shows; `kicad/kicad_manager_frame.cpp`, the call with `NULL_REPORTER`.
- KiCad does: no message. The user believes that backups are made.
- Kelvin does: the project manager shows "Project backup failed" with the cause (`back_up`, `crates/app/src/project_manager/mod.rs`) and writes it to stderr. A backup that left a file out is still written, `BackupOutcome::Written` lists the file in `unread`, and `project.backup` returns that list.
- Why: the user finds out only when the backup is needed.
- Test: `project::manager_tests::a_backup_that_leaves_a_file_out_names_it`; `project_manager::control_tests::a_project_backup_that_fails_in_the_background_reaches_the_user` (app).
- Outputs: the archive has the same entries and bytes. A backup that succeeds shows nothing and returns what it returned before.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A backup zip that does not fit without zip64 is refused, not wrapped

- Lane: S1b
- Reason class: loses or corrupts work
- KiCad source: `common/project/project_archiver.cpp`, which writes the backup through wxZip (`wxZipOutputStream`); wxZip fails loudly when an entry count, offset or size does not fit.
- KiCad does: the write fails and the failure is reported up the save path; no truncated archive is left as the backup.
- Kelvin does: `ZipWriter` (`crates/engine/src/project/zip.rs`) streams to the destination instead of building the archive in memory, and returns `ZipError::TooLarge` for more than 65,535 entries, an offset or size above `u32::MAX - 1`, or a name longer than `u16::MAX`; `archive` (`crates/engine/src/project/archiver.rs`) maps that to `ArchiveError::TooLarge` and writes through `atomic_file::write_with`, so a failed backup leaves no partial archive. Before this entry Kelvin's hand-written writer truncated those fields silently (and wrapped its entry count).
- Why: a backup that cannot be read back is worse than none, because the first save proceeds as if the user's files were held safely.
- Test: `a_zip_of_more_than_65535_entries_or_a_name_too_long_is_refused`.
- Outputs: for every folder that fits, the archive has the same entries and bytes as before; a folder that does not fit is refused with a message that offers saving without a backup.
- Decided: the orchestrator, 2026-12-10: approved (KiCad also refuses through wxZip; Kelvin no longer truncates; no archive that fits changes).

### A settings file that does not parse is kept before it is written over

- Lane: userdata
- Reason class: loses or corrupts work
- KiCad source: `common/settings/json_settings.cpp`, `JSON_SETTINGS::LoadFromFile`, `catch( nlohmann::json::parse_error& )`, which calls `migrateFromLegacy` on the `.json` file; then, with `m_deleteLegacyAfterMigration`, `SaveToFile` and `wxRemoveFile( path )`.
- KiCad does: it takes the broken file for a legacy file, saves the defaults and removes the path, with trace messages only. Read in the source, not measured.
- Kelvin does: before it writes over a settings file that does not parse, `try_save_to_file` (`crates/engine/src/settings/json_settings.rs`) copies it to `<name>.unreadable` (then `-1`, `-2`); when the copy fails, nothing is written. The app names such files at start ("Settings not read").
- Why: one wrong character loses every setting, color theme or hotkey list in that file.
- Test: `settings::tests::a_settings_file_that_does_not_parse_is_kept_aside_before_it_is_written_over`.
- Outputs: a settings file that parses is written as before, and no copy is made.
- Decided: 2026-12-08, the orchestrator (pre-approved class).

### A sheet name with a character that Windows refuses does not hide its plot

- Lane: weird
- Reason class: loses or corrupts work
- KiCad source: `eeschema/sch_plotter.cpp`, `SCH_PLOTTER::createPlotFileName` (line 838), and `common/common.cpp`, `EnsureFileDirectoryExists` (line 648).
- KiCad does: on Windows, with a sheet named `OSD3358: SIP A` (oresat-c3), `wxFileName` reads `oresat-c3-OSD3358:` in the plot's name as a volume. `kicad-cli sch export svg` creates a folder `oresat-c3-OSD3358\out` below the working directory and writes the plot there into an NTFS alternate data stream (measured 2026-12-08). The user's output folder holds no plot.
- Kelvin does: on Windows only, `ReplaceIllegalFileNameChars` (`common/string_utils.cpp`, characters `\/:"<>|*?`, replaced by `_`) is applied to the sheet names in the file name (`SchPlotSession::written_file_name`, `crates/engine/src/sch/plot/job.rs`). The plot is a real file in the chosen folder, and `Plotted to` names that path. The chosen folder's name is not changed. macOS and Linux keep KiCad's names.
- Why: the exact port writes an empty file `oresat-c3-OSD3358` with the plots in hidden streams while the log says that each sheet was plotted.
- Test: `oresat_c3_plots_of_a_sheet_named_with_a_colon_are_real_files_on_windows` (`crates/engine/tests/cases/weird_sheets.rs`).
- Outputs: the contents of every plot, also the file name written inside it, stay equal to KiCad's.
- Decided: orchestrator, 2026-12-08, option (b), Windows only.

## Lane gardening (v0.2): a failed settings save is reported

### Installed packages list and color theme: a failed save is reported

- Lane: gardening (g-app2)
- Reason class: loses or corrupts work
- KiCad source: `pcm.cpp` lines 925 to 946 (the save of the list of installed packages, its result ignored); `common/settings/json_settings.cpp`, `JSON_SETTINGS::SaveToFile` (a failed write is traced only).
- KiCad does: no message. The user believes that the packages are pinned or installed, or that a color theme is saved, when the file was not written.
- Kelvin does: the Plugin and Content Manager shows "Could not save the list of installed packages: {error}" (`pcm_pin` in `crates/app/src/pcm_dialog/mod.rs`; the apply and install-from-file work in `crates/app/src/pcm_dialog/work.rs` pushes the same words as a `Report::Error`). The color theme saves return the error (`write_override_item_colors` and `restore_user_theme_in` in `crates/app/src/shell/layers_panel/colors.rs`); the callers toast "The color theme could not be written: {error}" (`close_preferences` in `crates/app/src/preferences/mod.rs`) or name the setting that could not be saved (`toggle_override_item_colors`).
- Why: the user believes a setting was saved.
- Test: `preferences::common_tests::cancel_writes_the_old_colours_back_to_the_user_theme_file_and_removes_a_file_that_the_session_made` (the theme write-back); the PCM toast and report lines are verified by throwaway probes run by the lane (a folder under a regular file), not kept.
- Outputs: every file is written as before, with the same bytes and order. A save that succeeds shows nothing new. Only the report of a failed save differs.
- Decided: 2026-12-09, the orchestrator (pre-approved class).

### Background thread that does not start: the failure is reported

- Lane: gardening (slop-b)
- Reason class: the user waits for a program that never starts
- KiCad source: none. The agent bar, the ghost diff and the MCP attach server are Kelvin features with no KiCad counterpart, so KiCad has no behaviour to port here.
- KiCad does: nothing, because the features do not exist in KiCad.
- Kelvin does: a failed thread start is reported where the result was dropped before. The ghost diff sets its DRC state to `Unavailable` with "the checking thread did not start: {error}" (`crates/app/src/shell/ghost_diff.rs`), which the status line shows as "DRC near the change did not run: ...". An agent launch returns the spawn error from `Process::start` (`crates/app/src/shell/agentbar/run.rs`, after killing the child) and the agent bar shows "{agent} did not start: {error}. Check {program}." An attach connection whose thread does not start prints "kelvin: `kelvin mcp --attach` cannot serve a connection, its thread did not start: {error}" to stderr (`crates/app/src/shell/attach/wire.rs`) and the listener serves the next connection.
- Why: the dropped result left the ghost diff in "checking" for ever, left the agent program waiting on a prompt that was never written or unread output, and left an MCP client connected to a server that never answers.
- Test: none kept. A thread spawn failure cannot be forced in a test without a fault-injection seam, which this package does not add; the three sites were verified by reading the poll and launch paths that consumed the dropped results.
- Outputs: no file Kelvin writes differs. A thread that starts shows nothing new. Only the report of a failed start differs.
- Decided: 2026-12-09, the orchestrator (package `slop-ab.md`, lane B item 1).

### Probe report that cannot be written: the failure is reported

- Lane: gardening (slop-b)
- Reason class: loses or corrupts work
- KiCad source: none. The `kprobe` timing probe is Kelvin diagnostics with no KiCad counterpart.
- KiCad does: nothing, because the probe does not exist in KiCad.
- Kelvin does: when `KPROBE_OUT` names a file that cannot be written, the probe prints "kprobe: could not write the report to {path}: {error}" instead of "kprobe: report written" (`crates/engine/src/kprobe.rs`).
- Why: the probe claimed the report was written when it was lost, and the measurement the user asked for was gone with no sign.
- Test: none kept. The probe runs only under `KPROBE_REST` and `KPROBE_OUT` in a timed app run; the lane verified the branch by reading `first_full_frame`.
- Outputs: the report bytes are unchanged on success, and the success line is unchanged. Only the report of a failed write differs.
- Decided: 2026-12-09, the orchestrator (package `slop-ab.md`, lane B item 1).

## Lane S-2 (v0.2 release)

### IPC API commits are per connection, and die with the connection

- Lane: S-2 (S3b; `crates/api/src/editor.rs` `Commits`, `crates/api/src/nng.rs` `RequestServer::run`)
- Reason class: loses or corrupts work
- KiCad source: `common/api/api_handler_editor.cpp` (`API_HANDLER_EDITOR::m_commits`, `m_activeClients`, `HandleBeginCommit`, `HandleEndCommit`)
- KiCad does: commits are keyed by the client name from the request header. A client that disconnects with a commit open leaves it in the map for ever: a later client with the same name is refused ("already has a commit in progress"), and two live clients with one name share one commit, so either can end the other's commit under its own message and the staged items land in the wrong undo entry.
- Kelvin does: a commit is keyed by (connection, client name). The transport gives each accepted connection an id and reports its end; `Commits::drop_connection` removes that connection's pending commits and active marks without touching the engine. A commit ended by the same connection behaves as before.
- Why: a crashed script locks its name out of the API for the life of the process, and one script can commit another script's staged items with its own message. Both lose or corrupt the user's work silently.
- Test: `a_commit_dies_with_its_connection` and `two_connections_with_one_name_do_not_share_a_commit` (`crates/api/src/tests.rs`).
- Outputs: no file or number differs because a commit that is ended by the same connection behaves as before. Only what happens after a disconnect or with a name clash on two connections differs.
- Decided: 2026-12-10, the orchestrator (rule 37): approved, as proposed by lane S-2 (package S3b step 1).

### IPC API messages over 256 MiB are answered, and the connection is closed

- Lane: S-2 (S3b; `crates/api/src/nng.rs` `read_message`, `RequestServer::serve_pipe`, `RequestClient::dial`)
- Reason class: crashes
- KiCad source: `libs/kinng/src/kinng.cpp` (`KINNG_REQUEST_SERVER::listenThread`: `nng_rep0_open`, only `NNG_OPT_RECVTIMEO` set to 500 ms, no `NNG_OPT_RECVMAXSZ`; on a receive error other than timeout the loop breaks and the listener thread ends); nng 1.x default for `NNG_OPT_RECVMAXSZ` is unlimited.
- KiCad does: sets no receive limit. A message that nng refuses ends the listener thread, so the API server stops accepting connections for the rest of the process, with no answer to the client.
- Kelvin does: caps a message at 256 MiB in both directions (`MAX_MESSAGE_SIZE`). A head that names more reads no body: the server answers an `ApiResponse` with `AS_BAD_REQUEST` ("the request is N bytes and the limit is M bytes; split it into several requests") and closes that one connection. `RequestClient::recv_max_size` follows the same value.
- Why: Kelvin cannot copy the unlimited allocation either: a head that claims a huge length must not allocate it before anything arrives. And a listener thread that ends on one bad message leaves the user without the API and without a word.
- Test: `an_oversize_request_gets_an_error_response` (`crates/api/src/nng.rs`) and `a_request_above_1_mib_is_served` (`crates/api/src/tests.rs`).
- Outputs: every message at or under the cap is served as in KiCad. Above the cap KiCad gives no answer and stops listening; Kelvin answers once and closes one connection.
- Decided: 2026-12-10, the orchestrator (rule 37): approved, the 256 MiB cap and the one answer before the close, as proposed by lane S-2 (package S3b step 2).

## Lane window (0.2.0 release, W1B): keys macOS keeps for itself

### Route Corner 45 on macOS: Ctrl+Option+W

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `pcbnew.InteractiveRouter.SwitchRounding45`, default hotkey Ctrl+W (`crates/engine/src/action/table.rs`); Kelvin's `ROWS` spec `mod+w` (`crates/app/src/shell/keymap.rs`).
- KiCad does: on macOS, Ctrl reads as Cmd, so the chord is Cmd+W.
- Kelvin does: on macOS the action takes Ctrl+Option+W (`mac_keys` in `crates/app/src/shell/keymap.rs`, both presets); Cmd+W is Close. Option+W was the first candidate but Arc 90 already holds it in the same scope, so the next candidate stands.
- Why: Cmd+W closes the window on macOS; a drawing command cannot own it, and the user would lose the corner switch and the close key at once.
- Test: `no_key_in_either_preset_is_reserved_on_mac` (`crates/app/src/shell/keymap/tests.rs`).
- Outputs: no file Kelvin writes differs. Windows and Linux keep Ctrl+W. Only the macOS chord differs.
- Decided: 2026-12-09, package W1B (owner decision default, with its collision fallback).

### Move Individually on macOS: Ctrl+Option+M

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `pcbnew.InteractiveMove.moveIndividually`, default hotkey Ctrl+M (`crates/engine/src/action/table.rs`); Kelvin's `ROWS` spec `mod+m`.
- KiCad does: on macOS the chord is Cmd+M.
- Kelvin does: on macOS the action takes Ctrl+Option+M (`mac_keys`, both presets); Cmd+M is Minimize (the standard Window menu). Option+M was the first candidate but Show Project Manager already holds it everywhere, so the next candidate stands.
- Why: Cmd+M minimizes on macOS; the command would minimize the window instead of moving items.
- Test: `no_key_in_either_preset_is_reserved_on_mac`.
- Outputs: no file Kelvin writes differs. Windows and Linux keep Ctrl+M. Only the macOS chord differs.
- Decided: 2026-12-09, package W1B (owner decision default, with its collision fallback).

### Plugin and Content Manager on macOS: Ctrl+Option+M

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `kicad.Control.pluginContentManager`, default hotkey Ctrl+M (`crates/engine/src/action/table.rs`); Kelvin's `ROWS` spec `mod+m` (Manager scope).
- KiCad does: on macOS the chord is Cmd+M.
- Kelvin does: on macOS the action takes Ctrl+Option+M (`mac_keys`, both presets); Cmd+M minimizes. Option+M was the first candidate but Show Project Manager already holds it everywhere, so the next candidate stands.
- Why: as Move Individually.
- Test: `no_key_in_either_preset_is_reserved_on_mac`.
- Outputs: no file Kelvin writes differs. Windows and Linux keep Ctrl+M. Only the macOS chord differs.
- Decided: 2026-12-09, package W1B (owner decision default, with its collision fallback).

### Cycle Arc Edit Mode on macOS: Option+Shift+Space

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `common.Interactive.cycleArcEditMode`, default hotkey Ctrl+Space (`crates/engine/src/action/table.rs`); Kelvin's `ROWS` spec `ctrl+space`.
- KiCad does: Ctrl+Space on every platform.
- Kelvin does: on macOS the action takes Option+Shift+Space (`mac_keys`, both presets); Ctrl+Space is kept by macOS for input-source switching.
- Why: the system takes the chord before the app sees it; the command would be unreachable by its key on macOS.
- Test: `no_key_in_either_preset_is_reserved_on_mac`.
- Outputs: no file Kelvin writes differs. Windows and Linux keep Ctrl+Space. Only the macOS chord differs.
- Decided: 2026-12-09, package W1B (owner decision default).

### Zoom Tool and Hotkeys lose their macOS chord

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `common.Control.zoomTool`, default hotkey Ctrl+F5, and `common.SuiteControl.listHotKeys`, default hotkey Ctrl+F1 (`crates/engine/src/action/table.rs`); Kelvin's `ROWS` specs `mod+f5` and `mod+f1`.
- KiCad does: on macOS the chords are Cmd+F5 and Cmd+F1.
- Kelvin does: on macOS both actions have no chord (`mac_keys` binds `none` there, both presets); the palette and the menus still reach them. Cmd+F5 is a macOS accessibility key and F-keys need Fn on laptops.
- Why: macOS keeps Cmd+F5 for itself, so the exact chord cannot reach the app.
- Test: `no_key_in_either_preset_is_reserved_on_mac`.
- Outputs: no file Kelvin writes differs. Windows and Linux keep Ctrl+F5 and Ctrl+F1. Only the macOS chords differ.
- Decided: 2026-12-09, package W1B.

### Hierarchy in the KiCad preset on macOS: Option+H

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `eeschema.EditorTool.showHierarchy`, default hotkey Ctrl+H (`crates/engine/src/action/table.rs`).
- KiCad does: on macOS the chord is Cmd+H.
- Kelvin does: in the KiCad preset on macOS the action falls back to Option+H, the Kelvin preset's chord (`mac_keys`); Cmd+H hides the app (the app menu's Hide item).
- Why: Cmd+H hides Kelvin on macOS; binding it to Hierarchy would hide the app when the user asks for the navigator.
- Test: `no_key_in_either_preset_is_reserved_on_mac`.
- Outputs: no file Kelvin writes differs. Windows and Linux keep Ctrl+H in the KiCad preset. Only the macOS chord in that preset differs.
- Decided: 2026-12-09, package W1B.

### Close Project on macOS: Cmd+W

- Lane: window (W1B)
- Reason class: cannot exist outside KiCad
- KiCad source: `kicad.Control.closeProject` has no default hotkey (`crates/engine/src/action/table.rs`); Kelvin's `ROWS` row bound it to nothing.
- KiCad does: no chord.
- Kelvin does: on macOS `CloseProject` takes Cmd+W in both presets (`mac_keys`): with several projects open it closes the active one and the next takes its place (`workspace::close_active`, asking to save first); with one project it closes that project the same way and shows the start screen, also when the Project Manager is in front; with no project open the Close Project item is disabled and holds no chord (AppKit would swallow it), so Cmd+W belongs to Window > Close and closes the window through `leaving::asked` (`crates/app/src/project_manager/mod.rs`). `leaving::close_key` takes the press before the editors' key handlers, so nothing in front of an open project leaves it to the standard Window > Close item, which has the same chord and would close the window: an open palette, form, compare view or calculator closes first, an open dialog refuses the close of its project, and a held key closes once.
- Why: Cmd+W is the macOS close-window key; without the binding the standard item would close the window without the per-project save question the tab close asks.
- Test: `no_key_in_either_preset_is_reserved_on_mac` (the binding); `closing_a_tab_with_unsaved_work_asks_and_a_clean_tab_closes_at_once` (the last project leaves the start screen).
- Outputs: no file Kelvin writes differs. Only macOS has the chord; Close Project itself returns to the start screen on every platform, as KiCad's does.
- Decided: 2026-12-09, package W1B. Changed 2026-12-24: closing the last project quit Kelvin.

### Quit with a settings dialog open

- Lane: window (W1C)
- Reason class: cannot exist outside KiCad
- KiCad source: wxWidgets modality; a wx modal dialog blocks the frame's close.
- KiCad does: refuses to quit while a modal dialog is open.
- Kelvin does: Cmd+Q and the close button close the open settings dialog as its Cancel button does, then ask about unsaved work (`close_settings_dialogs` in `crates/app/src/shell/leaving.rs`). A dialog that asks before it discards edits (rule editor, Plugin and Content Manager, footprint assignment) shows its question and Kelvin stays open. A running install or simulation keeps Kelvin open and says so.
- Why: Kelvin's dialogs are sheets inside one window, and macOS expects Cmd+Q to quit.
- Test: `quitting_with_a_dialog_open_closes_it_and_asks_about_the_work`.
- Outputs: no file Kelvin writes differs.
- Decided: 2026-12-10, the orchestrator (rule 37): approved. A dialog that would discard edits asks first, so no work is lost.

## Lane U2e (v0.2 release): confirm dialogs

### A reply marked destructive is never the Enter default

- Lane: release U2e (confirm family)
- Reason class: loses or corrupts work
- KiCad source: `common/confirm.cpp` lines 137 to 147 (`ConfirmRevertDialog`: `wxOK_DEFAULT` with the OK button labelled "Revert" and the extended message "Your current changes will be permanently lost.")
- KiCad does: the default button answers on Enter, so in the revert dialog one Enter press discards the current changes.
- Kelvin does: `Dialog::destructive(Reply)` (`crates/app/src/shell/confirm.rs`) marks a reply whose action discards work, as data, not by its label. `enter_reply` drops a destructive default, so Enter has no default there, and `view` draws that reply as a quiet danger button without the primary style or the Enter key cap. Dialogs whose default is the safe reply (for example the unsaved-changes dialog, whose KiCad default is Save, `common/confirm.cpp` lines 65 to 88) keep their Enter default.
- Why: a default that loses the user's work on one keystroke is the harm the exact port would do; package U2e owner decision 1.
- Test: `a_destructive_default_has_no_enter_binding` (`crates/app/src/shell/confirm_tests.rs`).
- Outputs: no file Kelvin writes differs and no number or order in an output differs. Only which reply Enter picks in a dialog whose default reply discards work differs.
- Decided: 2026-12-10, package U2e (owner decision 1), through the U-2 lead; confirmed by the orchestrator (rule 37).

### Template overwrite checks use the names that the copy step writes

- Lane: release T-C, C2
- Reason class: loses or corrupts work
- KiCad source: `kicad/project_template.cpp` lines 227 to 270 and 274 to 363, `kicad/tools/kicad_manager_control.cpp` lines 333 to 363.
- KiCad replaces the template basename in the preview. The copy step keeps the names of worksheets, some legacy libraries and files inside footprint libraries. A nested worksheet can therefore replace a file the user never saw in the prompt.
- Kelvin takes the destination list from the copy plan. The app shows relative paths, binds approval to the displayed project and checks the current conflicts again in the worker. The project command still requires explicit overwrite permission.
- Tests: `a_template_cannot_overwrite_a_nested_worksheet_that_keeps_its_name_without_approval` and `overwrite_approval_does_not_cover_a_file_created_while_the_worker_was_queued`.
- Outputs: approved copies keep KiCad's names, bytes and order. An unapproved conflict stops creation before the first copy.
- Decided: 2026-12-13 by the release orchestrator, rule 37.

The copy plan also refuses a source and destination that identify the same file before it starts copying. This prevents a partial project or damage to the template when the user selects its own directory. Test: `overwrite_cannot_copy_a_template_onto_itself_or_leave_a_partial_project`. The check compares the identity of each existing destination with every source, including hard links to a different source. Test: `a_destination_hard_link_cannot_replace_another_template_source`. An external writer can still change a path between the last check and the copy.

## New Jobset and unsaved edits in 0.2.0

The project manager used to remove the selected file before writing an empty jobset. If the temporary file could not be created, the original was lost. Creating a jobset at the open editor’s path could also empty the disk file while the editor still showed the old contents.

Kelvin writes the empty jobset to a sibling file and replaces the chosen entry only after the write and flush succeed. A new jobset still replaces a link. An ordinary save still follows it. With pending edits, Kelvin asks before creating a different file and refuses to replace the edited file. The empty jobset format is unchanged.

The release orchestrator reproduced both losses on Windows on 2026-12-13. The regression tests are `failing_to_create_a_replacement_jobset_keeps_the_previous_file` and `creating_a_jobset_waits_for_unsaved_edits_before_replacing_any_file` in `crates/app/src/project_manager/control_tests.rs`.

The jobset editor now belongs to its project tab. A clean board can still have an edited jobset. Closing, replacing or quitting asks about those edits separately after the project prompt. Cancel and failed saves keep the tab open. The status rail includes jobset edits.

### Local history restore protects unrelated files

- Lane: independent card 01
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp`, lines 2448 to 2507, `RestoreCommit`
- KiCad does: removes an existing `_restore_temp` tree, uses `_restore_discard` for rollback and removes the backups even if rollback fails.
- Kelvin does: `restore_locked` and `overlay_snapshot` in `crates/engine/src/vcs/local_history.rs` reserve private directories, reject links and roll back only attempted replacements. Backups survive a failure. The CLI checks the offer again under the history lock.
- Why: the audit lost a user's notes and overwrote a newer edit. A failed rollback could also destroy the last copy.
- Test: `an_interrupted_restore_rolls_back_new_and_replaced_files_without_touching_old_scratch_names`, `a_restore_whose_rollback_fails_keeps_the_originals_and_names_their_folder`, `restore_and_rollback_refuse_a_link_to_an_unrelated_directory` and `restore_rejects_changes_to_the_snapshot_or_the_files_present_and_missing_at_offer_time`.
- Outputs: successful restores copy the same snapshot bytes. Only scratch paths, retained backups and conflict handling differ.
- Decided: 2026-12-12, orchestrator approval in BATCH at 23:50 UTC.

### Unchanged setup pages keep their original data

KiCad 10.0.8 rebuilds net classes, stackup and board finish from the dialog controls on OK. That can drop a non-default class’s differential via gap, replace a custom finish or insert an implicit stackup. Kelvin leaves an unchanged page alone so a read followed by an identical write preserves those values. When a class keeps its name or changes only its capitalization, changing its patterns or other visible settings also preserves its hidden differential via gap and unrecognized project fields. See `common/dialogs/panel_setup_netclasses.cpp` and `pcbnew/board_stackup_manager/panel_board_stackup.cpp` and `panel_board_finish.cpp`.

### ngspice init files in the current folder

- Lane: simulator (release hardening, 2026-12-14).
- Reason class: loses or corrupts work
- KiCad source: `eeschema/sim/ngspice.cpp`, `NGSPICE::init_dll` (the `m_ngSpice_Init` call, about line 579)
- KiCad does: calls `ngSpice_Init` in whatever folder is current. ngspice then runs `.spiceinit` (and on Windows `spice.rc`, `spinit` and `../share/ngspice/scripts/spinit`) from that folder.
- Kelvin does: `refuse_working_folder_init` (`crates/engine/src/sim/simulator/ngspice.rs`) does not start the simulator when one of these files is in the current folder, unless that folder is the user's home. `candidate_folders` skips relative `PATH` entries.
- Why: these files are command files that can run programs, so a downloaded project folder could run code when a simulation starts.
- Test: `contract_an_init_file_in_the_working_folder_stops_the_simulator_unless_the_folder_is_home`, `contract_a_relative_path_entry_loads_no_library_from_the_working_folder`
- Outputs: a run that starts gives the same numbers and files as before. A folder with one of these files gives an error and no output.

### Interrupted Windows checkpoints release the history lock

- Kelvin's long-running router can publish a checked draft while it continues to search. In the interrupted workflow, terminating the worker left the recovery offer visible but blocked access to the saved draft.
- KiCad 10.0.8 uses a scoped file lock in `common/history_lock.cpp` and `include/lockfile.h`. Normal cleanup runs when the owner is destroyed. Forced process termination skips that cleanup.
- Kelvin keeps its existing exclusive `.history/.repo.lock` marker open on Windows. Windows removes it when the last handle closes, including at process exit. A second writer cannot open or delete the active marker. A pre-existing marker still follows the existing stale-lock policy. Other platforms are unchanged.
- This covers recovery of an interrupted agent job, which runs outside KiCad. Project files, snapshots and generated outputs are unchanged. The regression is `an_interrupted_checkpoint_releases_the_history_lock_on_process_exit`. The MCP workflow also kills a live route, refuses a generic save and loads the draft into memory without writing the board.

## Lane 021-attach-live (0.2.1): the attached agent loop

### An attached edit that leaves only the board unsaved runs no ERC

- Lane: 021-attach-live
- Reason class: none of the three; the owner's order of 2026-12-18 for 0.2.1, to make the live attach loop faster than KiCad's.
- KiCad source: none. The `do` tool and its `verify` block are Kelvin features with no KiCad counterpart.
- KiCad does: nothing, because the feature does not exist in KiCad.
- Kelvin does: a `do` call whose `verify` is the default or `"both"` runs DRC and also ERC. When the unsaved files are only `.kicad_pcb` or `.kicad_dru` files, and the call does not save, the ERC is not run, and the reply has no `erc` block (`only_the_board_is_unsaved` in `crates/ax/src/do_tool.rs`; the attach side asks the app for no ERC checks in `Observations::erc_follows`, `crates/cli/src/session/remote.rs`). A `save`, `verify: "erc"`, and any edit that leaves a schematic or project file unsaved run ERC as before.
- Why: an ERC reads the schematic and the project, which such an edit did not change, so its result is the one of the last check; running it twice (saved and live) cost about 0.6 s of each call on `pic_programmer`.
- Outputs: no file Kelvin writes differs. The DRC block and its delta equal those of a full check (the numbers are in `docs/progress/021-attach-live.md`). Only the `erc` block of the reply is absent for these edits.
- Decided: owner's order of 2026-12-18, "we'll do AS MANY IMPROVEMENTS AS POSSIBLE".

### A third agent mode, Trusted, applies and saves without asking

- Lane: 021-attach-live
- Reason class: none of the three; the owner's order of 2026-12-18 for 0.2.1 ("no approval stall per edit once the user chose to trust the session").
- KiCad source: none. The agent bar and its modes are Kelvin features.
- KiCad does: nothing, because the feature does not exist in KiCad.
- Kelvin does: `AgentMode` has a third value, `TrustedLive` ("Trusted" in the mode menu, `trusted_live` in the saved conversation). It applies edits at once like Auto-apply and, in addition, runs the agent's `save`, `render` with `save`, plugin scaffold and a script's file writes inside the project without a proposal. The version control and project-file writes of an attached agent and the run of a Python plugin stay held, as in Auto-apply. The run card still offers undo of the whole run. Review stays the default and Auto-apply keeps its meaning.
- Why: Auto-apply still stopped at the first `save`, so a person who had decided to trust the session clicked once per save.
- Test: `a_trusted_run_saves_without_a_proposal_and_the_person_can_still_undo_it` (`crates/app/src/shell/attach/tests.rs`).
- Outputs: no file format differs. The files that a trusted save writes are those of the same save in the other modes.
- Decided: owner's order of 2026-12-18.

### `render` takes `look: "text"`

- Lane: 021-attach-live
- Reason class: none of the three; the owner's order of 2026-12-18 for 0.2.1 (text-first inspection).
- KiCad source: none. The `render` tool is a Kelvin feature.
- KiCad does: nothing, because the feature does not exist in KiCad.
- Kelvin does: `render {look: "text"}` answers with text only: the window, the outline, the nearest parts with their boxes and the nets on each side of their pads, and the free rectangles that no part covers (`Ax::spatial`, `crates/engine/src/ax/spatial.rs`). No picture is drawn.
- Why: a model that reads a picture pays about 300 tokens and 8 to 16 s of rendering for what a few lines of numbers say exactly.
- Outputs: no file differs; the pictures that other `render` calls draw are unchanged.
- Decided: owner's order of 2026-12-18.

### `render` takes `look: "grid"`

- Lane: 022-agent-context
- Reason class: none of the three; the owner's plan of 2026-12-20 for 0.2.2.
- KiCad source: none. The `render` tool is a Kelvin feature.
- KiCad does: nothing, because the feature does not exist in KiCad.
- Kelvin does: `render {look: "grid"}` answers with a character map of the board (or of `box` or `focus`): one character per square cell, `#` where a part's box touches the cell, `k` for a keepout rectangle that forbids tracks or footprints, `1` to `9` for the number of unrouted connections whose straight line crosses the cell, `.` for free. The reply names the box, the cell size, the free rectangles of at least 3 mm and the keepout boxes (`Ax::grid`, `crates/engine/src/ax/grid.rs`). The map has at most 288 cells.
- Why: an agent that wants to know where a part fits pays 130 to 280 KB of picture for what 200 to 600 bytes of text say.
- Test: `the_grid_of_a_sixty_part_board_stays_under_six_hundred_bytes` (`crates/engine/src/ax/tests/grid.rs`).
- Outputs: no file differs.
- Decided: owner's order of 2026-12-20.

### `.kelvin/intent.toml` and `kelvin.intent()`

- Lane: 022-agent-context
- Reason class: none of the three; the owner's plan of 2026-12-20 for 0.2.2.
- KiCad source: none.
- KiCad does: nothing, because the feature does not exist in KiCad.
- Kelvin does: a project may hold `.kelvin/intent.toml` beside its files: `fab`, `rails`, `critical_nets`, `high_speed_nets`, `locked_parts` and `notes`. `open` and `summary` show it when it exists, and name the problem when it does not parse. `kelvin.intent()` reads it; `kelvin.intent({...})` replaces the keys it names and writes the file (undone with the run, never written by a preview). No KiCad file is read or written for it, and the entries are advice to the agent: nothing refuses an edit because of them.
- Why: every new agent session otherwise finds the power rails and the parts not to move again from the design.
- Test: `a_broken_file_is_named_not_trusted_and_a_patch_that_would_break_it_is_refused`, `a_throw_after_the_write_puts_the_file_back_and_a_preview_never_writes` (`crates/plugins/src/intent.rs`).
- Outputs: no KiCad file differs.
- Decided: owner's order of 2026-12-20.

### A Claude agent in the Agent Bar stays up between messages

- Lane: 022-agent-context
- Reason class: none of the three; the owner's plan of 2026-12-20 for 0.2.2.
- KiCad source: none.
- KiCad does: nothing, because the Agent Bar does not exist in KiCad.
- Kelvin does: the Agent Bar starts Claude with `--input-format stream-json` and keeps the process, its Kelvin attach connection and its prompt cache for the next message, for at most 5 minutes without a message (the process ends itself by closing its input). A new conversation, another agent, another project, Stop and a process that has exited start a fresh process that resumes the saved session. Codex and Droid have no input that stays open and start per message as before.
- Why: each message otherwise pays the start of the agent program, of its Kelvin server and of its tool list again.
- Test: `a_new_conversation_does_not_reuse_the_warm_agent`, `an_agent_left_idle_closes_its_own_input_and_exits_but_a_busy_one_is_left_alone` (`crates/app/src/shell/agentbar/tests.rs`).
- Outputs: no file differs.
- Decided: owner's order of 2026-12-20.

### `do` replies name the unsaved files, the check coverage and the library check once

- Lane: 022-agent-context
- Reason class: none of the three; the owner's plan of 2026-12-20 for 0.2.2.
- KiCad source: none. The `do` tool is a Kelvin feature.
- KiCad does: nothing, because the feature does not exist in KiCad.
- Kelvin does: within one agent session, a `do` reply names `unsaved` (the files that hold the edit) only when the list changed since the last reply, and a check block carries `coverage` and `library_checks` only when they differ from the last check of the same kind and scope in the session. A new session, a project change and a save start the telling again. Check results, `revision`, `scope` and every finding are in every reply as before; the text `check` reply carries no `took_ms` (the JSON reply keeps it).
- Why: these lines were 40 % of each repeated edit reply (459 B before, 292 B after, on the bench scenario of `pic_programmer`).
- Outputs: no file differs; the saved board of the scenario has the same sha256 before and after.
- Decided: owner's order of 2026-12-20.

## IPC clients

### An open commit belongs to one connection

- Lane: audit 2026-12-16, S-IPC-06
- Reason class: loses or corrupts work
- KiCad source: `common/api/api_handler_editor.cpp`, `handleBeginCommit`, `handleEndCommit`, `getCurrentCommit` and `pushCurrentCommit`.
- KiCad does: keys `m_commits` and `m_activeClients` by client name only and keeps them when the client goes away. A second process with the same name is refused `BeginCommit`, but its edits join the first one's commit, and its `EndCommit` with the right id pushes or drops them.
- Kelvin does: `commit_key` in `crates/api/src/editor.rs` is (connection, client name), and `drop_connection` discards the staged edits when the socket closes. Two connections with one name each hold a commit of their own.
- Why: two programs, or a new run of a program that crashed, would otherwise share staged edits and apply or drop work that is not theirs. A commit left by a dead process would also block its client name until the editor closes.
- Cost: a client that reconnects between `BeginCommit` and `EndCommit` loses its staged edits. They never reached the board, and its `EndCommit` answers `AS_BAD_REQUEST` ("does not has a commit in progress"), so the loss is reported.
- Test: `a_commit_dies_with_its_connection` and `two_connections_with_one_name_do_not_share_a_commit` (`crates/api/src/tests.rs`).
- Outputs: no file format, number or order differs. Only which staged edits an `EndCommit` applies differs.
- Decided: approved on 2026-12-16 for Kelvin 0.2.0.

### `GetKiCadBinaryPath("kicad-cli")` answers the `kelvin` program

- Lane: audit 2026-12-16, S-IPC-08
- Reason class: cannot exist outside KiCad's program
- KiCad source: `common/api/api_handler_common.cpp`, `handleGetKiCadBinaryPath`, and `FindKicadFile` of `common/gestfich.cpp`.
- KiCad does: looks for the named program beside its own, then under `$KICAD` and the system folders, and answers the bare name when it finds none.
- Kelvin does: the same, with one added step. When no `kicad-cli` lies beside the running program and a `kelvin` program does, `beside_program` in `crates/api/src/common.rs` answers its path for `kicad-cli`, ahead of `$KICAD` and the system folders. `kelvin` takes the `kicad-cli` commands. No other name is redirected, and a path is added only for a file that exists.
- Why: Kelvin has no program named `kicad-cli`, so a plugin got a name that does not run, or another installation's program.
- Test: `kicad_cli_is_answered_with_the_kelvin_program_only_when_that_file_exists_and_no_kicad_cli_does` (`crates/api/src/tests/origin.rs`).
- Outputs: files that a plugin exports through this path are Kelvin's. `GetVersion` and the message schemas are unchanged. `kelvin version` prints Kelvin's text, not KiCad's.
- Decided: approved on 2026-12-16 for Kelvin 0.2.0.

### The app keeps a recovery point before a client discards work

- Lane: audit 2026-12-16, S-IPC-04
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/api/api_handler_pcb.cpp`, `handleRevertDocument`, and `common/api/api_handler_common.cpp`, `handleSetTextVariables`.
- KiCad does: `RevertDocument` drops the unsaved edits and the undo history with no prompt. `SetTextVariables` with `MMM_REPLACE` clears every text variable and saves the project.
- Kelvin does: the same, with the same reply. In the app it first stores the unsaved design or the old project file in the store that autosave uses, keeps the replaced design or variables, and shows a notice with Restore. When that copy cannot be written, the request answers `AS_BAD_REQUEST` and changes nothing.
- Why: a plugin would otherwise destroy the person's work with no way back.
- Cost: a client gets an error where KiCad would proceed, only when the recovery copy fails. `kelvin api serve` is unchanged.
- Tests: `restore_brings_back_what_a_client_s_revert_discarded_and_the_reply_is_unchanged` and `restore_brings_back_the_text_variables_that_a_client_replaced` (`crates/app/src/shell/api_host.rs`).
- Outputs: no file format, number or order differs.
- Decided: approved on 2026-12-16 for Kelvin 0.2.0.

## Lane teardrop (0.2.1): ports of Backplane's teardrop work (pull request 47)

### `td_curve_segcount` of 0 loads as straight edges

- Lane: 021-teardrop
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/board_design_settings.cpp`, the `teardrop_options` and `teardrop_parameters` loaders (`if( entry["td_curve_segcount"].get<int>() > 0 ) td_prm->m_CurvedEdges = true;`).
- KiCad does: a saved `td_curve_segcount` of 0 never turns curved edges off. Only a value above 0 is read, so a default that curves (the T-junction target below) comes back curved after the person saved it straight.
- Kelvin does: `read_teardrop_settings` of `crates/engine/src/pcb/design_settings.rs` and `load_teardrops` of `crates/engine/src/core/setup/board_rules.rs` set `curved_edges` to `count > 0` whenever the key is present.
- Why: a saved "straight" setting would reload as curved and change the teardrops the next time they are rebuilt.
- Tests: `zero_curve_segcount_loads_as_straight_edges_after_a_curved_legacy_option` (`crates/engine/src/pcb/teardrop/tests.rs` and `crates/engine/src/core/setup/tests.rs`) and `a_curved_legacy_option_stays_curved_for_every_target_after_a_save_and_reload` (`crates/engine/src/core/setup/teardrop_tests.rs`).
- Outputs: a file in which every target has a `td_curve_segcount` entry loads and saves as before. A legacy `teardrop_options` entry with a count above 0 followed by a `teardrop_parameters` entry with 0 now loads straight, where KiCad loads curved. A legacy `teardrop_options` entry with a count above 0 and a target entry without a count (or no entry for the target) still loads curved, and `inherit_legacy_teardrop_options` of `crates/engine/src/project/project_file/defaults.rs` writes the inherited count (and `td_allow_use_two_tracks`, `td_on_pad_in_zone`) into those targets before the defaults are filled, so the save that drops the legacy keys from `teardrop_options` keeps the value, as KiCad's save does.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### Teardrops keep out of keepouts for tracks and the copper-to-edge clearance

- Lane: 021-teardrop
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/teardrop/teardrop_utils.cpp`, `TEARDROP_MANAGER::collidesWithOtherNets` (checks copper of other nets only).
- KiCad does: a teardrop that reaches into a rule area that bars tracks, or comes closer to the board edge than the copper-to-edge clearance, is kept. The DRC then reports a keepout or edge violation that the person did not draw.
- Kelvin does: `violates_keepout_or_edge` of `crates/engine/src/pcb/teardrop/utils.rs`, called by `collides_exempt` for every generated teardrop (pad, via, neckdown and T-junction), treats a keepout overlap or an edge closer than the `EdgeClearance` constraint (less the DRC epsilon) as a collision. The existing fitting then narrows the teardrop (pads and vias) or shrinks it (T-junctions), or leaves it out. The edges and the constraint are the ones of the DRC check `edge_clearance`: `collect_edges` and `edge_constraint` of `crates/engine/src/pcb/drc/edge_clearance.rs` are shared, so the stroke of an Edge.Cuts line counts as zero as it does there (a Margin line keeps its stroke), slotted NPTH holes are edges, and a constraint that is ignored or negative is no constraint. A rule that tests geometry is evaluated on the candidate teardrop and the answer is not cached across candidates; other rules are cached per track and edge. The candidate is the shape of every spatial predicate: `intersectsArea`, `insideArea`, `intersectsKeepout`, `intersectsCourtyard`, `intersectsFrontCourtyard`, `intersectsBackCourtyard` (the courtyard search box is widened to the candidate) and `enclosedByArea` (the candidate polygon is the one that must lie inside the area). One case does not take the replaced shape: `enclosedByArea` of an edge, whose replaced shape is a zero-width stroke with no area to enclose, tests the drawn geometry of the edge. A rule area that allows tracks (a rule area with a name, as `Band` in `intersectsArea('Band')`), a footprint rule area and a footprint courtyard are collected as areas for the rules that test them. The custom rules are the ones of the design in memory (`Design::rules_source`), not the file on disk. Rules that do not compile are refused before the board is touched, in the teardrop update (the board keeps its zones and nets) and in every zone fill: the report carries `rules_error` and every caller says so. `zone.fill`, `zone.fill_selected`, `zone.fill_dirty`, the background fill (the app shows the refusal), the draft refill, the route repair refill, the fanout, the preparation of the automatic route, the high-voltage check and the DRC refill refuse the command; the fab bundle adds a failed check "Zone fill", the stitching returns an error, the plugin fab check returns an error, and the CLI jobs report an error message and stop at once: the DRC job (`refill_zones`) before its report and its saved board, the gerber, SVG, DXF, PDF and PS plot jobs and the ODB export (`check_zones`) before any plot or export file, and the panel build before it returns a panel (`FabError::Invalid`); the `xtask` zone gates fail a board whose fill is refused before they compare or hash it. A legacy board (`legacy_teardrops`) is validated first like any other: its fill is refused and its bytes stay. The fills stay as they were. The route verification refills (`missing_connections`) run only inside `planes::refill`, `check_retained` and the automatic route after the preparation has refilled with the same rules, so they cannot reach the refusal first. The clipping happens when a teardrop is generated. An edit of a keepout, an edge or a zone does not regenerate an ordinary teardrop, as in KiCad, where a teardrop is regenerated only for the pads, vias and tracks of a commit and the copper that it touches; the next fill, the Set Teardrops command or an edit of the copper beside the teardrop applies the new keepout or edge. The T-junction fillets are regenerated by every commit (see "T-junction teardrops").
- Why: the person would get teardrops that break their own keepouts and the manufacturer's edge limit.
- Tests: `a_teardrop_that_would_reach_a_keepout_for_tracks_is_left_out`, `a_teardrop_is_narrowed_until_it_keeps_the_copper_to_edge_clearance`, `the_stroke_width_of_the_edge_line_does_not_change_the_teardrop_the_way_the_drc_sees_no_stroke`, `a_margin_line_clips_the_teardrop_by_its_stroke_and_the_clearance_where_an_edge_line_counts_no_stroke`, `custom_rules_given_in_memory_decide_the_edge_clearance_of_a_teardrop`, `a_rule_that_tests_the_area_a_candidate_reaches_is_evaluated_on_the_candidate_and_not_on_the_track`, `rules_that_do_not_compile_leave_the_teardrops_as_they_were`, `a_refused_update_leaves_every_net_of_the_board_as_it_was`, `a_fill_with_rules_that_do_not_compile_refuses_and_leaves_the_board_as_it_was` (`crates/engine/src/pcb/teardrop/tests.rs`); `a_legacy_board_with_rules_that_do_not_compile_keeps_its_bytes_in_a_full_fill` and `a_rule_that_tests_the_enclosing_area_is_evaluated_on_the_candidate_and_not_on_the_track` (`crates/engine/src/pcb/teardrop/tests.rs`); `a_drc_job_that_cannot_refill_zones_stops_before_its_report_and_its_saved_board`, `a_plot_job_that_cannot_refill_zones_stops_before_it_plots` and `an_odb_export_that_cannot_refill_zones_stops_before_it_exports` (`crates/engine/src/pcb/export/refused_fill_tests.rs`); `a_panel_whose_zones_cannot_be_refilled_for_rules_that_do_not_compile_is_refused` (`crates/engine/src/fab/panel/tests.rs`); `the_zone_and_route_commands_that_refill_refuse_rules_that_do_not_compile_and_say_why` (`crates/engine/src/core/pcb_teardrops_tests.rs`); `a_zone_fill_with_rules_that_do_not_compile_is_refused_and_changes_nothing` (`crates/engine/src/core/pcb_teardrops_tests.rs`).
- Outputs: a board whose teardrops are not rebuilt saves byte for byte as before. A rebuilt teardrop that KiCad would keep inside a keepout or inside the edge clearance is narrower, or absent. The saved zones are standard `teardrop` zones.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### T-junction teardrops

- Lane: 021-teardrop
- Reason class: cannot exist outside KiCad (a feature of the Backplane fork of KiCad that KiCad 10.0.8 does not have)
- KiCad source: none in 10.0.8; the port of `pcbnew/teardrop/teardrop_tjunction.cpp` of Backplane_KiCad pull request 47.
- KiCad does: no fillets where a track ends on another track of its net.
- Kelvin does: `add_teardrops_on_t_junctions` of `crates/engine/src/pcb/teardrop/tjunction.rs` adds a fillet in each inside corner of a T (a stem ending on a straight track of the same net and layer away from the ends of that track, or on two tracks in line at a junction), 100 % of the crossing width up the stem and a 300 % span along the crossing track by default. The target is off by default. Four tracks that meet at one point get one fillet in each of the four corners, not two for each. It is switched on by `teardrops.set` (`t_junction.enabled`) or `board.edit_teardrops` (`t_junctions`; the action `specified` takes no T-junction values and refuses only an explicit `t_junctions: true`), and saved in the project as one object `board.design_settings.teardrop_t_junction` (the fields of a `teardrop_parameters` entry without the name, and `td_ontjunction`), written only when set or already present, and patched field by field: a no-op write-back leaves the bytes of the object, and an unknown field in it, as they were. A fillet is tried at full size first. Only when the full size fails, and the lower bound of the search is below it, a smaller fillet is tried from the smallest valid size (at least 25 % of the full size, the exact bound times 1.000001 against rounding), so a fillet that is valid at half size is kept when the full size hits something and a fillet whose smallest valid size is the full size is not lost to the rounding. Every commit that changes the board, the design rules, the nets or the project settings, while the target is on, removes every fillet and builds all of them again after KiCad's update of the ordinary teardrops and after the nets are propagated (`rebuild` of `crates/engine/src/pcb/teardrop/mod.rs` with the T target, called by `update_teardrops_after_edit` and by every full update). The fillets are those of a full rebuild by construction, so a fourth arm, a via, a deleted stem, a keepout, an edge or a changed rule cannot leave a stale fillet. Discovery uses an R-tree of the track boxes and the arms of a stem are the tracks whose box meets its end, taken in the order of their ids. One edit (the move of one track) of a board with 10,000 same-net tracks that have open ends took 0.70 to 1.04 s in the full pass and the global update of the same board 1.18 s (measured on 2026-12-19, debug build, PC seat-eng2); the incremental mechanism of the earlier rounds took 1.06 s on the same board, so the full pass costs no more at this size and is not tuned. The edge test of a candidate skips the edges that lie farther than the largest edge clearance of the rules before it evaluates a rule. The id of a fillet is a name hash of the stem, its end, the crossing track and its end (`fillet_uuid`), moved along its own chain to the first id that no other item and no mask uses (`t_fillet_id`), so it goes back to its own id when the other item is gone. KiCad omits names and UUIDs on every teardrop. Kelvin marks generated fillets and their mask zones in memory. When a project enables T-junctions and its board contains track-end zones, Kelvin rebuilds a copy on open and matches the saved layer, net and exact outline points against generated fillets. It leaves the loaded copper, fill, priorities and file format alone. A zone that no longer matches, for example after an external rule edit, stays until the next full update. Board Setup adds or removes fillets on Apply. Set Teardrops applies the T-junction scope to the entire board for Add and Remove. KiCad 10 removes the fillets on refill, as the setup page warns. A numeric `td_curve_segcount` is read by one conversion (`curved_edges_of` of `crates/engine/src/pcb/design_settings.rs`) in the generation and in the setup page, so `0.0` is straight everywhere and a write-back of the page keeps the saved count.
- Why: the person asked for the fillets; the copper at a T is the weak spot of a thin stem.
- Tests: `turning_t_junctions_on_and_off_in_board_setup_updates_only_the_fillets_and_undo_restores_them` and `reopening_a_t_and_editing_an_unrelated_drawing_does_not_duplicate_its_fillets` in `crates/engine/src/core/pcb_teardrops_tests.rs` cover the toggle and saved zones. Geometry tests include `a_straight_t_junction_fillet_has_the_five_hand_computed_corners_and_a_positive_simple_area`, `a_curved_t_junction_fillet_has_the_area_of_the_straight_one_minus_the_parabola_segment`, `four_tracks_meeting_at_a_point_get_one_fillet_in_each_of_the_four_corners`, `a_fillet_that_is_valid_only_at_half_size_is_kept_when_the_full_size_hits_a_keepout`, `t_junction_fillets_are_off_until_the_target_is_enabled` and `a_t_junction_fillet_shrinks_to_stay_out_of_a_keepout_for_tracks` (`crates/engine/src/pcb/teardrop/tests.rs`); `a_fillet_whose_corners_lie_on_one_line_is_rejected_and_one_with_an_area_is_emitted_as_built` (`crates/engine/src/pcb/teardrop/tjunction.rs`); `the_four_corners_of_a_junction_and_their_masks_get_eight_distinct_ids` (`crates/engine/src/pcb/teardrop/tests.rs`); `a_fourth_arm_regenerates_every_fillet_of_the_junction_and_deleting_it_restores_the_three_arm_fillets` and `moving_the_crossing_track_of_a_t_regenerates_the_fillets_of_the_stem_that_stayed` (`crates/engine/src/core/pcb_teardrops_tests.rs`); `t_junction_settings_are_stored_beside_the_teardrop_arrays_of_kicad_and_not_inside_them`, `writing_the_teardrop_page_back_unchanged_keeps_the_bytes_of_a_sparse_t_junction_object` and `changing_one_t_junction_field_patches_that_field_and_keeps_the_rest_of_the_object` (`crates/engine/src/core/setup/teardrop_tests.rs`); `a_saved_t_junction_option_does_not_block_the_specified_action_but_an_explicit_one_does`, `deleting_the_stem_in_the_batch_that_adds_the_fillets_leaves_no_fillet_behind`, `a_via_of_the_same_net_added_at_a_junction_replaces_its_fillets_and_deleting_it_brings_them_back` and `the_ids_of_a_fillet_do_not_depend_on_which_junction_was_edited_before` (`crates/engine/src/core/pcb_teardrops_tests.rs`); `a_table_cell_that_has_the_id_of_a_fillet_makes_the_fillet_take_another_id` and `zero_curve_segcount_loads_as_straight_edges_after_a_curved_legacy_option` (`crates/engine/src/pcb/teardrop/tests.rs`).
- Outputs: the fillets are `teardrop` zones of type `track_end`, as a track-to-track teardrop is, so a `.kicad_pcb` with them opens in KiCad 10. The project file of a board that never uses the target is unchanged (`teardrops.set` with the defaults of the target does not add the object). Proved with KiCad 10.0.8 (`save_board_project.py` of the `pcb_open_save` check, run through the `kcli` wrapper on a project with distinct values in all four targets): KiCad's save drops a fourth `td_t_junction` entry from `teardrop_parameters` and `td_ontjunction` from `teardrop_options`, and writes the three standard entries and the five standard options with the values it read; it keeps the object `board.design_settings.teardrop_t_junction` and a top-level `kelvin` object as they were. So the settings of the T-junction target sit in the kept object: a save in KiCad leaves them and the standard entries untouched.
- KiCad refill (measured with stock KiCad 10.0.8, `kcli pcb drc --refill-zones --save-board`, which runs the tool `ZONE_FILLER_TOOL::FillAllZones` including `TEARDROP_MANAGER::UpdateTeardrops` with a full update, on boards written by Kelvin): KiCad removes every zone that has a teardrop attribute and regenerates only what the pad, via and track-to-track entries describe, so the T fillets are gone after a refill. tj-straight: 2 fillets, 0.52 mm2 of F.Cu fill, to none; tj-curved: 2, 0.387593 mm2, to none; tj-four: 4, 1.12 mm2, to none; tj-mixed (a via with a teardrop beside a T): 3 zones, 1.06284 mm2, to the 1 teardrop of the via, 0.542717 mm2; via-only (the control): the via teardrop comes back, 0.54284 mm2 in Kelvin's file and 0.542717 mm2 after KiCad's refill (KiCad's fill rounds the corners by the minimum width). The track copper, the project file and the settings object of the T target stay. What the person loses: a board that was refilled in stock KiCad (Fill All Zones, B, `pcb drc --refill-zones`, or Set Teardrops with remove) and saved has no T fillets until Kelvin updates the teardrops again; by the source of `BOARD_COMMIT::Push` (not measured), a stock KiCad edit of a track removes the fillets that touch it in the same way. Nothing else is lost: the fillets only add copper. Kelvin can prevent the loss by saving the fillets as plain zones, without the `(attr (teardrop ...))` entry and with a name and a uuid (a teardrop zone has no uuid in the file). Measured on the same boards with that change: the plain fillets survive the refill and keep their copper to within the same rounding (tj-straight 0.52 to 0.51989 mm2, tj-curved 0.387593 to 0.387367, tj-four 1.12 to 1.119934). The price, not paid: stock KiCad then does not follow edits of the tracks (a moved track leaves its fillet behind as copper of the net), and Kelvin would find its fillets by their name and not by the teardrop type. Kept as teardrop zones (the orchestrator's decision of 2026-12-19: plain zones leave orphan copper after a KiCad track edit; Kelvin regenerates the fillets).
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### Teardrops after an edit: KiCad's update for the ordinary ones, a full pass for the T fillets

- Lane: 021-teardrop
- Date: 2026-12-19 (Astra round 5; the design of the round 4 was withdrawn)
- Reason class: forced by the batch (the ordinary part), cannot exist outside KiCad (the T part)
- KiCad source: `pcbnew/board_commit.cpp` (`BOARD_COMMIT::Push`: the lists of stale pads, vias and tracks and the dirty copper, `RemoveTeardrops` before the connectivity is rebuilt, `UpdateTeardrops` after `RecalculateRatsnest`), `pcbnew/teardrop/teardrop.cpp` (`teardropUuid`, `maskUuidFor`, the priorities from 30000 by area and id), `common/kiid.cpp` (`KIID::Combine`).
- KiCad does: one commit for each command. The ordinary teardrops (pads, vias and track to track) of the pads, vias and tracks that the commit touched and of the tracks that are connected to them are removed and made again from the settings, after the nets are propagated; teardrops of other copper stay as they are, even when a keepout, an edge or a rule that now applies would change them. The id of a teardrop is the combination of the ids of its track and its pad or via (slot increments for a crossing track), the id of its mask the next one, and the priorities go to the teardrops that were made, from 30000, by layer, by filled area (larger first) and by id.
- Kelvin does, for the ordinary teardrops: the same. The staleness lists, the dirty copper, the ids, the priorities and the saved order are the ones of KiCad (`teardrop_edit` of `crates/engine/src/core/pcb_teardrops.rs`, `remove_teardrops` and `update_teardrops_after_edit` of `crates/engine/src/pcb/teardrop/edit.rs`). Only what a batch of commands forces differs: (1) one update at the end of a batch, from the difference between the state of each touched item at the start of the batch and its state at the end (`Commit::teardrop_items`), with the connectivity of the board before the first change (`watch_board`); the nets are propagated before the update (`Commit::propagate_nets`), as `RecalculateRatsnest` is in KiCad; (2) a command that makes the teardrops of the whole board (a fill, `board.edit_teardrops`, the repairs that refill) marks them current (`Commit::teardrops_are_current`): the edits before it are covered by it, the edits after it are updated against the state that it left; (3) `zone.unfill` updates the pending edits first, so that the unfill reaches the teardrops that they made, as the unfill command after them in KiCad does; (4) KiCad's `SKIP_TEARDROPS` of the lock command is not ported: a lock is a change of the item, so its teardrops are made again with the same result unless they were stale. The id of an ordinary teardrop that equals the id of another item moves to the next free id (`free_teardrop_ids`, forced by the unique ids of Kelvin's boards). Rules that do not compile are refused before the board is touched.
- Kelvin does, for the T fillets (the extension of Backplane_KiCad pull request 47, off by default): when the target is on and the commit changed the board, the design rules, the nets or the project settings, every fillet is removed and all of them are made again, after the update of the ordinary teardrops and the propagation of the nets. The result equals a full rebuild by construction. See "T-junction teardrops" for IDs, rebuild time and how Kelvin identifies saved fillets.
- Why: rounds 2 to 4 of the lane replaced the update of KiCad's port (anchors and links) by regions, name-hash ids and a net difference. Each missed cases, and the last also moved teardrops that KiCad leaves alone: an unrelated drawing removed a saved teardrop of KiCad's own issue 24649 board, KiCad's priorities and order were lost, and explicit deletions and unfills were undone.
- Tests: `two_translated_pairs_created_together_take_the_priorities_of_kicad_by_their_combined_ids`, `a_teardrop_loaded_from_a_file_keeps_its_saved_bytes_when_an_unrelated_drawing_is_added`, `the_teardrop_of_kicads_issue_24649_board_keeps_its_saved_bytes_when_a_dwgs_user_line_is_added`, `teardrops_that_board_delete_items_removed_stay_removed_until_their_owners_change`, `the_net_that_connectivity_gives_a_via_after_the_edit_is_the_net_of_its_teardrop`, `a_move_after_the_global_teardrop_command_in_the_same_batch_is_seen`, `a_teardrop_is_unfilled_by_an_unfill_that_follows_the_move_of_its_via_in_the_same_batch`, `custom_rules_that_are_not_saved_yet_decide_the_edge_clearance_of_a_new_teardrop`, `a_keepout_for_tracks_changes_the_fillets_of_a_t_and_leaves_an_ordinary_teardrop_as_kicad_does`, `deleting_the_stem_in_the_batch_that_adds_the_fillets_leaves_no_fillet_behind`, `a_fillet_that_was_moved_off_the_id_of_a_deleted_table_cell_gets_its_own_id_back` (`crates/engine/src/core/pcb_teardrops_tests.rs`); `the_t_junction_fillets_after_random_edit_sequences_are_the_bytes_of_a_full_rebuild` (`crates/engine/src/core/pcb_teardrops_property_tests.rs`: 16 runs of 80 steps with three nets, tracks in four directions, vias, pads, keepouts, edges, locks, fills, unfills, rule changes, target switches and undo; the saved bytes, priorities and fills included, are compared with a full rebuild after every step; only the fill content of the teardrop zones is left out after a fill, an unfill or an undo, because the zone filler and the generator fill a teardrop differently).
- Outputs: no saved file differs in a token. A file that KiCad wrote keeps its teardrops byte for byte under an edit that KiCad would not touch them for.
- Limits (not proved): the property test covers the T fillets only; the ordinary update is pinned by hand-checked cases, not by a property. A teardrop that a keepout, an edge or a rule would change stays stale until a fill, Set Teardrops or an edit of its copper, as in KiCad.

## Lane 021-pns-fix (0.2.1): router fixes from the KiCad forks

### Walkaround head: the squared distance to the cursor is 64 bits

- Lane: 021-pns-fix
- Reason class: none of the three; the owner approved it on 2026-12-18 for 0.2.1 as a port of robbederks/kicad-source#4 (merged there).
- KiCad source: `pcbnew/router/pns_line.cpp`, `LINE::Walkaround`, the variable `lastDst` and the local `d` inside the `inLast && v_next` branch.
- KiCad does: keeps the squared distance from a hull vertex to the cursor in an `int`. Above 46 um it overflows, so the test "do the vertices still come closer to the cursor" compares leftover bits. For some cursor positions over an obstacle the walk goes round the whole hull and the head is cut back to the first hull corner, so the track blinks.
- Kelvin does: the same walk with `last_dst` and `d` as `i64` (`crates/engine/src/router/pns_line/walkaround.rs`, `Line::walkaround`).
- Why: the routed head leaves the cursor and returns on the next move.
- Test: `walkaround_head_follows_a_cursor_over_the_obstacle_beyond_46_um` (`crates/engine/src/router/tests/pns_fork_fixes.rs`), the sweep of robbederks/kicad-source#4. Without the fix it fails at the cursor y = -182000 nm (routed end x = 10089884, cursor x = 30000000).
- Outputs: no file format differs. The walkaround path differs only where KiCad's compare overflowed.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### ArcHull: the hull is built from a polyline with the same tolerance it is expanded by

- Lane: 021-pns-fix
- Reason class: none of the three; the owner approved it on 2026-12-18 for 0.2.1 as a port of robbederks/kicad-source#8 (merged there).
- KiCad source: `pcbnew/router/pns_utils.cpp`, `ArcHull`.
- KiCad does: expands the hull by `SHAPE_ARC::DefaultAccuracyForPCB()` (5 um) but converts the arc to a polyline with `ARC_LOW_DEF` (20 um). The polyline cuts up to about 10 um inside the arc, so the hull cuts into the clearance area, a track walked along it still collides, and the walkaround stops short of the cursor or gives up.
- Kelvin does: the same, with the polyline converted at `default_accuracy_for_pcb()` (`arc_hull` in `crates/engine/src/router/pns_utils.rs`). The hull has up to about 1.8 times as many points.
- Why: a track routed past an arc stops short with room to spare.
- Test: `arc_hull_keeps_the_clearance_to_the_arc` (`crates/engine/src/router/tests/pns_fork_fixes.rs`), the hull-to-arc distance check of robbederks/kicad-source#8 over 144 arcs. Without the fix the first arc (radius 0.5 mm, 20 degrees) is 397403 nm from the track centre where 400000 nm is the limit.
- Outputs: no file format differs. Walkaround paths past arc tracks differ, and no longer undercut the clearance.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### Via pushout: the hole is pushed out with the hole clearance

- Lane: 021-pns-fix
- Reason class: none of the three; the owner approved it on 2026-12-18 for 0.2.1 as a port of robbederks/kicad-source#9 (open there, not merged).
- KiCad source: `pcbnew/router/pns_via.cpp`, `VIA::PushoutForce( NODE*, const ITEM*, VECTOR2I& )`.
- KiCad does: pushes only the copper of the via out of the other item, with the copper clearance. The collision check also looks at the hole, so a via that only its hole makes too close (hole clearance plus hole radius larger than copper clearance plus via radius) finds nothing to push and the drag or the placement stops.
- Kelvin does: also computes the push of the hole with `get_clearance(hole, other)` when that is not negative, on the layers that are relevant to the hole, and keeps the larger of the two forces (`pushout_force_from` in `crates/engine/src/router/pns_via.rs`).
- Why: a dragged via sticks and a via placed at the end of a track does not follow the cursor, with free space beside the track.
- Tests: `dragged_via_slides_along_neighbours_at_hole_clearance` and `placed_via_slides_along_the_track_at_hole_clearance` (`crates/engine/src/router/tests/pns_fork_fixes.rs`), the clearance sets of robbederks/kicad-source#9. Without the fix the drag finds no position at the sets where the hole decides (copper 0.09 mm, hole to copper 0.2 mm).
- Outputs: no file format differs. A via is pushed out where KiCad left it stuck. A cursor far into the clearance can jump the via to the other side of the track, which KiCad does already when the copper clearance is the larger one.

## Kelvin 0.2.1: router drag

### A walkaround drag that cannot be solved at the cursor stays at the nearest valid point

- Lane: 021-pns-drag, Robbe Derks PR #1 (`robbederks/kicad-source`, "keep dragged track at the nearest valid position in walkaround")
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/router/pns_dragger.cpp`, `DRAGGER::Drag`
- KiCad does: when walkaround has no solution at the cursor, the preview falls back to the undragged track, while `FixRoute` commits the last position that did solve. The track snaps back on screen and the committed result differs from what was shown.
- Kelvin does: `Dragger::drag_walkaround_nearest` (`crates/engine/src/router/pns_dragger.rs`) halves the distance between the last reachable point and the cursor up to 8 times, keeps the furthest point that solves and leaves that solution in the drag node, so the preview and the commit agree.
- Why: the board changes to something other than what the person was shown.
- Test: `walkaround_drag_stops_at_the_nearest_valid_point_instead_of_snapping_back` (`crates/engine/src/router/tests/drag.rs`).
- Outputs: no file format, number or order differs; only a drag that KiCad would have shown snapped back is affected.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### A dragged differential pair walks round obstacles on one side, and walked lines keep their own track

- Lane: 021-pns-drag, Robbe Derks PR #6 (`robbederks/kicad-source`, "keep a dragged differential pair together when walking around obstacles")
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/router/pns_multi_dragger.cpp`, `MULTI_DRAGGER::multidragWalkaround` and `tryWalkaround`
- KiCad does: walks each dragged track round the obstacles on its own with the shortest-way policy, so one track of a pair can pass a via on the left and the other on the right and the pair wraps the via. When the tracks are walked in reverse order, `postWalkLines` is written at the loop index instead of the index of the track that was walked, so the walked lines are stored under the wrong track and the leader segments follow the wrong tracks.
- Kelvin does: `MultiDragger::multidrag_walkaround` (`crates/engine/src/router/pns_multi_dragger.rs`). For two tracks whose nets are a coupled differential pair it first walks both clockwise and both counter-clockwise, in both orders, counts the vias, pads and track ends that came to lie between the tracks and were not there before, and keeps the result with nothing new in between, then the shortest. If the pair cannot stay together, or the tracks are not a pair, each track takes the shortest way as before. Walked lines are stored under the index of the track that was walked.
- Why: the pair is torn apart round an obstacle, and a reversed walk reports the leader segment of the other track.
- Tests: `walkaround_multidrag_keeps_a_diff_pair_on_one_side_of_a_via` (`crates/engine/src/router/tests/drag.rs`).
- Outputs: no file format, number or order differs; only the geometry of a multi-track walkaround drag of a pair is affected.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### A track end with nothing attached moves with a segment dragged by the multi-drag

- Lane: 021-pns-drag, Robbe Derks PR #5 (`robbederks/kicad-source`, "take a track's loose end along when dragging several tracks")
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/router/pns_line.cpp`, `LINE::DragSegment` and `LINE::dragSegment45`; `pcbnew/router/pns_multi_dragger.cpp`
- KiCad does: `dragSegment45` keeps the ends of a line in place and adds a 45 degree jog back to the old end point. The multi-drag uses it for ends that are attached to nothing, so a track that ends in the open folds into a hook while the rest of it follows the drag.
- Kelvin does: `Line::drag_segment` (`crates/engine/src/router/pns_line/drag.rs`) takes `loose_start` and `loose_end`; a loose end moves with the dragged segment, perpendicular to it, and no jog is added. `MultiDragger::start` marks an end loose when it is the end of a single track and nothing else on its layers lies under that point (`is_loose_end`), so a track that ends inside a pad still stays attached. Dragging a single track is unchanged.
- Why: the drag leaves a hook of copper in the open.
- Test: `multidrag_takes_a_loose_track_end_along_and_keeps_the_pad_end_attached` (`crates/engine/src/router/tests/drag.rs`).
- Outputs: no file format, number or order differs.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### Several selected vias are dragged together in walkaround and shove

- Lane: 021-pns-drag, Robbe Derks PR #2 (`robbederks/kicad-source`, "drag several selected vias at once")
- Reason class: loses or corrupts work (`optimize_and_update_dragged_line` dropped the dragged vias and lines already collected); the rest is an owner-approved feature of the 0.2.1 plan
- KiCad source: `pcbnew/router/pns_dragger.cpp`, `DRAGGER::startDragVia`, `dragViaMarkObstacles`, `dragViaWalkaround`, `dragShove`, `optimizeAndUpdateDraggedLine`; `pcbnew/router/router_tool.cpp`, `ROUTER_TOOL::CanInlineDrag`
- KiCad does: drags one via. `CanInlineDrag` refuses a selection of several vias. `optimizeAndUpdateDraggedLine` clears the list of dragged items before it adds the optimized line, so a via or line that was added earlier in the same step is forgotten by the collision check and the preview.
- Kelvin does: `Dragger` (`crates/engine/src/router/pns_dragger.rs`) keeps `initial_vias` and `dragged_vias`. The via nearest to the cursor leads and the others keep their offsets. Fanout lines between two dragged vias keep their shape, the others are dragged by the corner, walked round obstacles in walkaround and shove, and the shove heads keep one order from step to step. In walkaround and shove the router (`Router::start_dragging_set`) hands a selection of only vias to this dragger after the same checks as before (`MultiDragger::vias_can_move_together`); mark obstacles keeps the rigid group move of 0.2.0. The app accepts a selection of only vias as a drag (`routable`, `crates/app/src/shell/tools/route.rs`). `optimize_and_update_dragged_line` no longer clears the dragged items; its callers do, where KiCad did. In a multi-via drag a fanout line is turned to start at its via by position; `findViaFanoutByHandle` turns it by the index of the dragged segment, which leaves a one-segment track from via A to via B running A to B at both vias, so the track between two dragged vias would have been dragged twice.
- Why: the selected vias could only be moved rigidly, and in a drag a via or line that was collected earlier in the step was dropped from the check.
- Tests: `walkaround_and_shove_drag_several_vias_and_their_fanout_together`, `drag_moves_all_selected_vias_and_both_exits_in_either_order_with_one_undo` (`crates/engine/src/core/route_drag_tests.rs`).
- Outputs: no file format, number or order differs.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

## Lane 021-manual (0.2.1)

### Help and Getting Started open the Kelvin manual

- Lane: 021-manual
- Reason class: cannot exist outside KiCad (KiCad's pages describe KiCad's menus and keys; Kelvin's keys, tools and agent features are not in them)
- KiCad source: `common/tool/common_control.cpp`, `COMMON_CONTROL::ShowHelp` and `COMMON_CONTROL::GetInvolved`; `URL_DOCUMENTATION`.
- KiCad does: Help opens `https://go.kicad.org/docs/<version>/<language>/<editor>/` and Getting Started opens the `getting_started_in_kicad` guide of the same site.
- Kelvin does: `address` (`crates/app/src/shell/web_help.rs`) opens `https://trykelvin.app/manual/` for Getting Started, and for Help the page of the open view: `board/` for the board, footprint and 3D views, `schematic/` for the schematic and symbol views, `fabrication/` for the Gerber viewer. Get Involved and Donate still open KiCad's pages, and the About dialog keeps its credit to KiCad.
- Why: the KiCad pages teach KiCad's key bindings and menus, which differ from Kelvin's, and say nothing of the agent bar, the Checks panel or the `kelvin` commands.
- Outputs: no file, number or order. The Help menu entry and its palette command read "Kelvin Manual" instead of "Getting Started with KiCad".
- Decided: approved by the owner on 2026-12-18 for Kelvin 0.2.1.

### Rotate by Angle on the canvas

- Lane: 0.2.1 `rotate`
- Reason class: cannot exist outside KiCad
- KiCad source: `pcbnew/tools/edit_tool.cpp`, `EDIT_TOOL::Rotate`, and `common/tool/actions.cpp` (`rotateCcw` `R`, `rotateCw` `Shift+R`).
- KiCad does: `R` and `Shift+R` turn the selection by `editing_rotation_angle` (90 degrees). Any other angle needs the properties dialog of each item.
- Kelvin does: the same for `R` and `Shift+R`. A new command `kelvin.Edit.rotateByAngle` (palette "Rotate by Angle", `Ctrl+R` or `Cmd+R`) opens a one-field angle input under the selection in the board and footprint editors. Typing previews the rotation in an engine draft; `Enter` aborts the draft and runs `board_item.rotate` or `footprint_item.rotate` with the typed angle once, as one undo step; `Esc` aborts the draft. `crates/app/src/shell/tools/rotate_card.rs`.
- Why: the owner approved arbitrary-angle rotation on 2026-12-18 (issue 5: "how do I rotate a component by 45 degrees?"). `Shift+R` is KiCad's rotate clockwise in the board, footprint and schematic keymaps and the router's mode cycle, so the new command takes the nearest free chord, `Mod+R`.
- Schematic and symbol editors: not offered. KiCad rotates schematic items in 90 degree steps only, and the command says so.
- Tests: `enter_turns_the_footprint_by_exactly_the_typed_angle_in_one_undo_step`, `escape_leaves_the_footprint_and_the_history_exactly_as_they_were`, `any_other_engine_command_ends_the_preview_instead_of_failing_busy` (`crates/app/src/shell/tools/rotate_card_tests.rs`).
- Outputs: the saved `.kicad_pcb` differs from KiCad's only by the orientation and position that the typed angle gives. No new token.

### Edge auto-pan is on by default, wider, and keeps running while a gesture holds the pointer at the edge

- Lane: 0.2.1 autopan (issue #7)
- Reason class: cannot exist outside KiCad
- KiCad source: `common/view/wx_view_controls.cpp`, `WX_VIEW_CONTROLS::handleAutoPanning` and `onTimer`, and the `input.auto_pan` default of `common/settings/common_settings.cpp`.
- KiCad does: leaves `input.auto_pan` off, starts the pan in a margin of 2 % of the view, steps the view by a fixed number of points per 20 ms timer tick, stops when the pointer leaves the canvas, and pans while any tool is armed.
- Kelvin does: `input.auto_pan` defaults to true (`crates/engine/src/settings/common_settings.rs`); the Preferences toggle and the speed setting stay. The zone is 6 % of the shorter side of the canvas, clamped to 32 to 72 points, and the speed rises with the square of the depth from 0 at the inner edge to full at the border, 800 points per second times the speed setting factor (`crates/app/src/canvas/auto_pan.rs`). The view steps from the frame clock. It pans only while a gesture runs: a route with its start placed, a route drag, a move, a drawing with its first point set, a measure, a point drag, a box, lasso or table-cell selection. When the pointer leaves the canvas within two zones of an edge during a gesture, the pointer counts as held on that edge and the view keeps panning at full speed until the pointer returns, the gesture ends, Esc is pressed or the window loses focus. After each step the active tool receives a pointer move at the same screen point, so the route head, the moving items and the box follow the pointer (`crates/app/src/shell/stage.rs`, `crates/app/src/shell/tools/mod.rs`). The box-select corner is anchored in world coordinates while the view pans.
- Why: KiCad's margin is about 16 points on a 800 point view and the setting is off, so routing to the edge of the view needed a manual pan (issue #7). The head did not follow the pointer while the view moved.
- Test: `edge_auto_pan_waits_for_a_started_route_and_the_head_stays_under_the_pointer_while_the_view_pans` (`crates/app/src/shell/tools/auto_pan_tests.rs`) and `a_0_2_0_settings_folder_with_auto_pan_off_turns_it_on_once_and_the_users_later_choice_holds` (`crates/app/src/shell/settings_load.rs`).
- Outputs: no file format, number or order differs. On the first start of 0.2.1 a saved `input.auto_pan: false` is set to true once (`migrate_once`, `crates/app/src/shell/settings_load.rs`), because 0.2.0 saved false as its default; the marker is `migrations.auto_pan_on` in `kelvin.json`, and a later choice of the user holds. The only change in `kicad_common.json` is that value.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### Translucent tracks get a 1 px outline

- Lane: 021-hairline (Kelvin 0.2.1)
- Reason class: owner's decision for 0.2.1 (a drawing aid that KiCad 10.0.8 does not have; no saved or exported file differs)
- KiCad source: none. The idea is Robbe Derks's pull request 7 to `robbederks/kicad-source` (`pcbnew/pcb_painter.cpp`, `PCB_TRACK::ViewGetLOD`, `GAL_LAYER_ORDER`).
- KiCad does: with a track opacity below 100 %, overlapping and joined tracks of one layer blend into one flat shape.
- Kelvin does: while the track opacity is below 100 %, each straight and arc track also draws a one pixel hairline along both edges and around both ends, in the copper layer's colour at the square root of the track opacity. The hairlines live on a virtual view layer above each copper layer (`track_border_layer_for` in `crates/render/src/pcb/layers.rs`, ids after `LAYER_3D_END`, so no KiCad id moves), follow that copper layer's visibility, and are drawn by `Painter::paint_track` only when `PaintState::translucent_tracks` holds, the tracks are filled (not sketch mode), and the view is neither printing nor plotting. A track under 1 mm wide at the KiCad view scale of 91 dpi (about 3 px) draws none (`track_lod`). Vias, pads, zones and the router's preview have no outline. `BoardScene::set_opacity` repaints the tracks only when the opacity crosses 100 %.
- Why: overlapping tracks on different layers stay readable at the opacity people use to see through a dense board.
- Tests: `a_translucent_segment_gets_two_hairline_edges_and_two_hairline_caps_that_hide_under_1_mm_wide_on_screen`, `no_border_when_opaque_in_sketch_mode_when_printing_or_when_plotting` and `crossing_full_opacity_adds_and_removes_the_borders_and_equals_a_fresh_build` (`crates/render/src/pcb/track_border_tests.rs`).
- Outputs: no `.kicad_pcb`, `.kicad_pro` or plot file differs. The plotters, `kelvin pcb export` and the project plate run at full track opacity or with `printing` set, so they draw no outline.
- Decided: approved by the owner on 2026-12-18 for Kelvin 0.2.1.

## Router in 0.2.1

### Orthogonal pad entry and exit

- Lane: 021 pad-entry
- Reason class: none of the three; the owner's plan of 2026-12-18 (`docs/plans/2026-12-18-0.2.1.md`, "Orthogonal pad entry is on by default") orders it.
- KiCad source: `pcbnew/router/pns_line_placer.cpp` (`LINE_PLACER::Trace`, `rhWalkBase`, `rhWalkOnly`, `rhShoveOnly`), `pns_optimizer.cpp` (`OPTIMIZER::smartPadsSingle`), `pns_shove.cpp` (`SHOVE::runOptimizer`), `pns_routing_settings.cpp`. The new code is a port of `pcbnew/router/pns_pad_entry.cpp` and `.h` of the Backplane KiCad fork (pull request 49, commit 82d468cd5cf); KiCad 10.0.8 has no such file.
- KiCad does: a track that starts at a pad centre or ends on a pad leaves it along the router's own posture, often as a 45 degree line through the pad corner. The smart pad optimizer picks breakouts from a list that includes diagonals.
- Kelvin does: with the router setting `orthogonal_pad_entry` on, the first segment leaves a start pad, and the last segment enters an end pad, along one of the pad's four own axes (its angle including the footprint rotation), and runs at least one track width past the pad edge before the first 45 or 90 degree bend. The smart pad optimizer uses only those four axis breakouts. In walkaround and shove an exit that would collide is not taken and the line stays as the router made it; in highlight mode the least bad exit is shown. Straight-line ortho mode and free-angle routing in highlight mode are left alone. Once a click has fixed the first segments, the exit is committed and not rebuilt.
- Default: on, for the interactive router, the route commands of the CLI and the agent tools. The setting is `orthogonal_pad_entry` of `route.set_settings`, the checkbox "Leave and enter pads straight" in Interactive Router Settings, and the palette action "Straight pad exits". The route HUD shows its state.
- Why: tracks that leave a pad at an angle through its corner are a manufacturing and review problem the owner wants gone by default.
- Cost: routes that start or end on pads differ from KiCad's router in the first and last segment, and a few more corners can appear near a pad. A route that is the same as KiCad's with the setting off needs `orthogonal_pad_entry` set to false.
- Outputs: the setting is router session state. It is written to no board, project or settings file, so saved `.kicad_pcb`, `.kicad_sch` and `.kicad_pro` files carry no new token and stay readable by KiCad 10. Only the tracks that the router places differ.
- Tests: the `pad_entry_*` tests of `crates/engine/src/router/tests/pad_entry.rs`.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

### The pointer is never moved by default: no warp on zoom or move, and no warp from the arrow keys

- Lane: 0.2.1 nowarp
- Reason class: cannot exist outside KiCad
- KiCad source: `common/settings/common_settings.cpp` (`input.center_on_zoom` and `input.warp_mouse_on_move`, both true), and `common/tool/common_tools.cpp`, `COMMON_TOOLS::CursorControl`, which warps the system pointer.
- KiCad does: centres the view and warps the pointer on zoom, warps the pointer to the anchor of a moved item, and moves the system pointer with the arrow keys.
- Kelvin does: both settings default to false (`crates/engine/src/settings/common_settings.rs`); they stay in Preferences, and a saved value is kept. The arrow keys (`Action::CursorStep`, `crates/app/src/shell/mod.rs`) move Kelvin's own cursor and crosshair and pan the view at the edge, but never warp the system pointer. The two settings are the only remaining routes to a warp (`zoom_by_step` for `input.center_on_zoom`, the footprint drag start for `input.warp_mouse_on_move`).
- Why: owner decision of 2026-12-18; users asked that no trace of mouse warping remain.
- Outputs: no file output changes. The default written to `kicad_common.json` for `input.center_on_zoom` and `input.warp_mouse_on_move` changes from true to false; `xtask settings-migrate` lists both in `KELVIN_DEFAULTS_IN_DEVIATIONS`. On the first start of 0.2.1 a saved true for either setting is set to false once (`migrate_once`, `crates/app/src/shell/settings_load.rs`, owner decision of 2026-12-19), because 0.2.0 saved true as its default; the marker is `migrations.warp_off` in `kelvin.json`, and a later choice of the user holds.
- Decided: owner, 2026-12-18.

### An inductor that no coil can fill is refused

- Lane: 021-microwave-guard
- Reason class: crashes
- KiCad source: `pcbnew/microwave/microwave_inductor.cpp`, `BuildCornersList_S_Shape` (`for( segm_count = 0; ; segm_count++ )`) and `createInductorBetween`.
- KiCad does: with the same start and end point, or two points so close that the coil has no width, and a positive length, the loop adds no length at any `segm_count` and never ends; the counter overflows.
- Kelvin does: `board.add_microwave_inductor` refuses start equal to end with a positive length ("The inductor's start and end are the same point."), and `build_corners_list_s_shape` (`pcb_microwave.rs`) refuses "Requested length too large" when a pass has no segment length and no radius, since no later pass can add length.
- Why: the exact port panics on the overflow in a debug build and spins forever in a release build.
- Cost: none for any input where KiCad finishes; the refusal replaces a hang.
- Test: `an_inductor_whose_pads_cannot_hold_any_coil_is_refused_where_kicad_loops_until_its_counter_overflows` (`crates/engine/src/core/pcb_microwave_tests.rs`).
- Outputs: no file format, number or order differs.
- Decided: approved by the orchestrator on 2026-12-18 for Kelvin 0.2.1.

### A dragged edit point keeps the pointer's offset from its handle

- Lane: 021-feedback
- Reason class: cannot exist outside KiCad's own program
- KiCad source: `pcbnew/tools/pcb_point_editor.cpp`, `PCB_POINT_EDITOR::setEditedPoint` (`controls->ForceCursorPosition( true, aPoint->GetPosition() )`) and `Main` (the drag).
- KiCad does: while the pointer is within reach of a handle, the point editor puts KiCad's own cursor exactly on the handle, so the drag starts at the handle's position and the handle follows the cursor from there.
- Kelvin does: the pointer is the operating system's and stays where it is, up to 12 points from the handle's centre. The handle moves by the distance the pointer travels from the press (`PointEdit::grab`, `point_edit.rs`), snapped as KiCad snaps the cursor.
- Why: a pointer-to-handle offset would otherwise make the handle jump to the pointer, and to another grid point, on the first move.
- Cost: none; after the first move the handle sits where KiCad's would for the same pointer travel.
- Test: `issue_feedback_2_a_zone_corner_pressed_beside_its_handle_moves_by_the_distance_the_pointer_travels` (`crates/app/src/shell/tools/point_edit/drag_tests.rs`).
- Outputs: no file format, number or order differs.
- Decided: owner, 2026-12-18 (the 0.2.1 plan), listed in the lane's progress file.

## Lane 021-whatsnew (0.2.1)

### Help has a What's New entry and the editor shows a line after an update

- Lane: 021-whatsnew
- Reason class: cannot exist outside KiCad's own program (KiCad has no list of what a Kelvin release changed)
- KiCad source: `eeschema/menubar.cpp`, `pcbnew/menubar_pcb_editor.cpp`, `EDA_BASE_FRAME::AddStandardHelpMenu` (the Help menu: Help, Getting Started, List Hotkeys, Get Involved, Donate, Report Bug, About).
- KiCad does: the Help menu has those seven entries and the window shows nothing after an update.
- Kelvin does: the Help menu has an eighth entry, What's new (`kelvin.Shell.whatsNew`, a shell action like About, so it works in every editor and in the project manager, and Search finds it), which opens a card beside the board (the board stays usable) with the list written in `docs/release/whats-new/<version>.toml`. One item opens the agent mode control through a new command, `kelvin.Agent.mode`, that only shows the control. After an update, and not after a fresh install, a downgrade or a second start of the same version, the editor shows one line under the title bar ("Updated to 0.2.1 · 7 new things · See what's new"). It goes when the person starts work. The last version shown is kept in the `whats_new` section of `kelvin.json`, never in a file that KiCad reads.
- Why: a person who updates needs one place that says what they can now do, without a dialog on the way.
- Cost: none for files; the line takes 36 points of the canvas height until work begins, and the camera is compensated so the board does not move in the window when the line comes or goes.
- Test: `the_pad_stays_where_it_was_in_the_window_when_the_line_comes_and_goes` and `the_line_is_owed_after_an_update_and_never_on_a_fresh_install_twice_or_after_a_downgrade` (`crates/app/src/shell/whats_new/tests.rs`).
- Outputs: no file format, number or order differs. `kelvin.json` gains `{"whats_new": {"seen": "<version>"}}`.
- Decided: owner, 2026-12-19 (the lane's brief).

### Help names Kelvin in the About entry, in every language

- Reason class: cannot exist outside KiCad's own program (the entry opens Kelvin's About dialog)
- KiCad source: `common/tool/actions.cpp`, `ACTIONS::about`; the `kicad.mo` catalogs.
- KiCad does: the entry reads "About KiCad", translated by the catalog of the language.
- Kelvin does: the entry, its Search command and its row in the Hotkeys list read "About Kelvin" (action id `common.SuiteControl.about` unchanged). KiCad's catalogs do not have that message, so `Translations::set_language` adds Kelvin's own translation of it (`crates/engine/src/i18n/kelvin_messages.rs`) to the catalog that it loads. The dialog links to Kelvin's website, its GitHub repository and the release notes of the running version; its header, its Version tab and Copy Version Info give Kelvin's own version, with KiCad's compatibility version under Build Info. On macOS the About item of the app menu opens the same dialog.
- Outputs: no file format, number or order differs.
- Decided: orchestrator, 2026-12-25 (review of pull request 132); 2026-12-26 for the links, the version and the macOS menu item (review of pull request 144).

### Report Bug becomes Report a problem, with local facts, an agent draft and a filing through gh

- Lane: 021-bugreport
- Reason class: cannot exist outside KiCad's own program (KiCad's report page belongs to KiCad's tracker and its own log; Kelvin has its own tracker and no KiCad log to attach)
- KiCad source: `common/tool/common_control.cpp`, `COMMON_CONTROL::ReportBug`, and `common/dialog_about/dialog_about.cpp`.
- KiCad does: Help > Report Bug opens the new-issue page of KiCad's tracker with the version text in the body.
- Kelvin does: the menu entry reads "Report a problem" (action id `common.SuiteControl.reportBug` unchanged) and opens a report surface (`crates/app/src/shell/palette/report.rs`). It lists the version (`CARGO_PKG_VERSION`), KiCad compatibility on its own line, system, graphics adapter and recent problems. Kelvin keeps no log file; `feedback.rs` records each refusal and failed save or load as a structured summary (kind, id of the command that ran last, an allowlisted error class, a count, a stable id, the document) and the report lists only that summary. A document is its board file (or, when nothing is saved, a number unique to that open), never its folder, so two boards in one folder keep their drafts, consent and notices apart. The notice text, and any file name, reference or library name in it, joins the report only when "Include my board details" is ticked and only for a problem recorded in the document that the report was opened from. Each problem row can be removed (by its id) and the section can be left out. The home folder shows as `~`, the user name as `<user>`; other users' folders, network paths, other absolute paths (also after `=` or `:`), e-mail addresses, token-like strings and the value after a `password:`-style label are replaced. The board's file name and item counts join only when the box is ticked. With AI on and a detected Claude or Codex in the agent bar (not one from agents.json), a drafting run (`Agent::launch_text`: no MCP server, no tools, no user settings or hooks, no saved session, the prompt on stdin, nothing of Kelvin's environment) writes the title and body from the person's line and the facts as plain text. The sentence naming the recipient and scope sits beside the button, and Return in the line field does not start the run. The facts sent are frozen while the run works. Unticking the box after a draft was written with board details keeps the text but blocks every outgoing route until the person edits it, ticks the box again or drafts again. Other agents (Droid cannot be started without tools) are not offered. The draft is kept in memory per document until it is discarded or filed. Esc goes back one step, stops the running step, or closes. The review step shows the exact payload: for "Open on GitHub" the title and body the address carries (the whole address is capped at 7,000 characters, title included, and a cut is said), and "Copy report" puts the full text on the clipboard and is the only action that writes it. "Review and file" appears only when a real `gh.exe` is found on Windows (shims are skipped) or `gh` elsewhere. Pressing it reads the active account with `gh auth status --hostname github.com --active`, which is shown on the confirm step. After the confirm Kelvin reads the active account again, and if it changed asks for a new confirm; otherwise it runs `gh issue create --repo github.com/hridaya423/kelvin --title <title> --body-file -` without a shell, with the text on stdin. Kelvin never kills gh: after the deadline, or on Stop, it stops waiting and says gh is still running, and Open on GitHub is offered. The returned address must be an issue of that repository. A nonzero exit after the report was handed over, a timeout, a stop or a missing address is an unknown outcome, and "Back to draft" waits until the person opened the issue list in the browser for that attempt. A rejection is shown only when gh's output shows a refusal before sending. When no account can be named, only the browser path is offered.
- Why: a bug report that carries the facts a maintainer asks for first, and that the person has seen in full before it leaves Kelvin, replaces a bare form. Kelvin never reads a GitHub token and posts nothing without a click.
- Cost: none for files or numbers; the report surface is new.
- Test: `palette::report::tests` (`crates/app/src/shell/palette/report/tests.rs`).
- Outputs: no file format, number or order differs.
- Decided: owner, 2026-12-19 ("do both" delivery paths).

## Lane 021-apicompare (0.2.1)

### The IPC API refuses a created or replaced board item that leaves the board range of about 1 m

- Lane: 021-apicompare (the guard came with S4a, `docs/plans/2026-12-09-release/S4a-argument-layer-and-coordinate-range.md` step 6; its entry was missing)
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/api/api_handler_pcb.cpp` `handleCreateUpdateItemsInternal`, `common/api/api_utils.cpp` `UnpackVector2` (`VECTOR2I( x_nm, y_nm )`: an `int64` narrowed to `int` with no check), `PCB_TRACK::GetBoundingBox` (the box wraps at `int`).
- KiCad does: stores the item as it unpacks. KiCad's own geometry works inside `INT_MAX / 2` (about 1.07 m): past it, sums of two coordinates and boxes wrap, so a track or shape lands at another place than the client asked for.
- Kelvin does: `Engine::apply_typed` (`crates/engine/src/core/engine_apply.rs`) refuses the batch with "the item would leave the board range of about 1 m" when the box of a created item, or of the replacement of an item, leaves `[-INT_MAX / 2, INT_MAX / 2]`, without the half stroke that the box adds to the item's own points, and the item it replaces (same id) did not (`Extremes::beyond_range_without_stroke`, `crates/engine/src/core/commit/range.rs`: the half stroke of a track, a shape and a table is taken off the box). `unpack_distance` and the point unpackers (`crates/api/src/utils.rs`) refuse a single value that does not fit 32 bits.
- Why: the wrapped item is a silent edit of the user's board at a place nobody asked for.
- Cost: an item that KiCad itself can hold is not refused. The circle of `issue25089/odb_circle_edge_cases` has its end at `INT_MAX / 2` and the table cells of `issue24525` come back from KiCad's own `PCB_TEXTBOX::Serialize` as rectangles that end at `INT_MAX / 2`; their boxes pass the limit by half a stroke (0.05 mm) and were refused by the first form of the guard, which measured the stroked box (the 8 `api-compare` failures of 2026-12-19 on those two boards).
- Test: `a_track_past_the_board_range_is_refused_and_one_whose_stroke_reaches_past_the_limit_is_made` and `a_track_beyond_the_32_bit_range_is_refused` (`crates/api/src/tests.rs`), `a_typed_batch_beyond_the_range_is_refused` (`crates/engine/src/core/pcb_range_tests.rs`); the whole-corpus `cargo xtask api-compare` runs both boards.
- Outputs: no file format, number or order differs for any item that fits.
- Ruled: 2026-12-19, orchestrator, accepted.

## Lane 021-schonly (0.2.1)

### The app opens a project that has a schematic and no board file on a new empty board

- Lane: 021-schonly (issue #17)
- Reason class: crashes (Kelvin 0.2.0 closed the window when Board was chosen in such a project)
- KiCad source: `kicad/kicad_manager_control.cpp` `KICAD_MANAGER_CONTROL::Execute` (the PCB editor is started on the project's `.kicad_pcb` name with `KICTL_CREATE`), `pcbnew/files.cpp` `PCB_EDIT_FRAME::OpenProjectFiles` (a board file that does not exist opens as a new empty board named after the project).
- KiCad does: creates the empty board when the PCB editor is started, and writes the file on the first save.
- Kelvin does: `Engine::open_with` (the app's open, `crates/engine/src/core/engine_open.rs`) builds the new board at project open from `project::create::stub_board()`, at `<project>.kicad_pcb`. The project still opens on its schematic. The board is not marked modified, so no file is written until an edit to the board is saved. `Engine::open` (CLI, MCP, tests) is unchanged: a design with no board stays without one. The commands and queries that need a board (`crates/engine/src/core/board_required.rs`) refuse with "the project has no board" when none is loaded, as `schematic_only.rs` does for schematics.
- Why: the board of such a project could not be shown, and the board queries that the shell runs in the Board view panicked.
- Cost: the board exists a moment earlier than in KiCad; the in-app agent tools see an empty board where `kelvin do` refuses with "no board".
- Test: `a_project_with_no_board_file_opens_in_the_app_with_an_empty_board_written_only_after_an_edit_issue_17` and `no_query_or_command_panics_on_a_project_without_a_board_issue_17` (`crates/engine/src/core/board_only_tests.rs`), `board_in_a_project_without_a_board_file_shows_the_projects_empty_board_issue_17` (`crates/app/src/shell/menu_reach_tests/schematic_only.rs`).
- Outputs: no file format, number or order differs; no `.kicad_pcb` is written unless the user edits the board and saves.
- Decided: owner, 2026-12-19 (the lane's brief).

## Lane 021-smart-guides-45 (0.2.1)

### Alt during a board move adds 45 degree and two-point guides

- Lane: 021-smart-guides-45
- Reason class: none of the three; the owner's order of 2026-12-18 for 0.2.1 (smart guides with Alt, the stretch item of i2cjak bp.13.8).
- KiCad source: `pcbnew/tools/edit_tool.cpp` `EDIT_TOOL::Move` and `common/tool/grid_helper.cpp` `GRID_HELPER::BestSnapAnchor`. KiCad has no alignment guides at all, and the Alt key means nothing during a move.
- KiCad does: the moved item follows the cursor through the grid and KiCad's own snap anchors and snap lines only.
- Kelvin does: while Alt is held in a board move or placement, `smart_guides::solve` calls `guides::solve_slanted` (`crates/app/src/canvas/guides.rs`). The item's origin (its centre when it has none) snaps to a line at 45 degrees through the origin or centre of a nearby part or text. Alt and a click on a part pins it; two pins give their midpoint, their perpendicular bisector and their axis. Releasing Alt, the drop, Esc and a tool switch end the pins. Without Alt the code path and its results are those of 0.2.0. A snap that would make two courtyards of one side touch is refused, as for the orthogonal guides. The click that pins does not place the item.
- Why: placing a part at 45 degrees to its neighbours, or halfway between two connectors, took a ruler and the keyboard.
- Cost: Alt-click over a part pins it and does not place there; place with Alt released.
- Test: `holding_alt_puts_the_carried_part_on_a_45_degree_line_of_a_neighbour_and_plain_moves_show_none`, `alt_click_pins_two_parts_and_the_carried_part_lands_on_their_midpoint` (`crates/app/src/shell/tools/smart_guides_tests.rs`) and the pure cases of `crates/app/src/canvas/guides.rs`.
- Outputs: no file format differs; a saved board holds only the final position.
- Decided: approved on 2026-12-18 for Kelvin 0.2.1.

## Lane 021-linux-ngspice (0.2.1)

### The Linux package carries ngspice, its code models and the OpenMP runtime

- Lane: 021-linux-ngspice
- Reason class: cannot exist outside KiCad's own program (KiCad's Linux builds rely on the distribution's `libngspice` and `ngspice` packages; a Kelvin tarball has no package manager behind it)
- KiCad source: `eeschema/sim/ngspice.cpp` `NGSPICE::init_dll` (it opens the system `libngspice`) and the `spinit` file that the distribution installs.
- KiCad does: loads `libngspice.so` from the system library path and takes the XSPICE code models (`*.cm`) from the folder that the distribution's `spinit` names.
- Kelvin does: the Linux package holds `libngspice.so.0` and `libgomp.so.1` in the program folder and the code models in `lib/ngspice` of the version folder (the Windows layout). `Ngspice::locate` finds the bundled library before any system path, `KELVIN_NGSPICE` still wins, and `load_bundled_openmp` (`crates/engine/src/sim/simulator/ngspice.rs`) opens the bundled `libgomp.so.1` first when it sits beside the library, because a minimal Ubuntu has none. The package is built from the Ubuntu 22.04 packages `libngspice0`, `ngspice` and `libgomp1` (`tools/release/linux.sh`, `--ngspice-from`). `package-check` runs `.tran`, `.op` and an XSPICE digital circuit (the up-down counter demo) on every OS and has no Linux exemption.
- Why: a clean machine without `libngspice` could not run any simulation, and the README told the user to install it.
- Cost: the package grows by about 7.5 MB for the library, 0.45 MB for the code models and 0.13 MB for libgomp. The bundled ngspice is version 36 (Ubuntu 22.04), older than the 47 that the macOS package carries; a user who wants another build sets `KELVIN_NGSPICE`.
- Test: `contract_the_package_takes_ngspice_from_the_named_folder_before_the_install_and_finds_its_code_models` (`xtask/src/package.rs`), and the `package-check` gate on the extracted Linux tarball in a container with no system ngspice.
- Outputs: no saved file or computed number differs; simulation results come from the ngspice that runs.
- Decided: owner, 2026-12-19 (the lane's addendum).

## Lane 021-diff-and-step (0.2.1)

### STEP export builds its circles and cylinders from the polygon of each shape, not from the shape's own geometry

- Lane: 021-diff-and-step (`crates/engine/src/pcb/export/step/prism.rs`, `step_writer.rs`)
- Reason class: cannot exist outside KiCad's own program (the user decided on 2026-11-24 that Kelvin does not link OpenCascade; also see the entry on `UTILS_STEP_MODEL` above)
- KiCad source: `pcbnew/exporters/step/step_pcb_model.cpp` `STEP_PCB_MODEL::MakeShapes` (each contour goes through `approximateLineChainWithArcs`, every arc becomes a `GC_MakeArcOfCircle` edge, and `BRepPrimAPI_MakePrism` makes a cylindrical face of it), `AddHole` (`BRepPrimAPI_MakeCylinder` of the drill radius), `BRepAlgoAPI_Cut` for the board body.
- KiCad does: builds the board body, copper, pads, vias and holes as OpenCascade solids. A drill is a cylinder of exactly the drill radius cut out of the body.
- Kelvin does: a solid is a prism of integer polygons (the cuts of the body and the barrels are polygons made with `transform_circle_to_polygon` and `transform_oval_to_polygon`). Before 0.2.1 the writer wrote one plane face for each polygon edge, so every hole and arc was a ring of wall quads (pic_programmer: 4,713 plane faces and 14,133 line edges for the board body alone). Now `prism_faces(solid, origin, true)` runs the ported `approximate_line_chain_with_arcs` on each closed contour of the final polygons, keeps the arcs that pass the ported wire check (`arcs_valid`), and `step_writer` writes each arc as an `EDGE_CURVE` on a `CIRCLE` and each wall over an arc as one `CYLINDRICAL_SURFACE` face. A circle is the circle through the first, the middle and the last point of the arc, so its end points lie on it exactly. A full circle (a drill) is one edge from its first point to itself. The radius of a recovered drill is the radius of the polygon's points, which `ErrorLoc::Inside` puts on the drill circle: it differs from the drill radius by the rounding of the points to 1 nm. Parts that the heuristic does not take for arcs (contours of fewer than four points, turns of 30 degrees or more between long segments, runs under 10 degrees) stay plane faces, as in KiCad. A countersink cone stays a stack of short cylinders (`cuts.rs`, forced by the prism model). Component models: see the entry of lane 021-issue24 below (since issue #24 a STEP model's own entities are copied; before, every model was written as triangles).
- Why: Kelvin's STEP had no analytic geometry at all; a CAD user could not select or dimension a hole or an arc, and the board body of pic_programmer took 133,231 STEP entities against 8,039 now.
- Cost: the arcs come from a heuristic on polygons. On layered exports of large boards the export takes about 1.7 times as long (debug build: pic_programmer `step-layers` 23.5 s to 39.6 s, complex_hierarchy 40.0 s to 70.7 s). Planar faces differ in count from KiCad's where KiCad's OpenCascade fuses coplanar neighbours (ecc83-pp_v2 26 planes against 24, StickHub 32 against 16).
- Test: `a_round_hole_in_a_slab_is_one_exact_cylinder_between_two_circles` (`crates/engine/src/pcb/export/step/tests.rs`); the gate is `cargo xtask model3d-compare step`, `step-layers`, `step-fixture`, `step-cuts`, `step-fuse`, `step-cut-vias`, `step-net-filter` and `step-origin` (64 of 64 boards equal in area, volume and box to KiCad's STEP). Read back with OpenCascade (`cadquery-ocp`): pic_programmer has 245 cylinders, 490 circles and volume 23542.838 mm3 in both KiCad's and Kelvin's file, and `BRepCheck_Analyzer` calls both valid (Kelvin before: 4713 planes, 14133 lines, volume 23548.369).
- Outputs: no `.kicad_pcb`, `.kicad_sch` or `.kicad_pro` is written or changed. STL, PLY, GLB, U3D, PDF, BREP and XAO exports are unchanged (they call `prism_faces` with `exact` false or read the polygons).
- Decided: 2026-12-19, the lane brief (the owner's 0.2.1 addendum, lane 4).

## Lane 021-issue24 (0.2.1)

### STEP export copies a STEP model's entities from its file instead of re-writing them through OpenCascade

- Lane: 021-issue24 (issue #24; `crates/engine/src/pcb/export/step/exact.rs`, `component.rs`, `step_writer.rs`)
- Reason class: cannot exist outside KiCad's own program (the user decided on 2026-11-24 that Kelvin does not link OpenCascade)
- KiCad source: `pcbnew/exporters/step/step_pcb_model.cpp` `getModelLabel` (`readSTEP` with `STEPCAFControl_Reader`, `.stpz` and `.gz` decompressed first), `transferModel` (`XCAFDoc_Editor::Extract` of the free shapes into a new label named after the model file, `rescaleShapes` when the scale is not 1), `AddComponent`, `WriteSTEP` (`STEPCAFControl_Writer`).
- KiCad does: reads each STEP model into an XCAF document and writes it again with OpenCascade, under one product named after the model file, placed once per footprint. Every surface, solid, colour and name of the model is kept. OpenCascade writes one `PLANE` entity per planar face and adds a `PRODUCT_RELATED_PRODUCT_CATEGORY` per product.
- Kelvin does: before, every model was tessellated and written as one `OPEN_SHELL` in a `SHELL_BASED_SURFACE_MODEL` of flat triangles per colour (pic_programmer: 38 surface models, 35,537 faces, 30.9 MB). Now `read_exact` reads the model's data section as text; when every length unit is the millimetre and the model has a product structure, `ExactModel::copy_into` writes its entities into the output with new numbers, leaving out the management entities (approvals, people, dates, security, categories) that nothing else refers to. The copy is the child of a product named after the model file (`NEXT_ASSEMBLY_USAGE_OCCURRENCE` with an identity placement), and that product is placed once per footprint with the footprint's transform, as in KiCad's tree. The solids, surfaces, curves, colours and product names of the model are the bytes of its file, renumbered. A planar surface that the model file shares between faces stays one entity (video: 4,815 `PLANE` entities against KiCad's 5,693, the same 8,792 faces). Another model (IGES, a STEP file in inches or metres, a STEP file without product structure, a model scale other than 1) is still tessellated; each colour group whose triangles close (every edge met once in each direction) is written as a `CLOSED_SHELL` in a `MANIFOLD_SOLID_BREP`, an open one as before. A `.stpz` in zip form is not read (gzip only).
- Why: the export was the hand-off to mechanical CAD, and it gave surface bodies with no volume and faceted pins (issue #24).
- Test: `issue_24_a_step_model_keeps_its_exact_solid_and_surfaces`, `a_watertight_mesh_part_is_a_solid_and_an_open_one_a_surface` (`crates/engine/src/pcb/export/step/tests.rs`). Against kicad-cli 10.0.8 on copies of pic_programmer, video and complex_hierarchy: the same counts of `MANIFOLD_SOLID_BREP`, `CLOSED_SHELL`, `ADVANCED_FACE`, `CYLINDRICAL_SURFACE`, `B_SPLINE_SURFACE_WITH_KNOTS` and `PRODUCT`; read back with OpenCascade, every solid valid and the per-solid volumes equal (numbers in `docs/progress/021-issue24.md`).
- Outputs: no `.kicad_pcb`, `.kicad_sch` or `.kicad_pro` is written or changed. Entity numbers and their order differ from KiCad's file, as they did before. BREP and XAO keep the triangles of the earlier entry; STL, PLY, GLB, U3D and PDF are unchanged.
- Decided: 2026-12-19, the lane brief (issue #24, owner-approved 0.2.1 deviations of 2026-12-18).

## Lane 021-showlive (0.2.1)

### An attached agent shows things in the person's open window

- Lane: 021-showlive (issue #21)
- Reason class: Kelvin feature with no KiCad counterpart (the owner approved it for 0.2.1 on 2026-12-19)
- KiCad source: none. KiCad has no agent, no attach server and no view the agent can move.
- KiCad does: nothing.
- Kelvin does: an attached `render` with `to: "window"` (`crates/ax/src/ax/picture/window.rs`, `crates/app/src/shell/attach/show.rs`) switches the window to the board or a schematic sheet, frames the box a picture of the same `focus`, `view`, `sheet`, `box` or `violation` would show, and draws the `marks` of `render` as a temporary overlay on the live canvas. The overlay is not saved, is not in undo, and clears on Esc, on its Clear control, on `render {to: "window", marks: []}`, when the next show replaces it, or when another project opens. It runs at the `read` level with no proposal or review. An unattached `kelvin mcp` refuses `to`. The standalone `tools/list` is unchanged; only the attached list names the argument.
- Why: a person who reviews a design with an agent needs the agent to point at the part, net or area it means, in the window the person already looks at.
- Cost: the attached `tools/list` grows by the `to` property of `render`.
- Test: `a_show_to_the_window_frames_the_part_draws_its_marks_and_leaves_the_design_untouched` (`crates/app/src/shell/attach/show_tests.rs`).
- Outputs: no `.kicad_pcb`, `.kicad_sch` or `.kicad_pro` is written or changed; a show leaves the revision, the undo history and the unsaved list as they were.
- Decided: owner, 2026-12-19 (the lane's brief).

## Lane 022-spice-polish (0.2.2)

### Simulator plot: envelope decimation, split panes and fix buttons on the failure card

- Lane: 022-spice-polish
- Reason class: Kelvin feature (the owner approved the 0.2.2 plan on 2026-12-20); the decimation also fixes a loss of data in the picture
- KiCad source: `common/plotting/mathplot.cpp` (`mpFXYVector::Plot` draws every point on the one plot; there is no split view); `eeschema/sim/sim_plot_tab.cpp`; `eeschema/sim/simulator_frame.cpp` (a failure is text in the console).
- KiCad does: draws all points of a trace on one plot with up to three y axes, and reports a failed run as text.
- Kelvin does: `envelope` (`crates/app/src/simulator/plot.rs`) draws at most four vertices for each pixel column of a trace (first, minimum, maximum, last, in path order), where the earlier stride code kept every n-th point and could drop a one-sample spike; the new `Split panes` pill draws one pane for each unit (voltage, current, power) with the shared x axis, cursors and zoom; the failure card (`crates/app/src/simulator/failure.rs`, `failure_fix.rs`) offers `Choose model`, `Show symbol` and `Add ground`.
- Why: a 1 ns switching spike has to show at any zoom level, and the three units crowd one pane.
- Cost: none outside the picture. The PNG export uses the same envelope.
- Test: `a_one_sample_spike_in_fifty_thousand_points_survives_the_decimation_and_reaches_the_plot` (`crates/app/src/simulator/plot.rs`).
- Outputs: the traces, the CSV, the measurements and the workbook keep KiCad's values; `Add ground` is the only action that edits the schematic (one undo step); it places `power:GND` on pin 2 of the first `V` symbol.
- Decided: owner, 2026-12-20 (the plan).

## Lane 022-incremental-drc (0.2.2)

### The design checks update after each finished edit while Checks is open

- Lane: 022-incremental-drc
- Reason class: cannot exist outside KiCad (the owner's design of 2026-12-20: "so we can improve the DRC speed w/o wasting battery/memory"; the orchestrator decides the entry)
- KiCad source: pcbnew/dialogs/dialog_drc.cpp (OnRunDRCClick); pcbnew/board_commit.cpp:231 (zones refill on commit only with `m_AutoRefillZones`, default false)
- KiCad does: runs DRC only when the user presses Run in the DRC dialog; the markers stay as they were after an edit until the next run.
- Kelvin does: after the first run of the design checks, each finished edit (a track dropped, a part moved, an undo or redo) starts a check of what the edit changed while the Checks panel is open (`crates/app/src/shell/checks/after_edit.rs`, `State::poll_after_edit`). Nothing runs on a timer, during a drag or another gesture, or while a draft is open; a drag that starts while a check runs stops that check, and the check runs again when the drag ends. With Checks closed nothing runs, and the panel checks the accumulated changes when it opens. The check is `pcb::drc::incremental::check`: it equals a full run of the panel (refill of every zone on a copy, then DRC) and refills, on a scratch copy, only the zones that the edit reaches. The document's zone fills never change: only the explicit Run keeps its refill, as before.
- Why: a full run after each edit wastes time and battery on a large board; without the update the panel shows results of a board that no longer exists.
- Test: `pcb::drc::incremental_tests::incremental_checks_after_random_edits_equal_full_checks` (random edits on corpus boards; each incremental result equals the full run, marker for marker and in the same order), `shell::checks::after_edit::tests::a_finished_edit_updates_the_design_checks_and_a_drag_or_draft_stops_and_holds_them`.
- Outputs: none differ. The markers, their order, items, severities, exclusions, counts and overflow flags equal those of a full run of the same board. No file changes: the saved board keeps its fills until the user refills. As a backstop no output reads an updated result: while the panel shows one, Save of the report runs a full check (`DrcInput::full_report`) instead of writing the shown markers, and the notice before a fab output (plot, drill, positions, STEP, the jobset's exports) asks for a full run (`Checks::updated_after_edit`). The `drc.report` query, the jobs and `kelvin pcb drc` always run a full check.
- Test: `shell::checks::after_edit::tests::a_result_updated_after_an_edit_never_reaches_a_saved_report_or_passes_the_check_before_a_fab_output`.
- Decided: pending, named for the orchestrator in the lane report of 2026-12-20.

## Lane 022-issues49-50 (0.2.2)

### A colour theme chosen in Preferences is saved for the board and the schematic together

- Lane: 022-issues49-50
- Reason class: cannot exist outside KiCad's program (Kelvin's board and schematic share one theme; the orchestrator decides the entry)
- KiCad source: common/dialogs/panel_color_settings.cpp (each editor's page stores `appearance.color_theme` in its own settings file)
- KiCad does: the board and the schematic editor each keep their own `color_theme`.
- Kelvin does: Save in Preferences after a change of the shared theme writes the same `appearance.color_theme` to `pcbnew.json` and `eeschema.json`. At start the name in `pcbnew.json` wins; a name that only `eeschema.json` has is used when `pcbnew.json` names the default. The default name alone keeps Kelvin's own palette; a choice of KiCad Default made in Kelvin is noted in `kelvin.json`.
- Why: the choice was lost at each restart (issue 49).
- Test: `shell::saved_theme::tests::a_theme_saved_in_preferences_is_there_after_a_restart`, `a_start_shows_the_theme_that_the_settings_name`.
- Outputs: no design file changes. KiCad's schematic editor shows the theme that was chosen in Kelvin.
- Decided: the orchestrator, 2026-12-22.

## Reported issues (0.2.2)

### The text mirroring check reads text on hidden layers

- Lane: orchestrator
- Reason class: KiCad fixed it (10.0.9 dropped the test; the orchestrator decides the entry, the owner ordered the fix of issue 58)
- KiCad source: pcbnew/drc/drc_test_provider_text_mirroring.cpp:114-118 (10.0.8), line 116 (10.0.9)
- KiCad does: 10.0.8 skips a text whose layer is hidden in `.kicad_prl` or marked `hide` in the board, so a design check misses an error that the last view hid. 10.0.9 checks it.
- Kelvin does: what 10.0.9 does (`crates/engine/src/pcb/drc/text_mirroring.rs`).
- Why: the result of a design check must not depend on which layers were last shown.
- Test: `pcb::drc::tests_misc::a_hidden_layer_does_not_hide_its_mirrored_text_issue58`.
- Outputs: a DRC report has more `mirrored_text_on_front_layer` and `nonmirrored_text_on_back_layer` rows than 10.0.8 where such a layer is hidden, and the same rows as 10.0.9. No design file changes.
- Decided: the orchestrator, 2026-12-22.

### A bus member that a scalar port renames keeps its pins in every sheet order

- Lane: orchestrator (pull request 68 of jotego, issue 67)
- Reason class: loses or corrupts work
- KiCad source: `eeschema/connection_graph.cpp:3340-3353` (`propagateToNeighbors`, the second pass over `stale_bus_members`)
- KiCad does: uses the live member as the key and as the value to copy. The copy can change the member during the pass, so pins of one net can end on two nets. The set is ordered by pointer, so the result changes between runs: 10.0.9 split the net in 8 of 25 runs with one sheet order.
- Kelvin does: keeps the member as the key and copies the connection that renamed it once, before the pass (`crates/engine/src/sch/connectivity/propagate.rs`).
- Why: the netlist lost a connection that the schematic draws.
- Test: `a_bus_member_shared_with_a_scalar_port_stays_connected_in_both_sheet_orders` (`crates/engine/tests/cases/weird_sheets.rs`).
- Outputs: a netlist of such a design has the connection that KiCad drops in some runs. No other netlist changes.
- Decided: the orchestrator, 2026-12-22.

## Lane 022-save-bug-b (0.2.2)

### A save that leaves a document unsaved moves HEAD once, to the draft on top of the save

- Lane: 022-save-bug-b
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp` (`LOCAL_HISTORY::RunRegisteredSaversAndCommit`, `commitInBackground`, `TagSave`)
- KiCad does: moves HEAD to the save commit and tags it `Last_Save_*`; an unsaved document gets a new auto-save commit only later. A program that dies in between leaves HEAD on the marked save.
- Kelvin does: when a save leaves a schematic or a board unsaved, `commit_under_draft` (`crates/engine/src/vcs/history_savers.rs`) builds the save commit and the "Autosave" commit on it as objects, moves HEAD once to the "Autosave" commit and then tags the save commit, all under one history lock. A save that writes every open schematic and board runs as before.
- Why: Kelvin offers unsaved work from the commits above the last mark, so a mark at HEAD says that there is none.
- Test: `vcs::tests_savers::a_kill_before_head_moves_to_the_new_draft_leaves_the_old_draft_offered`, `a_kill_between_the_head_move_and_the_save_tag_offers_the_new_draft` and the two beside them; `autosave::tests::library_save_kill`.
- Outputs: no commit, message, author, parent or tag differs after a save that finishes. Only the order of the ref updates differs: HEAD moves before the tags, and never stops on the save commit.
- Decided: the orchestrator, 2026-12-22.

## Lane 023-attach-sim (0.2.3)

### A run shows its plot while it goes only when ngspice can lock its vectors

- Lane: 023-attach-sim
- Reason class: crashes
- KiCad source: `eeschema/sim/ngspice.cpp:573-577` (`NGSPICE::init_dll` loads `ngSpice_LockRealloc` and `ngSpice_UnlockRealloc` when the library has them) and `eeschema/sim/ngspice.h:153-170` (`NGSPICE_LOCK_REALLOC` does nothing without them)
- KiCad does: reads the vectors of a running simulation without a lock when the library has no such functions, as ngspice 36 has not.
- Kelvin does: `Loaded::wait` (`crates/engine/src/sim/simulator/ngspice.rs`) reads no vector while the run goes unless the library has both functions. The plot appears when the run ends.
- Why: ngspice moves a vector when it grows, so a read without the lock can read freed memory.
- Test: `contract_a_plot_is_read_while_the_run_goes_only_between_both_realloc_locks`.
- Outputs: the finished run has the same numbers. Only the plot during the run is missing with such a library; the library that KiCad 10 brings has both functions.
- Decided: the orchestrator, 2026-12-23.

## Lane 023-setplot (0.2.3)

### A tuned value in a circuit that ngspice does not parse

- Lane: 023-setplot
- Reason class: crashes
- KiCad source: `eeschema/sim/simulator_frame_ui.cpp` (`SIMULATOR_FRAME_UI::applyTuners`), with the commands of `sim_model_ideal.cpp:51`, `sim_model_source.cpp:180` and `sim_model_r_pot.cpp:52`
- KiCad does: sends `alter @<device>=<value>` or `altermod @<device>[position]=<value>` for each tuner after the netlist is loaded, also when ngspice did not parse the circuit (an unknown model or an unknown analysis). ngspice 36 then ends the program with SIGSEGV. Measured with the library alone, with KiCad's commands; KiCad itself was not run with ngspice 36. ngspice 46, which KiCad 10.0.8 ships, prints `Error: no such device or model name <device>`.
- Kelvin does: `Loaded::tune` (`crates/engine/src/sim/simulator/ngspice.rs`) asks ngspice for its state with `showmod` and `state`. When the circuit was not parsed, it writes that line to the log and does not send the command.
- Why: on Linux Kelvin uses the ngspice of the distribution, and the crash loses unsaved work.
- Test: `a_tuned_value_in_a_circuit_that_ngspice_does_not_parse_is_an_error_line_and_changes_a_parsed_circuit` (`crates/engine/src/sim/simulator/tests.rs`).
- Outputs: the log has the line of ngspice 46 with every version. No value, file or order differs.
- Decided: the orchestrator, 2026-12-23.

## Lane 024-rust-io (0.2.4)

### A size in a damaged file that the file cannot hold is a load error

- Lane: 024-rust-io
- Reason class: crashes
- KiCad source: `pcbnew/pcb_io/pads/pads_parser.cpp` and `pads_parser.h:103` (`MAXIMUMLAYER`, 250 layers at most), `thirdparty/compoundfilereader/compoundfilereader.h` (`ReadFile`), `eeschema/sch_io/altium/altium_parser_sch.cpp` (`LOCATIONCOUNT`, `DISPLAYMODECOUNT`), `eeschema/sch_io/altium/sch_io_altium.cpp` (font sizes), `eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy_lib_cache.cpp` (`loadPolyLine`), `pcbnew/pcb_io/kicad_legacy/pcb_io_kicad_legacy.cpp` (nets), `thirdparty/dxflib_qcad/dl_dxf.cpp` (vertices, knots, control and fit points), `gerbview/excellon_read_drill_file.cpp` and `gerbview/rs274_read_XY_and_IJ_coordinates.cpp` (repeats), `eeschema/sim` raw files, and the image readers
- KiCad does: reserves or repeats as often as the file says. A damaged count such as 99999999999 takes all memory and ends the program.
- Kelvin does: `claimed::check` (`crates/engine/src/claimed.rs`) compares the count with the bytes that the file has. It always accepts up to 16 MiB of items, so a file with a count that is only a little wrong loads as in KiCad. A larger count is an error that names the count. PADS refuses more than 250 layers, and names the file and the value. An Altium stream that is longer than its file is a damaged file. A drill or Gerber repeat stops at 8 million items.
- Why: an allocation that fails ends Kelvin and loses the unsaved work in every open document.
- Test: none; the damaged files and the crash runs over the importers in `docs/progress/024-rust-io.md` show it.
- Outputs: none for a file that KiCad loads within these limits. For any other file there is an error in place of an output.
- Decided: the orchestrator, 2026-12-24.

### A zip entry with a wrong checksum is loaded with a warning

- Lane: 024-rust-io
- Reason class: loses or corrupts work
- KiCad source: `gerbview/files.cpp` (`unarchiveFiles`) and `pcbnew/pcb_io/easyedapro`, `eeschema/sch_io/easyedapro` (`EASYEDAPRO::IterateZipFiles`), `pcbnew/pcb_io/easyeda/pcb_io_easyeda_plugin.cpp` (`FindBoardInStream`)
- KiCad does: checks no checksum of its own and loads the entry. Whether a message appears depends on `wxZipInputStream`.
- Kelvin does: loads the entry in the same way and adds one line that names it: "The checksum of the zip entry <name> is wrong, so the layer may be damaged" ("the file" for an EasyEDA project). The line is in the messages of the Gerber viewer, in the log of an import, in `warnings` of `kelvin.fab.read`, and in the reason that `kelvin.export.fab_check` gives for a refused zip.
- Why: a damaged copper layer that loads without a word can send a wrong board to the fab.
- Test: none; `docs/progress/024-rust-io.md` has the run on a damaged zip.
- Outputs: the board, the layers and their order are the same. Only the message is added.
- Decided: the orchestrator, 2026-12-24.

### Links that form a loop in a damaged Altium or Allegro board end

- Lane: 024-rust-io
- Reason class: crashes
- KiCad source: `pcbnew/pcb_io/altium/altium_pcb.cpp` (`ParseBoard6Data`, the loops over `nextId`), `pcbnew/pcb_io/allegro/allegro_builder.cpp` (`shapeToPolySet`, the loop over the holes)
- KiCad does: follows the link from each layer or hole to the next until it finds 0. When the links of a damaged file form a loop, it never ends.
- Kelvin does: returns the error "Board6 stream, the layers of the stackup form a loop" when it has followed more links than there are layers. The holes of an Allegro shape end at the first hole that comes a second time.
- Why: the import hangs, and with it the app and the unsaved work in every open document.
- Test: none; `docs/progress/024-rust-io.md` has the run on the damaged Altium files. The Allegro loop was found by reading and has no file.
- Outputs: none for a file that KiCad loads. An Altium file with a loop gives an error in place of a hang, an Allegro file loads.
- Decided: the orchestrator, 2026-12-24.

### An Altium library symbol without a display mode is a load error when it has graphics

- Lane: 024-rust-io
- Reason class: crashes
- KiCad source: `eeschema/sch_io/altium/sch_io_altium.cpp` (`ParseLibFile`, `ParseLabel` and the other shape functions, `ParsePolygon` with `polyPoints[0]`)
- KiCad does: puts the graphics on the sheet when the symbol list is empty. A library has no sheet, so KiCad reads a null pointer. A polygon without points reads past an empty list.
- Kelvin does: `parse_lib_file` (`crates/engine/src/import/altium/sch_lib.rs`) returns an error that names the component. A polygon without points is left out.
- Why: the import of a damaged library ended Kelvin.
- Test: none; the damaged files and the crash runs over the importers in `docs/progress/024-rust-io.md` show it.
- Outputs: none, because KiCad ends without one.
- Decided: the orchestrator, 2026-12-24.

### A DXF spline whose knots nearly touch ends with an error

- Lane: 024-rust-io
- Reason class: crashes
- KiCad source: `thirdparty/tinyspline_lib/tinyspline.c` (`ts_int_bspline_find_knot`, `ts_bspline_to_beziers`)
- KiCad does: compares knots with a tolerance in one place and exactly in another, and can repeat the same steps forever.
- Kelvin does: `crates/engine/src/import_gfx/tinyspline.rs` stops the search for a knot when a step changes nothing, and stops the split into curves after more steps without a new point than the spline has points. Each step depends only on the spline and one index, so such a run has repeated an index and cannot end. The spline is then handled as one that KiCad cannot convert.
- Why: the import never ended.
- Test: none; the damaged files and the crash runs over the importers in `docs/progress/024-rust-io.md` show it.
- Outputs: none where KiCad ends: the added checks change no value.
- Decided: the orchestrator, 2026-12-24.

### A very large angle is reduced in one step

- Lane: 024-rust-io
- Reason class: crashes
- KiCad source: `libs/kimath/include/geometry/eda_angle.h` (`Normalize`, `NormalizeNegative`, `Normalize90`, `Normalize180`, `Normalize720`, `IsCardinal`, `IsCardinal90`), and the same loops in `pcbnew/pcb_io/altium/altium_pcb.cpp`, `pcbnew/pcb_io/cadstar`, `eeschema/sch_io/eagle` and `pcbnew/exporters/export_idf.cpp`
- KiCad does: adds or subtracts one turn at a time. An angle such as 1e30 does not change by a turn, so the loop never ends.
- Kelvin does: `eda_angle::unwound` (`crates/engine/src/geom/eda_angle.rs`) first replaces an angle over 360,000 degrees by the same direction between one and two turns, then runs the loop of KiCad. An infinite angle is 0.
- Why: a damaged angle stopped the import forever.
- Test: none; an own comparison of the old and new loops gave the same bits (`docs/progress/024-rust-io.md`).
- Outputs: none where KiCad ends: the removed turns are exact in a double, so each result has the same bits.
- Decided: the orchestrator, 2026-12-24.

### The 3D view shows the embedded model of each footprint

- Lane: 024-rust-io
- Reason class: cannot exist outside KiCad's own program (proposed; KiCad's fault is a wrong picture)
- KiCad source: `3d-viewer/3d_rendering/opengl/create_scene.cpp` (`load3dModels`) and `render_3d_opengl.cpp` (`m_3dModelMap`)
- KiCad does: keeps the loaded models of the OpenGL view under the file name in the footprint. Two footprints that embed different files under one name both show the first one. KiCad's ray tracer and its STEP, VRML and IDF exports read each footprint's own file.
- Kelvin does: `model_key` (`crates/engine/src/pcb/model3d/resolver.rs`) keeps an embedded model under the checksum of its content, so that the 3D view shows what the ray tracer and the exports show.
- Why: the view showed a part that the footprint does not have.
- Test: `a_changed_file_is_read_again_and_an_embedded_model_loads_until_it_is_removed` (`crates/engine/src/pcb/model3d/cache.rs`) covers the lookup; the pictures in `docs/progress/024-rust-io.md` cover the view.
- Outputs: only the picture of the 3D view, and only for a board with two such files.
- Decided: approved by the orchestrator, 24 December 2026. It changes the picture on the screen only; the ray tracer and the exports follow KiCad's own rule.

## Lane 024-git-appimage (0.2.4)

### A refused push offers Force push only for your own rewritten commits

- Lane: 024-git-appimage
- Reason class: loses or corrupts work
- KiCad source: `common/git/libgit_backend.cpp` (`Push`) and its forced push
- KiCad does: a forced push replaces the remote branch whatever it holds.
- Kelvin does: `Repo::replaceable` and `Repo::push` (`crates/engine/src/vcs/remote.rs`) force only when every commit that the remote branch holds beyond the local one was made in this clone and pushed from it, with `--force-with-lease` on that commit. In every other case the user pulls first.
- Why: the exact port deletes a teammate's commits from the shared branch.
- Test: `a_forced_push_replaces_only_the_old_versions_of_your_own_commits` (`crates/engine/src/vcs/tests_remote.rs`).
- Outputs: no file, number or order that Kelvin writes differs.
- Decided: the release owner's task for 0.2.4, 2026-12-24.

## Lane 040-router-hand (0.2.4)

### A shove drag does the full search only when the mouse rests or drops

- Lane: 040-router-hand
- Reason class: cannot exist outside KiCad's own program (an ordered feature: routing by hand that keeps up with the mouse)
- KiCad source: `pcbnew/router/pns_dragger.cpp` (`DRAGGER::Drag`, `dragShove`)
- KiCad does: each mouse move runs the shove to its iteration and time limit.
- Kelvin does: each move gets a small allowance, and the full drag of KiCad runs when the mouse rests or the track is dropped.
- Why: on a board with many rules one move takes 0.4 to 1 s in the exact port, and the track does not follow the mouse.
- Outputs: the tracks that were pushed on the way can end in other places than KiCad's. Each result passes the same clearance test of the router. Replays of single traces give the same copper as before.
- Decided: the orchestrator, 2026-12-24, on the owner's order of better routing by hand.

### `D` on one trace of a differential pair drags both

- Lane: 040-router-hand
- Reason class: cannot exist outside KiCad's own program (an ordered feature)
- KiCad source: `pcbnew/router/router_tool.cpp` (`InlineDrag`)
- KiCad does: `D` drags the one trace under the mouse and breaks the gap of the pair.
- Kelvin does: `D` moves both traces and keeps the gap; `G` drags the one trace.
- Outputs: the copper after a drag of a pair differs from KiCad's.
- Decided: the orchestrator, 2026-12-24, on the owner's order of better routing by hand.

### A drag by hand never leaves copper that breaks a rule or opens a net

- Lane: 040-router-hand
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/router/pns_shove.cpp` (`SHOVE::ShoveObstacleLine`, `SHOVE::shoveLineToHullSet`, `SHOVE::pushOrShoveVia`), `pcbnew/router/pns_dragger.cpp` (`DRAGGER::FixRoute`)
- KiCad does: the third attempt to push a line may move its end when no via holds it, also when the end meets a locked track, such as an arc of a tuning pattern. A pushed via may leave the pad that it connects. The drop commits both.
- Kelvin does: when the mouse rests and before the drop, `is_clean` (`crates/engine/src/router/clean.rs`) compares the dragged copper with the board before the drag. After a new clearance fault or a lost connection, `Router::step_back` (`pns_router/hand.rs`) starts the drag again from the untouched board and halves its way to the last clean place. With no clean place, the drop is refused. The walk to the nearest free place keeps the full clearance, not 0.0005 mm less. `shoved_aside` (`room.rs`) refuses such a push for ribbons and bundles. Mark obstacles mode is unchanged. A via that joins a trace only to a pour is not covered: the router does not hold the pours.
- Why: the exact port leaves clearance errors and open connections that the user does not see (jetson: 5 errors down to 0.0616 of 0.1 mm, 1 open connection).
- Test: `drag_refuses_locked_missing_or_blocked_members_without_a_partial_commit` (`crates/engine/src/core/route_drag_tests.rs`).
- Outputs: a drag can end short of the mouse where KiCad's does not. KiCad's router logs and the replays of single traces give the same copper as before.
- Decided: 2026-12-24, by the orchestrator.

### Kelvin counts active copies and shares anonymous usage data

- Lane: 026-telemetry
- Reason class: cannot exist outside KiCad's own program (an ordered feature)
- KiCad source: `common/app_monitor.cpp` (Sentry, off until the user agrees, with an ID for each user)
- KiCad does: sends crash reports and events with a random user ID when the user turned data collection on.
- Kelvin does: sends no crash report and no ID. One count a day says that a copy is in use and cannot be turned off. Usage totals and agent results are shared until the user turns off **Share anonymous usage data** (`usage.share` in `kelvin.json`). Speed, crash counts, autorouter results and setup steps are shared with **Help improve Kelvin** (`usage.improve`), which is on until the user unticks it on the last first-run step or in Preferences.
- Code: `crates/engine/src/usage.rs`, `crates/app/src/usage.rs`, `site/functions/usage.js`.
- Outputs: none. No design file changes.
- Decided: the owner, 2026-12-25.

## Lane 026-merge (0.2.6)

### A pull joins two people's changes to a board or schematic

- KiCad does: a pull whose merge conflicts is aborted, and the person resolves it outside KiCad. Plain git can also join a design file into one that does not open.
- Kelvin does: a board, schematic, symbol or footprint file that both sides changed is joined item by item. Only items that both changed in the same place are asked. Zone fills of a joined board are made again. A pull is refused while another merge is not finished, because KiCad's hard reset after a failed merge would throw its staged files away.
- Code: `crates/engine/src/vcs/three_way/`.
- Outputs: the joined file holds no new tokens and KiCad 10 reads it.
- Decided: the owner, 2026-12-25 (feature approval).

### A zone fill without area does not stop the STEP export

- Lane: orchestrator, 0.2.6
- Reason class: crashes
- KiCad source: `libs/kimath/src/geometry/shape_poly_set.cpp`, `SHAPE_POLY_SET::Unfracture` and `splitCollinearOutlines`.
- KiCad does: a fill whose outline runs back over itself leaves a polygon with no outline, and `splitCollinearOutlines` then reads the first outline of that empty polygon. On Windows `kicad-cli pcb export step --include-zones` ends without a file on `qa/data/pcbnew/issue24643`. On Linux the edges hash into other buckets and the export succeeds.
- Kelvin does: `unfracture` (`crates/engine/src/geom/shape_poly_set/unfracture.rs`) drops a polygon that has no outline left.
- Why: Kelvin stopped with a panic and wrote no STEP file.
- Test: none. `kelvin pcb export step --include-zones` on `issue24643` stopped before the change and writes the file after it.
- Outputs: no other output differs. A polygon without an outline has nothing to write.
- Decided: orchestrator, 2026-12-25.

### The VRML export of a board with many undrilled plated pads

- Lane: orchestrator, 0.2.6
- Reason class: crashes
- KiCad source: `pcbnew/exporters/exporter_vrml.cpp`, `ExportVrmlPadHole`; `pcb_io_kicad_sexpr_parser.cpp`, the 1 nm drill of a plated pad that names none.
- KiCad does: each such pad gets a hole whose plating ring has 80,008 corners. With 1,676 of them (`qa/data/pcbnew/plugins/allegro/boards/VCU118_REV2-0`) `kicad-cli pcb export vrml` ends with `std::bad_alloc` at 27 GB and writes no file.
- Kelvin does: `export_layers` (`crates/engine/src/pcb/export/vrml/exporter_vrml.rs`) leaves the 1 nm holes out when a board has more than 100 of them.
- Why: the export used all memory and wrote no file.
- Test: none. The export of that board ran out of memory before the change and writes the file after it.
- Outputs: no other output differs. A board with 100 or fewer such pads gets KiCad's holes.
- Decided: orchestrator, 2026-12-25.

## Lane 026-import (0.2.6)

### An Eagle hole without plating gets no copper ring

- KiCad does: the Eagle importer widens every drilled round pad to the drill plus twice the smallest ring of the design rules, also a `<hole>`, which is unplated. A 3.0 mm hole arrives with a 3.3 mm copper disc that the old factory files do not have.
- Kelvin does: an unplated hole keeps the size of its drill.
- Code: `crates/engine/src/import/eagle/pcb_io_eagle_elements.rs`.
- Outputs: an imported Eagle board has no copper ring around unplated holes, so its Gerbers differ from KiCad's.
- Decided: the owner, 2026-12-25 (imports only, where old factory files prove it).

### An Eagle board keeps its pours away from the board edge

- KiCad does: the Eagle importer does not read `mdCopperDimension`, so a pour refills closer to the board edge and to holes than Eagle filled it.
- Kelvin does: the imported project's copper to edge clearance is Eagle's `mdCopperDimension`.
- Code: `crates/engine/src/import/eagle/pcb_io_eagle.rs`.
- Outputs: the `.kicad_pro` holds another clearance, and refilled pours differ from KiCad's import.
- Decided: the owner, 2026-12-25 (imports only, where old factory files prove it).

### An Eagle pour keeps its distance from unplated holes

- KiCad does: a pour refills up to its own gap from an unplated hole, closer than Eagle's `mdCopperDimension`.
- Kelvin does: each unplated hole of an imported part carries that distance as its clearance.
- Code: `crates/engine/src/import/eagle/pcb_io_eagle_elements.rs`.
- Outputs: the board holds a pad clearance that KiCad's import does not write.
- Decided: the owner, 2026-12-25 (imports only, where old factory files prove it).

## Lane 026-kicad11 (0.2.6)

### The design check rounds the corners of a scaled pad as the Gerber files do

- KiCad source: 11.0.0-rc1 `pcbnew/padstack.cpp` (`PADSTACK::RoundRectRadius`)
- KiCad does: in a scaled footprint, the design check takes the corner radius of a rounded pad from the size before the scale. Its Gerber files take it from the scaled size.
- Kelvin does: takes the scaled size in both, so the check sees the copper that is made. A track 0.014 mm from such a pad is a clearance error in Kelvin and a short in KiCad 11.
- Why: a check of other copper than the factory makes can miss a fault or report a false one.
- Code: `crates/engine/src/kicad11/scaled.rs`.
- Outputs: none. Only design check results of KiCad 11 boards with scaled rounded pads.
- Decided: 2026-12-25, by the orchestrator.

### A scaled footprint with a part that cannot be scaled back saves at its real size

- KiCad does: keeps the scale of every scaled footprint.
- Kelvin does: when an edit adds a part to a scaled footprint that Kelvin cannot write at that scale (a custom-shaped pad, a dimension, a table, a barcode), the save writes the footprint with scale 1 and every part at the size it has on the board.
- Why: the save must not fail or change the size of the copper.
- Code: `crates/engine/src/kicad11/untouched.rs`.
- Outputs: the same copper; the file holds scale 1 for that footprint.
- Decided: 2026-12-25, by the orchestrator.

### The local history is packed while the project is open

- Lane: outside contribution
- Reason class: loses or corrupts work
- KiCad source: `common/local_history.cpp`, `LOCAL_HISTORY::EnforceSizeLimit` and `compactRepository`
- KiCad does: packs the history only when the project closes and the history is over the size limit, on the UI thread.
- Kelvin does: the same at close. Before that, `pack_beside_the_frame` (`crates/app/src/autosave.rs`) looks every 30 s, on its own thread, and `pack_loose_objects` (`crates/engine/src/vcs/history_limit.rs`) writes the loose objects into one more pack when they take over a quarter of the limit. It packs each loose object, also one that nothing names yet, and moves no commit, tag or mark, so it takes no history lock and an autosave or a save goes on beside it. A close stops a running pack and waits for it, and `enforce_size_limit` deletes what a killed pack left before it measures the history.
- Why: a board of 6.5 MB fills the 100 MB limit in a day. The pack at close then holds the window for 10 s and more, and the desktop offers to kill Kelvin while it rewrites the history that holds the user's unsaved work.
- Test: `the_size_limit_keeps_the_newest_commits_and_the_tagged_ones` (`crates/engine/src/vcs/tests_savers.rs`) and `a_session_that_ends_without_asking_leaves_the_unsaved_work_to_be_offered` (`crates/app/src/autosave/tests.rs`).
- Outputs: the storage inside `.history/.git` differs. A history that is smaller for it reaches the limit later, so the trim at close drops old commits later. No commit, message or tag changed.
- Decided: 2026-12-31, integration review of #302 in #316.

### Schematic Save As: the new project lists the new root sheet

- Lane: outside contribution
- Reason class: loses or corrupts work
- KiCad source: `common/settings/settings_manager.cpp`, `SaveProjectAs` and `SaveProjectCopy` (only the project file's own name changes); `eeschema/files-io.cpp`, `SCH_EDIT_FRAME::SaveProject`; `eeschema/eeschema_config.cpp`, `saveProjectSettings`; `common/project/project_file.cpp`, `PROJECT_FILE::SaveAs`.
- KiCad does: the project file of a schematic Save As or a saved copy still names the old root sheet in `schematic.top_level_sheets`. After Save As the editor goes on with the new sheet in memory, and the next save writes the new name into the list.
- Kelvin does: `save_schematic_copy` (`crates/engine/src/core/sch_save_as.rs`) writes the new root sheet into the list at once, and its display name when that was the old file name, as `PROJECT_FILE::SaveAs` does.
- Why: Kelvin opens the new project from disk after Save As. Beside the old sheet it opened the old sheet, and the next save changed that file instead of the new one.
- Test: `save_as_to_a_new_folder_writes_what_was_loaded_and_save_as_beside_the_file_leaves_it_and_its_project_opens_the_new_sheet` (`crates/engine/src/core/incomplete_sheet_tests.rs`).
- Outputs: only that list entry of the new `.kicad_pro` differs. The sheets, the `.kicad_prl` and the files of the board's Save As are the same.
- Decided: orchestrator, 2026-12-25.

### A ZIP archive exported by LiChuang EDA: entry names are decoded as GB18030 when they are not UTF-8

- Lane: lceda
- Reason class: loses or corrupts work
- KiCad source: `common/project/project_archiver.cpp` (the entry name is used as the archive stores it).
- KiCad does: reads a name that is not valid UTF-8 as CP437, so a Chinese file name from a LiChuang EDA export reaches the user's folder under a different name.
- Kelvin does: decodes the name as GB18030 before it is used as a path, in `crates/engine/src/project/zip.rs` (`decode_entry_name`, note `// Forced by LiChuang EDA exports:`).
- Why: the archives LCEDA exports carry GB18030 names without the UTF-8 flag; CP437 turns them into a different name, and the project then names files the design refers to by the original name.
- Outputs: archives Kelvin writes are unchanged; only names read from such an archive differ, and they are the ones the export meant.
- Test: none; a zip of the eDP project with a sheet named in Chinese, stored as GB18030, was imported by hand on 2026-12-27: all 428 pads, and the sheet kept its name.
- Decided: 2026-12-27, written by the audit repair, ratified by the orchestrator.

### A `.PrjPcb` exported by LiChuang EDA: the ini text is decoded as GB18030 when it is not UTF-8

- Lane: lceda
- Reason class: loses or corrupts work
- KiCad source: `common/settings/settings_manager.cpp` and the Altium project reader (`wxFileConfig`, which decodes as UTF-8).
- KiCad does: reads the `.PrjPcb` text as UTF-8; a Chinese document path becomes replacement characters and the document is not found.
- Kelvin does: decodes the bytes as GB18030 before parsing, in `crates/engine/src/import/altium/project_files.rs` (`decode_ini_bytes`, note `// Forced by LiChuang EDA exports:`).
- Why: without it the Altium project import finds no schematic and no board for an export whose paths are Chinese.
- Outputs: only which documents the import opens. Nothing Kelvin writes changes.
- Test: none; the eDP project with its sheet path in GB18030 was imported by hand on 2026-12-27 and gave the same board and sheets as the original.
- Decided: 2026-12-27, written by the audit repair, ratified by the orchestrator.

### An Altium project imported from a ZIP: its libraries are copied into the project

- Lane: lceda
- Reason class: cannot exist outside KiCad's own program
- KiCad source: none. KiCad's project import takes no ZIP; for a project on disk it links a library outside the project folder by its path.
- Kelvin does: copies each library that the ZIP holds into the new project and links it with `${KIPRJMOD}`. A second library with the same file name gets a number (`Parts_2`). A library that the project names but the ZIP lacks is left out with a warning. See `add_local_libraries` in `crates/engine/src/core/project_import_libs.rs`.
- Why: the ZIP is unpacked in a temporary folder that is deleted after the import, so a link to it would name a file that no longer exists.
- Outputs: only projects imported from a ZIP. The import of a project folder is unchanged.
- Test: `an_altium_project_or_its_zip_imports_the_board` (`crates/engine/src/core/project_import_altium_tests.rs`), case `libraries_beside_the_project_folder_in_a_zip_are_copied_and_no_temporary_path_is_written`.
- Decided: orchestrator, 2026-12-27.

### A board exported by LiChuang EDA as ASCII PcbDoc: Kelvin reads a format KiCad cannot read

- Lane: lceda
- Reason class: cannot exist outside KiCad's own program
- KiCad source: none. KiCad's Altium reader takes the binary compound document only.
- KiCad does: refuses an ASCII PcbDoc, so the user's exported board cannot be opened at all.
- Kelvin does: reads it (`crates/engine/src/import/altium/pcb_ascii.rs`) into the same board model the binary reader fills.
- Why: the export a user gets from LCEDA for a board they own is otherwise unreadable, which loses the work.
- Outputs: no file Kelvin writes changes. Only `project.import` of such a file succeeds where it used to be refused.
- Test: none. Unverified: one exported board was tried; records it does not handle are dropped (see docs/progress/lceda.md).
- Decided: 2026-12-27, written by the audit repair, ratified by the orchestrator.

### An Altium project that names a document in another letter case finds the file

- Lane: altium-143
- Reason class: loses or corrupts work
- KiCad source: `eeschema/sch_io/altium/sch_io_altium.cpp` and `kicad/import_proj.cpp`, which open the path that the `.PrjPcb` lists.
- KiCad does: on a file system that tells letter case apart, a project that lists `power.SchDoc` beside a file `Power.SchDoc` imports without that sheet.
- Kelvin does: `on_disk` (`crates/engine/src/import/altium/project_files.rs`) takes the file whose name differs only in case, when there is exactly one. With two candidates it refuses, as for a missing file.
- Why: Altium writes its projects on Windows, where the two names are one file. Without this a sheet is lost on Linux.
- Outputs: only which documents the import opens. A project whose names match imports as in KiCad.
- Test: none; `board.v2` and case-changed copies of the eDP project were imported by hand on Linux.
- Decided: orchestrator, 2026-12-27.

## Lane plugin setup

### A failed package update keeps the installed version, and a new plugin waits for trust

- Lane: feel033-plugins
- Reason class: loses or corrupts work
- KiCad source: `kicad/pcm/pcm_task_manager.cpp` (`installDownloadedPackage`, `InstallFromFile`)
- KiCad does: an update removes the installed version before it extracts the new one. When extraction fails, it removes the package folders, so the working version is gone. A newly installed Python plugin runs at the next plugin reload.
- Kelvin does: `ContentManager::place` (`crates/engine/src/project/pcm.rs`) keeps the previous folders until the new package list is safely on disk. If extraction or saving fails, Kelvin removes incomplete files and restores the previous version and trust decision. A new or replaced plugin stays in `untrusted_plugins.json` until the user enables that code. Existing unchanged plugins keep their previous trust. An unreadable or stale list blocks changes.
- Why: a failed download or a broken archive must not take away a working plugin, and third-party code must not run before the user allows it.
- Outputs: the installed files and `installed_packages.json` equal KiCad's after a successful install. `untrusted_plugins.json` and the locks for trust and package writes belong to Kelvin.
- Test: `install_from_file_reads_its_metadata_and_folders_without_records_count_as_installed`
- Decided: 2026-12-29, the owner's approval of the 0.3.3 UX plan.

## Board2Pdf plot settings

Board2Pdf 2.0.0 uses the CLI version to choose the KiCad color profile. In a Kelvin session it wrote a profile under 0.3 while the plot engine read 10.0, so black-and-white exports contained color. For the child process of com.gitlab.dennevi.Board2Pdf, the CLI reports its KiCad compatibility version and reads a private plot profile. The standard CLI still reports Kelvin's version. No user's KiCad color settings change. See [the two-page reproduction](progress/feel033-plugins.md).

## One command for the zone fill display

- KiCad source: `pcbnew/tools/pcb_actions.cpp` (`zoneDisplayEnable`, `zoneDisplayDisable`, `zoneDisplayToggle`), `common/hotkey_store.cpp` (`HOTKEY_STORE::Init`)
- KiCad does: it lists "Draw Zone Fills", "Draw Zone Outlines" and "Toggle Zone Display" as three commands, each with its own key.
- Kelvin does: "Draw Zone Fills" switches between fills and outlines, and it is the only one in the menus and the hotkey list. The two other names still run it from a saved toolbar or hotkey file.
- Why: a user asked for one switch and one key (issue 282). No work is at risk.
- Outputs: no design file changes. A hotkey file that Kelvin saves has the same key for all three names. When a file has different keys for them, the first one that is set stays.
- Test: `every_menu_entry_resolves_and_is_listed_once_in_its_palette`
- Decided: 2026-12-30, the owner's order to finish and merge pull request 291.

### A project's ODBC library connects only after the user allows it

- Lane: outside contribution
- Reason class: loses or corrupts work
- KiCad source: `eeschema/sch_io/database/sch_io_database.cpp`, `connect`
- KiCad does: it connects with the connection string of the library file, which can name a driver file in the project folder.
- Kelvin does: a database library from the project's own table connects only after the user presses Test connection in its settings (`crates/engine/src/database/permission.rs`). The permission holds for that file and that connection. Libraries of the user's own table and SQLite files need none.
- Why: a library search ran code from the project folder.
- Test: `the_library_manager_reads_a_database_row_and_resolves_the_source_symbols`
- Outputs: a library that is not allowed shows an error in place of its symbols.
- Decided: 2026-12-31, integration review of #308 in #316.

### A project's own git settings do not start programs

- Lane: outside contribution
- Reason class: cannot exist outside KiCad
- KiCad source: `common/git/`, which uses libgit2. libgit2 runs no hook, no file monitor and no filter program.
- KiCad does: nothing with those settings.
- Kelvin does: it runs the `git` program, which obeys them. `Programs` (`crates/engine/src/vcs/programs.rs`) reads the repository's own configuration first. Hooks, the file monitor and `textconv` programs from it are off. An operation that would start a filter, merge driver, credential helper or another program from the repository's own configuration, or from the configuration of one of its submodules, is refused, and so is a push with a pre-push hook. The local history in `.history` runs none of them and never refuses. `git config --global --add kelvin.trustedRepository <folder>` brings git's normal behavior back for one repository.
- Why: opening a project from a ZIP file or a shared folder ran a program that the project named.
- Test: `programs_named_by_a_project_s_own_git_settings_do_not_run`
- Outputs: none differ.
- Decided: 2026-12-31, integration review of #309 in #316.

### EasyEDA Pro .elibz2 libraries

- Lane: 050-elibz2
- Reason class: format added after KiCad 10.0.8.
- KiCad source: KiCad 83bc97c5452a84f29d4cd13f8a84cbf570fe5c95, `common/io/easyedapro/easyedapro_v3_parser.cpp`, `pcbnew/pcb_io/easyedapro/pcb_io_easyedapro_v3_parser.cpp` and `eeschema/sch_io/easyedapro/sch_easyedapro_v3_parser.cpp`.
- KiCad does: 10.0.8 cannot read .elibz2. The development branch reads .elibu documents inside the archive.
- Kelvin does: `import/easyedapro/v3.rs` groups metadata and geometry by UUID and translates the records for the existing library readers.
- Why: issue #283 reports having to redraw a community footprint.
- Outputs: symbol and footprint libraries. Project import stays on the 10.0.8 reader.
- Test: import the R0402 and C0402 exports from Hongshiits/furandoru-stc32g-e05 and KiCad’s LS2K0300 symbol and footprint samples.

## Lane krm-hug

### Hug and push, a fourth routing mode beside KiCad's three

- Lane: krm-hug
- Reason class: cannot exist outside KiCad's own program (an ordered feature)
- KiCad source: `pcbnew/router/pns_line_placer.cpp` (`LINE_PLACER::routeHead`), `pcbnew/router/pns_dragger.cpp` (`DRAGGER::Drag`)
- KiCad does: walkaround slides around every obstacle and never pushes; shove walks around pads only and pushes every track in the straight line of the route.
- Kelvin does: the modes of KiCad are unchanged. In the added hug mode, routing (`pns_line_placer/hug.rs`, `pns_diff_pair_placer/hug.rs`), dragging (`pns_dragger/hug.rs`) and ribbons (`ribbon/mod.rs` `solve`) first slide along the edge of obstacles and push only when the slide cannot reach the pointer, and copper pushed by an earlier move springs back when the slide reaches again.
- Why: the owner ordered the mode; pushing only when sliding does not fit keeps the copper of others where it was.
- Outputs: no file, number or order differs in the three modes of KiCad.
- Decided: the owner's approved plan of 2026-12-29 (Hug & Push).

### Reject a differential pair with no path

- KiCad 10.0.8 starts `DIFF_PAIR_PLACER::tryWalkDp` in `pcbnew/router/pns_diff_pair_placer.cpp` with a positive score and tests for a positive score after all four attempts. If none succeeds, the default pair has no points.
- Kelvin requires a successful candidate before optimization. The Jetson AGX Thor replay reached the last point of an empty chain and panicked. Hug and push also checks that both tracks have a segment before reading their ends.
- This prevents a crash. Successful candidates keep their original score, order and geometry.

### A pair tuning pattern with no base line for the partner keeps the track widths

- Lane: routing
- Reason class: loses or corrupts work
- KiCad source: `pcbnew/generators/pcb_tuning_pattern.cpp`, `PCB_TUNING_PATTERN::Update` and `EditFinish`.
- KiCad does: in a pair mode where `initBaseLines` finds no base line on the coupled net, `resetToBaseline` never runs, so `EditFinish` gives every track outside the pattern a width that was never set (`m_assembledLineWidth` has no initializer).
- Kelvin does: `edit_finish` (`crates/engine/src/router/pcb_tuning_pattern/mod.rs`) restores the width only when `reset_to_baseline` recorded one, so those tracks keep their own width.
- Why: Kelvin's copy of the unset width is 0, which leaves copper with no width on the board.
- Outputs: only the width of tracks that would otherwise have no defined width.
- Test: `placing_a_tuning_pattern_where_one_was_deleted_rebuilds_it` (`crates/engine/src/core/pcb_generators_tests.rs`), its last assert.
- Accepted on 2 January 2027 to prevent a zero-width copper trace.

### Keep simulation files out of KiCad’s IBIS cache

The KiCad 10.0.8 SPICE exporter prepares its IBIS directory before it reads symbols. Kelvin did this in KiCad’s own cache. Simulating amplifier-ac deleted a file belonging to another session, even though the design has no IBIS parts. If the directory could not be created, the export skipped every symbol.

Kelvin prepares a private directory only for the driver calculation. It stores the generated model by content alongside extracted simulation libraries, checks existing contents before reuse and reports write failures. The path in an IBIS include changes. The driver equations and pin assignments stay the same.
