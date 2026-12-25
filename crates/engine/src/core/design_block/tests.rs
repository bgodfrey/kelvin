use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::sch::screen::SchItem;

use super::super::{Call, Engine};

const R1: &str = "dddddddd-0000-4000-8000-000000000001";
const FOOTPRINT: &str = "dddddddd-0000-4000-8000-000000000010";

pub(super) fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

pub(super) fn project(name: &str) -> (PathBuf, Engine) {
    static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let index = OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::test_ref::scratch(&format!("blocks-{name}-{index}"));
    std::fs::write(dir.join("p.kicad_pro"), "{}\n").unwrap();
    std::fs::write(
        dir.join("p.kicad_sch"),
        "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") \
         (uuid \"dddddddd-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))\n",
    )
    .unwrap();
    std::fs::write(dir.join("p.kicad_pcb"), crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    engine.apply_batch(&[call("design_block.create_library", json!({ "path": "Blocks.kicad_blocks", "description": "test" }))]).unwrap();
    (dir, engine)
}

fn schematic_with_resistor(engine: &mut Engine) -> Vec<Kiid> {
    engine
        .apply_batch(&[
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000], "id": R1 })),
            call("wire.add", json!({ "document": "p.kicad_sch", "points": [[25_400_000, 20_320_000], [12_700_000, 20_320_000]] })),
        ])
        .unwrap();
    engine.design().screen(engine.design().documents()[0]).items.iter().map(SchItem::uuid).collect()
}

fn block_dir(dir: &Path, name: &str) -> PathBuf {
    dir.join("Blocks.kicad_blocks").join(format!("{name}.kicad_block"))
}

