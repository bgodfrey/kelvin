use std::path::{Path, PathBuf};

use crate::shell::keymap::Action;
use crate::shell::palette::form;
use crate::shell::{State, confirm, open};

fn pic_path() -> &'static str {
    crate::test_ref::demo_for("symbol-editor", "pic_programmer/pic_programmer.kicad_pro")
}

fn copied_editor(tag: &str) -> (State, PathBuf) {
    let source = Path::new(pic_path()).parent().filter(|source| source.is_dir()).unwrap();
    let directory = crate::test_ref::scratch(tag);
    for entry in std::fs::read_dir(source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.show_symbol_editor();
    (s, directory)
}

fn written(directory: &Path) -> String {
    std::fs::read_to_string(directory.join("pic_programmer.kicad_sym")).unwrap().replace("\r\n", "\n")
}

fn shown(s: &State, name: &str) -> bool {
    let form = s.palette.form.as_ref().unwrap();
    (form.dialog.unwrap().shown)(&form.values(), name)
}

#[test]
fn new_symbol_asks_before_it_replaces_a_symbol_of_the_same_name_and_overwrite_writes_it() {
    let (mut s, directory) = copied_editor("new-symbol-overwrite");
    s.open_library_symbol("pic_programmer:24C16".into(), true);
    s.run(Action::SymbolNewSymbol);
    let open = s.palette.form.as_mut().unwrap();
    assert!(open.fill("name", "24c16"));
    assert!(open.fill("reference", "XPROBE"));
    form::apply(&mut s);
    assert!(s.palette.form.is_some(), "the dialog stays open under the question");
    let asked = confirm::shown_texts(&s).expect("KiCad asks to overwrite");
    assert_eq!((asked.title.as_str(), asked.message.as_str(), asked.buttons.as_slice()), ("Overwrite symbol", "Symbol '24c16' already exists in library 'pic_programmer'.", ["Overwrite".to_owned(), "Cancel".to_owned()].as_slice()));
    confirm::answer(&mut s, confirm::Reply::Cancel);
    assert!(s.palette.form.is_some(), "Cancel leaves the dialog as it was");
    form::apply(&mut s);
    confirm::answer(&mut s, confirm::Reply::Ok);
    assert!(s.palette.form.is_none());
    s.run(Action::SaveAll);
    let text = written(&directory);
    assert!(text.contains("\"XPROBE\""), "the new symbol has the reference that was typed");
    assert!(!text.contains("(symbol \"24C16\""), "the old symbol is gone, replaced");
    assert!(text.contains("(symbol \"24c16\""));
    let _ = std::fs::remove_dir_all(&directory);
}

fn field_text(file: &str, symbol: &str, field: &str) -> Option<String> {
    let at = file.find(&format!("(symbol \"{symbol}\"\n"))?;
    let block = &file[at..at + file[at..].find("\n\t(symbol \"").unwrap_or(file.len() - at)];
    let from = block.find(&format!("(property \"{field}\" \""))? + format!("(property \"{field}\" \"").len();
    Some(block[from..from + block[from..].find('"')?].to_owned())
}

#[test]
fn update_symbol_fields_lists_the_fields_of_the_symbol_and_its_parent_and_writes_only_the_ticked_ones() {
    let (mut s, directory) = copied_editor("update-fields");
    s.apply_symbol_call("lib_symbol.create", serde_json::json!({ "library": "pic_programmer", "name": "DERIVED", "parent": "24C16" })).unwrap();
    s.open_library_symbol("pic_programmer:DERIVED".into(), true);
    s.open_lib_properties();
    s.lib_properties.as_mut().unwrap().fields[1].text = rune::TextEdit::new("OWN VALUE");
    s.lib_properties.as_mut().unwrap().fields[4].text = rune::TextEdit::new("Own description");
    s.lib_properties_ok();
    s.run(Action::SymbolUpdateFields);
    let open = s.palette.form.as_mut().expect("a derived symbol opens the dialog");
    assert_eq!(open.values()["parent"], "24C16", "the parent is shown, read only");
    let listed: Vec<(String, bool)> = open.ticks("fields").into_iter().map(|(name, on)| (name.to_owned(), on)).collect();
    assert_eq!(listed.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Reference", "Value", "Footprint", "Datasheet", "Description"], "the five mandatory fields lead the list");
    assert!(listed.iter().all(|(_, on)| *on), "every field starts ticked");
    open.tick_all("fields", false);
    assert!(open.tick("fields", "Value", true));
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "{:?}", s.ui.toasts.iter().map(|t| t.detail.clone()).collect::<Vec<_>>());
    s.run(Action::SaveAll);
    let file = written(&directory);
    assert_eq!(field_text(&file, "DERIVED", "Value").as_deref(), Some("24C16"), "the ticked field takes the parent's text");
    assert_eq!(field_text(&file, "DERIVED", "Description").as_deref(), Some("Own description"), "the field that is not ticked stays");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_fields_table_edit_of_a_group_row_reaches_every_symbol_of_the_group_in_the_saved_library_file() {
    use crate::lib_fields::{Step, table};
    let (mut s, directory) = copied_editor("fields-group");
    s.open_library_symbol("pic_programmer:24C16".into(), true);
    s.run(Action::SymbolLibraryFieldsTable);
    let t = table(&mut s);
    let column = |t: &crate::lib_fields::LibFields, name: &str| t.columns.iter().position(|column| column.name == name).unwrap();
    let (reference, keywords) = (column(t, "Reference"), column(t, "Keywords"));
    s.lib_fields_group_by(reference);
    s.lib_fields_grouping();
    let t = table(&mut s);
    let (row, size) = (0..t.shown_rows.len()).map(|row| (row, t.targets(row).len())).max_by_key(|(_, size)| *size).unwrap();
    assert!(size > 1 && t.is_group(row), "some reference is shared by several symbols, {size}");
    let mut tx = rune::Tx::default();
    s.lib_fields_begin(row, keywords, Some("grouped edit"), &mut tx);
    s.lib_fields_commit(Step::Stay, &mut tx);
    s.lib_fields_ok();
    assert!(s.lib_fields.is_none());
    s.run(Action::SaveAll);
    assert_eq!(written(&directory).matches("\"grouped edit\"").count(), size);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn pin_properties_adds_alternate_functions_refuses_one_without_a_name_and_writes_the_rest_into_the_library_file() {
    use crate::shell::palette::form_alternates::{add, delete};
    use kelvin_engine::sch::lib_symbol::LibItem;
    let (mut s, directory) = copied_editor("pin-alternates");
    s.open_library_symbol("pic_programmer:24C16".into(), true);
    let pin = s.symbol_view("pic_programmer", "24C16").unwrap().items.iter().find_map(|item| match item { LibItem::Pin(pin) => Some(pin.clone()), _ => None }).unwrap();
    s.set_selection([pin.uuid].into_iter().collect());
    s.run(Action::Properties);
    assert!(!shown(&s, "alt_name") && !shown(&s, "all_units") && !shown(&s, "all_body_styles"), "no row is selected and the symbol has one unit and one body style");
    add(&mut s);
    assert!(shown(&s, "alt_name") && shown(&s, "alt_type") && shown(&s, "alt_shape"));
    let open = s.palette.form.as_mut().unwrap();
    assert!(open.fill("alt_name", "SDA_ALT"));
    open.choose("alt_type", "output");
    form::changed(&mut s, "alt_name");
    add(&mut s);
    form::apply(&mut s);
    assert!(s.palette.form.is_some(), "a row without a name keeps the dialog open");
    delete(&mut s);
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "{:?}", s.ui.toasts.iter().map(|t| t.detail.clone()).collect::<Vec<_>>());
    s.run(Action::SaveAll);
    assert!(written(&directory).contains("(alternate \"SDA_ALT\" output line)"));
    s.set_selection([pin.uuid].into_iter().collect());
    s.run(Action::Properties);
    let draft = s.palette.form.as_ref().unwrap().alternates.as_ref().unwrap();
    assert_eq!(draft.rows.len(), 1, "the dialog lists the alternate that the pin has");
    s.palette.form = None;
    the_panel_writes_one_property_of_the_selected_item(&mut s, pin.uuid);
    let _ = std::fs::remove_dir_all(&directory);
}

fn the_panel_writes_one_property_of_the_selected_item(s: &mut State, id: kelvin_engine::kiid::Kiid) {
    use super::item::{ItemChoice, ItemText, PanelPick};
    use crate::shell::model::Units;
    use kelvin_engine::sch::lib_symbol::{LibItem, Pin};
    let items = |s: &State| s.symbol_view("pic_programmer", "24C16").unwrap().items;
    let pin = |s: &State| -> Pin { items(s).into_iter().find_map(|item| match item { LibItem::Pin(pin) if pin.uuid == id => Some(pin), _ => None }).unwrap() };
    let shape = |s: &State| items(s).into_iter().find_map(|item| match item { LibItem::Shape(shape) => Some(shape), _ => None }).unwrap();
    let (before, drawn) = (pin(s), shape(s));
    let begin = |s: &mut State, id, property, text: &str| {
        s.begin_symbol_item_edit(id, property, &mut rune::Tx::default());
        s.symbol_editor.field_text = rune::TextEdit::new(text);
    };

    s.doc.cursor.units = Units::Mm;
    begin(s, id, ItemText::PinX, "12.7");
    s.set_selection([drawn.uuid].into_iter().collect());
    s.doc.cursor.units = Units::Inch;
    assert!(s.commit_symbol_field());
    assert_eq!(pin(s), Pin { position: kelvin_engine::geom::V2::new(127_000, before.position.y), ..before.clone() }, "the text goes to the pin it was typed for, in the units it was typed in, and changes nothing else");

    s.doc.cursor.units = Units::Mm;
    begin(s, id, ItemText::PinNameSize, "abc");
    s.set_selection([drawn.uuid].into_iter().collect());
    s.open_library_symbol("pic_programmer:7805".into(), true);
    assert_eq!((s.symbol_editor.open.as_deref(), s.shown_selection()), (Some("pic_programmer:24C16"), vec![id]), "refused text brings its pin back into view");
    assert_eq!(s.symbol_editor.field_text.text, "abc", "and is kept until it is corrected");
    s.symbol_editor.field_text = rune::TextEdit::new("2");
    assert!(s.commit_symbol_field());
    s.begin_symbol_field_edit("Reference", &mut rune::Tx::default());
    s.symbol_editor.field_text = rune::TextEdit::new("123");
    s.set_selection([id].into_iter().collect());
    assert!(!s.commit_symbol_field() && s.shown_selection().is_empty(), "refused text of a field brings the fields back into view");
    s.symbol_editor.edit = None;
    s.panel_pick(PanelPick::Item(id, ItemChoice::PinType, "output"));
    let after = pin(s);
    assert_eq!((after.name_text_size, kelvin_engine::sch::pin_type_token(after.kind), after.alternates.len()), (20_000, "output", 1), "a choice keeps the alternates");

    begin(s, drawn.uuid, ItemText::LineWidth, "0.5");
    assert!(s.commit_symbol_field());
    s.panel_pick(PanelPick::Item(drawn.uuid, ItemChoice::LineStyle, "dash"));
    let after = shape(s);
    assert_eq!((after.stroke.width, after.stroke.style.token(), after.fill == drawn.fill), (5_000, "dash", true));

    s.apply_symbol_call("lib_symbol.create", serde_json::json!({ "library": "pic_programmer", "name": "DERIVED", "parent": "24C16" })).unwrap();
    s.open_library_symbol("pic_programmer:DERIVED".into(), true);
    let inherited = s.symbol_editor.pin_rows[0].id;
    s.begin_symbol_item_edit(inherited, ItemText::PinName, &mut rune::Tx::default());
    assert!(s.symbol_editor.edit.is_none(), "the drawing of a derived symbol is its parent's, so the panel takes no text for it");

    let field = super::parts::field_id("Value");
    let held = |s: &State| s.symbol_view("pic_programmer", "DERIVED").unwrap().ordered_fields()[1].clone();
    let before = held(s);
    begin(s, field, ItemText::TextX, "5.08");
    assert!(s.commit_symbol_field());
    s.panel_pick(PanelPick::Item(field, ItemChoice::TextOrientation, "vertical"));
    let after = held(s);
    assert_eq!((after.text.pos, after.text.angle, &after.text.text, after.text.size), (kelvin_engine::geom::V2::new(50_800, before.text.pos.y), 90.0, &before.text.text, before.text.size), "a derived symbol has fields of its own, and each change leaves the rest");

    let target = |name: &str| serde_json::json!({ "library": "pic_programmer", "symbol": name });
    s.apply_symbol_call("lib_symbol.create", serde_json::json!({ "library": "pic_programmer", "name": "DUAL" })).unwrap();
    let mut args = target("DUAL");
    args["unit_count"] = 2.into();
    s.apply_symbol_call("lib_symbol.set_properties", args).unwrap();
    s.open_library_symbol("pic_programmer:DUAL".into(), true);
    assert!(s.symbol_call("lib_pin.add", serde_json::json!({ "number": "1", "at": [0, 0], "unit": 1 })));
    let pins = |s: &State| s.symbol_view("pic_programmer", "DUAL").unwrap().items.iter().filter(|item| matches!(item, LibItem::Pin(_))).count();
    let moved = s.symbol_editor.pin_rows[0].id;
    assert_eq!(pins(s), 2, "the other unit has a matching pin");
    s.panel_pick(PanelPick::ItemUnit(moved, 0));
    assert!(pins(s) == 1 && s.ui.toasts.iter().any(|toast| toast.detail.contains("1 matching pin")), "a pin made common takes the place of the matching one, and the panel says so");
    s.panel_pick(PanelPick::ItemUnit(moved, 2));
    assert_eq!((s.symbol_editor.unit, s.shown_selection()), (2, vec![moved]), "an item that is moved to another unit stays in view");
    begin(s, moved, ItemText::PinLength, "abc");
    s.panel_pick(PanelPick::Unit(1));
    assert_eq!(s.symbol_editor.unit, 2, "refused text keeps its unit in view");
}
