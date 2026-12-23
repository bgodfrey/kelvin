use std::path::{Path, PathBuf};

use kelvin_engine::import::schematic_format::{SchematicFileType, guess_schematic_file_type};
use serde_json::{Value, json};

use super::palette::form::{self, Outcome};
use super::keymap::Action;
use super::{State, View, open};
use crate::test_ref::installed_pic as board;
use crate::test_ref::pic_project as pic_path;

mod lifecycle;

fn args(s: &State) -> Value {
    s.palette.form.as_ref().expect("a form is open").call().args
}

fn fill(s: &mut State, name: &str, text: &str) {
    assert!(s.palette.form.as_mut().unwrap().fill(name, text), "{name} is a text field");
    form::check(s);
}

#[test]
fn a_save_keeps_the_other_dialogs_and_replaces_the_controls_it_names() {
    let mut controls = json!({ "Create Array": { "nx": 3 }, "Move Item|pcb_editor": { "x": 1, "__geometry": { "w": 300 } } });
    let saved = json!({ "x": 2, "polar": true });
    crate::dialogs::merge(&mut controls, "Move Item|pcb_editor", saved.as_object().unwrap());
    assert_eq!(controls, json!({ "Create Array": { "nx": 3 }, "Move Item|pcb_editor": { "x": 2, "polar": true, "__geometry": { "w": 300 } } }));
    let mut empty = Value::Null;
    crate::dialogs::merge(&mut empty, "Outset Items", saved.as_object().unwrap());
    assert_eq!(empty, json!({ "Outset Items": { "x": 2, "polar": true } }));
}

fn choose(s: &mut State, name: &str, value: &str) {
    s.palette.form.as_mut().unwrap().choose(name, value);
    form::check(s);
}

fn footer(s: &State) -> String {
    match &s.palette.form.as_ref().unwrap().outcome {
        Outcome::Missing(names) => format!("missing {}", names.join(", ")),
        Outcome::Preview(diff) => format!("{} changed", diff.modified.len()),
        Outcome::Ready(words) => words.clone(),
        Outcome::Invalid => "invalid".into(),
        Outcome::Failed(message) => message.clone(),
    }
}

pub(super) fn project_copy(tag: &str) -> (PathBuf, State) {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch(&format!("import-form-test-{tag}"));
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    (directory, s)
}

fn import_file(s: &mut State, file: &Path) -> String {
    s.import_non_kicad_schematic();
    let toast = s.ui.toasts.last().map(|t| t.detail.clone());
    s.palette.form.as_mut().unwrap_or_else(|| panic!("the import form opens for {file:?}; view {:?}, toast {toast:?}", s.ui.view)).export.as_mut().unwrap().path = rune::TextEdit::new(file.to_string_lossy().as_ref());
    form::check(s);
    form::apply(s);
    match s.palette.form.as_ref() {
        Some(form) => match &form.outcome {
            Outcome::Failed(message) | Outcome::Ready(message) => message.clone(),
            _ => String::new(),
        },
        None => s.ui.toasts.last().map(|t| t.detail.clone()).unwrap_or_default(),
    }
}

