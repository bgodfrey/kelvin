use serde_json::{Value, json};

use crate::ax::{Fault, handle};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::write_board;

use super::pcb_tests::{board, call, footprint};
use super::{DocId, Engine};

const DOC: &str = "(property \"Doc\" \"kicad-embed://d.txt\" (at 0 4 0) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-000000000090\") (effects (font (size 1 1) (thickness 0.15)))) \
                   (embedded_files (file (name \"d.txt\") (type other) (data |eJwDAAAAAAE=|) (checksum \"00\")))";

fn open(name: &str) -> (Engine, String) {
    let engine = board(name, &footprint(DOC));
    let id = engine.design().pcb().footprints[0].uuid.to_string();
    (engine, id)
}

fn rows(engine: &Engine, id: &str) -> Vec<Value> {
    engine.query("board.footprint_field_table", &json!({ "footprint": id })).unwrap()["fields"].as_array().unwrap().clone()
}

fn edit(engine: &mut Engine, id: &str, rows: &[Value]) -> Result<(), String> {
    engine.apply_batch(&[call("board.edit_footprint_fields", json!({ "footprint": id, "rows": rows }))]).map(drop).map_err(|error| error.error.to_string())
}

fn fields(engine: &Engine) -> Vec<(String, String, i32)> {
    engine.design().pcb().footprints[0].fields.iter().map(|field| (field.name(), field.text.base.text.clone(), field.ordinal)).collect()
}