fn groups(engine: &Engine) -> Vec<crate::sch::items::Group> {
    let doc = engine.design().documents()[0];
    engine
        .design()
        .screen(doc)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Group(group) => Some(group.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_created_library_is_in_the_project_table() {
    let (dir, engine) = project("library");
    let table = std::fs::read_to_string(dir.join("design-block-lib-table")).unwrap();
    assert!(table.contains("(name \"Blocks\")") && table.contains("(uri \"${KIPRJMOD}/Blocks.kicad_blocks\")"), "{table}");
    let listed = engine.query("design_block.libraries", &json!({})).unwrap();
    let row = listed["libraries"].as_array().unwrap().iter().find(|row| row["nickname"] == "Blocks").unwrap().clone();
    assert_eq!((row["scope"].as_str(), row["blocks"].as_i64(), row["writable"].as_bool()), (Some("project"), Some(0), Some(true)));
}

#[test]
fn saving_a_selection_writes_the_block_and_groups_the_items() {
    let (dir, mut engine) = project("sch-save");
    let ids = schematic_with_resistor(&mut engine);
    let ids: Vec<String> = ids.iter().map(Kiid::to_string).collect();
    let save = json!({ "ids": ids, "library": "Blocks", "name": "divider", "keywords": "res", "fields": [["Datasheet", "~"]] });
    let preview = engine.preview_batch(&[call("design_block.save_selection", save.clone())]).unwrap();
    assert_eq!(preview.added.len(), 1, "the group");
    assert!(!block_dir(&dir, "divider").exists(), "a preview writes no file");

    engine.apply_batch(&[call("design_block.save_selection", save.clone())]).unwrap();
    let folder = block_dir(&dir, "divider");
    assert_eq!(
        std::fs::read_to_string(folder.join("divider.json")).unwrap(),
        "{\n\"description\": \"\",\n\"keywords\": \"res\",\n\"fields\": {\n\"Datasheet\": \"~\"\n}\n}"
    );
    let text = std::fs::read_to_string(folder.join("divider.kicad_sch")).unwrap();
    let screen = crate::sch::parse_schematic(&text).unwrap();
    assert_eq!(screen.items.len(), 2);
    assert!(screen.lib_symbols.contains_key("Device:R"));
    let group = groups(&engine).pop().unwrap();
    assert_eq!((group.name.as_str(), group.design_block.as_ref().map(|id| id.format())), ("divider", Some("Blocks:divider".to_string())));
    assert_eq!(group.members.len(), 2);

    let again = engine.apply_batch(&[call("design_block.save_selection", save)]).unwrap_err();
    assert_eq!(again.error.to_string(), "Design block 'divider' already exists in library 'Blocks'.");

    engine.undo().unwrap();
    assert!(groups(&engine).is_empty());
    assert!(folder.join("divider.kicad_sch").is_file(), "undo leaves the library");
    let listed = engine.query("design_block.list", &json!({ "library": "Blocks" })).unwrap();
    assert_eq!(listed["blocks"][0]["id"], "Blocks:divider");
    assert_eq!(listed["blocks"][0]["has_schematic"], true);
    assert_eq!(listed["blocks"][0]["has_board"], false);
}

#[test]
fn placing_a_block_twice_keeps_uuids_unique_and_groups_whole() {
    let (dir, mut engine) = project("sch-place");
    let ids: Vec<String> = schematic_with_resistor(&mut engine).iter().map(Kiid::to_string).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "divider" }))]).unwrap();
    for x in [76_200_000, 127_000_000] {
        engine
            .apply_batch(&[call("design_block.place", json!({ "block": "Blocks:divider", "document": "p.kicad_sch", "at": [x, 50_800_000] }))])
            .unwrap();
    }
    let doc = engine.design().documents()[0];
    let items = &engine.design().screen(doc).items;
    let mut seen = BTreeSet::new();
    for item in items {
        for id in super::super::sch_item::reader_ids(item) {
            assert!(seen.insert(id), "uuid {id} is held twice");
        }
    }
    let placed = groups(&engine);
    assert_eq!(placed.iter().map(|group| group.name.as_str()).collect::<Vec<_>>(), ["divider", "divider1", "divider2"]);
    for group in &placed {
        assert_eq!(group.members.len(), 2);
        for member in &group.members {
            assert!(items.iter().any(|item| item.uuid() == *member), "group {} lost member {member}", group.name);
        }
    }
    let references: BTreeSet<String> = items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(super::super::sch_create::shown_reference(engine.design(), doc, symbol)),
            _ => None,
        })
        .collect();
    assert_eq!(references, BTreeSet::from(["R1".to_string(), "R2".to_string(), "R3".to_string()]));

    engine.save().unwrap();
    let reopened = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    let reopened_groups = groups(&reopened);
    assert_eq!(reopened_groups.len(), 3);
    assert!(reopened_groups.iter().all(|group| group.members.len() == 2));
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_case_only_block_rename_keeps_every_file() {
    let (dir, mut engine) = project("case-rename");
    let ids: Vec<String> = schematic_with_resistor(&mut engine).iter().map(Kiid::to_string).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "LDO" }))]).unwrap();
    engine.apply_batch(&[call("design_block.set_properties", json!({ "block": "Blocks:LDO", "name": "ldo", "overwrite": true }))]).unwrap();
    let library = dir.join("Blocks.kicad_blocks");
    let names = |folder: &Path| -> Vec<String> {
        let mut listed: Vec<String> =
            std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        listed.sort();
        listed
    };
    assert_eq!(names(&library), ["ldo.kicad_block"]);
    assert_eq!(names(&library.join("ldo.kicad_block")), ["ldo.json", "ldo.kicad_sch"]);
    let listed = engine.query("design_block.list", &json!({ "library": "Blocks" })).unwrap();
    assert_eq!(listed["blocks"][0]["id"], "Blocks:ldo");
    engine.apply_batch(&[call("design_block.set_properties", json!({ "block": "Blocks:ldo", "name": "LDO" }))]).unwrap();
    assert_eq!(names(&library), ["LDO.kicad_block"]);
    assert_eq!(names(&library.join("LDO.kicad_block")), ["LDO.json", "LDO.kicad_sch"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_block_drawn_as_a_sheet_copies_its_schematic_into_the_project() {
    let (dir, mut engine) = project("sch-sheet");
    let ids: Vec<String> = schematic_with_resistor(&mut engine).iter().map(Kiid::to_string).collect();
    let save = json!({ "ids": ids, "library": "Blocks", "name": "divider", "fields": [["Datasheet", "~"]] });
    engine.apply_batch(&[call("design_block.save_selection", save)]).unwrap();
    let draw = json!({ "block": "Blocks:divider", "document": "p.kicad_sch", "at": [101_600_000, 25_400_000], "size": [25_400_000, 12_700_000] });
    engine.apply_batch(&[call("design_block.place_as_sheet", draw.clone())]).unwrap();

    let root = engine.design().documents()[0];
    let sheets: Vec<crate::sch::sheet::Sheet> = engine.design().screen(root).sheets().cloned().collect();
    assert_eq!(sheets.len(), 1);
    let sheet = &sheets[0];
    assert_eq!((sheet.name(), sheet.file_name()), ("divider", "divider.kicad_sch"));
    let user: Vec<(&str, &str, bool)> = sheet
        .fields
        .iter()
        .filter(|field| field.id == crate::sch::field::FieldId::User)
        .map(|field| (field.name.as_str(), field.text.text.as_str(), field.text.visible))
        .collect();
    assert_eq!(user, [("Datasheet", "~", false)]);
    assert!(dir.join("divider.kicad_sch").is_file(), "the block's schematic is copied next to the root");
    let group = groups(&engine).into_iter().find(|group| group.members == [sheet.uuid]).unwrap();
    assert_eq!((group.name.as_str(), group.design_block.as_ref().map(|id| id.format())), ("divider1", Some("Blocks:divider".to_string())));

    let child = engine.design().document("divider.kicad_sch").unwrap();
    let mut seen = BTreeSet::new();
    for doc in [root, child] {
        for item in &engine.design().screen(doc).items {
            for id in super::super::sch_item::reader_ids(item) {
                assert!(seen.insert(id), "uuid {id} is held twice");
            }
        }
    }
    let references: Vec<String> = engine
        .design()
        .screen(child)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(super::super::sch_create::shown_reference(engine.design(), child, symbol)),
            _ => None,
        })
        .collect();
    assert_eq!(references, ["R2"]);

    let again = engine.apply_batch(&[call("design_block.place_as_sheet", draw.clone())]).unwrap_err();
    assert_eq!(again.error.to_string(), "'divider.kicad_sch' already exists.");
    let mut other = draw;
    other["file"] = json!("second.kicad_sch");
    engine.apply_batch(&[call("design_block.place_as_sheet", other)]).unwrap();
    let names: Vec<String> = engine.design().screen(root).sheets().map(|sheet| sheet.name().to_string()).collect();
    assert_eq!(names, ["divider", "divider1"]);

    engine.save().unwrap();
    let reopened = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    assert_eq!(reopened.design().schematic().hierarchy.len(), 3);
}