#[test]
fn eeschema_editorcontrol_importnonkicadschematic_opens_its_form_and_replaces_the_schematic_of_the_open_project_in_each_format_that_the_engine_reads() {
    let (directory, mut s) = project_copy("formats");
    s.import_non_kicad_schematic();
    assert_eq!(s.palette.form.as_ref().expect("File > Import opens its form").name, "project.import_schematic");
    assert_eq!(footer(&s), "missing Schematic to import");
    s.palette.form = None;
    let refused = import_file(&mut s, &directory.join("missing.sch"));
    assert!(refused.starts_with("No loader can read the specified file"), "{refused}");
    let own = import_file(&mut s, &directory.join("pic_programmer.kicad_sch"));
    assert!(own.starts_with("This is a KiCad schematic"), "{own}");
    let before = std::fs::read_to_string(directory.join("pic_programmer.kicad_sch")).unwrap();
    let no_root = Path::new(crate::test_ref::corpus("kicad/qa/data/eeschema/io/cadstar/issue14447_arc_connection.csa"));
    let message = import_file(&mut s, no_root);
    assert!(message.contains("there is no root sheet"), "{message}");
    let cadstar = concat!(env!("CARGO_MANIFEST_DIR"), "/../../xtask/fixtures/import/cadstar/c3.csa");
    let sources = [
        crate::test_ref::corpus("kicad/qa/data/eeschema/io/eagle/eagle-import-testfile.sch"),
        cadstar,
        crate::test_ref::corpus("kicad/qa/data/eeschema/plugins/altium/issue16903/hierarchical_schematic_top.SchDoc"),
        crate::test_ref::corpus("kicad/qa/data/eeschema/io/geda/bezier_test.sch"),
    ];
    for source in sources.map(Path::new) {
        let (each, mut s) = project_copy("each");
        let wrote = import_file(&mut s, source);
        assert!(wrote.starts_with("Imported into pic_programmer.kicad_pro"), "{source:?}: {wrote}");
        assert!(s.pending.is_some(), "the project reloads after the import");
        assert!(s.empty_drawing_sheet_pending, "{source:?}: the session holds the empty drawing sheet, which a save writes");
        assert!(!each.join("empty.kicad_wks").exists(), "{source:?}: no drawing sheet file is written before a save");
        assert_ne!(std::fs::read_to_string(each.join("pic_programmer.kicad_sch")).unwrap(), before, "{source:?} replaces the schematic");
        let _ = std::fs::remove_dir_all(&each);
    }
    let cover = Path::new(crate::test_ref::corpus("kicad/qa/data/eeschema/plugins/altium/issue22943/1_cover.SchDoc"));
    let (each, mut s) = project_copy("log");
    import_file(&mut s, cover);
    let log = s.palette.form.as_ref().and_then(|f| f.export.as_ref()).and_then(|e| e.log.clone()).expect("an import with messages keeps its form and shows the log");
    assert_eq!(log.len(), 14);
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "Enter closes the report");
    let _ = std::fs::remove_dir_all(&each);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_pads_logic_file_with_the_asc_extension_imports_as_pads_logic_and_not_as_ltspice() {
    let logic = Path::new(crate::test_ref::corpus("kicad/qa/data/eeschema/plugins/pads/simple_schematic.txt"));
    let (directory, mut s) = project_copy("pads-asc");
    let asc = directory.join("logic.asc");
    std::fs::copy(logic, &asc).unwrap();
    assert_eq!(guess_schematic_file_type(&asc), Some(SchematicFileType::Ltspice), "KiCad's order sends the .asc file to LTspice");
    let wrote = import_file(&mut s, &asc);
    assert!(wrote.starts_with("Imported into pic_programmer.kicad_pro"), "{wrote}");
    let (other, mut s) = project_copy("ltspice-asc");
    let ltspice_file = other.join("circuit.asc");
    std::fs::write(&ltspice_file, "Version 4\nSHEET 1 880 680\n").unwrap();
    let ltspice = import_file(&mut s, &ltspice_file);
    assert!(!ltspice.starts_with("Kelvin has no loader"), "{ltspice}");
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn update_pcb_reports_a_dry_run_changes_nothing_and_update_pcb_keeps_the_dialog_open() {
    let (directory, mut s) = project_copy("update-pcb");
    s.set_view(View::Board);
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::UPDATE_PCB);
    let form = s.palette.form.as_ref().expect("the dialog opens");
    assert_eq!(form.name, "board.update_from_schematic");
    assert!(form.messages.is_empty());
    let values = form.values();
    assert_eq!((values["replace_footprints"].clone(), values["update_fields"].clone(), values["delete_extra_footprints"].clone()), (json!(true), json!(true), json!(false)), "KiCad's first options");
    let footprints = |s: &State| s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints.len();
    let before = footprints(&s);
    (crate::dialogs::pcb::UPDATE_PCB.buttons[0].press)(&mut s);
    assert!(!s.palette.form.as_ref().unwrap().messages.is_empty(), "the dry run reports");
    assert!(!s.engine.as_ref().unwrap().can_undo(), "the dry run changes nothing");
    s.palette.form.as_mut().unwrap().toggle("delete_extra_footprints", true);
    form::apply(&mut s);
    assert!(s.palette.form.is_some(), "the dialog stays open to show the report");
    assert_eq!(footprints(&s), before, "the board of the demo has every footprint of its schematic");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn update_schematic_from_pcb_opens_with_kicads_options_reports_a_dry_run_and_the_update_changes_the_symbols_it_names() {
    let (directory, mut s) = project_copy("update-sch");
    s.run(Action::UpdateSchematicFromPcb);
    let form = s.palette.form.as_ref().expect("the dialog opens");
    assert_eq!(form.name, "schematic.update_from_board");
    let values = form.values();
    assert_eq!(
        ["relink_footprints", "references", "footprints", "values", "net_names", "attributes", "other_fields", "prefer_unit_swaps", "prefer_pin_swaps"].map(|name| values[name].clone()),
        [json!(false), json!(true), json!(true), json!(true), json!(true), json!(true), json!(true), json!(true), json!(true)],
        "KiCad's checkboxes: all on except the re-link"
    );
    assert_eq!(values["allow_unconstrained_pin_swaps"], json!(false), "the preference of the schematic editor starts off");
    s.palette.form = None;
    s.ui.eeschema.input_allow_unconstrained_pin_swaps = true;
    s.run(Action::UpdateSchematicFromPcb);
    assert_eq!(s.palette.form.as_ref().unwrap().values()["allow_unconstrained_pin_swaps"], json!(true), "the dialog hands the preference to the update");
    (crate::dialogs::sch::UPDATE_FROM_PCB.buttons[0].press)(&mut s);
    assert!(!s.engine.as_ref().unwrap().can_undo(), "the dry run changes nothing");
    assert_eq!(s.last_output["changes"], 0, "a demo whose board follows its schematic has nothing to back-annotate: {:?}", s.last_output);
    form::apply(&mut s);
    assert!(s.last_output["messages"].is_array(), "the update reports its rows: {:?}", s.last_output);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn remap_symbols_backs_up_the_project_and_reports_its_messages() {
    let (directory, mut s) = project_copy("remap");
    s.run(Action::RemapSymbols);
    let form = s.palette.form.as_ref().expect("the dialog opens");
    assert_eq!((form.name, form.dialog.unwrap().title), ("project.remap_symbols", "Remap Symbols"));
    form::apply(&mut s);
    assert!(s.palette.form.is_some(), "the dialog stays open and shows the report");
    let messages: Vec<String> = s.last_output["messages"].as_array().unwrap().iter().map(|row| row["message"].as_str().unwrap().to_owned()).collect();
    assert!(messages.first().is_some_and(|text| text.starts_with("Backing up file ")), "{messages:?}");
    assert_eq!(messages.last().map(String::as_str), Some("The symbols now use the new symbol library table."));
    assert!(!matches!(s.palette.form.as_ref().unwrap().outcome, crate::shell::palette::form::Outcome::Preview(_)), "the button is disabled after the remap, as `m_remapped` does");
    let backups = std::fs::read_dir(directory.join("rescue-backup")).map_or(0, Iterator::count);
    form::apply(&mut s);
    assert_eq!(std::fs::read_dir(directory.join("rescue-backup")).map_or(0, Iterator::count), backups, "a second press backs nothing up again");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn library_tables_check_the_nicknames_move_rows_and_ok_writes_the_project_table() {
    use kelvin_engine::library::LibraryKind;
    use kelvin_engine::project::library_table::{LibraryTable, LibraryTableType};
    let (directory, mut s) = project_copy("library-tables");
    s.open_library_tables(LibraryKind::Symbol);
    s.library_tables_tab(1);
    let rows = |s: &State| s.library_tables.as_ref().unwrap().side().unwrap().entries.len();
    let first = rows(&s);
    assert!(first > 0, "the project of the demo has its own symbol library");
    s.library_tables_add();
    let added = first;
    assert_eq!(s.library_tables_selected_key().map(|(row, _)| row), Some(format!("library-row-1-{added}")), "the new row is the row to scroll to and to type in");
    assert!(s.library_tables.as_ref().unwrap().reveal, "adding a row, by any caller, asks the view to scroll to it");
    s.reveal_library_row(&mut rune::Tx::default());
    assert!(!s.library_tables.as_ref().unwrap().reveal, "the request is taken once");
    crate::library_tables::edit_of(&mut s, added, crate::library_tables::URI).clone_from(&rune::TextEdit::new("${KIPRJMOD}/extra.kicad_sym"));
    s.library_tables_ok();
    assert!(s.library_tables.is_some(), "a library without a nickname keeps the dialog open");
    assert_eq!(s.library_tables.as_ref().unwrap().status.as_deref(), Some(format!("Row {}: Library must have a nickname.", added + 1).as_str()), "the message names the row of the marked cell");
    crate::library_tables::edit_of(&mut s, added, crate::library_tables::NICKNAME).clone_from(&rune::TextEdit::new("a:b"));
    s.library_tables_ok();
    assert_eq!(s.library_tables.as_ref().unwrap().status.as_deref(), Some(format!("Row {}: Illegal character ':' in nickname 'a:b'.", added + 1).as_str()));
    crate::library_tables::edit_of(&mut s, added, crate::library_tables::NICKNAME).clone_from(&rune::TextEdit::new("extra"));
    s.library_tables_select(added);
    s.library_tables_move(true);
    assert_eq!(s.library_tables.as_ref().unwrap().selected, Some(added - 1));
    let new = added - 1;
    let duplicate = s.library_tables.as_ref().unwrap().side().unwrap().entries[added].cells[0].text.clone();
    crate::library_tables::edit_of(&mut s, new, crate::library_tables::NICKNAME).clone_from(&rune::TextEdit::new(duplicate.clone()));
    s.library_tables_ok();
    assert_eq!(s.library_tables.as_ref().unwrap().status.as_deref(), Some(format!("Row {}: Multiple libraries cannot share the same nickname ('{duplicate}').", added + 1).as_str()));
    crate::library_tables::edit_of(&mut s, new, crate::library_tables::NICKNAME).clone_from(&rune::TextEdit::new("extra"));
    s.library_tables_toggle(new, true);
    s.library_tables_ok();
    assert!(s.library_tables.is_none());
    let written = LibraryTable::read(&directory.join("sym-lib-table"), LibraryTableType::Symbol).expect("OK writes the project table");
    assert_eq!(written.rows.len(), first + 1);
    let extra = written.row("extra").expect("the new row is written");
    assert_eq!((extra.uri.as_str(), extra.hidden, extra.disabled), ("${KIPRJMOD}/extra.kicad_sym", true, false));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn migrate_libraries_asks_then_writes_the_current_format_and_replaces_the_row() {
    use crate::library_tables::{FORMAT, NICKNAME, URI, edit_of};
    use kelvin_engine::library::LibraryKind;
    let (directory, mut s) = project_copy("library-migrate");
    let legacy = "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n# R\n#\nDEF R R 0 0 N Y 1 F N\nF0 \"R\" 0 0 50 H V C CNN\nF1 \"R\" 0 0 50 H V C CNN\nDRAW\nS -50 -50 50 50 0 1 0 N\nENDDRAW\nENDDEF\n#\n#End Library\n";
    std::fs::write(directory.join("old.lib"), legacy).unwrap();
    s.open_library_tables(LibraryKind::Symbol);
    s.library_tables_tab(1);
    s.library_tables_add();
    let row = s.library_tables.as_ref().unwrap().selected.unwrap();
    for (column, text) in [(NICKNAME, "old"), (URI, "${KIPRJMOD}/old.lib"), (FORMAT, "Legacy")] {
        edit_of(&mut s, row, column).clone_from(&rune::TextEdit::new(text));
    }
    s.library_tables_select(0);
    s.library_tables_migrate();
    assert_eq!(s.library_tables.as_ref().unwrap().status.as_deref(), Some("Select one or more rows containing libraries to save as current KiCad format."), "a KiCad row has nothing to migrate");
    s.library_tables_select(row);
    s.library_tables_migrate();
    let asked = s.library_tables.as_ref().unwrap().migration.as_ref().map(|migration| migration.question.clone());
    assert_eq!(asked.as_deref(), Some("Save 'old' as current KiCad format (*.kicad_sym) and replace legacy entry in table?"));
    s.library_tables_answer(false);
    assert!(!directory.join("old.kicad_sym").exists(), "No leaves the files alone");
    s.library_tables_migrate();
    s.library_tables_answer(true);
    let written = std::fs::read_to_string(directory.join("old.kicad_sym")).expect("the library is saved in the current format");
    assert!(written.contains("(symbol \"R\""));
    let entry = &s.library_tables.as_ref().unwrap().side().unwrap().entries[row];
    assert_eq!((entry.cells[URI].text.as_str(), entry.cells[FORMAT].text.as_str()), ("${KIPRJMOD}/old.kicad_sym", "KiCad"), "the row points at the new file");
    s.library_tables_migrate();
    assert!(s.library_tables.as_ref().unwrap().migration.is_none(), "a KiCad row is not offered again");
    edit_of(&mut s, row, FORMAT).clone_from(&rune::TextEdit::new("Legacy"));
    s.library_tables_migrate();
    s.library_tables_answer(true);
    let overwrite = s.library_tables.as_ref().unwrap().migration.as_ref().map(|migration| migration.question.clone());
    assert!(overwrite.is_some_and(|question| question.contains("already exists")), "an existing file is asked about");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_nested_table_row_opens_as_a_tab_and_ok_writes_the_nested_table() {
    use crate::library_tables::{FORMAT, NICKNAME, URI, edit_of};
    use kelvin_engine::library::LibraryKind;
    use kelvin_engine::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
    let (directory, mut s) = project_copy("library-nested");
    let inner = LibraryTableRow { nickname: "inner".into(), library_type: "KiCad".into(), uri: "${KIPRJMOD}/inner.kicad_sym".into(), ..LibraryTableRow::default() };
    let table = LibraryTable { table_type: LibraryTableType::Symbol, version: Some(7), rows: vec![inner] };
    std::fs::write(directory.join("nested-sym-table"), table.write()).unwrap();
    s.open_library_tables(LibraryKind::Symbol);
    s.library_tables_tab(1);
    s.library_tables_add();
    let row = s.library_tables.as_ref().unwrap().selected.unwrap();
    for (column, text) in [(NICKNAME, "nest"), (URI, "${KIPRJMOD}/nested-sym-table"), (FORMAT, "Table")] {
        edit_of(&mut s, row, column).clone_from(&rune::TextEdit::new(text));
    }
    s.library_tables_select(row);
    s.library_tables_edit_options();
    assert!(s.library_tables.as_ref().unwrap().options.is_none(), "a nested table has no options");
    s.library_tables_open_table();
    let tables = s.library_tables.as_ref().unwrap();
    assert_eq!((tables.tab, tables.sides.len(), tables.nested.clone()), (2, 3, vec!["nest".to_owned()]));
    assert_eq!(tables.side().unwrap().entries.len(), 1, "the tab lists the rows of the nested table");
    s.library_tables_tab(1);
    s.library_tables_select(row);
    s.library_tables_open_table();
    assert_eq!(s.library_tables.as_ref().unwrap().sides.len(), 3, "the same table opens one tab");
    s.library_tables_add();
    let added = s.library_tables.as_ref().unwrap().selected.unwrap();
    for (column, text) in [(NICKNAME, "second"), (URI, "${KIPRJMOD}/second.kicad_sym")] {
        edit_of(&mut s, added, column).clone_from(&rune::TextEdit::new(text));
    }
    s.library_tables_ok();
    assert!(s.library_tables.is_none());
    let written = LibraryTable::read(&directory.join("nested-sym-table"), LibraryTableType::Symbol).expect("OK writes the nested table");
    assert_eq!(written.rows.iter().map(|row| row.nickname.as_str()).collect::<Vec<_>>(), ["inner", "second"]);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_project_installed_after_a_non_kicad_schematic_import_shows_the_empty_drawing_sheet_and_leaves_the_save_to_write_it() {
    let (directory, mut s) = project_copy("empty-sheet");
    let full = s.sheets.as_ref().expect("the schematic opens").drawing_sheet.items.len();
    assert!(full > 0 && !s.engine.as_ref().unwrap().project_modified());
    s.empty_drawing_sheet_pending = true;
    s.install(open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    assert!(!s.empty_drawing_sheet_pending);
    assert!(s.sheets.as_ref().unwrap().drawing_sheet.items.len() < full, "the page shows the empty layout");
    assert!(s.engine.as_ref().unwrap().project_modified() && !directory.join("empty.kicad_wks").exists());
    s.engine.as_mut().unwrap().save().unwrap();
    assert!(directory.join("empty.kicad_wks").is_file());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_pad_dialog_loads_the_pad_and_sends_back_values_that_change_nothing() {
    use super::model::ItemAction;
    let mut s = board();
    super::inspector::scene(&mut s, "pad", false);
    let selection = s.doc.selection.clone().expect("the pad is described");
    assert!(selection.groups.iter().flat_map(|g| &g.props).any(|p| p.name == "Pad Type"), "a pad has an inspector");
    assert_eq!(selection.actions, [ItemAction::PadProperties], "the inspector offers the complete form");
    s.item_action(ItemAction::PadProperties);
    let sent = args(&s);
    let before = s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, board)| board.clone()).unwrap();
    s.engine_call(kelvin_engine::core::Call { command: "board.set_pad_properties".into(), args: sent.clone() });
    let after = s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, board)| board.clone()).unwrap();
    let id = sent["selection"][0].as_str().unwrap().to_owned();
    let pad = |board: &kelvin_engine::pcb::board::Board| board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.uuid.to_string() == id).cloned().unwrap();
    assert_eq!(pad(&before), pad(&after), "the loaded values give the same pad back: {sent:?}");
    assert!(!s.engine.as_ref().unwrap().can_undo(), "a form that changes nothing makes no undo step");
}

#[test]
fn the_pad_dialog_shows_a_pad_of_a_back_footprint_as_seen_from_the_front() {
    use super::model::ItemAction;
    let mut s = board();
    super::inspector::scene(&mut s, "pad", false);
    s.item_action(ItemAction::PadProperties);
    let id = args(&s)["selection"][0].as_str().unwrap().to_owned();
    let find = |s: &State| {
        let board = s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, board)| board.clone()).unwrap();
        let footprint = board.footprints.iter().find(|f| f.pads.iter().any(|p| p.uuid.to_string() == id)).cloned().unwrap();
        let pad = footprint.pads.iter().find(|p| p.uuid.to_string() == id).cloned().unwrap();
        (footprint, pad)
    };
    let (footprint, front_pad) = find(&s);
    let shown_before = args(&s);
    s.engine_call(kelvin_engine::core::Call { command: "board_item.flip".into(), args: serde_json::json!({ "ids": [footprint.uuid.to_string()] }) });
    let (flipped, back_pad) = find(&s);
    assert!(flipped.is_flipped() && back_pad != front_pad, "the footprint is on the back now");
    s.item_action(ItemAction::PadProperties);
    let shown_after = args(&s);
    for name in ["orientation", "size_x", "size_y", "offset_y", "copper_smd", "copper_through", "copper_npth"] {
        assert_eq!(shown_before.get(name), shown_after.get(name), "{name} is shown as for a footprint on the front");
    }
    s.engine_call(kelvin_engine::core::Call { command: "board.set_pad_properties".into(), args: shown_after });
    assert_eq!(find(&s).1, back_pad, "the loaded values give the same pad back");
}

#[test]
fn the_pad_dialog_edits_the_inner_layers_of_a_front_inner_back_padstack_and_keeps_the_values_of_each_layer() {
    use super::model::ItemAction;
    use kelvin_engine::pcb::layer::{F_CU, B_CU};
    use kelvin_engine::pcb::padstack::{INNER_LAYERS, PadstackMode};
    let mut s = board();
    super::inspector::scene(&mut s, "pad", false);
    s.item_action(ItemAction::PadProperties);
    let notify = |s: &mut State, name: &str| {
        let form = s.palette.form.as_mut().unwrap();
        (form.dialog.unwrap().changed)(form, name);
    };
    let size = |s: &State| s.palette.form.as_ref().unwrap().values()["size_x"].as_i64().unwrap();
    let front = size(&s);
    choose(&mut s, "padstack_mode", "front_inner_back");
    notify(&mut s, "padstack_mode");
    choose(&mut s, "edit_layer", "Inner Layers");
    notify(&mut s, "edit_layer");
    assert_eq!(size(&s), front, "a layer without its own values shows the front layer");
    fill(&mut s, "size_x", "3");
    choose(&mut s, "edit_layer", "F.Cu");
    notify(&mut s, "edit_layer");
    assert_eq!(size(&s), front, "the front layer shows its own size");
    choose(&mut s, "edit_layer", "Inner Layers");
    notify(&mut s, "edit_layer");
    assert_eq!(size(&s), 3_000_000, "the inner layers show the size that was typed");
    let sent = args(&s);
    let id = sent["selection"][0].as_str().unwrap().to_owned();
    s.engine_call(kelvin_engine::core::Call { command: "board.set_pad_properties".into(), args: sent });
    let board = s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, board)| board.clone()).unwrap();
    let pad = board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.uuid.to_string() == id).unwrap();
    assert_eq!(pad.padstack.mode, PadstackMode::FrontInnerBack);
    assert_eq!((pad.padstack.copper_layer(INNER_LAYERS).shape.size.x, pad.padstack.copper_layer(F_CU).shape.size.x, pad.padstack.copper_layer(B_CU).shape.size.x), (3_000_000, front as i32, front as i32));
}

