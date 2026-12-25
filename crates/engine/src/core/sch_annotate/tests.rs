use serde_json::{Value, json};

use crate::core::Engine;
use crate::core::sheet_fixture_tests::root_items;
use crate::core::sch_import_tests::{call, project, source_file};
use crate::sch::screen::SchItem;

fn run(engine: &mut Engine, command: &str, args: Value) -> (Vec<String>, u64, usize) {
    let applied = engine.apply_batch(&[call(command, args)]).unwrap();
    let output = &applied.output[0];
    let lines = output["messages"].as_array().map_or_else(Vec::new, |lines| lines.iter().map(|line| line["message"].as_str().unwrap().to_string()).collect());
    (lines, output["changed"].as_u64().expect("the command returns changed"), applied.diff.modified.len())
}

fn messages(engine: &mut Engine, command: &str, args: Value) -> Vec<String> {
    run(engine, command, args).0
}

#[test]
fn annotation_records_every_symbol_as_kicad_and_counts_the_changed_ones() {
    let (dir, mut engine) = project("annotate");
    engine
        .apply_batch(&[
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [50_800_000, 25_400_000] })),
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000] })),
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "74xx:74LS00", "at": [76_200_000, 25_400_000] })),
        ])
        .unwrap();
    engine.save().unwrap();
    assert!(engine.modified().is_empty());
    let saved = std::fs::read(dir.join("p.kicad_sch")).unwrap();
    let unchanged = run(&mut engine, "schematic.annotate", json!({}));
    assert_eq!(unchanged, (vec!["Annotation complete.".to_string()], 0, 0), "only symbols whose reference changes are recorded");
    assert!(engine.modified().is_empty(), "an annotation that changes nothing leaves the schematic unmodified");
    engine.save().unwrap();
    assert_eq!(std::fs::read(dir.join("p.kicad_sch")).unwrap(), saved, "and the file keeps its bytes");

    let (lines, changed, recorded) = run(&mut engine, "annotation.clear", json!({}));
    assert_eq!(lines, ["Cleared annotation for R.", "Cleared annotation for R.", "Cleared annotation for 74LS00 (unit A)."]);
    assert_eq!((changed, recorded), (3, 3));
    let (lines, changed, recorded) = run(&mut engine, "annotation.clear", json!({}));
    assert_eq!((lines.len(), changed, recorded), (0, 0, 0), "a cleared schematic: no message, no change, nothing recorded");

    let (lines, changed, _) = run(&mut engine, "schematic.annotate", json!({}));
    assert_eq!(lines, ["Annotated R as R1.", "Annotated R as R2.", "Annotated 74LS00 (unit A) as U1A.", "Annotation complete."]);
    assert_eq!(changed, 3);

    let (lines, changed, _) = run(&mut engine, "schematic.annotate", json!({ "reset": true, "method": "sheet_x100" }));
    assert_eq!(lines, ["Updated R from R1 to R101.", "Updated R from R2 to R102.", "Updated 74LS00 (unit A) from U1A to U101A.", "Annotation complete."]);
    assert_eq!(changed, 3);
    let renumbered = run(&mut engine, "annotation.increment", json!({ "first": "R102", "all_sheets": true }));
    assert_eq!(renumbered, (Vec::new(), 1, 1), "an increment modifies only the references that it renumbers, as KiCad's does");
}

#[test]
fn clearing_a_selection_takes_the_selected_symbols_and_not_a_selected_group() {
    let (dir, mut engine) = project("clear-group");
    let source = source_file(&dir, &mut engine);
    std::fs::copy(&source, dir.join("beside.kicad_sch")).unwrap();
    engine
        .apply_batch(&[call("sheet.import", json!({ "document": "p.kicad_sch", "file": "beside.kicad_sch", "at": [76_200_000, 76_200_000] }))])
        .unwrap();
    let items = root_items(&engine);
    let group = items
        .iter()
        .find_map(|item| match item {
            SchItem::Group(group) => Some(group.clone()),
            _ => None,
        })
        .expect("the import makes a group");
    let loose = items
        .iter()
        .find(|item| matches!(item, SchItem::Symbol(_)) && !group.members.contains(&item.uuid()))
        .expect("the first resistor is outside the group")
        .uuid();
    let selection = json!({ "scope": "selection", "document": "p.kicad_sch", "ids": [group.uuid.to_string(), loose.to_string()] });
    assert_eq!(messages(&mut engine, "annotation.clear", selection), ["Cleared annotation for R."]);
    assert_eq!(
        messages(&mut engine, "schematic.annotate", json!({})),
        ["Annotated R as R1.", "Annotation complete."],
        "the grouped resistor kept R2"
    );
}