#[test]
fn placing_moves_the_anchor_to_the_point() {
    let (_dir, mut engine) = project("sch-anchor");
    let ids: Vec<String> = schematic_with_resistor(&mut engine).iter().map(Kiid::to_string).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "d" }))]).unwrap();
    let applied = engine
        .apply_batch(&[call(
            "design_block.place",
            json!({ "block": "Blocks:d", "document": "p.kicad_sch", "at": [50_800_000, 50_800_000], "place_as_group": false }),
        )])
        .unwrap();
    let doc = engine.design().documents()[0];
    let wire_ends: Vec<crate::geom::V2> = applied
        .diff
        .added
        .iter()
        .filter(|change| change.kind == "wire")
        .flat_map(|change| {
            let id = Kiid::parse(&change.id).unwrap();
            let item = engine.design().screen(doc).items.iter().find(|item| item.uuid() == id).unwrap().clone();
            crate::sch::wires::connection_points(&item, &engine.design().screen(doc).lib_symbols)
        })
        .collect();
    assert!(wire_ends.contains(&crate::geom::V2::new(508_000, 508_000)), "{wire_ends:?}");
    assert!(groups(&engine).len() == 1, "the saved selection's group only");
}

#[test]
fn properties_rename_and_delete_move_the_folder() {
    let (dir, mut engine) = project("props");
    let ids: Vec<String> = schematic_with_resistor(&mut engine).iter().map(Kiid::to_string).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "a" }))]).unwrap();
    let bad = engine.apply_batch(&[call("design_block.set_properties", json!({ "block": "Blocks:a", "name": "x/y" }))]).unwrap_err();
    assert_eq!(bad.error.to_string(), "Illegal character '/' in name 'x/y'.");
    engine
        .apply_batch(&[call("design_block.set_properties", json!({ "block": "Blocks:a", "name": "b", "description": "renamed" }))])
        .unwrap();
    assert!(!block_dir(&dir, "a").exists());
    assert!(block_dir(&dir, "b").join("b.kicad_sch").is_file());
    let info = engine.query("design_block.info", &json!({ "block": "Blocks:b" })).unwrap();
    assert_eq!(info["description"], "renamed");
    engine.apply_batch(&[call("design_block.delete", json!({ "block": "Blocks:b" }))]).unwrap();
    assert!(!block_dir(&dir, "b").exists());
}

