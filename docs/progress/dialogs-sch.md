# Scope dialogs-sch

Lane `shell`, branch `t3/shell-lane-implementation`. Brief: `docs/briefs/ui.md`, section "dialogs-pcb and dialogs-sch"; `docs/briefs/lane-shell.md`. Owned: `crates/app/src/dialogs/sch/` and the rows of `docs/parity/11-dialogs.md` with stream `dialogs-sch`. The dialog form is the one of dialogs-pcb (`docs/progress/dialogs-pcb.md`), with the additions below.

## Hand-over 2026-11-21 (lane shell to lane views)

The scope `dialogs-sch` moves from lane shell to lane views (orchestrator decision of round 63). No slice is in flight. Open rows: `grep -n "| dialogs-sch |" docs/parity/*.md`; many `not started` rows are the schematic property dialogs (Text, Label, Sheet, Sheet Pin, Wire & Bus, Junction, Line, Image, Table, Table Cell, Shape).

How a dialog is built (lane shell, form system stays with lane shell): a `static Dialog` in `crates/app/src/dialogs/sch/` (or `pcb/`) names the engine command or query, the `Control` list (section, label, picker, help), `args` (values to command arguments), `shown` (conditional controls), `load` (fills from the selection), `closed`. Register it in `dialogs/sch.rs` `DIALOGS`; open it with `crate::dialogs::open(s, &DIALOG)` from an `Action` row in `shell/keymap.rs` and `shell/mod.rs`. `Form::of_dialog` accepts an engine command or an engine query. A dialog loads from the selection each time (reset the fields first, see `dialogs/pcb/track_via_properties.rs`: restored last values would otherwise stay in fields that `load` does not fill). Scenes go into the list at the end of `shell/mod.rs`; judge each snapshot on a project copy. New app tests go into a test file of the scope, not into `dialog_tests.rs` (rule 25).

The status of each row is in the ledger; the history of lane shell is in the Reports of `docs/progress/lane-shell.md` and in this file below.

## Additions to the dialog form (2026-11-19)

