use std::path::Path;

use rune::TextEdit;

use super::super::{State, View, open};

fn pic_path() -> &'static str {
    crate::test_ref::demo_for("symbol-editor", "pic_programmer/pic_programmer.kicad_pro")
}

pub(in crate::shell) fn editor() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.show_symbol_editor();
    s
}

#[test]
fn a_field_edit_commits_through_lib_field_set_and_a_refusal_keeps_the_typed_text() {
    let mut s = editor();
    s.open_library_symbol("Device:R".into(), false);
    assert!(s.symbol_editor.fields.iter().any(|row| row.name == "Reference" && row.text == "R"));
    assert!(!s.symbol_editor.edited);
    s.symbol_editor.field_text = TextEdit::new("https://example.com/r.pdf");
    s.symbol_editor.edit = Some(super::FieldEdit { name: "Datasheet".into(), error: None, armed: true });
    assert!(s.commit_symbol_field());
    assert!(s.symbol_editor.edit.is_none());
    assert!(s.symbol_editor.fields.iter().any(|row| row.name == "Datasheet" && row.text == "https://example.com/r.pdf"));
    assert!(s.symbol_editor.edited);
    s.symbol_editor.field_text = TextEdit::new("123");
    s.symbol_editor.edit = Some(super::FieldEdit { name: "Reference".into(), error: None, armed: true });
    assert!(!s.commit_symbol_field());
    assert_eq!(s.symbol_editor.field_text.text, "123");
    assert!(s.symbol_editor.edit.as_ref().is_some_and(|edit| edit.error.is_some()));
}

#[test]
fn the_pin_table_edits_adds_and_deletes_pins_and_one_undo_takes_all_of_it_back() {
    let mut s = editor();
    s.open_library_symbol("Amplifier_Operational:LM2904".into(), true);
    s.open_pin_table();
    let t = s.pin_table.as_ref().expect("the table opens on a symbol");
    assert_eq!((t.rows.len(), t.numbers().get_summary(), t.numbers().get_duplicates()), (8, "1-8".to_owned(), "none".to_owned()));
    let mut tx = rune::Tx::default();
    s.pin_table_begin(0, 1, Some("OUT_A"), &mut tx);
    s.pin_table_commit(0, 0, &mut tx);
    s.pin_table_add();
    s.pin_table_activate(7, 0, &mut tx);
    s.pin_table_delete();
    s.pin_table_add();
    let t = s.pin_table.as_ref().unwrap();
    assert_eq!((t.rows.len(), t.removed.len(), t.numbers().get_summary()), (9, 1, "1-7,9-10".to_owned()));
    s.pin_table_ok();
    assert!(s.pin_table.is_none());
    let pins = |s: &State| s.engine.as_ref().unwrap().query("lib_symbol.pin_table", &serde_json::json!({ "library": "Amplifier_Operational", "symbol": "LM2904" })).unwrap()["pins"].clone();
    let after = pins(&s);
    let numbers: Vec<&str> = after.as_array().unwrap().iter().map(|pin| pin["number"].as_str().unwrap()).collect();
    assert!(numbers.contains(&"9") && numbers.contains(&"10") && !numbers.contains(&"8"), "{numbers:?}");
    assert!(after.as_array().unwrap().iter().any(|pin| pin["name"] == "OUT_A"));
    s.history_apply(false).unwrap();
    let back = pins(&s);
    let numbers: Vec<&str> = back.as_array().unwrap().iter().map(|pin| pin["number"].as_str().unwrap()).collect();
    assert_eq!(numbers.len(), 8);
    assert!(numbers.contains(&"8") && !numbers.contains(&"9") && !back.as_array().unwrap().iter().any(|pin| pin["name"] == "OUT_A"));
}

#[test]
fn a_change_of_scope_in_the_library_fields_table_keeps_the_edits_that_are_not_applied() {
    use crate::lib_fields::{Scope, Step, table};
    let mut s = editor();
    s.open_library_symbol("Amplifier_Operational:LM358".into(), true);
    s.run(crate::shell::keymap::Action::SymbolLibraryFieldsTable);
    let mut tx = rune::Tx::default();
    table(&mut s).new_field = TextEdit::new("Manufacturer");
    s.lib_fields_add(&mut tx);
    let column = |t: &crate::lib_fields::LibFields, name: &str| t.columns.iter().position(|column| column.name == name).unwrap();
    let (keywords, maker) = (column(table(&mut s), "Keywords"), column(table(&mut s), "Manufacturer"));
    let row = table(&mut s).rows.iter().position(|row| row.symbol == "LM358").unwrap();
    let shown = table(&mut s).shown_rows.iter().position(|at| *at == row).unwrap();
    s.lib_fields_begin(shown, keywords, Some("kept across scopes"), &mut tx);
    s.lib_fields_commit(Step::Stay, &mut tx);
    s.lib_fields_begin(shown, maker, Some("Texas Instruments"), &mut tx);
    s.lib_fields_commit(Step::Stay, &mut tx);
    let other = if table(&mut s).scope == Scope::Whole { Scope::Related } else { Scope::Whole };
    s.lib_fields_scope(other);
    let t = table(&mut s);
    let row = t.rows.iter().find(|row| row.symbol == "LM358").unwrap();
    let (keywords, maker) = (column(t, "Keywords"), column(t, "Manufacturer"));
    assert_eq!((row.cells[keywords].as_str(), row.cells[maker].as_str()), ("kept across scopes", "Texas Instruments"));
    assert!(t.dirty());
}