fn footprint(pad_net: &str) -> String {
    format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{FOOTPRINT}\") (at 10 10) \
         (property \"Reference\" \"R1\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000011\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"10k\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000012\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"{pad_net}\") (uuid \"dddddddd-0000-4000-8000-000000000013\")))"
    )
}

#[test]
fn a_board_selection_saves_and_places_with_new_uuids_and_nets() {
    let (dir, mut engine) = project("pcb");
    let track = "(segment (start 9 10) (end 0 10) (width 0.25) (layer \"F.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-000000000020\"))";
    engine.apply_batch(&[call("item.add", json!({ "document": "p.kicad_pcb", "text": format!("{} {track}", footprint("SIG")) }))]).unwrap();
    let ids = [FOOTPRINT, "dddddddd-0000-4000-8000-000000000020"];
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "r" }))]).unwrap();
    let text = std::fs::read_to_string(block_dir(&dir, "r").join("r.kicad_pcb")).unwrap();
    let block = crate::pcb::parse_board(&text).unwrap();
    assert_eq!((block.footprints.len(), block.tracks.len()), (1, 1));
    assert!(block.nets.iter().any(|net| net == "SIG"));

    engine
        .apply_batch(&[call("design_block.place", json!({ "block": "Blocks:r", "document": "p.kicad_pcb", "at": [50_000_000, 50_000_000] }))])
        .unwrap();
    let board = engine.design().pcb();
    assert_eq!(board.footprints.len(), 2);
    let placed = board.footprints.iter().find(|footprint| footprint.uuid.to_string() != FOOTPRINT).unwrap();
    assert_eq!(placed.pos, crate::geom::V2::new(51_000_000, 50_000_000), "the track start, 1 mm left of the footprint, is the reference");
    assert_eq!(board.net_name(placed.pads[0].net), "SIG");
    let mut seen = BTreeSet::new();
    for (_, item) in engine.design().board_items() {
        for id in super::super::pcb_item::ids(item) {
            assert!(seen.insert(id), "uuid {id} is held twice");
        }
    }
    let linked: Vec<_> = board.groups.iter().filter(|group| group.lib_id.as_deref() == Some("Blocks:r")).collect();
    assert_eq!(linked.len(), 2, "the saved selection's group and the placed one");
    let group = linked.iter().find(|group| !group.members.contains(&Kiid::parse(FOOTPRINT).unwrap())).unwrap();
    assert!(group.members.contains(&placed.uuid));

    let saved_group = linked.iter().find(|group| group.members.contains(&Kiid::parse(FOOTPRINT).unwrap())).unwrap().uuid;
    let refused = engine.apply_batch(&[call("design_block.save_to_linked", json!({ "group": saved_group.to_string() }))]).unwrap_err();
    assert_eq!(refused.error.to_string(), "Design block 'r' already has a layout.");
    engine.apply_batch(&[call("design_block.save_to_linked", json!({ "group": saved_group.to_string(), "overwrite": true }))]).unwrap();
}