#[test]
fn the_field_table_lists_the_fields_and_edit_footprint_fields_adds_changes_and_removes_them_in_one_step() {
    let (mut engine, id) = open("fp-fields");
    let before = engine.design().render(DocId::Board);
    let mut table = rows(&engine, &id);
    assert_eq!(table.iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Reference", "Value", "Datasheet", "Description", "Doc"]);
    assert_eq!((table[0]["mandatory"].clone(), table[4]["mandatory"].clone()), (json!(true), json!(false)));
    assert_eq!(table[1]["x"], json!(0));
    assert_eq!(table[1]["y"], json!(2_000_000));

    table[1]["text"] = json!("22k");
    table[4]["x"] = json!(1_000_000);
    let added = json!({ "name": "Notes", "text": "hello", "shown": false, "width": 1_000_000, "height": 1_000_000, "thickness": 150_000, "italic": false, "layer": "F.Fab", "orientation": 0.0, "upright": false, "x": 0, "y": 0, "knockout": false, "mirrored": false });
    table.push(added);
    edit(&mut engine, &id, &table).unwrap();
    let after = fields(&engine);
    assert_eq!(after.iter().map(|(name, text, _)| (name.as_str(), text.as_str())).collect::<Vec<_>>(), [("Reference", "R1"), ("Value", "22k"), ("Datasheet", ""), ("Description", ""), ("Doc", "kicad-embed://d.txt"), ("Notes", "hello")]);
    assert_eq!((after[4].2, after[5].2), (42, 43), "the user fields take the ordinals from 42");
    assert_eq!(engine.design().pcb().footprints[0].fields[4].text.base.pos.x - engine.design().pcb().footprints[0].pos.x, 1_000_000);
    assert!(engine.design().pcb().footprints[0].embedded_files.contains_key("d.txt"), "the field still points at the file");

    let mut table = rows(&engine, &id);
    table.remove(4);
    edit(&mut engine, &id, &table).unwrap();
    assert_eq!(fields(&engine).len(), 5);
    assert!(engine.design().pcb().footprints[0].embedded_files.is_empty(), "the file that no field points at is removed");

    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn the_page_refuses_what_kicads_dialog_refuses() {
    let (mut engine, id) = open("fp-fields-checks");
    let table = rows(&engine, &id);
    let with = |index: usize, key: &str, value: Value| {
        let mut changed = table.clone();
        changed[index][key] = value;
        changed
    };
    assert_eq!(edit(&mut engine, &id, &with(4, "name", json!("  "))).unwrap_err(), "Fields must have a name.");
    assert_eq!(edit(&mut engine, &id, &with(1, "width", json!(100))).unwrap_err(), "Text width must be at least 0.001 mm.");
    assert_eq!(edit(&mut engine, &id, &with(1, "height", json!(300_000_000))).unwrap_err(), "Text height must be at most 250 mm.");
    assert!(edit(&mut engine, &id, &with(1, "thickness", json!(900_000))).unwrap_err().starts_with("Text thickness is too large for the text size.\nIt will be clamped at "));
    assert_eq!(edit(&mut engine, &id, &table[1..]).unwrap_err(), "The first 4 fields are mandatory.");
    assert_eq!(edit(&mut engine, &id, &with(0, "text", json!("R 1"))).unwrap_err(), "The reference designator cannot contain space character(s).");
    assert!(engine.apply_batch(&[call("board.edit_footprint_fields", json!({ "footprint": "cccccccc-0000-4000-8000-0000000000ff", "rows": [] }))]).is_err());
    assert_eq!(fields(&engine).len(), 5, "a refused edit changes nothing");
}

#[test]
fn with_a_current_variant_the_texts_go_to_the_variant_and_the_base_texts_stay() {
    let (mut engine, id) = open("fp-fields-variant");
    engine.apply_batch(&[call("variant.add", json!({ "editor": "board", "name": "Fresh" }))]).unwrap();
    let mut table = rows(&engine, &id);
    table[1]["text"] = json!("47k");
    edit(&mut engine, &id, &table).unwrap();
    let footprint = &engine.design().pcb().footprints[0];
    assert_eq!(footprint.field_text("Value"), Some("10k"), "the base text stays");
    assert_eq!(footprint.field_value_for_variant("Fresh", "Value"), "47k");
    assert_eq!(rows(&engine, &id)[1]["text"], json!("47k"), "the page shows the text of the current variant");
    engine.apply_batch(&[call("variant.set_current", json!({ "editor": "board", "name": "" }))]).unwrap();
    assert_eq!(rows(&engine, &id)[1]["text"], json!("10k"));
}

#[test]
fn a_cross_reference_that_names_another_footprint_is_stored_as_its_id_and_shown_as_its_reference() {
    let (mut engine, id) = open("fp-fields-xref");
    let second = footprint("").replace("000000000001", "000000000021").replace("000000000004", "000000000024").replace("000000000005", "000000000025").replace("\"R1\"", "\"R2\"").replace("\"10k\"", "\"47k\"");
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": second }))]).unwrap();
    let second_id = engine.design().pcb().footprints[1].uuid.to_string();
    let mut table = rows(&engine, &id);
    table[3]["text"] = json!("${R2:Value} and ${Nobody:Value}");
    edit(&mut engine, &id, &table).unwrap();
    assert_eq!(fields(&engine)[3].1, format!("${{{second_id}:Value}} and ${{Nobody:Value}}"));
    assert_eq!(rows(&engine, &id)[3]["text"], json!("${R2:Value} and ${Nobody:Value}"));
}

fn placed(name: &str, items: &str) -> (Engine, std::path::PathBuf) {
    let file = crate::test_ref::scratch(name).join("b.kicad_pcb");
    let empty = write_board(&Board::default());
    let end = empty.trim_end().rfind(')').unwrap();
    std::fs::write(&file, format!("{}{items}\n)\n", &empty[..end])).unwrap();
    (Engine::open(&file).unwrap(), file)
}

fn part(number: u32, reference: &str) -> String {
    let mut text = footprint("").replace("\"R1\"", &format!("\"{reference}\""));
    for last in [1, 4, 5] {
        text = text.replace(&format!("cccccccc-0000-4000-8000-00000000000{last}"), &uuid(number, last));
    }
    text
}

fn uuid(number: u32, last: u32) -> String {
    format!("{number:x}{last:x}cdef00-0000-4000-8000-{number:011x}{last:x}")
}

fn patch(changes: Value) -> super::Call {
    call("board.patch_fields", json!({ "changes": changes }))
}

fn visible(engine: &Engine, footprint: usize, field: &str) -> bool {
    engine.design().pcb().footprints[footprint].fields.iter().find(|held| held.name() == field).unwrap().text.base.visible
}

#[test]
fn patch_fields_changes_only_the_named_visibility_in_one_step_that_save_reopen_and_undo_keep() {
    let (mut engine, file) = placed("pcb-patch-fields-save", &footprint(DOC));
    engine.apply_batch(&[call("variant.add", json!({ "editor": "board", "name": "Fresh" }))]).unwrap();
    let id = engine.design().pcb().footprints[0].uuid.to_string();
    let before = engine.design().render(DocId::Board);
    let hide = patch(json!([{ "footprint": id, "field": "Reference", "shown": false }, { "footprint": id, "field": "Doc", "shown": false }]));

    engine.apply_batch(std::slice::from_ref(&hide)).unwrap();
    let after = engine.design().render(DocId::Board);
    let hidden = |text: &str| text.lines().filter(|line| line.trim() == "(hide yes)").count();
    assert_eq!(hidden(&after), hidden(&before) + 2);
    assert_eq!(after.lines().filter(|line| line.trim() != "(hide yes)").collect::<Vec<_>>(), before.lines().filter(|line| line.trim() != "(hide yes)").collect::<Vec<_>>(), "no variant entry, no field or embedded file is touched");

    let revision = engine.revision();
    assert!(engine.apply_batch(&[hide]).unwrap().diff.is_empty());
    assert_eq!(engine.revision(), revision, "the same patch again is no edit");

    engine.save().unwrap();
    let reopened = Engine::open(&file).unwrap();
    assert_eq!((visible(&reopened, 0, "Reference"), visible(&reopened, 0, "Doc"), visible(&reopened, 0, "Value")), (false, false, true));
    assert!(reopened.design().pcb().footprints[0].embedded_files.contains_key("d.txt"));

    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before, "one Undo takes back both changes, and the second patch added no step");
    engine.save().unwrap();
    let reopened = Engine::open(&file).unwrap();
    assert_eq!((visible(&reopened, 0, "Reference"), visible(&reopened, 0, "Doc")), (true, true));
}

#[test]
fn patch_fields_names_every_problem_of_a_list_and_changes_nothing() {
    let (mut engine, id) = open("patch-fields-refused");
    let before = engine.design().render(DocId::Board);
    let changes = json!([
        { "footprint": id, "field": "Reference", "shown": false },
        { "footprint": id, "field": "Value", "shown": "false" },
        { "footprint": id, "field": "Reference", "layerName": "F.Fab", "shown": true },
        { "footprint": id, "field": "Nope", "shown": false },
    ]);
    assert_eq!(
        engine.apply_batch(&[patch(changes)]).unwrap_err().error.to_string(),
        "The argument 'changes[1].shown': got string, expected boolean, such as false. The argument 'changes[2].layerName': unknown key; allowed \
         footprint, field, shown. The argument 'changes[2].shown': conflicts with changes[0], which sets the same field to false. The argument 'changes[3].field': R1 has no \
         field Nope; it has Reference, Value, Datasheet, Description, Doc."
    );
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn patch_fields_refuses_the_whole_list_for_a_locked_footprint_or_a_locked_group() {
    let locked = part(2, "R2").replace("(layer \"F.Cu\")", "(locked yes) (layer \"F.Cu\")");
    let group = format!("(group \"held\" (uuid \"dddddddd-0000-4000-8000-000000000001\") (locked yes) (members \"{}\"))", uuid(3, 1));
    let (mut engine, _) = placed("pcb-patch-fields-locked", &format!("{}{locked}{}{group}", part(1, "R1"), part(3, "R3")));
    let before = engine.design().render(DocId::Board);
    let changes: Vec<Value> = [1, 2, 3].map(|number| json!({ "footprint": uuid(number, 1), "field": "Reference", "shown": false })).to_vec();
    assert_eq!(
        engine.apply_batch(&[patch(json!(changes))]).unwrap_err().error.to_string(),
        "The argument 'changes[1].footprint': R2 Reference is locked; unlock it first. The argument 'changes[2].footprint': R3 Reference is locked; unlock it first."
    );
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn patch_fields_through_ax_takes_board_selectors_and_reports_name_and_type_errors_together() {
    let parts = [part(1, "R1"), part(10, "R2"), part(3, "R3"), part(4, "R3")].concat();
    let (mut engine, _) = placed("pcb-patch-fields-ax", &parts);
    let second = Kiid::parse(&uuid(10, 1)).unwrap();
    let hide = |footprint: &str| json!({ "footprint": footprint, "field": "Reference", "shown": false });

    let calls = engine.ax().resolve(&[patch(json!([hide("pcb:R1"), hide(&format!("pcb:{}", handle(second)))]))]).unwrap();
    engine.apply_batch(&calls).unwrap();
    assert_eq!([0, 1, 2].map(|index| visible(&engine, index, "Reference")), [false, false, true]);

    let ambiguous = engine.ax().resolve(&[patch(json!([hide("pcb:R3")]))]).unwrap_err();
    assert_eq!(ambiguous.error, Fault::Ambiguous);
    assert_eq!(ambiguous.choices, [format!("id:{}", uuid(3, 1)), format!("id:{}", uuid(4, 1))]);
    assert!(ambiguous.cause.contains("changes[0].footprint"), "{ambiguous}");

    let mixed = engine
        .ax()
        .resolve(&[patch(json!([hide("pcb:R9"), { "footprint": "R1", "field": "Value", "shown": "no" }, hide("sch:R1")]))])
        .unwrap_err();
    assert_eq!(mixed.error, Fault::BadArgument);
    for path in ["changes[0].footprint: no footprint", "changes[1].shown: got string", "changes[2].footprint: sch: names a schematic symbol"] {
        assert!(mixed.cause.contains(path), "{path}: {mixed}");
    }

    let wrong_editor = engine.ax().resolve(&[call("item.delete", json!({ "ids": [format!("sch:{}", handle(second))] }))]).unwrap_err();
    assert_eq!(wrong_editor.error, Fault::NotFound, "{wrong_editor}");
    let right_editor = engine.ax().resolve(&[call("item.delete", json!({ "ids": [format!("pcb:{}", handle(second))] }))]).unwrap();
    assert_eq!(right_editor[0].args["ids"], json!([second.to_string()]));
}