fn pin_names(s: &State) -> Vec<(String, String)> {
    let answer = s.engine.as_ref().unwrap().query("lib_symbol.pin_table", &serde_json::json!({ "library": "Amplifier_Operational", "symbol": "LM2904" })).unwrap();
    let mut pins: Vec<(String, String)> = answer["pins"].as_array().unwrap().iter().map(|pin| (pin["number"].as_str().unwrap().to_owned(), pin["name"].as_str().unwrap().to_owned())).collect();
    pins.sort();
    pins
}

#[test]
fn the_pin_table_exports_all_pins_or_only_the_shown_pins_with_the_edits_that_ok_has_not_applied() {
    let mut s = editor();
    s.open_library_symbol("Amplifier_Operational:LM2904".into(), true);
    s.open_pin_table();
    let mut tx = rune::Tx::default();
    s.pin_table_begin(0, 1, Some("EDITED"), &mut tx);
    s.pin_table_commit(0, 0, &mut tx);
    let (csv, count) = s.pin_table_export_text().unwrap();
    assert_eq!((count, csv.lines().count()), (8, 9), "all pins and the header");
    assert!(csv.contains("EDITED"), "an edit that OK has not applied is in the file");
    s.pin_table_filter(crate::pin_table::Filter::Unit);
    s.pin_table.as_mut().unwrap().export_shown_only = true;
    let shown = s.pin_table.as_ref().unwrap().layout.iter().map(Vec::len).sum::<usize>();
    let (csv, count) = s.pin_table_export_text().unwrap();
    assert!(shown < 8 && count == shown && csv.lines().count() == shown + 1, "only the pins of the current unit");
    s.pin_table.as_mut().unwrap().export_shown_only = false;
    assert_eq!(s.pin_table_export_text().unwrap().1, 8, "the filter does not matter for all pins");
}