#[test]
fn a_linked_block_updates_from_the_selection_the_sheet_and_the_board() {
    let (dir, mut engine) = project("updates");
    let ids: Vec<String> = schematic_with_resistor(&mut engine).iter().map(Kiid::to_string).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "divider" }))]).unwrap();
    let group = groups(&engine).pop().unwrap().uuid.to_string();
    let added = engine
        .apply_batch(&[call("wire.add", json!({ "document": "p.kicad_sch", "points": [[50_800_000, 20_320_000], [63_500_000, 20_320_000]] }))])
        .unwrap();
    let wire = added.diff.added.iter().find(|change| change.kind == "wire").unwrap().id.clone();
    let update = json!({ "block": "Blocks:divider", "ids": [group.clone(), wire] });
    let refused = engine.apply_batch(&[call("design_block.update_from_selection", update.clone())]).unwrap_err();
    assert_eq!(refused.error.to_string(), "Design block 'divider' already has a schematic.");
    let mut overwrite = update;
    overwrite["overwrite"] = json!(true);
    engine.apply_batch(&[call("design_block.update_from_selection", overwrite)]).unwrap();
    let block_file = block_dir(&dir, "divider").join("divider.kicad_sch");
    let saved = crate::sch::parse_schematic(&std::fs::read_to_string(&block_file).unwrap()).unwrap();
    assert_eq!(saved.items.len(), 3, "the group's two members and the extra wire");
    assert_eq!(groups(&engine).pop().unwrap().members.len(), 3, "the extra wire joins the group");

    engine.apply_batch(&[call("design_block.place_linked", json!({ "group": group, "at": [101_600_000, 50_800_000] }))]).unwrap();
    let placed: Vec<(String, usize)> = groups(&engine).into_iter().map(|group| (group.name, group.members.len())).collect();
    assert_eq!(placed, [("divider".to_string(), 3), ("divider1".to_string(), 3)]);

    let root = engine.design().schematic().hierarchy[0].path.as_string();
    engine
        .apply_batch(&[call("design_block.update_from_sheet", json!({ "block": "Blocks:divider", "sheet": root, "overwrite": true }))])
        .unwrap();
    let sheet = crate::sch::parse_schematic(&std::fs::read_to_string(&block_file).unwrap()).unwrap();
    assert_eq!(sheet.items.len(), engine.design().screen(engine.design().documents()[0]).items.len());

    engine.apply_batch(&[call("design_block.update_from_board", json!({ "block": "Blocks:divider" }))]).unwrap();
    assert!(block_dir(&dir, "divider").join("divider.kicad_pcb").is_file());
    let again = engine.apply_batch(&[call("design_block.update_from_board", json!({ "block": "Blocks:divider" }))]).unwrap_err();
    assert_eq!(again.error.to_string(), "Design block 'divider' already has a layout.");

    engine.apply_batch(&[call("design_block.save_board", json!({ "library": "Blocks" }))]).unwrap();
    let board = std::fs::read_to_string(block_dir(&dir, "p").join("p.kicad_pcb")).unwrap();
    assert_eq!(board, crate::richio::text_mode(&engine.design().render(super::super::DocId::Board)));
}

fn shown_references(engine: &Engine) -> Vec<String> {
    let design = engine.design();
    let doc = design.documents()[0];
    let mut shown: Vec<String> = design
        .screen(doc)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(super::super::sch_create::shown_reference(design, doc, symbol)),
            _ => None,
        })
        .collect();
    shown.sort();
    shown
}

#[test]
fn a_block_placed_with_kept_annotations_or_without_annotation_still_renumbers_its_power_symbols() {
    let (_dir, mut engine) = project("power-keep");
    engine
        .apply_batch(&[
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000] })),
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "power:+5V", "at": [50_800_000, 25_400_000] })),
        ])
        .unwrap();
    assert_eq!(shown_references(&engine), ["#PWR01", "R1"]);
    let ids: Vec<String> = engine.design().screen(engine.design().documents()[0]).items.iter().map(|item| item.uuid().to_string()).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "rail" }))]).unwrap();

    let place = |x: i64, extra: Value| {
        let mut args = json!({ "block": "Blocks:rail", "document": "p.kicad_sch", "at": [x, 76_200_000] });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        call("design_block.place", args)
    };
    engine.apply_batch(&[place(101_600_000, json!({ "keep_annotations": true }))]).unwrap();
    assert_eq!(shown_references(&engine), ["#PWR01", "#PWR02", "R1", "R1"], "the placed resistor keeps R1, the colliding power symbol takes the next number");
    engine.apply_batch(&[place(152_400_000, json!({ "auto_annotate": false }))]).unwrap();
    assert_eq!(shown_references(&engine), ["#PWR01", "#PWR02", "#PWR03", "R1", "R1", "R?"], "without annotation the resistor is not numbered and the power symbol still is");
}

