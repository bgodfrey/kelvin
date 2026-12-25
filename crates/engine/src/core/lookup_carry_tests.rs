use std::sync::Arc;

use serde_json::{Value, json};

use super::lookup_carry::{Lineage, Touch, Why, touch_of};
use super::pcb_snap::{SnapIndex, snap_index};
use super::pcb_tests::call;
use super::{BoardItems, Diff, Engine, ItemChange, board_item_map};
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;

fn pic() -> Engine {
    demo("pic_programmer")
}

fn demo(name: &str) -> Engine {
    let from = crate::test_ref::reference(&format!("kicad/demos/{name}"));
    let dir = crate::test_ref::scratch("lookup-carry");
    for entry in std::fs::read_dir(&from).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    Engine::open(&dir.join(format!("{name}.kicad_pro"))).unwrap()
}

struct Held {
    revision: u64,
    items: Arc<BoardItems>,
    snap: Arc<SnapIndex>,
}

fn held(engine: &Engine) -> Held {
    Held { revision: engine.revision(), items: engine.board_items(), snap: snap_index(engine) }
}

fn run(engine: &mut Engine, command: &str, args: Value) {
    engine.apply_batch(&[call(command, args)]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
}

fn after(engine: &Engine, before: &Held) -> (Touch, bool, bool) {
    let touch = engine.board_lineage.since(before.revision, engine.revision());
    let now = held(engine);
    let board = engine.design().pcb();
    let fresh = board_item_map(board);
    assert!(now.items.keys == fresh.keys && now.items.items == fresh.items && now.items.shared == fresh.shared, "the item table differs from a fresh one");
    assert_eq!(now.snap.difference(&SnapIndex::build(board)), None);
    (touch, Arc::ptr_eq(&before.items, &now.items), now.snap.shares_keys(&before.snap))
}

fn busiest(engine: &Engine) -> Kiid {
    engine.design().pcb().footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid
}

#[test]
fn moves_and_their_undo_and_redo_keep_the_item_table_and_patch_the_snap_index() {
    let mut engine = pic();
    let footprint = busiest(&engine).to_string();
    let board = engine.design().pcb();
    let (track, zone) = (board.tracks[3].uuid().to_string(), board.zones[0].uuid.to_string());
    let drawing = board.drawings.iter().find(|d| matches!(d, Drawing::Shape(_))).unwrap().uuid().to_string();
    let text = board.drawings.iter().find(|d| matches!(d, Drawing::Text(_))).map(|d| d.uuid().to_string());
    let mut steps: Vec<(&str, Value)> = vec![
        ("item.move", json!({ "ids": [footprint], "dx": 1_270_000, "dy": -2_540_000 })),
        ("board_item.rotate", json!({ "ids": [footprint], "angle": 90.0 })),
        ("item.move", json!({ "ids": [track], "dx": 254_000, "dy": 0 })),
        ("item.move", json!({ "ids": [zone], "dx": 254_000, "dy": 254_000 })),
        ("item.move", json!({ "ids": [drawing], "dx": 0, "dy": 508_000 })),
    ];
    if let Some(text) = text {
        steps.push(("item.move", json!({ "ids": [text], "dx": 508_000, "dy": 0 })));
    }
    for (command, args) in steps {
        let before = held(&engine);
        run(&mut engine, command, args);
        let (touch, table_kept, keys_kept) = after(&engine, &before);
        assert!(matches!(touch, Touch::Modified(_)), "{command}: {touch:?}");
        assert!(table_kept && keys_kept, "{command}: table kept {table_kept}, snap keys kept {keys_kept}");
    }
    for redo in [false, false, true] {
        let before = held(&engine);
        if redo { engine.redo() } else { engine.undo() }.unwrap();
        let (_, table_kept, keys_kept) = after(&engine, &before);
        assert!(table_kept && keys_kept, "redo {redo}");
    }
}

#[test]
fn several_edits_between_two_reads_are_carried_together() {
    let mut engine = pic();
    let before = held(&engine);
    let footprints: Vec<String> = engine.design().pcb().footprints.iter().take(3).map(|f| f.uuid.to_string()).collect();
    for footprint in &footprints {
        run(&mut engine, "item.move", json!({ "ids": [footprint], "dx": 2_540_000, "dy": 0 }));
    }
    let (touch, table_kept, keys_kept) = after(&engine, &before);
    let Touch::Modified(ids) = touch else { panic!("{touch:?}") };
    assert!(footprints.iter().all(|f| ids.contains(&Kiid::parse(f).unwrap())), "{ids:?}");
    assert!(table_kept && keys_kept);
}

#[test]
fn touch_rebuild_cases() {
    let cases: [(&str, fn()); 5] = [("an_added_item_rebuilds", || {
                let mut engine = pic();
                let before = held(&engine);
                let at = engine.design().pcb().footprints[0].pos;
                run(&mut engine, "board.add_via", json!({ "at": [at.x + 7_000_000, at.y + 7_000_000], "allow_drc_violations": true }));
                assert_eq!(after(&engine, &before), (Touch::Rebuild(Why::Added), false, false));
                        }),
        ("a_removed_item_rebuilds", || {
                let mut engine = pic();
                let before = held(&engine);
                let track = engine.design().pcb().tracks[0].uuid().to_string();
                run(&mut engine, "item.delete", json!({ "ids": [track] }));
                assert_eq!(after(&engine, &before), (Touch::Rebuild(Why::Removed), false, false));
                        }),
        ("changed_board_settings_rebuild", || {
                let mut engine = pic();
                let before = held(&engine);
                run(&mut engine, "board_stackup.apply_preset", json!({ "preset": "jlcpcb-4-7628" }));
                assert_eq!(after(&engine, &before), (Touch::Rebuild(Why::BoardSettings), false, false));
                        }),
        ("changed_text_variables_of_the_project_rebuild", || {
                let mut engine = pic();
                let before = held(&engine);
                run(&mut engine, "text_variables.set", json!({ "variables": { "WHO": "somebody with a long name" } }));
                assert_eq!(after(&engine, &before), (Touch::Rebuild(Why::ProjectSettings), false, false));
                        }),
        ("a_change_whose_id_is_no_uuid_rebuilds", || {
                let change = |id: &str| ItemChange { document: "b.kicad_pcb".to_string(), id: id.to_string(), kind: "footprint" };
                let diff = Diff { modified: vec![change("not a uuid")], ..Diff::default() };
                assert_eq!(touch_of(&diff, Some("b.kicad_pcb"), None), Touch::Rebuild(Why::UnreadableId));
                assert_eq!(touch_of(&diff, Some("other.kicad_pcb"), None), Touch::Modified(Vec::new()));
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}




#[test]
fn a_modified_diff_that_moves_an_item_in_its_list_keeps_neither() {
    let mut engine = pic();
    let board = engine.design().pcb();
    for id in [board.tracks[0].uuid(), board.footprints[0].uuid] {
        let shown = engine.query("item", &json!({ "id": id.to_string() })).unwrap();
        let before = held(&engine);
        engine
            .apply_batch(&[call("item.delete", json!({ "ids": [id.to_string()] })), call("item.add", json!({ "document": shown["document"], "text": shown["text"] }))])
            .unwrap();
        let (touch, table_kept, keys_kept) = after(&engine, &before);
        assert!(matches!(touch, Touch::Modified(_)), "the diff says modified: {touch:?}");
        assert!(!table_kept && !keys_kept, "table kept {table_kept}, snap keys kept {keys_kept}");
    }
}

#[test]
fn the_kept_steps_hold_a_bounded_number_of_ids() {
    let ids = |count: usize| Touch::Modified(vec![Kiid([1; 16]); count]);
    let mut lineage = Lineage::default();
    lineage.note(1, 2, ids(20_000));
    assert_eq!((lineage.since(1, 2), lineage.held_ids()), (Touch::Rebuild(Why::TooManyItems), 0));
    for step in 2..12 {
        lineage.note(step, step + 1, ids(6_000));
        assert!(lineage.held_ids() <= 16 * 1024, "{} ids held", lineage.held_ids());
    }
    assert_eq!(lineage.since(2, 12), Touch::Rebuild(Why::Untracked));
    assert!(matches!(lineage.since(10, 12), Touch::Modified(_)));
    for step in 12..200 {
        lineage.note(step, step + 1, Touch::Modified(Vec::new()));
    }
    assert_eq!(lineage.since(100, 200), Touch::Rebuild(Why::Untracked));
    assert_eq!(lineage.since(140, 200), Touch::Modified(Vec::new()));
}


#[test]
fn a_revision_that_no_step_leads_to_rebuilds() {
    let mut engine = pic();
    let footprint = busiest(&engine).to_string();
    let mut draft = engine.begin_draft().unwrap();
    let mark = draft.mark();
    engine.extend_draft(&mut draft, &[call("item.move", json!({ "ids": [footprint], "dx": 1_270_000, "dy": 0 }))]).unwrap();
    let before = held(&engine);
    engine.rewind_draft(&mut draft, mark);
    assert_eq!(after(&engine, &before), (Touch::Rebuild(Why::Untracked), false, false));
    engine.abort_draft(draft);

    let mut lineage = Lineage::default();
    lineage.note(1, 2, Touch::Modified(vec![Kiid([1; 16])]));
    lineage.note(3, 4, Touch::Modified(vec![Kiid([2; 16])]));
    assert_eq!(lineage.since(1, 4), Touch::Rebuild(Why::Untracked));
    assert_eq!(lineage.since(1, 2), Touch::Modified(vec![Kiid([1; 16])]));
}

#[test]
fn an_item_table_that_no_longer_fits_the_board_is_not_kept() {
    let engine = pic();
    let board = engine.design().pcb();
    let table = board_item_map(board);
    let f = board.footprints.iter().position(|f| f.pads.len() > 1).unwrap();
    let ids = [board.footprints[f].uuid];
    assert!(table.still_holds(board, &ids).is_some());
    let mut fewer = board.clone();
    fewer.footprints[f].pads.pop();
    assert_eq!(table.still_holds(&fewer, &ids), None, "a pad less");
    let mut renamed = board.clone();
    renamed.footprints[f].pads[0].uuid = Kiid([7; 16]);
    assert_eq!(table.still_holds(&renamed, &ids), None, "another pad uuid");
    let mut swapped = board.clone();
    swapped.tracks.swap(0, 1);
    assert_eq!(table.still_holds(&swapped, &ids), None, "two tracks in each other's place");
    let mut moved = board.clone();
    moved.footprints.swap(0, 1);
    assert_eq!(table.still_holds(&moved, &ids), None, "two footprints in each other's place");
    assert_eq!(table.still_holds(board, &[Kiid([9; 16])]), None, "an id that the table does not have");
}

#[test]
fn a_shape_and_a_text_that_trade_places_in_a_footprint_are_not_patched() {
    let engine = pic();
    let board = engine.design().pcb();
    let (f, shape, text) = board
        .footprints
        .iter()
        .enumerate()
        .find_map(|(f, fp)| Some((f, fp.drawings.iter().position(|d| matches!(d, Drawing::Shape(_)))?, fp.drawings.iter().position(|d| matches!(d, Drawing::Text(_)))?)))
        .unwrap();
    let mut changed = board.clone();
    let (was_shape, was_text) = (changed.footprints[f].drawings[shape].clone(), changed.footprints[f].drawings[text].clone());
    let (Drawing::Shape(mut line), Drawing::Text(mut words)) = (was_shape, was_text) else { unreachable!() };
    let (first, second) = (line.uuid, words.uuid);
    (line.uuid, words.uuid) = (second, first);
    changed.footprints[f].drawings[shape] = Drawing::Text(words);
    changed.footprints[f].drawings[text] = Drawing::Shape(line);
    let table = board_item_map(board);
    let touched = table.still_holds(&changed, &[board.footprints[f].uuid]).expect("the same uuids in the same places");
    assert!(!SnapIndex::build(board).patch(&changed, &touched));
}


#[test]
fn a_box_that_names_another_footprint_follows_that_footprint() {
    let mut engine = pic();
    let board = engine.design().pcb();
    let visible_value = |f: &crate::pcb::footprint::Footprint| f.fields.iter().any(|field| field.name() == "Value" && field.text.base.visible);
    let mut shown = board.footprints.iter().filter(|f| visible_value(f));
    let (reader, named) = (shown.next().unwrap(), shown.next().unwrap());
    let (reader, named, reference) = (reader.uuid.to_string(), named.uuid.to_string(), named.reference().to_string());
    let value = |engine: &mut Engine, footprint: &str, text: &str| {
        let mut rows = engine.query("board.footprint_field_table", &json!({ "footprint": footprint })).unwrap()["fields"].as_array().unwrap().clone();
        rows.iter_mut().find(|row| row["name"] == "Value").unwrap()["text"] = json!(text);
        run(engine, "board.edit_footprint_fields", json!({ "footprint": footprint, "rows": rows }));
    };
    value(&mut engine, &reader, &format!("${{{reference}:VALUE}}"));
    let before = held(&engine);
    let width = |engine: &Engine| crate::pcb::item_bbox::footprint_bbox(engine.design().pcb(), engine.design().pcb().footprints.iter().find(|f| f.uuid.to_string() == reader).unwrap(), true).unwrap().size().x;
    let narrow = width(&engine);
    value(&mut engine, &named, &"a value that is very much longer than before ".repeat(8));
    assert!(width(&engine) > narrow, "the box of the reading footprint follows the other value");
    let (touch, table_kept, keys_kept) = after(&engine, &before);
    assert!(matches!(touch, Touch::Modified(_)) && table_kept && keys_kept, "{touch:?} {table_kept} {keys_kept}");
}

#[test]
fn the_box_of_a_group_follows_its_member() {
    let mut engine = pic();
    let members: Vec<String> = engine.design().pcb().footprints.iter().take(2).map(|f| f.uuid.to_string()).collect();
    run(&mut engine, "board_item.group", json!({ "ids": members }));
    let before = held(&engine);
    run(&mut engine, "item.move", json!({ "ids": [members[0]], "dx": 12_700_000, "dy": 12_700_000 }));
    let (_, table_kept, keys_kept) = after(&engine, &before);
    assert!(table_kept && keys_kept);
}

#[test]
#[ignore = "release: compares the carried item table and snap index with fresh ones after edits on corpus boards, jetson among them"]
fn the_carried_lookups_equal_fresh_ones_on_corpus_boards() {
    for name in ["pic_programmer", "video", "jetson-agx-thor-baseboard", "kit-dev-coldfire-xilinx_5213", "complex_hierarchy", "interf_u", "stickhub"] {
        let mut engine = demo(name);
        let board = engine.design().pcb();
        let busy = busiest(&engine).to_string();
        let small = board.footprints.iter().find(|f| (2..=16).contains(&f.pads.len())).unwrap_or(&board.footprints[0]).uuid.to_string();
        let mut steps: Vec<(&str, Value)> = vec![
            ("item.move", json!({ "ids": [busy], "dx": 1_270_000, "dy": -635_000 })),
            ("board_item.rotate", json!({ "ids": [small], "angle": 90.0 })),
        ];
        if let Some(track) = board.tracks.get(board.tracks.len() / 2) {
            steps.push(("item.move", json!({ "ids": [track.uuid().to_string()], "dx": 254_000, "dy": 0 })));
        }
        if let Some(zone) = board.zones.first() {
            steps.push(("item.move", json!({ "ids": [zone.uuid.to_string()], "dx": 254_000, "dy": 254_000 })));
        }
        if let Some(drawing) = board.drawings.first() {
            steps.push(("item.move", json!({ "ids": [drawing.uuid().to_string()], "dx": 0, "dy": 508_000 })));
        }
        let (mut kept, mut count, mut other) = (0, 0, Vec::new());
        let mut before = held(&engine);
        let mut compare = |engine: &Engine, before: &mut Held, what: &str| {
            let (touch, table_kept, keys_kept) = after(engine, before);
            count += 1;
            if table_kept && keys_kept {
                kept += 1;
            } else {
                other.push(format!("{what}: {touch:?}, table kept {table_kept}, snap keys kept {keys_kept}"));
            }
            *before = held(engine);
        };
        for (command, args) in steps {
            match engine.apply_batch(&[call(command, args)]) {
                Ok(_) => compare(&engine, &mut before, command),
                Err(error) => eprintln!("kcount {name}: {command} refused: {error:?}"),
            }
        }
        for redo in [false, true] {
            if redo { engine.redo() } else { engine.undo() }.unwrap();
            compare(&engine, &mut before, if redo { "redo" } else { "undo" });
        }
        let table = before.items.keys.capacity() * size_of::<Kiid>() + before.items.items.capacity() * size_of::<crate::pcb::expr::item::ItemId>();
        eprintln!("kcount {name}: not carried: {other:?}");
        eprintln!("kcount {name}: {kept} of {count} edits carried; item table {} entries {table} bytes; snap index (tree boxes, the rest, boxes that read the board) {:?}", before.items.keys.len(), before.snap.held_bytes());
    }
}