- `Dialog::args` takes the form (`fn(&Values, &Form) -> Values`): the selected ids, and the document and page number of the sheet that the schematic view shows (`Form::document`, `Form::page`, from `form::sheet_of`). A sheet or selection scope sends them.
- `Dialog::apply` is KiCad's label of the button that runs the command ("OK", "Annotate", "Replace All"). `Dialog::buttons` are the other buttons of the dialog; each runs a function and the dialog stays open. `Dialog::default` names the button that Enter presses (KiCad's `SetDefault`); `None` is the apply button.
- `Dialog::modeless`: KiCad shows Annotate and Find with `Show`, so the dialog stays open after its command runs and checks its values again.
- `Dialog::selection`: the board dialogs refuse to open without a selection; the schematic dialogs open without one.
- `Dialog::load` is `TransferDataToWindow`: it runs after the remembered values (`DIALOG_SHIM::LoadControlState` runs first, in `onInitDialog`) and sets the values that KiCad keeps in its settings.
- `Dialog::closed` runs in `dialogs::remember`, which runs on every close (Escape, the scrim, the palette key, Apply of a modal dialog), as KiCad's destructor does.
- The footer shows the dialog's buttons; the default button has the Enter keycap. A missing value names the control's label.
- `Form::toggle` sets a switch; `Sheets::page_order` gives the sheets in page-number order (`by_page` uses it).
- `State::focus_on_selection` is `EDA_DRAW_FRAME::FocusOnLocation` with `VIEW::SetCenter` and its obscuring rectangles (`stage::unobscured_centre`, the deflate search of KiCad on the engine's `ShapePolySet`). The panels are KiCad's docked panes: the viewport test and the centre use the canvas less the panels. The palette's open dialog is the obscuring window.

## Slice 1

- Annotate Schematic (`dialogs/sch/annotate.rs`, `eeschema.EditorControl.annotate`, no key): Scope, Recurse into subsheets, Order, Options, Regroup symbol units (shown with Reset existing annotations, where KiCad enables it), Numbering and the first number. Annotate runs `schematic.annotate`; Clear Annotation runs `annotation.clear` with the same scope. On open, the scope, recursion, options and regrouping come from the editor's settings (`s.ui.eeschema`, `annotation.*`), the order, numbering and first number from the project (`Design::annotation`). On close, the editor's settings take the first group, and the project takes the order, numbering and first number that differ from its own through `schematic_annotation.set`, as `~DIALOG_ANNOTATE` does (KiCad marks the schematic modified; Kelvin's call is an undo step).
- Increment Annotations From (`dialogs/sch/increment.rs`, `eeschema.EditorControl.incrementAnnotations`): Start reference designator, Increment by, and Current sheet only or All sheets, on `annotation.increment`. The engine's refusals show at their controls ("U ends in neither a number nor ?", "the increment is 1 to 64").
- Find and Replace (`dialogs/sch/find.rs`, `common.Interactive.findAndReplace`, Ctrl+Alt+F): Search for, Replace with, Match case, Whole words only, Search pin names and numbers, Include hidden fields, Search the current sheet only, Replace matches in reference designators. Find is the default button; F3 and Shift+F3 search from the dialog (`OnCharHook`). Replace All runs `schematic.replace_all` and the dialog stays open. The dialog reads and writes the search data in `s.ui.eeschema` (`find_replace.*`).
- Find Next and Find Previous (`common.Interactive.findNext` F3, `common.Interactive.findPrevious` Shift+F3, schematic view): `SCH_FIND_REPLACE_TOOL::FindNext` over the matches of `schematic.find`: the current sheet after the last match, then the later sheets in page order, then a wrap to the first page with "Reached end of schematic." ("Reached end of sheet." with the current sheet only). The match's sheet shows, its item is selected, and the view centres it when it is near the edge or under the dialog. No text opens the dialog; no match says "No matches found.".
- Tests (`shell/dialog_tests.rs`): `annotate_clears_and_annotates_in_one_open_dialog_and_keeps_its_options_where_kicad_does`, `increment_annotations_names_its_controls_and_shows_the_engines_errors_at_them`, `find_next_walks_the_matches_in_page_order_and_wraps_and_replace_all_keeps_the_dialog_open`, `a_dialog_sends_the_found_item_to_the_middle_of_the_largest_free_part_of_the_canvas`.
- Snapshots (`D:/kelvin/snaps/dialogs-sch/`, judged; script `D:/kelvin/shell/sch-dialog-snaps.sh`): `s1-annotate.png`, `s1-annotate-reset.png`, `s1-annotate-error.png`, `s1-increment.png`, `s1-increment-error.png`, `s1-find-replace.png`, `s1-find-replace-found.png` (D2 selected, the inspector shows it), `s1-find-replace-none.png` (the toast "No matches found.").

Decisions:

- The palette dialog stays where it is; KiCad's modeless dialogs float where the user puts them. KiCad's deflate search gives the middle of the U-shaped free area beside a centred dialog, and that middle lies under the dialog. The centring treats the dialog as a band across the canvas, so the found item shows below the dialog; the scrim dims the canvas beside the dialog anyway.
- A snapshot scene runs before the first layout, so the canvas has no size and the page fit of the first frame wins. The scene `find-replace-found` therefore shows D2 at its place under the dialog. The centring is covered by the test of `unobscured_centre`.
- A find match on a field or a pin selects its symbol; a sheet pin match selects the pin's id, which the view does not show selected.
- Find Next keeps its place as the match (sheet, item, kind, name). A match that no longer matches loses the place, and the search goes on with the later sheets. KiCad keeps the item and goes on after it on the same sheet.

Open:

- Annotate: the Annotation Messages report panel (lane schematic's `schematic.annotate` returns messages from `dev-next` `ad25eb41`).
- Find: Regular Expression, Search the current selection only and Search net names (the engine's find has no such modes); Replace of one match and `common.Interactive.replaceAndFindNext` (no engine command replaces one match); the find and replace histories; Show search panel; `common.Control.updateFind` (KiCad brightens every match of the current sheet while the dialog is open).
- Engine observation for lane schematic: the preview of `schematic.annotate` on an annotated schematic says "124 changed": `Commit::modify` records each symbol in scope, also when it stays equal, and the diff lists every recorded item as modified.

## Slice 2: Symbol Properties (`dialog_symbol_properties`, `eeschema.EditorControl.properties`, key E)

Decision: no dialog. `Properties` (E) shows the inspector on the selection (done before this slice); the inspector is the dialog's whole place. Each function of the dialog goes where the table says. A dialog above the palette form would break the rule "no dialog opens above another dialog", and every property is an edit that history can undo.

| Function of KiCad's dialog | Place in Kelvin | State |
| --- | --- | --- |
| Fields grid: text of Reference, Value, Footprint, Datasheet, Description, user fields | Inspector, group "Fields": one row for each field, edited in place, `field.set` | done before this slice |
| Fields grid: Show (visible), Show name, H and V align, Italic, Bold, Size, Orientation, X, Y, Font, Color, Allow autoplace, Private | Open. `field.set` takes `text`, `at` and `visible` only; the rest needs lane schematic's engine to set a field's text attributes (see the need below) | open |
| Add Field, Delete Field, Move Up, Move Down | Open. `symbol.set_fields` adds a field to the symbols of a reference; `symbol.remove_field` removes a column of the whole table, not one symbol's field; no command deletes or reorders the field of one symbol | open |
| General: Unit, Body style | Inspector rows "Unit" and "Body Style" (`item.set`) | done before this slice |
| General: Angle, Mirror | Rows "Orientation" (list), "Mirror X" and "Mirror Y" | done before this slice |
| General: Show pin numbers, Show pin names | Rows "Pin numbers" and "Pin names", and the "Pin Display" group (`SYMBOL` class) | done before this slice |
| Attributes: Exclude from simulation, BOM, board, position files, Do not populate | Group "Attributes" (`item.set`, with the current variant) | done before this slice |
| Library link (read-only text) | Row "Library Link" | done before this slice |
| Update Symbol from Library | Button "Update from library" below the list: runs `symbol.update` on the selected symbol with the update defaults. One undo step, no confirmation | done |
| Change Symbol | Button "Change symbol…": opens the palette form of `symbol.update` with the selected symbol as `ids`, the first field `new_lib_id` | done |
| Pin table: Number, Base Name, Alternate Assignment, Electrical Type, Graphic Style | Inspector, group "Pins": one row for each pin of the symbol, sorted by `PIN_NUMBERS::Compare` (ported in `engine/src/sch/pin_numbers.rs`); the value is the alternate assignment for a pin whose library pin has alternates, else the base name; type and style are in the row's help. Left out for a symbol with several body styles, as KiCad disables the page | read-only; the alternate choice waits for the engine (below) |
| Edit Library Symbol | Button "Edit library symbol..." below the list: `edit_library_symbol` opens the library symbol in the symbol editor view | done (lane views 2026-11-21) |
| Edit Symbol (the schematic copy of the library symbol, `SYMBOL_PROPS_EDIT_SCHEMATIC_SYMBOL`) | Open. The symbol editor opens library symbols only; the copy in the schematic needs a load and a save-back that the schematic lane owns | open |
| Simulation Model | Button "Simulation model..." (`sim_model_dialog/`, `sim.model_editor` and `sim.set_model`) | done (sim lane) |
| Embedded Files page | Open: the app has no embedded files panel | open |
| Template field names not yet on the symbol | Open with the field rows | open |

Needs of lane schematic (engine): (1) a command that sets the alternate of a placed pin (`SCH_PIN::SetAlt`, then `SyncOtherUnits`); (2) a command that adds, deletes and reorders the fields of one symbol and sets a field's text attributes, as `TransferDataFromWindow` does; (3) the simulation model parameters as a query and a command.

Tests (`shell/dialog_tests.rs`): `a_symbol_shows_its_pins_in_number_order_and_the_buttons_of_the_symbol_dialog`; engine `sch::pin_numbers::tests::compare_gives_the_results_of_kicads_qa_cases` (the cases of `qa/tests/eeschema/test_pin_numbers.cpp`).

Snapshots (`D:/kelvin/snaps/dialogs-sch/`, judged): `s2-inspect-symbol.png`, `s2-2x-inspect-symbol.png` (the two buttons below the list), `strip-s2-pins.png` (the list scrolls to the Pins group; script `D:/kelvin/shell/scripts/symbol_pins.json`).

## Slice 3: Symbol Fields Table (`dialog_symbol_fields_table`, `eeschema.EditorControl.editSymbolFields`)

Decision: the table is a task with its own flow (a spreadsheet of every symbol), so it stays a panel of its own, as the rule editor does: an overlay over the schematic view (`crates/app/src/fields_table/`). A cell edit is one undo step through `symbol.set_fields` at once, and the table is never "applied": KiCad's OK and Apply, Save Schematic & Continue and the unsaved-changes question have no place, because history holds every edit. The engine side is `symbol.fields_table` (`core/sch_fields_table.rs`) on `jobs::bom_model::DataModel`, which gained KiCad's scope (`SetPath`, `SetScope`) and `GetValue` for the grid.

| Function of KiCad's dialog (Edit tab) | State |
| --- | --- |
| View controls: Show and Group by of each field; the quantity and the item number refuse Group by with KiCad's messages | done |
| Filter (`OnFilterText`, `EDA_COMBINED_MATCHER`), Scope (Entire Project, Current Sheet Only, Current Sheet and Down), Group symbols | done |
| Grid: column sort (same column inverts, another starts up; the item number is not sorted by), unresolved cell text, `-- mixed values --`, a group's references as a range | done |
| Grid: edit of a text cell for every symbol of the row; a flip of an attribute cell (`${DNP}` and the exclusions); the reference, the quantity and the item number are computed and not edited | done |
| The effective sort column when the project's preset has none: the reference, as the model falls back | done |
| Add Field (name input under the field list), Rename Field (name input of the open field), Remove Field (button of the open field; no confirmation, the footer offers Undo): `symbol.add_field`, `symbol.rename_field` (new argument `keep_empty`, so that a field that was just added and is still empty survives a rename), `symbol.remove_field`. Mandatory and generated columns keep their name and stay; a name that a column has is refused with KiCad's message | done (3b) |
| Column label edit (label input of the open field); column move (the two arrows of the open field, in place of the drag) | done (3b) |
| BOM view presets (choice, Save preset..., Delete preset, `savePresetsToSchematic`), the view kept in the project's `schematic.bom_settings` and reopened | done (3c) |
| Variants panel (add, rename, copy, edit description, delete; the current variant) | done (3g, lane views 2026-11-21): strip under the toolbar |
| Cell edit while a variant is current (`ApplyData` with the variant) | open: refused with a sentence; needs `variant.set_field` and `variant.set_attribute` for each member of the row, with its sheet path |
| Export tab: delimiters, keep tabs and line breaks, format presets (apply, save, delete), output file, preview, Export | done (3d) |
| Attribute cells inherited from the sheet read-only (`rowAttributeInheritedFromSheet`) | done (3e, lane views 2026-11-21) |
| Selection sync with the canvas (`OnTableRangeSelected`), the row of the selected symbol on opening | done (3f, lane views 2026-11-21); `OnSchItemsChanged` (canvas selection moves the active row while the table stays open) is not needed: the table is modal |
| `OnMenu`: Include DNP symbols, Include symbols excluded from the BOM as two checkboxes under the field list (two further checkboxes for the cross-probe modes) | done (3f) |

Tests: engine `core::sch_fields_table_tests` (2); app `the_fields_table_sorts_filters_and_edits_a_cell_of_every_symbol_of_a_row`.
Snapshots (`D:/kelvin/snaps/fields-table/`, judged): `s3-symbol-fields-table.png`, `s3-2x-symbol-fields-table.png`, `s3-symbol-fields-table-filter.png`, `s3-symbol-fields-table-edit.png`.

Faults found by looking and fixed: the checkbox labels showed beside the boxes and cluttered the field list (now the accessible label only); the sort arrow was missing for a preset without a sort field.

## Slice 3b: the table by keyboard, and the field list (18:40, written before the code)

The user's task (the rule of 2026-11-19, step 2):

- Who: the engineer who prepares a BOM or fixes a property for many symbols (the value, the footprint, a part number) before a release.
- How often: a few times in a project, in bursts. A burst is tens to hundreds of cell edits in one sitting; field changes (a new column, a rename, a removal) happen once or twice in a project.
- Shortest path: open the table by the key or the palette, type in the filter (the filter has the focus on opening), press Down to enter the grid, type the new text over the active cell, Enter (the edit commits and the next row of the column is active), and so on; Escape leaves the cell. Nothing else is needed for the common case. Slice 3a was pointer-only; that was a miss against section 2 of the design bar and this slice corrects it.
- Field changes live where the fields are: the field list on the left. A press on a field opens its name, label and order inline under it. No dialog opens over the table, and no confirmation asks for a removal: the table's edits are history steps, and the footer offers Undo.
- States designed: filter with no match (done), no symbol in scope (done), cell in edit, read-only cell (status line names the reason), field selected, mandatory or generated field selected (name and removal disabled with the reason), a name that the table refuses (inline error under the input, KiCad's message), many rows (virtual list; the keyboard reveals a row), long text (truncated with help).

### Slice 3b result

- Keyboard: the filter has the focus on opening; Down or Enter enters the grid. In the grid only the active cell is a tab stop (Tab leaves the grid). Arrows, Home, End, Ctrl+Home, Ctrl+End, Page Up and Down move; Enter and F2 edit with the text selected; typed text replaces the cell; Space or Enter flips an attribute; Delete empties the cell; Enter commits and the next row of the column is active (the row that followed before the sort); Tab and Shift+Tab commit and move right and left; Escape cancels; Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y undo and redo with the history. A cell that the table computes says why in the footer.
- Footer: the result of the last edit, in words ("Value of U6 changed."), with Undo; a refusal in the error colour.
- Faults found by looking (`D:/kelvin/snaps/fields-table/3b-*.png`) and corrected: the open field's inputs overflowed the 300 px panel and its buttons were cut (inputs grow with `min_w(0)`; the arrows became icon buttons); the inputs were taller and larger than the rows (now 28 px, label size). `design-slop` audit of the snapshots: no decorative layer, no card repetition, no echo; the open field is a well inside the list because it is the one open item (hierarchy, not decoration).
- Open items of the scope: see the table above (edit of a cell in a variant; title block variables of the sheet in the output file name).
- Decision: a removed field that the project's field name templates list comes back in the list unticked; `symbol.remove_field` then changes no symbol and the field says so.

## Slice 4: Plot Schematic (`dialog_plot_schematic`, `common.Control.plot`; written before the code, 19:50)

The user's task (the rule of 2026-11-19, step 2):

- Who: the engineer who sends the schematic for review, for a release, or to a customer as a PDF, or as SVG for a document.
- How often: a few times in a project; before each release.
- Shortest path: File > Plot opens the form with the defaults of KiCad's dialog and the project directory as the output; Enter plots every sheet. The common case needs no field. The less common case (one sheet, black and white, a variant, a theme) is a change of one field.
- The form is the export form of the board exports (slice 2 of `dialogs-pcb.md`) with a job in the place of a query: the arguments are the parameters of `jobs::ExportSchPlot` under their own names, so the same values give the same result as `kicad-cli sch export` and as a jobset. The output is a directory for every format, as KiCad's dialog has it; the PDF takes the project's name.
- A limit that the form says: the engine's plot job reads the saved schematic files; KiCad's dialog plots the schematic in memory. When the schematic has unsaved changes, the form says so before the write ("Unsaved changes are not in the plot. Save first.") and does not save for the user. This is a need of lane schematic (see `docs/progress/lane-shell.md`, "For the orchestrator").
- States: no schematic, unsaved changes (notice), a refusal (the job's message in the footer, the form stays), written (the toast names the files and the job's own messages), long output (several files: the toast names the count and the directory).

Result (20:14):

- Built: `shell/plot.rs` (the twelve arguments of the job, `JobSpec`, `State::plot`); File > Plot (`common.Control.plot`) opens the form; Enter runs `ExportSchPlot` through `run_export` into the chosen directory. The PDF options show for PDF only, as in KiCad's dialog. The minimum line width is in mm in the form and in 100 nm in the job. "Plot all pages" off plots the sheet that the view shows.
- Test: `the_plot_form_runs_the_plot_job_into_the_chosen_directory_for_every_sheet_or_the_current_one`. `kelvin-app`: 107 passed, 0 failed.
- Snapshots judged (`D:/kelvin/snaps/export/`): `p-plot-schematic.png` (PDF, all pages), `p-plot-schematic-current.png` (SVG, current sheet, PDF options hidden). Faults found by looking and corrected: the toggle rows took two lines each and pushed the options off the dialog (compact one-line rows for export forms); the PDF options showed for SVG (`shown`); the line width had no unit (label says mm). `design-slop` audit: no decorative layer, no card echo; the form is a plain list of KiCad's own controls. Accepted: Color theme and Design variant are empty fields whose help line says what empty means.
- Open: Export units of the DXF options and "Open file after plot" (the shell opens no external program); a theme chooser in place of the theme name; plot from the in-memory design (see "For the orchestrator" in `lane-shell.md`).

### File > Import > Non-KiCad Schematic, complete (2026-11-20, task note before the code)

- Who: the engineer who moves a design from Altium, CADSTAR, Eagle or PADS into the open project; once per design, so the file path and one Enter are the whole path. The form is KiCad's `OnImportProject` in one card: a path field, the replace warning under it, the Show import issues toggle (`FILEDLG_IMPORT_NON_KICAD`), Enter imports.
- States: empty (hint, warning), a missing or unreadable file ("No loader can read the specified file: '<path>'." as KiCad's `wxLogError`), a KiCad schematic (nothing to import), a format without a Kelvin loader (EasyEDA, EasyEDA Pro, LTspice, gEDA: "Kelvin has no loader for <name> schematics yet."), a loader error (KiCad's "Error loading schematic '<path>'." and the loader's text), success without messages (the project reloads, toast), success with messages (the card becomes the Report panel, "Report" as `DIALOG_HTML_REPORTER`, Enter or Esc closes).
- Code: `engine/import/schematic_format.rs` (`guess_schematic_file_type`: the loop of `OnImportProject` over `SCH_FILE_T_vector`, each plugin's `CanReadSchematicFile`; KiCad, legacy, Altium, CADSTAR, Eagle, EasyEDA, EasyEDA Pro, gEDA, LTspice, PADS in that order); `shell/import.rs` (the form of `project.import_schematic`; the project op is lane interchange's `SCH_EDIT_FRAME::importFile`); `JobSpec.report`, `Export.log` and the report panel in `palette/form*.rs`; `State.keep_view` keeps the view across the reload; the notice of a job form shows under its output field, in the warning colour, instead of inside the footer.
- Decisions: KiCad asks "This operation replaces the contents of the current schematic, which will be permanently lost. Do you want to proceed?" before the file dialog, when the root page has items. The form shows the sentence under the field and Import is the answer. KiCad's own import changes the editor's memory and waits for Save; the project op writes the files at once, so the warning says the same and is true. The toggle is not stored in `eeschema.json` yet (KiCad stores `system.show_import_issues`); it starts on, as KiCad's default.
- Tests: `the_import_form_replaces_the_schematic_of_the_open_project_in_each_format_that_the_engine_reads` (a private project copy; refused path, KiCad file, gEDA file, CADSTAR file without a root sheet, then Eagle, CADSTAR and Altium imports that replace the page and reload, and an Altium file with 14 messages that keeps the report until Enter).
- Snapshots judged: `D:/kelvin/snaps/import/k-import-non-kicad.png` (warning under the field), `n-import-non-kicad-unsupported.png` (gEDA: the message names gEDA), `q-import-non-kicad-report.png` (the report, 14 messages, schematic view kept, 8 sheets). Faults corrected by looking: the warning showed only after a path was typed; the project came back on the board view; the toast repeated the footer of the report; the message lines had blank gaps from trailing line feeds; the loader name was lower case.

### Slice 3c, part 1: Generate BOM (2026-11-19, 21:45)

- Who: the engineer who sends the BOM to purchasing or the assembler; each release. Shortest path: Tools > Generate BOM, Enter writes `<project>.csv` with Grouped By Value and CSV; a change is one choice.
- `shell/bom.rs`: the form of `ExportSchBom` (`JobSpec`, as the plot) with the output file, the four BOM presets, the three format presets, Exclude DNP, the variant and the delimiter overrides. The job reads the saved files; the form warns about unsaved changes. Test `the_bom_form_writes_the_bill_of_materials_with_the_chosen_presets`. Snapshot judged: `D:/kelvin/snaps/export/b-generate-bom.png`; fault corrected: the footer said "Writes into <file>" for a file (`JobSpec.file`).
- Open in 3c: the project's own BOM presets and format presets as choices (the engine lists them in `schematic.bom_presets` and `schematic.bom_fmt_presets`; the argument list needs a dynamic choice), saving the table's view as a preset, the Export tab inside the fields table with the live text preview (needs `format` on `symbol.fields_table`), variants panel, inherited attribute cells, cross-probe.

### Find and Replace: single Replace (2026-11-19, 22:05)

- The dialog has a Replace button (`OnReplace`) and the action `common.Interactive.replaceAndFindNext` (palette, no default key): the match that Find selected is replaced through `schematic.replace` while it still matches, one history step; then Find Next runs from the nearest earlier match that is still in the list, so the matches after the replaced one are not skipped. With no current match nothing happens, as in KiCad. Test `replace_changes_the_current_match_then_finds_the_next_one`.

### Annotate: the Annotation Messages panel and the true count (2026-11-19, 22:25)

- The dialog has the panel of `m_MessageWindow` ("Annotation Messages:", 120 px, scrolls): Annotate and Clear Annotation clear it and fill it with the messages that the command returns (errors red, warnings amber); before the first run a hint says what it is for. `Dialog.report` names the panel; `Form.messages` holds the lines; `State.last_output` keeps the answer of the last `engine_apply`.
- The footer count of a dialog whose command counts its changes (`changed` in the answer) reads that count: "124 symbols changed", "No reference changes." The diff holds every symbol that KiCad's commit records (the history step keeps its size). `Engine::preview_batch_output` returns the answer with the diff.
- Test `annotate_clears_and_annotates_in_one_open_dialog_and_keeps_its_options_where_kicad_does` checks the messages. Snapshots judged: `D:/kelvin/snaps/annotate/m-annotate.png`, `m-annotate-cleared.png`, `m-annotate-messages.png`, `n-annotate.png`; no fault found beyond the count, which the second set shows corrected.

## Slice 3c: the BOM presets of the Symbol Fields Table (2026-11-20, 03:30)

The user's task: the engineer who prepares a BOM picks a view (which fields, which grouping, which sort) and wants the same view the next day, and wants to keep a view of their own for the next project release.

- Shortest path: the preset list is at the top of the field panel; one press applies a preset; "Save as preset..." keeps the present view under a name; "Delete preset" removes the user preset that is current. A built-in preset cannot be replaced or deleted (KiCad's sentences). The table closes with its view saved in `schematic.bom_settings` and opens with it.
- Decision, by looking: the first form was a drop-down (the kit's `Select`). The kit sizes its list to 160 points, so "Grouped By Value" and "Grouped By Value and Footprint" both showed as "Grouped By Val...". The presets are a list of rows in the panel now (at most five rows, then it scrolls); the current one is marked, and "Custom view" shows when no preset equals the view.
- Engine: `bom_presets.set` takes `bom_settings`, the shape of one preset (the view that the table closed with). Test `the_fields_table_applies_saves_and_deletes_bom_presets_and_opens_with_the_view_it_closed_with` (apply, custom view after a sort or a grouping change, replace refused, save, restore, delete, Undo, reopen).
- States: built-in only, user preset current, custom view, naming (input with Save; Escape cancels), refused name (error under the input), preset deleted (footer offers Undo).
- Snapshots judged (`D:/kelvin/snaps/sheets/`): `g-symbol-fields-table.png` (the list, "Custom view"), `g-symbol-fields-table-preset-name.png` (naming with a refused name). Fault found by looking: the drop-down truncation above; the "Custom view" mark crowded the title (now at the right).
- Open in 3d: format presets and the Export tab with its live preview (the table query needs a `format` argument that the schematic lane owns), variants panel, inherited attribute cells, cross-probe.


## Slice 3d: the Export tab of the Symbol Fields Table (2026-11-20, 04:10, written before the code)

The user's task:

- Who: the engineer who sends a BOM to a supplier or a build house, in the format that they ask for (comma, tab, semicolon; quotes or not).
- How often: once for each release; the format stays the same from release to release.
- Shortest path: open the table, press "Export" next to the title, pick the format preset (CSV, TSV, Semicolons, or their own), read the text, press "Export". The project keeps the format and the file name, so the next release is: open, Export, Export.
- What they need to see before they write: the text, as the file will hold it, and it changes when they change the view on the Edit tab, a delimiter, or a preset.
- States designed: preview of a table with rows; no rows ("Nothing to export" in the preview and the Export button disabled); a delimiter that is empty (KiCad allows it: no string delimiter means no quoting); a format that no preset equals ("Custom format"); a preset being named; a refused name (a built-in name); the output path empty (footer error, KiCad's sentence "No output file specified in Export tab."); a path that cannot be made (footer error with KiCad's sentence); written (footer: "Wrote BOM output to '<path>'").
- Layout: two tabs in the title row (Edit, Export). The Export tab keeps the left column (format presets, the four delimiters, Keep tabs, Keep line breaks) and the right side holds the output file and the Export button above the preview. The preview is monospace, scrolls both ways, and is not editable.
- KiCad details kept: the preview and the export never include the symbols that are excluded from the BOM (`PreviewRefresh` switches the include flag off); a tab in a delimiter shows as `\t`; the file name keeps its variables (`${PROJECTNAME}`) and the project keeps it in `schematic.bom_export_filename`, the format in `schematic.bom_fmt_settings`.
- Differences, deliberate: KiCad asks "Export unsaved data?" when the table has edits that the schematic has not got; the table of Kelvin edits the design at once, so there is nothing to ask. KiCad shows a modal "Wrote BOM output" box; Kelvin writes it in the footer.

Done in 3d (04:50): `symbol.fields_table` takes `format` and answers `export` (the text of `DATA_MODEL::Export`); `bom_presets.set` takes `bom_fmt_settings` and `bom_export_filename`, and the `setup` query (page `bom_presets`) answers both. App: `fields_table/export.rs` (state, preview, presets, write), `export_view.rs` (tabs, left column, preview). The preview never lists the symbols that are excluded from the BOM (KiCad's `PreviewRefresh`).

- Test `the_export_tab_previews_the_text_of_its_format_writes_it_and_opens_with_the_format_it_closed_with`; engine `a_format_gives_the_text_of_the_export_tab_with_the_delimiters_of_the_format`, `bom_presets_write_kicads_preset_form_and_keep_an_absent_list`.
- Snapshots judged (`D:/kelvin/snaps/sheets/`): `i-symbol-fields-table-export.png` (CSV), `j-symbol-fields-table-export-tsv.png` (TSV, tabs in the preview), `i-symbol-fields-table-export-name.png` (a refused name). Fault found by looking: the open tab looked like the closed one (now a marked chip, as the presets).
- Round 14 feedback on Generate BOM (orchestrator, 04:45): the four delimiter fields were empty and said "Empty keeps the format preset's". They show the value of the chosen format preset as the placeholder now (`, (comma)`, `" (double quote)`, `\t (tab)`, `none`), it follows the format preset choice, and the hints are short. Mechanism: `JobOption.follows` (a choice that sets the placeholder of other fields). Test: `the_bom_form_writes_the_bill_of_materials_with_the_chosen_presets`.
- Differences: no "Export unsaved data?" question (the table edits the design at once); a footer sentence instead of KiCad's modal "Wrote BOM output"; the file name expands only `${PROJECTNAME}` (KiCad expands every text variable and environment variable). Open: expand the other variables; variants panel, inherited attribute cells, cross-probe.

## Slice 3e: Push Pad Properties in the footprint editor (2026-11-20, 05:20, dialogs-pcb)

The user's task:

- Who: the footprint author who has set up one pad and wants the same settings on the other pads of the footprint.
- How often: a few times for each new footprint.
- Shortest path: select the pad, run "Push Pad Properties to Other Pads", leave the four options as they are, press "Change Pads on Current Footprint". Enter does the same.
- States designed: the four options (KiCad default: all on); no pad selected (the action refuses with its engine sentence); done (the footer names the number of changed pads).
- Layout: the argument form of the command, one row for each option with a switch. Labels wrap at two lines in the label column.
- Snapshot judged: `D:/kelvin/snaps/sheets/l-push-pad-properties.png`. No fault found: the options read as KiCad's four sentences, the apply button names the action, Esc closes.
- Done: `dialogs/pcb/push_pad.rs`, `Action::PushPadSettings`, `footprint_editor::push_pad_settings`, scene `push-pad-properties`; test in `shell/dialog_tests.rs`.

## Slice 3f: Board Statistics (2026-11-20, 06:15, dialogs-pcb, written before the code)

The user's task:

- Who: the board designer who checks the size, the copper area, the drill sizes and the part counts before they send the board to the fab.
- How often: a few times for each board, before each release.
- Shortest path: Inspect > Board Statistics, read the report, press "Generate Report File" to keep it.
- States designed: options as KiCad remembers them for the session (exclude footprints with no pads, subtract holes from the board area, subtract holes from the copper areas); the report changes at once with each option; the file name is `<board>_report.txt` beside the board; an empty file name (footer error); written (footer sentence); a project with no board (toast).
- Units follow the editor units (mm or mil, as the status bar).
- Differences, deliberate: one monospace report view with the same text as the file, where KiCad shows a General tab with four grids and a Drill holes tab; Kelvin writes the file at once from the path in the field, where KiCad opens a save dialog.
- Done: engine `board.statistics` takes `format` (`text` answers `text`); `board_statistics/` (state, view, scenes); `Action::BoardStatistics`; tests `board_statistics_answers_the_report_file_of_the_dialog_as_text` (engine) and `board_statistics_shows_the_report_follows_its_options_and_writes_the_file` (app).
- Snapshots judged: `D:/kelvin/snaps/sheets/m-board-statistics.png`, `m-board-statistics-options.png`. Fault found by looking: the file name in the field was cut (sheet now wider).

## Slice 3g: Update PCB from Schematic (2026-11-20, 06:40, dialogs-pcb)

The user's task:

- Who: the designer who changed the schematic (a new part, a changed footprint, a renamed net) and brings the board up to date.
- How often: many times in a project; the options stay the same.
- Shortest path: open the dialog (F8 or the menu), press "Perform dry run", read what changes, press "Update PCB".
- States designed: seven options with KiCad's first values (replace footprints and update fields on; the rest off); no report yet (a sentence that says what the two buttons do); a dry-run report; the report after the update (the dialog stays open, as KiCad's does); an engine refusal (the schematic is not annotated: toast "Not done" with the engine's sentence).
- Done: `dialogs/pcb/update_pcb.rs` (a `Dialog` over `board.update_from_schematic`, the dry run is a button), `Dialog.idle` (the sentence of an empty report, so the Annotate sentence is not in the form code), `record_messages` reads `report` rows as well as `messages`.
- Differences, deliberate: KiCad runs the dry run when the dialog opens and after each option; Kelvin runs it on the button (a dialog `load` has no engine write access). "Apply design block layouts" is left out: the engine does not port it.
- Test: `update_pcb_reports_a_dry_run_changes_nothing_and_update_pcb_keeps_the_dialog_open`. Snapshots judged: `D:/kelvin/snaps/sheets/n-update-pcb.png`, `n-update-pcb-report.png`. No fault found; the report well scrolls and cuts a row at its edge, as every scroll well does.
- Round 17 feedback (06:25): Close of the Symbol Fields Table is the quiet (Outline) button now, as the Export button of its tab is the filled one; the Board Statistics panel follows the same rule.

## Slice 3h: Update Symbols from Library and Change Symbols (2026-11-20, 09:30, task note)

The user's task:

- Who: the designer whose library changed (a new footprint, a fixed datasheet link) or who swaps a part (`R` for `R_Small`).
- How often: now and then, on one symbol, a match, or the whole sheet.
- Shortest path: palette (or menu), choose the scope, press Update. The footer previews the number of symbols that change before any press.
- States designed: five scopes (the match field shows only for the scope that uses it); Change needs the new library identifier (footer names it); nine options with Check All / Uncheck All; the dry-run preview.
- Done: `dialogs/sch/change_symbols.rs` (two `Dialog` statics over `symbol.update`), the engine argument `user_fields` (the names of the `fields` list update the named fields; `user_fields` updates every other field, as KiCad's checklist of user fields does), the two `Action` rows and scenes `update-symbols`, `update-symbols-match`, `change-symbols`.
- Differences, deliberate: KiCad lists every user field of the schematic in the checklist; Kelvin has one toggle for them all. "Update symbol shape and pins", "Update keywords and footprint filters" and the pin name and number visibilities have no engine argument, so the dialog does not offer them. KiCad shows a report panel after the run; Kelvin shows the preview count and the diff of the change.
- Test: `update_symbols_sends_the_scope_the_fields_and_the_options_and_change_symbols_needs_the_new_identifier`; engine test `fields_with_user_fields_updates_the_named_fields_and_every_user_field`. Snapshots judged: `D:/kelvin/snaps/changesymbols/cs-update-symbols.png`, `cs-update-symbols-match.png`, `cs-change-symbols.png`.
- Faults seen in the pictures: the options list is longer than the sheet, so the last options sit below the fold of the scroll well (the form scrolls; no cue shows it); the footer text wraps to two lines next to the two long buttons. Both come from the shared form and are not fixed here.

## Slice 3i: Footprint Properties of the footprint editor (2026-11-20, 10:40, dialogs-pcb, task note)

The user's task:

- Who: the librarian who fixes a library footprint (a description, an attribute, an override) after drawing it.
- How often: once per footprint, often several fields in a row.
- Shortest path: open the footprint, then the menu or the palette (`Footprint Properties`), change the fields, OK.
- States designed: no footprint open (toast says to open one); every control loaded from the open footprint (blank override means "netclass value" and sends null); the dry-run count in the footer.
- Done: `dialogs/pcb/footprint_properties.rs`, the action `FootprintProperties` (`pcbnew.ModuleEditor.footprintProperties`), scene `footprint-properties`. Text controls of every dialog now fill the row (the description of a library footprint does not fit 180 px); the numeric controls keep their width. Judged: `D:/kelvin/snaps/fpprops/f-footprint-properties.png`, `f-find-replace.png` (wider Search field), `f-update-symbols-match.png`.
- Not offered, with the reason: the Fields tab and the footprint name (the footprint editor renames through its own command), custom layers, private layers and the 3D models tab (the engine command has the arguments; the controls need a layer list and a model grid).
- Fault seen: the footer says `1 changed` as soon as the dialog opens, because the engine rewrites the footprint with the values it holds; the shared form shows the dry run of every command at once.


## Slice 3i: variant cell edit and title block variables of the Symbol Fields Table (2026-11-21, 12:10)

- A cell edit while a variant is current writes the value of the variant: one batch with `variant.set_field` (text cells) or `variant.set_attribute` (attribute cells) for each symbol of the row, with the sheet path of the symbol; one undo step. The refusal sentence of slice 3g is gone. `State::engine_apply_all` applies several calls as one batch; `engine_apply` calls it.
- The output file name takes `${TITLE}`, `${ISSUE_DATE}`, `${REVISION}`, `${COMPANY}` and `${COMMENT1}` to `${COMMENT9}` from the title block of the current sheet.
- Tests: `a_cell_edit_while_a_variant_is_current_writes_the_value_of_the_variant_and_leaves_the_default`; `the_output_file_name_of_the_export_tab_expands_text_variables_and_the_project_folder` now checks the title block variables. Scenes: the three of slice 3g to 3h are unchanged.
- Nothing is open in the row. It carries the mark `READY FOR CONFIRMATION (rule 14, size L)`.

### 2026-12-29, the symbol fields table as a BOM manager (branch `bom-editor`)

- Task: an engineer completes part numbers, values and footprints of a whole design before an order, several times for each board. The shortest path is one table with the groups of the BOM, open to the single symbol, filled from a spreadsheet.
- Done, from KiCad 10.0.8 `fields_data_model.cpp`, `dialog_symbol_fields_table.cpp` and `grid_tricks.cpp`: open and close a group and edit one symbol of it; a range of cells with copy, cut, paste and clear in one undo step; column width (kept in `field_editor.field_widths`) and order by dragging; the footprint chooser and the document of a cell; the tint of a value that the current variant sets; the resolved text of a cell with variables; the fields panel that hides; Browse for the output file; Save schematic. `Generate Bill of Materials...` opens the Export tab, as `SCH_EDITOR_CONTROL::GenerateBOM` does; its old form is gone. The BOM list (`Alt+B`) has Edit fields.
- Engine: `symbol.fields_table` takes `detail` and then answers `children`, `resolved` and `overridden`.
- Kept from Kelvin's own design: an edit applies at once and undo takes it back. KiCad holds the edits until OK or Apply.
- The table is a view of its own since the same day: `BOM` in the title bar and `Alt+B`, at the level of Schematic, Board and 3D (`State::bom_shown`, `fields_table::page`, `fields_table/keys.rs`). The dialog is gone. `View` has no new variant: the view below stays as it was, and its camera does not move while the user walks the rows.
- The BOM drawer (`shell/workspace/bom.rs`, 2026-12-04) is gone. Its stock, prices, total and selection of the parts are in the table (`fields_table/supply.rs`), on `parts::jlc` in place of its own reader, read off the frame. New: Update prices (network only on the press, with Stop), a manufacturer part number as the key when there is no LCSC number, the number of boards, DNP symbols left out of the cost. Lost: the list beside the board. A half of the split view could bring it back.
- Engine: `detail` also answers `populated`; `parts::jlc::Wanted` reads a part from the cache or asks for it.
- Speed (same day): an edit changes the cells in place and Regroup reads the table again, as KiCad's grid does; the hidden sheet is drawn again once, on leaving (`State::sheet_waits`). The part of each row is found once per load. Debug build, worst frame of twelve edits on `vme-wren`: 3,590 ms before, 136 ms after; p95 of a walk on `video`: 127 ms before, 18 ms after.
- Remaining: a drag over cells to select them (Shift with a click or an arrow does it now); the context menu of a cell; the choice of the supplier columns is not kept between runs; suppliers other than JLCPCB.
- Judged by eye with replayed input: `symbol-fields-table-*`, `generate-bom`, `workspace-bom`, `bom-prices`. Not seen in a window: the system clipboard, the save dialog of Browse, the start of an outside PDF program, Update prices against the network from the app.
- Sidebar (2026-12-29): the fields panel is the app's own left dock (`dock::left`, `fields_table::panel::sidebar`), with its width, splitter, title bar toggle and Files tab; the rows use the parts of the Layers panel. The three bars are one, in the style of the search pane (chips, 28 pt fields, muted headings, rows without rules); scope and grouping moved to Table Options, the variant commands to a menu, Edit and Export to a button and a way back. The footer is one line of facts; the file is saved with the key of every view.
- Search (2026-12-29): `find` looks in the references and every field, hidden ones too, and changes the view only. KiCad's `filter_string` keeps its meaning (references, kept in the presets, followed by the export); it is in Table Options and shows as a chip while it is set.
- Review of 2026-12-30: rows excluded from the BOM are dimmed, marked, and out of the count and the cost, by the rule of the export (`is_out_of_bom`; the count equals the lines of the CSV). Two eyes above the table show DNP and excluded symbols. A narrow window puts two commands in a menu. The supplier columns show once a price is read. Open: the texts are in English only, three menu commands lead to the BOM, the site manual is old. Done since: the supplier columns and the open sections are kept in `kelvin.json` (section `bom`); a drag over the cells selects them and scrolls at the edge; a right click opens the menu of the cells (`cell_menu.rs`).
- Small windows (2026-12-30): a button above the table fits the columns to the window and to their content (on by default, kept as `fit_columns` in the section `bom`); sizing a column by hand turns it off. When even the headings do not fit, they are cut with their text in the help, down to 56 pt a column; below that the table scrolls. The bar measures its own controls and moves Show in schematic, then Update prices, to the menu only when they do not fit. Judged at 960, 1000, 1180, 1354 and 1800 pt.
- Languages (2026-12-30): every text of the BOM goes through `State::tr`, `tr_with` (a `%s` template, KiCad's own where it has one) or `tr_as` (Kelvin's wording in English, KiCad's message for the lookup). `State::heading` translates the built-in column headings on the screen only; the label field, the project and the export keep the stored label. Scene `bom-spanish` (needs `KICAD_STOCK_DATA_HOME` with `internat`). Open: Kelvin's own texts have no catalog, so they stay in English; the view switch and the Files tab too.
- Moving a column (2026-12-30): `columns::Lifted` holds the drag; the heading and the cells of the column follow the pointer by `El::offset`, the columns between slide aside on `motion::MODERATE` (at once under Reduce Motion), and the drop lands at once.
- Closing (2026-12-30): the owner tried in a real window Update prices with real part numbers, copy and paste with a spreadsheet, Browse and a PDF datasheet, and the settings kept after a restart; all worked. `xtask scenes` on macOS: 16 `symbol-fields-table*` and 12 `*bom*` scenes, 0 failures (the probe scene now goes to the sheet, the preset name scene opens its section). Not run: Windows, Linux, the full scene sweep.
- Menu (2026-12-30): Tools > Bill of Materials groups the view, KiCad's two commands for it and the legacy generator; `menu_reach_tests` keeps KiCad's entries in the menu bar. The manual and the pages of the site that name the BOM are current.