fn part(name: &str, reference: &str, at: i32, uuid: u32) -> String {
    format!(
        "(footprint \"{name}\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-0000000001{uuid:02}\") (at {at} 10) \
         (property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-0000000002{uuid:02}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"v\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-0000000003{uuid:02}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-0000000004{uuid:02}\")))"
    )
}

fn reference_positions(engine: &Engine, members: &[Kiid]) -> Vec<(String, crate::geom::V2)> {
    let footprints = &engine.design().pcb().footprints;
    footprints.iter().filter(|footprint| members.contains(&footprint.uuid)).map(|footprint| (footprint.reference().to_string(), footprint.pos)).collect()
}

#[test]
fn applying_a_linked_layout_moves_the_group_footprints_to_the_block_and_replaces_the_group_routing() {
    let (_dir, mut engine) = project("apply-layout");
    let track = "(segment (start 9 10) (end 0 10) (width 0.25) (layer \"F.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-000000000020\"))";
    let text = format!("{} {} {track}", part("R", "R1", 10, 1), part("C", "C1", 20, 2));
    engine.apply_batch(&[call("item.add", json!({ "document": "p.kicad_pcb", "text": text }))]).unwrap();
    let ids = ["dddddddd-0000-4000-8000-000000000101", "dddddddd-0000-4000-8000-000000000102", "dddddddd-0000-4000-8000-000000000020"];
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "rc" }))]).unwrap();
    let source_group = engine.design().pcb().groups[0].uuid;
    engine
        .apply_batch(&[call("design_block.place_linked", json!({ "group": source_group.to_string(), "at": [50_000_000, 50_000_000] }))])
        .unwrap();
    let placed = engine.design().pcb().groups.iter().find(|group| group.uuid != source_group).unwrap().clone();
    let capacitor = reference_positions(&engine, &placed.members).into_iter().find(|(name, _)| name == "C1").unwrap().1;
    let moved = engine.design().pcb().footprints.iter().find(|footprint| placed.members.contains(&footprint.uuid) && footprint.reference() == "C1").unwrap().uuid;
    engine.apply_batch(&[call("item.move", json!({ "ids": [moved.to_string()], "dx": 7_000_000, "dy": 3_000_000 }))]).unwrap();
    let displaced = reference_positions(&engine, &placed.members).into_iter().find(|(name, _)| name == "C1").unwrap().1;
    assert_ne!(displaced, capacitor);

    let result = engine.apply_batch(&[call("design_block.apply_layout", json!({ "ids": [placed.uuid.to_string()] }))]).unwrap();
    assert_eq!(result.output[0]["applied"], json!(1));
    let after = reference_positions(&engine, &placed.members);
    let at = |name: &str| after.iter().find(|(reference, _)| reference == name).unwrap().1;
    assert_eq!((at("C1").x - at("R1").x, at("C1").y - at("R1").y), (10_000_000, 0), "the capacitor is 10 mm right of the resistor again");
    assert_eq!(engine.design().pcb().tracks.len(), 2, "the source group's track and one copy for the placed group");
    let current = engine.design().pcb().groups.iter().find(|group| group.uuid == placed.uuid).unwrap();
    assert!(current.members.len() >= 3, "the copied track joins the group");

    let refused = engine.apply_batch(&[call("design_block.apply_layout", json!({ "ids": [FOOTPRINT] }))]).unwrap_err();
    assert_eq!(refused.error.to_string(), "No groups with a linked design block are selected.");
}