#[test]
fn the_fab_forms_write_gerber_layers_drill_files_and_placement_files_and_name_errors_before_the_write() {
    use super::keymap::Action;
    let (directory, mut s) = project_copy("fab");
    s.set_view(View::Board);
    let out = directory.join("fab-out");
    let set = |s: &mut State| {
        s.palette.form.as_mut().unwrap().export.as_mut().unwrap().path = rune::TextEdit::new(out.to_string_lossy().as_ref());
        form::check(s);
    };
    s.plot_board();
    set(&mut s);
    s.palette.form.as_mut().unwrap().tick_all("layers", false);
    form::check(&mut s);
    assert!(footer(&s).starts_with("missing"), "no layer chosen is named before the write: {}", footer(&s));
    s.palette.form.as_mut().unwrap().tick_all("layers", true);
    form::check(&mut s);
    assert!(footer(&s).contains("and 18 more files"), "the preview counts every layer file and the job file: {}", footer(&s));
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "a plot that wrote closes the form");
    let names: Vec<String> = std::fs::read_dir(&out).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.ends_with("-job.gbrjob")) && names.len() > 3, "{names:?}");
    s.fab_board(Action::GenerateDrill);
    set(&mut s);
    form::apply(&mut s);
    assert!(std::fs::read_dir(&out).unwrap().filter_map(Result::ok).any(|e| e.path().extension().is_some_and(|x| x == "drl")), "the Excellon drill files are written");
    s.fab_board(Action::GeneratePosition);
    set(&mut s);
    choose(&mut s, "format", "csv");
    form::apply(&mut s);
    assert!(std::fs::read_dir(&out).unwrap().filter_map(Result::ok).any(|e| e.path().extension().is_some_and(|x| x == "csv")), "the CSV placement files are written");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_cleanup_tracks_preview_leaves_the_board_unchanged() {
    let mut s = board();
    let track = json!({ "layer": "F.Cu", "start": [100_000_000, 90_000_000], "end": [105_000_000, 90_000_000], "width": 250_000 });
    for _ in 0..2 {
        s.engine_call(kelvin_engine::core::Call { command: "board.add_track".into(), args: track.clone() });
    }
    let tracks = |s: &State| s.engine.as_ref().unwrap().design().board.as_ref().map_or(0, |(_, board)| board.tracks.len());
    let before = tracks(&s);
    s.run(Action::CleanupTracks);
    (crate::dialogs::pcb::CLEANUP_TRACKS_AND_VIAS.buttons[0].press)(&mut s);
    assert_eq!(tracks(&s), before, "the preview changes nothing");
}

