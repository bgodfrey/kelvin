use std::path::Path;

use super::{State, View, open};
use crate::fields_table::table;

use crate::test_ref::pic_project as pic_path;

fn opened_pic() -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    s.open_fields_table();
    s
}

fn name_variant(s: &mut State, action: crate::fields_table::VariantAction, text: &str) {
    s.fields_table_variant_begin(action);
    table(s).variants.entry.as_mut().unwrap().input = rune::TextEdit::new(text);
    s.fields_table_variant_commit();
}

#[test]
fn a_cell_edit_while_a_variant_is_current_writes_the_value_of_the_variant_and_leaves_the_default() {
    use crate::fields_table::VariantAction;
    let mut s = opened_pic();
    let value = table(&mut s).columns.iter().position(|column| column.name == "Value").expect("the table lists Value");
    let before = table(&mut s).rows[0].cells[value].clone();
    name_variant(&mut s, VariantAction::Add, "Assembly B");
    let mut tx = rune::Tx::default();
    s.fields_table_begin(0, value, Some("variant-value"), &mut tx);
    assert!(table(&mut s).cell.is_some(), "a variant is edited through the table");
    s.fields_table_commit(crate::fields_table::Step::Stay, &mut tx);
    assert!(table(&mut s).rows.iter().any(|r| r.cells[value] == "variant-value"), "the table shows the value of the variant");
    s.fields_table_choose_variant(crate::fields_table::DEFAULT_VARIANT);
    assert_eq!(table(&mut s).rows[0].cells[value], before, "the default is unchanged");
    s.fields_table_choose_variant("Assembly B");
    assert!(table(&mut s).rows.iter().any(|r| r.cells[value] == "variant-value"), "the variant keeps its value");
    s.fields_table_history(false);
    assert!(table(&mut s).rows.iter().all(|r| r.cells[value] != "variant-value"), "undo takes the value of the variant back");
}

#[test]
fn the_export_runs_beside_the_frame_and_writes_the_text_of_the_preview_of_an_unsaved_design() {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch("fields-table-beside");
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    s.open_fields_table();
    let value = table(&mut s).columns.iter().position(|column| column.name == "Value").expect("the table lists Value");
    let mut tx = rune::Tx::default();
    s.fields_table_begin(0, value, Some("not-saved-yet"), &mut tx);
    s.fields_table_commit(crate::fields_table::Step::Stay, &mut tx);
    s.fields_table_tab(crate::fields_table::Tab::Export);
    let preview = table(&mut s).export.preview.clone();
    assert!(preview.contains("not-saved-yet"), "{preview}");
    table(&mut s).export.output = rune::TextEdit::new("${KIPRJMOD}/beside/bom.csv");
    s.waker = Some(std::sync::Arc::new(|| {}));
    s.fields_table_export();
    assert_eq!(s.palette.exports.len(), 1, "the export runs beside the frame");
    s.fields_table_export();
    assert!(table(&mut s).status.is_some(), "the second export of the same file is refused");
    assert_eq!(s.palette.exports.len(), 1);
    let started = std::time::Instant::now();
    while !s.palette.exports.is_empty() {
        crate::shell::palette::form_export::poll(&mut s);
        assert!(started.elapsed().as_secs() < 60, "the export did not end");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(std::fs::read_to_string(directory.join("beside/bom.csv")).unwrap(), preview);
    assert_eq!(std::fs::read_dir(directory.join("beside")).unwrap().count(), 1, "no temporary file is left");
    let _ = std::fs::remove_dir_all(&directory);
}
