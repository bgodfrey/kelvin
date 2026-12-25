use serde_json::{Value, json};

use super::pcb_snap::{SnapIndex, snap_index};
use super::pcb_tests::call;
use super::{Engine, board_item_map};
use crate::kiid::Kiid;

fn demo(name: &str) -> Engine {
    let from = crate::test_ref::reference(&format!("kicad/demos/{name}"));
    let dir = crate::test_ref::scratch("carry-attack");
    for entry in std::fs::read_dir(&from).unwrap().flatten() {
        if entry.path().is_file() {
            let to = dir.join(entry.file_name());
            std::fs::copy(entry.path(), &to).unwrap();
            let mut permissions = std::fs::metadata(&to).unwrap().permissions();
            permissions.set_readonly(false);
            std::fs::set_permissions(&to, permissions).unwrap();
        }
    }
    let project = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "kicad_pro")).unwrap();
    Engine::open(&project).unwrap()
}

fn delete_and_add_back(engine: &mut Engine, id: Kiid) -> Result<(), String> {
    let shown = engine.query("item", &json!({ "id": id.to_string() })).map_err(|error| format!("{error:?}"))?;
    let (text, doc) = (shown["text"].as_str().unwrap().to_string(), shown["document"].as_str().unwrap().to_string());
    engine
        .apply_batch(&[call("item.delete", json!({ "ids": [id.to_string()] })), call("item.add", json!({ "document": doc, "text": text }))])
        .map(|_| ())
        .map_err(|error| format!("{error:?}"))
}

fn check(engine: &Engine, what: &str) {
    let board = engine.design().pcb();
    let table = engine.board_items();
    let fresh = board_item_map(board);
    assert!(table.keys == fresh.keys && table.items == fresh.items && table.shared == fresh.shared, "{what}: the item table differs");
    assert_eq!(snap_index(engine).difference(&SnapIndex::build(board)), None, "{what}");
}

#[test]
#[ignore = "release: corpus boards (4-6) with long command/delete-repair sequences checking every lookup"]
fn many_commands_in_a_row_keep_the_lookups_equal() {
    for name in ["pic_programmer", "video", "stickhub", "kit-dev-coldfire-xilinx_5213", "royalblue54L_feather", "tiny_tapeout"] {
        let mut engine = demo(name);
        check(&engine, "open");
        let (mut ran, mut refused) = (0, Vec::new());
        let board = engine.design().pcb();
        let alone = board_item_map(board);
        let footprints: Vec<String> = board.footprints.iter().filter(|f| alone.sharing(&f.uuid).is_empty()).take(6).map(|f| f.uuid.to_string()).collect();
        let tracks: Vec<String> = board.tracks.iter().take(6).map(|t| t.uuid().to_string()).collect();
        let zones: Vec<String> = board.zones.iter().take(3).map(|z| z.uuid.to_string()).collect();
        let mut steps: Vec<(&str, Value)> = vec![
            ("board_item.group", json!({ "ids": [footprints[0], footprints[1]] })),
            ("item.move", json!({ "ids": [footprints[0]], "dx": 5_000_000, "dy": 0 })),
            ("board_item.flip", json!({ "ids": [footprints[2]] })),
            ("board_item.rotate", json!({ "ids": [footprints[1]], "angle": 37.0 })),
            ("board_item.lock", json!({ "ids": [footprints[3]] })),
            ("zone.fill", json!({})),
            ("board.set_title_block", json!({ "title": "a much longer title than any before" })),
            ("board_item.mirror", json!({ "ids": [tracks.first().cloned().unwrap_or_default()], "flip": "left_right" })),
            ("board.swap_layers", json!({ "map": { "F.SilkS": "B.SilkS" } })),
        ];
        if let Some(track) = tracks.first() {
            steps.push(("item.move", json!({ "ids": [track], "dx": 100_000, "dy": 100_000 })));
            steps.push(("board_item.change_track_width", json!({ "ids": [track], "increase": true })));
        }
        if let Some(zone) = zones.first() {
            steps.push(("item.move", json!({ "ids": [zone], "dx": 500_000, "dy": 0 })));
            steps.push(("zone.unfill", json!({})));
        }
        for (command, args) in steps {
            match engine.apply_batch(&[call(command, args)]) {
                Ok(_) => {
                    ran += 1;
                    check(&engine, &format!("{name}: {command}"));
                }
                Err(error) => refused.push(format!("{command}: {error:?}")),
            }
        }
        let mut undone = 0;
        while engine.undo().is_some() {
            undone += 1;
            check(&engine, &format!("{name}: undo {undone}"));
        }
        let mut redone = 0;
        while engine.redo().is_some() {
            redone += 1;
            check(&engine, &format!("{name}: redo {redone}"));
        }
        eprintln!("attack {name}: {ran} commands, {undone} undone, {redone} redone, all equal; refused {}", refused.len());
        for line in refused {
            eprintln!("attack   refused {:.160}", line);
        }
    }
}

#[test]
#[ignore = "release: corpus boards (4-6) with long command/delete-repair sequences checking every lookup"]
fn real_path_delete_and_add_of_footprints_and_tracks_then_undo() {
    for name in ["pic_programmer", "video", "stickhub", "kit-dev-coldfire-xilinx_5213"] {
        let mut engine = demo(name);
        let board = engine.design().pcb();
        let ids: Vec<Kiid> = board.footprints.iter().map(|f| f.uuid).take(30).chain(board.tracks.iter().map(|t| t.uuid()).rev().take(30)).collect();
        let mut batches = 0;
        check(&engine, "open");
        for id in ids {
            if delete_and_add_back(&mut engine, id).is_err() {
                continue;
            }
            batches += 1;
            check(&engine, &format!("{name}: delete and add {id}"));
            engine.undo().unwrap();
            check(&engine, &format!("{name}: undo {id}"));
        }
        eprintln!("attack real delete-add {name}: {batches} batches and undos equal");
    }
}