#[test]
fn the_pin_table_imports_a_table_to_replace_or_to_append_and_asks_about_the_messages_first() {
    use crate::pin_table::transfer::Source;
    let mut s = editor();
    s.open_library_symbol("Amplifier_Operational:LM2904".into(), true);
    s.open_pin_table();
    let (csv, _) = s.pin_table_export_text().unwrap();
    s.pin_table.as_mut().unwrap().import_replace = false;
    s.pin_table_read(Source::Text(&csv));
    let t = s.pin_table.as_ref().unwrap();
    assert_eq!((t.rows.len(), t.removed.len(), t.pending.is_none()), (16, 0, true), "append: the read pins join the pins");
    s.pin_table.as_mut().unwrap().import_replace = true;
    s.pin_table_read(Source::Text(&csv));
    let t = s.pin_table.as_ref().unwrap();
    assert_eq!((t.rows.len(), t.removed.len(), t.layout.len()), (8, 8, 8), "replace is the choice at first: it removes the pins that the symbol has and keeps the read ones");
    assert!(t.rows.iter().all(|draft| draft.id.is_none()));
    let bad = "Number\tColour\n30\tred\n";
    s.pin_table_read(Source::Text(bad));
    let t = s.pin_table.as_ref().unwrap();
    assert!(t.pending.as_ref().is_some_and(|pending| pending.messages.iter().any(|message| message.contains("Unknown columns"))));
    assert_eq!(t.rows.len(), 8, "nothing is read before the answer");
    s.pin_table_import_answer(false);
    let t = s.pin_table.as_ref().unwrap();
    assert!(t.pending.is_none() && t.rows.len() == 8, "Cancel drops the table");
    s.pin_table_read(Source::Text(bad));
    s.pin_table_import_answer(true);
    assert_eq!(s.pin_table.as_ref().unwrap().rows.len(), 1, "the answer OK reads the table in spite of the messages");
    let directory = crate::test_ref::scratch("pin-table-import");
    std::fs::write(directory.join("pins.csv"), &csv).unwrap();
    s.pin_table_read(Source::File(&directory.join("pins.csv")));
    assert_eq!(s.pin_table.as_ref().unwrap().rows.len(), 8, "a file is read like the clipboard");
    s.pin_table_ok();
    assert_eq!(pin_names(&s).len(), 8);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn edit_symbol_opens_the_schematic_copy_and_save_writes_the_edit_back_into_the_schematic_symbol() {
    use crate::shell::keymap::Action;
    use kelvin_engine::sch::screen::SchItem;
    use serde_json::json;
    let mut s = editor();
    s.set_view(View::Schematic);
    let (id, value) = {
        let schematic = s.engine.as_ref().unwrap().design().schematic.as_ref().unwrap();
        schematic
            .screens
            .iter()
            .flat_map(|loaded| &loaded.screen.items)
            .find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.lib_id.is_valid() && !symbol.lib_id.lib_nickname.is_empty() => Some((symbol.uuid, symbol.fields.iter().find(|field| field.id == kelvin_engine::sch::field::FieldId::Value).unwrap().text.text.clone())),
                _ => None,
            })
            .unwrap()
    };
    let shown_value = |s: &State| {
        let schematic = s.engine.as_ref().unwrap().design().schematic.as_ref().unwrap();
        schematic
            .screens
            .iter()
            .flat_map(|loaded| &loaded.screen.items)
            .find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.uuid == id => symbol.fields.iter().find(|field| field.id == kelvin_engine::sch::field::FieldId::Value).map(|field| field.text.text.clone()),
                _ => None,
            })
            .unwrap()
    };
    std::sync::Arc::make_mut(&mut s.selected).insert(id);
    s.run(Action::EditWithSymbolEditor);
    assert_eq!(s.symbol_editor.schematic_symbol, Some(id));
    assert!(s.symbol_editor.drawn, "the schematic copy is drawn");
    assert!(s.symbol_call("lib_field.set", json!({ "field": "Value", "text": "EDITED" })));
    assert!(s.symbol_editor.edited, "the copy is edited");
    assert_eq!(shown_value(&s), value, "the schematic keeps its symbol until the save");
    s.save_open_symbol();
    assert_eq!(shown_value(&s), "EDITED");
    assert!(!s.symbol_editor.edited, "the save clears the edited mark");
    assert_eq!(s.symbol_editor.schematic_symbol, Some(id), "the editor keeps the schematic copy open");
}

#[test]
fn save_all_leaves_the_schematic_copy_alone_because_only_save_to_schematic_writes_it() {
    use crate::shell::keymap::Action;
    use kelvin_engine::sch::screen::SchItem;
    let mut s = editor();
    s.set_view(View::Schematic);
    let id = s
        .engine
        .as_ref()
        .unwrap()
        .design()
        .schematic
        .as_ref()
        .unwrap()
        .screens
        .iter()
        .flat_map(|loaded| &loaded.screen.items)
        .find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.lib_id.is_valid() && !symbol.lib_id.lib_nickname.is_empty() => Some(symbol.uuid),
            _ => None,
        })
        .unwrap();
    std::sync::Arc::make_mut(&mut s.selected).insert(id);
    s.run(Action::EditWithSymbolEditor);
    assert!(s.symbol_call("lib_field.set", serde_json::json!({ "field": "Value", "text": "EDITED" })));
    s.run(Action::SaveAll);
    assert_eq!(s.ui.toasts.last().map(|toast| toast.title.as_str()), Some("Nothing to save"));
    assert!(s.symbol_editor.edited, "Save All does not take the edited mark off the schematic copy");
}

