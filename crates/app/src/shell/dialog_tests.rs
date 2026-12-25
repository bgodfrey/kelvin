use std::path::{Path, PathBuf};

use kelvin_engine::import::schematic_format::{SchematicFileType, guess_schematic_file_type};
use serde_json::Value;

use super::palette::form::{self, Outcome};
use super::{State, View};
use crate::test_ref::installed_pic as board;
use crate::test_ref::pic_project as pic_path;


fn args(s: &State) -> Value {
    s.palette.form.as_ref().expect("a form is open").call().args
}

fn fill(s: &mut State, name: &str, text: &str) {
    assert!(s.palette.form.as_mut().unwrap().fill(name, text), "{name} is a text field");
    form::check(s);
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
    crate::shell::scene_dir::copy_files(source, &directory).unwrap();
    let mut s = crate::shell::test_support::opened(directory.join("pic_programmer.kicad_pro"));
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
    s.run_command("board.set_pad_properties", sent.clone());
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
    s.run_command("board_item.flip", serde_json::json!({ "ids": [footprint.uuid.to_string()] }));
    let (flipped, back_pad) = find(&s);
    assert!(flipped.is_flipped() && back_pad != front_pad, "the footprint is on the back now");
    s.item_action(ItemAction::PadProperties);
    let shown_after = args(&s);
    for name in ["orientation", "size_x", "size_y", "offset_y", "copper_smd", "copper_through", "copper_npth"] {
        assert_eq!(shown_before.get(name), shown_after.get(name), "{name} is shown as for a footprint on the front");
    }
    s.run_command("board.set_pad_properties", shown_after);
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
    s.run_command("board.set_pad_properties", sent);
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