#[test]
fn a_selected_group_gives_the_symbols_of_its_nested_groups_and_nothing_else() {
    let (dir, mut engine) = project("nested-groups");
    let ids = ["eeeeeeee-0000-4000-8000-000000000001", "eeeeeeee-0000-4000-8000-000000000002", "eeeeeeee-0000-4000-8000-000000000003"];
    let place = |index: usize| call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000 * (index as i64 + 1), 25_400_000], "id": ids[index] }));
    engine.apply_batch(&[place(0), place(1), place(2)]).unwrap();
    run(&mut engine, "annotation.clear", json!({}));
    engine.save().unwrap();
    let file = dir.join("p.kicad_sch");
    let groups = format!(
        "(group \"InnerGroup\" (uuid \"eeeeeeee-0000-4000-8000-0000000000a1\") (members \"{}\"))          (group \"OuterGroup\" (uuid \"eeeeeeee-0000-4000-8000-0000000000a2\") (members \"eeeeeeee-0000-4000-8000-0000000000a1\" \"{}\"))",
        ids[0], ids[1]
    );
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replacen("(sheet_instances", &format!("{groups} (sheet_instances"), 1)).unwrap();
    let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    let outer = json!({ "scope": "selection", "document": "p.kicad_sch", "ids": ["eeeeeeee-0000-4000-8000-0000000000a2"] });
    let (lines, changed, _) = run(&mut engine, "schematic.annotate", outer);
    assert_eq!(lines.iter().filter(|line| line.starts_with("Annotated R as ")).count(), 2, "{lines:?}");
    assert_eq!(changed, 2, "the symbol of the inner group and the loose symbol of the outer group, and not the third");
    let design = engine.design();
    let doc = design.documents()[0];
    let shown: Vec<(String, String)> = root_items(&engine)
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some((symbol.uuid.to_string(), crate::core::sch_create::shown_reference(design, doc, symbol))),
            _ => None,
        })
        .collect();
    assert_eq!(shown.iter().filter(|(id, _)| id == ids[2]).map(|(_, reference)| reference.as_str()).collect::<Vec<_>>(), ["R?"]);
    assert!(shown.iter().filter(|(id, _)| id != ids[2]).all(|(_, reference)| reference.starts_with('R') && !reference.ends_with('?')), "{shown:?}");
}

#[test]
fn symbols_of_a_sheet_added_in_the_same_batch_are_found_and_annotated_without_a_refresh() {
    let (_dir, mut engine) = project("issue22651");
    let before = engine.design().schematic().hierarchy.len();
    engine
        .apply_batch(&[
            call("sheet.add", json!({ "document": "p.kicad_sch", "name": "TestSubSheet", "file": "s.kicad_sch", "at": [25_400_000, 25_400_000], "size": [25_400_000, 12_700_000] })),
            call("symbol.place", json!({ "document": "s.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000], "annotate": false })),
            call("symbol.place", json!({ "document": "s.kicad_sch", "lib_id": "Device:R", "at": [50_800_000, 25_400_000], "annotate": false })),
        ])
        .unwrap();
    assert_eq!(engine.design().schematic().hierarchy.len(), before + 1, "the sheet is in the hierarchy at once");
    let (lines, changed, _) = run(&mut engine, "schematic.annotate", json!({ "document": "s.kicad_sch", "scope": "sheet" }));
    assert_eq!(lines, ["Annotated R as R1.", "Annotated R as R2.", "Annotation complete."]);
    assert_eq!(changed, 2);
}

#[test]
fn annotate_refuses_a_start_number_out_of_range() {
    let (_dir, mut engine) = project("start-number-range");
    engine.apply_batch(&[call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000], "annotate": false }))]).unwrap();
    let depth = engine.undo_depth();
    for start_number in [2_147_483_647i64, -5, 1_000_000] {
        let refusal = engine.apply_batch(&[call("schematic.annotate", json!({ "start_number": start_number }))]).unwrap_err();
        assert!(
            matches!(refusal.error, crate::core::CommandError::Argument { ref name, .. } if name == "start_number"),
            "{start_number}: {refusal:?}"
        );
        assert_eq!(engine.undo_depth(), depth, "{start_number}");
    }
    let lines = messages(&mut engine, "schematic.annotate", json!({ "start_number": 999_999 }));
    assert_eq!(lines, ["Annotated R as R1000000.", "Annotation complete."]);
}