#[test]
fn a_changed_schematic_copy_is_titled_from_schematic_and_closing_the_editor_asks_to_save_it_first() {
    use crate::shell::confirm::{self, Reply};
    use crate::shell::keymap::Action;
    use kelvin_engine::sch::field::FieldId;
    use kelvin_engine::sch::screen::SchItem;
    use serde_json::json;
    let mut s = editor();
    s.set_view(View::Schematic);
    let id = {
        let schematic = s.engine.as_ref().unwrap().design().schematic.as_ref().unwrap();
        schematic
            .screens
            .iter()
            .flat_map(|loaded| &loaded.screen.items)
            .find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.lib_id.is_valid() && !symbol.lib_id.lib_nickname.is_empty() => Some(symbol.uuid),
                _ => None,
            })
            .unwrap()
    };
    let value = |s: &State| {
        let schematic = s.engine.as_ref().unwrap().design().schematic.as_ref().unwrap();
        schematic.screens.iter().flat_map(|loaded| &loaded.screen.items).find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == id => symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| field.text.text.clone()),
            _ => None,
        })
    };
    let before = value(&s);
    s.manager.shown = false;
    std::sync::Arc::make_mut(&mut s.selected).insert(id);
    s.run(Action::EditWithSymbolEditor);
    assert!(s.schematic_copy_reference().is_some_and(|reference| !reference.is_empty()), "the copy has a reference");
    s.run(Action::QuitEditor);
    assert!(s.manager.shown && !s.confirm.is_open(), "an unchanged copy closes at once");
    s.manager.shown = false;
    assert!(s.symbol_call("lib_field.set", json!({ "field": "Value", "text": "EDITED" })));
    assert!(s.symbol_editor.edited);
    s.run(Action::QuitEditor);
    assert!(s.confirm.is_open() && !s.manager.shown, "a changed copy asks first");
    confirm::answer(&mut s, Reply::Cancel);
    assert!(!s.manager.shown && s.symbol_editor.edited, "cancel keeps the editor and the change");
    s.run(Action::QuitEditor);
    confirm::answer(&mut s, Reply::No);
    assert!(s.manager.shown && !s.symbol_editor.edited, "discard closes and drops the change");
    assert_eq!(value(&s), before, "the schematic keeps its symbol");
    s.manager.shown = false;
    assert!(s.symbol_call("lib_field.set", json!({ "field": "Value", "text": "SAVED" })));
    s.run(Action::QuitEditor);
    confirm::answer(&mut s, Reply::Yes);
    assert_eq!(value(&s).as_deref(), Some("SAVED"), "the schematic takes the change");
    assert!(s.confirm.is_open() && !s.manager.shown, "the schematic is changed now, so the close asks about the project next");
    confirm::answer(&mut s, Reply::No);
    assert!(s.manager.shown);
}

#[test]
fn a_symbol_save_to_the_schematic_that_fails_says_so_and_not_saved() {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch("symbol-not-saved");
    for entry in std::fs::read_dir(source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
    let _ = std::fs::remove_dir_all(directory.join(".history"));
    std::fs::write(directory.join(".history"), "no folder for the history").unwrap();
    std::fs::write(directory.join("pic_programmer-backups"), "no folder for the backups").unwrap();
    let engine = s.engine.as_mut().unwrap();
    let id = engine.design().schematic().screens.iter().flat_map(|loaded| &loaded.screen.items).find_map(|item| match item {
        kelvin_engine::sch::screen::SchItem::Symbol(symbol) => Some(symbol.uuid),
        _ => None,
    });
    let id = id.expect("the sheet has a symbol");
    let name = engine.open_schematic_symbol(id).unwrap();
    let args = serde_json::json!({ "library": "Schematic Copy", "symbol": name, "field": "Value", "text": "edited" });
    engine.apply_batch(&[kelvin_engine::core::Call { command: "lib_field.set".into(), args }]).unwrap();
    s.save_symbol_to_schematic(id);
    let said: Vec<(&str, &str)> = s.ui.toasts.iter().map(|toast| (toast.title.as_str(), toast.detail.as_str())).collect();
    assert!(said.iter().any(|(title, detail)| *title == "Not saved" && detail.contains("backup")) && !said.iter().any(|(title, _)| *title == "Saved"), "{said:?}");
}

#[test]
fn a_symbol_saved_without_its_library_copy_is_not_reported_saved() {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch("symbol-copy-missing");
    for entry in std::fs::read_dir(source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
    let engine = s.engine.as_mut().unwrap();
    let id = engine.design().schematic().screens.iter().flat_map(|loaded| &loaded.screen.items).find_map(|item| match item {
        kelvin_engine::sch::screen::SchItem::Symbol(symbol) => Some(symbol.uuid),
        _ => None,
    });
    let id = id.expect("the sheet has a symbol");
    let name = engine.open_schematic_symbol(id).unwrap();
    let args = serde_json::json!({ "library": "Schematic Copy", "symbol": name, "field": "Value", "text": "edited" });
    engine.apply_batch(&[kelvin_engine::core::Call { command: "lib_field.set".into(), args }]).unwrap();
    s.symbol_editor.edited = true;
    drop(s.engine.take());
    s.save_symbol_to_schematic(id);
    let said: Vec<(&str, &str)> = s.ui.toasts.iter().map(|toast| (toast.title.as_str(), toast.detail.as_str())).collect();
    assert!(said.iter().any(|(title, detail)| *title == "Not saved" && *detail == "The schematic's library copy is not loaded; reload the project and try again."), "{said:?}");
    assert!(!said.iter().any(|(title, _)| *title == "Saved"), "{said:?}");
    assert!(s.symbol_editor.edited, "the edit is still there to save");
}