#[test]
fn the_reannotate_preview_leaves_the_board_unchanged() {
    let mut s = board();
    let references = |s: &State| -> Vec<String> { s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| footprint.reference().to_owned()).collect() };
    let before = references(&s);
    s.run(Action::Reannotate);
    fill(&mut s, "back_start", "1000");
    (crate::dialogs::pcb::REANNOTATE.buttons[0].press)(&mut s);
    assert_eq!(references(&s), before, "the preview changes nothing");
}

#[test]
fn configure_paths_name_validation_rejects_empty_reserved_and_malformed_names() {
    let mut s = State::blank();
    s.open_configure_paths();
    s.configure_paths_add();
    let last = s.configure_paths.as_ref().unwrap().rows.len() - 1;
    crate::configure_paths::edit_of(&mut s, last, true).clone_from(&rune::TextEdit::new("D:/libraries"));
    s.configure_paths_ok();
    assert_eq!(s.configure_paths.as_ref().unwrap().status.as_deref(), Some("Environment variable name cannot be empty."));
    crate::configure_paths::edit_of(&mut s, last, false).clone_from(&rune::TextEdit::new("KIPRJMOD"));
    s.configure_paths_ok();
    assert_eq!(s.configure_paths.as_ref().unwrap().status.as_deref(), Some("The name KIPRJMOD is reserved, and cannot be used."));
    crate::configure_paths::edit_of(&mut s, last, false).clone_from(&rune::TextEdit::new("my lib"));
    s.configure_paths_ok();
    assert_eq!(s.configure_paths.as_ref().unwrap().status.as_deref(), Some("A name takes upper case letters, digits and underscores only."));
}
