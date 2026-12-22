use serde_json::json;

use super::pcb_tests::{board, call};
use super::*;

const PARAMETERS: &str = "(teardrops (best_length_ratio 0.5) (max_length 1) (best_width_ratio 1) (max_width 2) (curved_edges no) (filter_ratio 0.9) (enabled yes) (allow_two_segments yes) (prefer_zone_connections yes))";
const VIA: &str = "dddddddd-0000-4000-8000-000000000001";
const TRACK: &str = "dddddddd-0000-4000-8000-000000000002";
const FAR_VIA: &str = "dddddddd-0000-4000-8000-000000000003";
const FAR_TRACK: &str = "dddddddd-0000-4000-8000-000000000004";
const LEFT: &str = "dddddddd-0000-4000-8000-000000000010";
const RIGHT: &str = "dddddddd-0000-4000-8000-000000000011";
const UP: &str = "dddddddd-0000-4000-8000-000000000012";
const DOWN: &str = "dddddddd-0000-4000-8000-000000000013";

fn via(id: &str, x: f64, y: f64) -> String {
    format!("(via (at {x} {y}) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") {PARAMETERS} (uuid \"{id}\"))")
}

fn track(id: &str, x: f64, y: f64) -> String {
    format!("(segment (start {x} {y}) (end {} {y}) (width 0.2) (layer \"F.Cu\") (net \"N1\") (uuid \"{id}\"))", x + 5.0)
}

fn add(engine: &mut Engine, text: String) {
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))]).unwrap();
}

fn teardrops(engine: &Engine) -> Vec<crate::pcb::zone::Zone> {
    engine.design().pcb().zones.iter().filter(|zone| zone.is_teardrop_area()).map(|zone| (**zone).clone()).collect()
}

fn two_pairs() -> Engine {
    let mut engine = board("teardrop-edit", "");
    add(&mut engine, via(VIA, 10.0, 10.0));
    add(&mut engine, track(TRACK, 10.0, 10.0));
    add(&mut engine, via(FAR_VIA, 60.0, 60.0));
    add(&mut engine, track(FAR_TRACK, 60.0, 60.0));
    engine
}

fn arm(id: &str, from: (f64, f64), to: (f64, f64)) -> String {
    format!("(segment (start {} {}) (end {} {}) (width 0.4) (layer \"F.Cu\") (net \"N1\") (uuid \"{id}\"))", from.0, from.1, to.0, to.1)
}

fn split_t() -> Engine {
    let mut engine = super::pcb_tests::board_with_project("t-fourth-arm", "");
    add(&mut engine, arm(LEFT, (5.0, 10.0), (10.0, 10.0)));
    add(&mut engine, arm(RIGHT, (10.0, 10.0), (15.0, 10.0)));
    add(&mut engine, arm(UP, (10.0, 6.0), (10.0, 10.0)));
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "t_junctions": true }))]).unwrap();
    engine
}

fn assert_distinct_ids(engine: &Engine) {
    let zones = teardrops(engine);
    let ids: std::collections::BTreeSet<_> = zones.iter().map(|zone| zone.uuid).collect();
    assert_eq!(ids.len(), zones.len(), "no two teardrop zones share an id");
}

fn copper_teardrops(engine: &Engine) -> Vec<crate::pcb::zone::Zone> {
    teardrops(engine).into_iter().filter(|zone| zone.is_on_copper_layer()).collect()
}

fn bare_t(name: &str) -> Engine {
    let mut engine = super::pcb_tests::board_with_project(name, "");
    add(&mut engine, arm(LEFT, (5.0, 10.0), (10.0, 10.0)));
    add(&mut engine, arm(RIGHT, (10.0, 10.0), (15.0, 10.0)));
    add(&mut engine, arm(UP, (10.0, 6.0), (10.0, 10.0)));
    engine
}

fn enable_t_junctions() -> Call {
    call("board.edit_teardrops", json!({ "action": "add", "t_junctions": true }))
}

fn pad_footprint(id: u32, at: (f64, f64), shape: &str, size: f64, net: &str) -> String {
    let (footprint, first, second, pad) = (format!("eeeeeeee-0000-4000-8000-{id:012x}"), format!("eeeeeeee-0000-4000-8000-{:012x}", id + 1), format!("eeeeeeee-0000-4000-8000-{:012x}", id + 2), format!("eeeeeeee-0000-4000-8000-{:012x}", id + 3));
    format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{footprint}\") (at {} {}) (property \"Reference\" \"R{id}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"{first}\") (effects (font (size 1 1) (thickness 0.15)))) (property \"Value\" \"1k\" (at 0 2 0) (layer \"F.Fab\") (uuid \"{second}\") (effects (font (size 1 1) (thickness 0.15)))) (pad \"1\" smd {shape} (at 0 0) (size {size} {size}) (layers \"F.Cu\" \"F.Mask\") (net \"{net}\") (uuid \"{pad}\")))",
        at.0, at.1
    )
}

#[test]
fn adding_a_track_to_a_via_with_teardrops_creates_the_teardrop() {
    let engine = two_pairs();
    assert_eq!(teardrops(&engine).len(), 2, "one teardrop for each via and track");
}

#[test]
fn moving_a_via_rebuilds_only_its_teardrop_and_undo_restores_it() {
    let mut engine = two_pairs();
    let before = teardrops(&engine);
    let ids = |zones: &[crate::pcb::zone::Zone]| zones.iter().map(|zone| zone.uuid).collect::<Vec<_>>();
    engine.apply_batch(&[call("item.move", json!({ "ids": [VIA], "dx": 0, "dy": 100_000 }))]).unwrap();
    let after = teardrops(&engine);
    assert_eq!(ids(&before), ids(&after));
    let changed: Vec<_> = before.iter().zip(&after).filter(|(old, new)| old != new).collect();
    assert_eq!(changed.len(), 1, "only the teardrop of the moved via changes");
    engine.undo().unwrap();
    assert_eq!(teardrops(&engine), before);
}

#[test]
fn deleting_a_track_removes_its_teardrop_and_keeps_the_other() {
    let mut engine = two_pairs();
    let before = teardrops(&engine);
    engine.apply_batch(&[call("item.delete", json!({ "ids": [TRACK] }))]).unwrap();
    let after = teardrops(&engine);
    assert_eq!(after.len(), 1);
    assert!(before.contains(&after[0]));
}

#[test]
fn a_saved_t_junction_option_does_not_block_the_specified_action_but_an_explicit_one_does() {
    let mut engine = super::pcb_tests::board_with_project("global-t-junction", "");
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "t_junctions": true }))]).unwrap();
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "specified", "max_length": 2_500_000 }))]).unwrap();
    assert!(engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "specified", "t_junctions": true }))]).is_err());
    let page = engine.query("setup", &json!({ "page": "teardrops" })).unwrap();
    assert_eq!(page["t_junction"]["enabled"], json!(true), "the first add switched the target on");
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "remove" }))]).unwrap();
    let page = engine.query("setup", &json!({ "page": "teardrops" })).unwrap();
    assert_eq!(page["t_junction"]["enabled"], json!(false), "the implicit remove switched the target off through the saved option");
}

#[test]
fn a_fourth_arm_regenerates_every_fillet_of_the_junction_and_deleting_it_restores_the_three_arm_fillets() {
    let mut engine = split_t();
    let copper = |engine: &Engine| teardrops(engine).iter().filter(|zone| zone.is_on_copper_layer()).count();
    assert_eq!(copper(&engine), 2, "the stem has a fillet in each upper corner");
    let three_arms: Vec<_> = teardrops(&engine).iter().map(|zone| (zone.uuid, zone.outline.clone())).collect();
    add(&mut engine, arm(DOWN, (10.0, 10.0), (10.0, 14.0)));
    assert_eq!(copper(&engine), 4, "one fillet in each of the four corners, none left from the three arms");
    assert_distinct_ids(&engine);
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
    engine.apply_batch(&[call("item.delete", json!({ "ids": [DOWN] }))]).unwrap();
    assert_eq!(copper(&engine), 2);
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
    let restored: Vec<_> = teardrops(&engine).iter().map(|zone| (zone.uuid, zone.outline.clone())).collect();
    assert_eq!(restored, three_arms, "the fillets of the three arms come back as they were");
}

#[test]
fn moving_the_crossing_track_of_a_t_regenerates_the_fillets_of_the_stem_that_stayed() {
    let mut engine = super::pcb_tests::board_with_project("t-crossing-moves", "");
    add(&mut engine, arm(LEFT, (5.0, 10.0), (15.0, 10.0)));
    add(&mut engine, arm(UP, (10.0, 6.0), (10.0, 10.0)));
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "t_junctions": true }))]).unwrap();
    let before = teardrops(&engine);
    assert_eq!(before.iter().filter(|zone| zone.is_on_copper_layer()).count(), 2);
    engine.apply_batch(&[call("item.move", json!({ "ids": [LEFT], "dx": 0, "dy": 100_000 }))]).unwrap();
    let after = teardrops(&engine);
    assert_eq!(after.len(), before.len());
    assert_ne!(after.iter().map(|zone| &zone.outline).collect::<Vec<_>>(), before.iter().map(|zone| &zone.outline).collect::<Vec<_>>(), "the junction moved with the crossing track");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
}

#[test]
fn a_zone_fill_with_rules_that_do_not_compile_is_refused_and_changes_nothing() {
    let dir = crate::test_ref::scratch("teardrop-broken-rules");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    std::fs::write(dir.join("b.kicad_dru"), "(version 1)\n(rule \"tight\" (constraint clearance (min 5mm)))\n(rule \"broken\" (constraint clearance (min").unwrap();
    let mut engine = Engine::open(&file).unwrap();
    add(&mut engine, "(segment (start 10 10) (end 15 10) (width 0.2) (layer \"F.Cu\") (net 1) (uuid \"dddddddd-0000-4000-8000-0000000000b1\"))".to_string());
    let before = engine.design().render(DocId::Board);
    let error = engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap_err().to_string();
    assert!(error.contains("custom rules do not compile"), "{error}");
    assert_eq!(engine.design().render(DocId::Board), before);
    let background = engine.zone_fill_input().unwrap().run(&crate::progress_reporter::ProgressReporter::new(0));
    assert!(background.unwrap_err().contains("custom rules do not compile"), "the background fill refuses too");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_zone_and_route_commands_that_refill_refuse_rules_that_do_not_compile_and_say_why() {
    let dir = crate::test_ref::scratch("teardrop-broken-rules-callers");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    std::fs::write(dir.join("b.kicad_dru"), "(version 1)\n(rule \"broken\" (constraint clearance (min").unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let zone = "eeeeeeee-0000-4000-8000-0000000000a1";
    add(&mut engine, format!("(zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"{zone}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 0 0) (xy 5 0) (xy 5 5) (xy 0 5))))"));
    let before = engine.design().render(DocId::Board);
    let error = engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [zone] }))]).unwrap_err().to_string();
    assert!(error.contains("custom rules do not compile"), "{error}");
    assert_eq!(engine.design().render(DocId::Board), before);
    let inputs = super::pcb_route::RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let mut board = engine.design().pcb().clone();
    let error = super::pcb_route_auto::planes::refill(&mut board, &inputs, &super::job::Job::default(), false).unwrap_err();
    assert!(error.contains("custom rules do not compile"), "{error}");
}

#[test]
fn deleting_the_stem_in_the_batch_that_adds_the_fillets_leaves_no_fillet_behind() {
    let mut control = bare_t("t-batch-control");
    control.apply_batch(&[enable_t_junctions()]).unwrap();
    assert_eq!(copper_teardrops(&control).len(), 2, "without the deletion the batch gives the two fillets");
    let mut engine = bare_t("t-batch-delete");
    engine.apply_batch(&[enable_t_junctions(), call("item.delete", json!({ "ids": [UP] }))]).unwrap();
    assert!(copper_teardrops(&engine).is_empty(), "the fillets of a deleted stem are gone");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
}

#[test]
fn a_stem_that_moves_after_its_fillets_were_made_in_the_same_batch_has_the_fillets_of_its_new_place() {
    let mut engine = bare_t("t-add-fill-move");
    engine.apply_batch(&[enable_t_junctions(), call("item.move", json!({ "ids": [UP], "dx": 1_000_000, "dy": 0 }))]).unwrap();
    assert_eq!(copper_teardrops(&engine).len(), 2, "the stem still ends on the crossing track");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
    let mut away = bare_t("t-add-fill-move-away");
    away.apply_batch(&[enable_t_junctions(), call("item.move", json!({ "ids": [UP], "dx": 0, "dy": -1_000_000 }))]).unwrap();
    assert!(copper_teardrops(&away).is_empty(), "a stem 1 mm off the crossing track has no fillet");
    assert_the_teardrops_of_a_full_rebuild(&away, None);
}

#[test]
fn a_via_of_the_same_net_added_at_a_junction_replaces_its_fillets_and_deleting_it_brings_them_back() {
    const PLAIN_VIA: &str = "dddddddd-0000-4000-8000-0000000000c1";
    let mut engine = split_t();
    let before: Vec<_> = teardrops(&engine).iter().map(|zone| (zone.uuid, zone.outline.clone())).collect();
    add(&mut engine, format!("(via (at 10 10) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"{PLAIN_VIA}\"))"));
    let with_via: Vec<_> = teardrops(&engine).iter().map(|zone| (zone.uuid, zone.outline.clone())).collect();
    assert_ne!(with_via, before, "the junction is a via contact now and the fillets of the bare junction are gone");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
    engine.apply_batch(&[call("item.delete", json!({ "ids": [PLAIN_VIA] }))]).unwrap();
    let restored: Vec<_> = teardrops(&engine).iter().map(|zone| (zone.uuid, zone.outline.clone())).collect();
    assert_eq!(restored, before);
}

#[test]
fn deleting_a_pad_that_sits_beside_a_t_regenerates_the_fillets_of_the_t() {
    let mut engine = bare_t("t-pad-beside");
    add(&mut engine, pad_footprint(0x100, (11.0, 9.0), "circle", 0.9, "N1"));
    engine.apply_batch(&[enable_t_junctions()]).unwrap();
    let with_pad = copper_teardrops(&engine).len();
    engine.apply_batch(&[call("item.delete", json!({ "ids": ["eeeeeeee-0000-4000-8000-000000000100"] }))]).unwrap();
    assert_eq!(copper_teardrops(&engine).len(), 2, "the two fillets of the bare T, {with_pad} with the pad beside it");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
    assert_distinct_ids(&engine);
}

#[test]
fn deleting_a_square_pad_under_the_corner_of_a_diagonal_t_gives_the_fillets_of_a_board_that_never_had_it() {
    const PAD: &str = "eeeeeeee-0000-4000-8000-000000000200";
    let diagonal = |name: &str| {
        let mut engine = super::pcb_tests::board_with_project(name, "");
        add(&mut engine, arm(LEFT, (7.0, 13.0), (13.0, 7.0)));
        add(&mut engine, format!("(segment (start 10 10) (end 13 13) (width 0.2) (layer \"F.Cu\") (net \"N1\") (uuid \"{UP}\"))"));
        engine
    };
    let outlines = |engine: &Engine| {
        let mut all: Vec<_> = copper_teardrops(engine).iter().map(|zone| (zone.uuid, zone.outline.clone())).collect();
        all.sort_by_key(|(id, _)| *id);
        all
    };
    let mut never = diagonal("t-square-pad-never");
    never.apply_batch(&[enable_t_junctions()]).unwrap();
    let mut engine = diagonal("t-square-pad");
    add(&mut engine, pad_footprint(0x200, (9.05, 9.05), "rect", 2.0, "N1"));
    engine.apply_batch(&[enable_t_junctions()]).unwrap();
    engine.apply_batch(&[call("item.delete", json!({ "ids": [PAD] }))]).unwrap();
    assert!(!copper_teardrops(&never).is_empty());
    assert_eq!(outlines(&engine), outlines(&never), "with the pad gone the fillets are those of the board that never had it");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
}

#[test]
fn a_fillet_that_was_moved_off_the_id_of_a_deleted_table_cell_gets_its_own_id_back() {
    const TABLE: &str = "dddddddd-0000-4000-8000-0000000000d1";
    let own: Vec<Kiid> = copper_teardrops(&split_t()).iter().map(|zone| zone.uuid).collect();
    assert_eq!(own.len(), 2);
    let mut engine = bare_t("t-table-cell");
    add(&mut engine, format!("(table (column_count 1) (uuid \"{TABLE}\") (layer \"Dwgs.User\") (border (external yes) (header yes) (stroke (width 0.15) (type solid))) (separators (rows no) (cols yes) (stroke (width 0.1) (type solid))) (column_widths 6) (row_heights 3) (cells (table_cell \"c\" (start 30 30) (end 36 33) (margins 1 1 1 1) (span 1 1) (layer \"Dwgs.User\") (uuid \"{}\") (effects (font (size 1.27 1.27)) (justify left)))))", own[0]));
    engine.apply_batch(&[enable_t_junctions()]).unwrap();
    let moved: Vec<Kiid> = copper_teardrops(&engine).iter().map(|zone| zone.uuid).collect();
    assert_eq!(moved.len(), 2);
    assert!(!moved.contains(&own[0]), "the id of the table cell stays with the cell");
    assert_distinct_ids(&engine);
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
    engine.apply_batch(&[call("item.delete", json!({ "ids": [TABLE] }))]).unwrap();
    let mut back: Vec<Kiid> = copper_teardrops(&engine).iter().map(|zone| zone.uuid).collect();
    back.sort();
    let mut own = own;
    own.sort();
    assert_eq!(back, own, "with the table gone the fillet has its own id again, as a full rebuild gives it");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
}

#[test]
fn group_leaves_out_a_teardrop_zone_that_the_file_holds() {
    use super::pcb_tests::{line, line_id};
    let zone_id = "eeeeeeee-0000-4000-8000-000000000001";
    let zone = format!("(zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"{zone_id}\") (hatch none 0.1) (attr (teardrop (type padvia))) (connect_pads yes (clearance 0)) (min_thickness 0.0254) (fill yes) (polygon (pts (xy 0 0) (xy 1 0) (xy 1 1))))");
    let empty = crate::pcb::write_board(&crate::pcb::board::Board::default());
    let dir = crate::test_ref::scratch("teardrop-group");
    let file = dir.join("b.kicad_pcb");
    let end = empty.rfind(')').unwrap();
    std::fs::write(&file, format!("{}{}\n{}\n{zone}\n)\n", &empty[..end], line(1, 0.0, 1.0, 0.0), line(2, 0.0, 1.0, 1.0))).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), zone_id] }))]).is_err());
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), zone_id, line_id(2)] }))]).unwrap();
    let group = engine.design().parent_group(DocId::Board, Kiid::parse(&line_id(1)).unwrap()).unwrap();
    assert_eq!(engine.design().parent_group(DocId::Board, Kiid::parse(&line_id(2)).unwrap()), Some(group));
    assert_eq!(engine.design().parent_group(DocId::Board, Kiid::parse(zone_id).unwrap()), None);
}

#[test]
fn the_ids_of_a_fillet_do_not_depend_on_which_junction_was_edited_before() {
    let (first, second) = ((("dddddddd-0000-4000-8000-000000000110", "dddddddd-0000-4000-8000-000000000111"), "dddddddd-0000-4000-8000-000000000112"), (("dddddddd-0000-4000-8000-000000000120", "dddddddd-0000-4000-8000-000000000121"), "dddddddd-0000-4000-8000-000000000122"));
    let mut engine = super::pcb_tests::board_with_project("t-history-free-ids", "");
    for (((left, right), up), y) in [(first, 10.0), (second, 30.0)] {
        add(&mut engine, arm(left, (5.0, y), (10.0, y)));
        add(&mut engine, arm(right, (10.0, y), (15.0, y)));
        add(&mut engine, arm(up, (10.0, y - 4.0), (10.0, y)));
    }
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "t_junctions": true }))]).unwrap();
    assert_eq!(copper_teardrops(&engine).len(), 4);
    assert_distinct_ids(&engine);
    engine.apply_batch(&[call("item.delete", json!({ "ids": [first.0.0, first.0.1, first.1] }))]).unwrap();
    assert_eq!(copper_teardrops(&engine).len(), 2, "the second junction keeps its fillets");
    assert_the_teardrops_of_a_full_rebuild(&engine, None);
}

#[test]
fn locking_a_via_leaves_the_teardrops_alone() {
    let mut engine = two_pairs();
    let before = teardrops(&engine);
    engine.apply_batch(&[call("item.set", json!({ "id": VIA, "property": "locked", "value": true }))]).unwrap();
    assert_eq!(teardrops(&engine), before);
}

fn assert_the_teardrops_of_a_full_rebuild(engine: &Engine, rules: Option<&str>) {
    let mut rebuilt = engine.design().pcb().clone();
    let project = engine.project.as_ref().map_or_else(|| crate::project::project_file::ProjectFile::parse("{}").unwrap(), |project| project.file.clone());
    let other_ids = foreign_ids(engine.design().reader_ids(DocId::Board), engine.design().pcb());
    crate::pcb::zone_fill::update_board_teardrops(&mut rebuilt, std::path::Path::new("none.kicad_pcb"), &project, rules, "", &other_ids).unwrap();
    free_teardrop_ids(&mut rebuilt, other_ids);
    let full: Vec<_> = rebuilt.zones.iter().filter(|zone| zone.is_teardrop_area()).collect();
    let incremental = teardrops(engine);
    assert_eq!(full.len(), incremental.len());
    for zone in full {
        let found = incremental.iter().find(|other| other.uuid == zone.uuid).expect("the same teardrop ids");
        assert_eq!(found.outline, zone.outline, "the outline of the incremental teardrop is the one of the full rebuild");
        assert_eq!(found.priority, zone.priority);
    }
}

fn near_the_first_via(engine: &Engine) -> Vec<crate::pcb::zone::Zone> {
    teardrops(engine).into_iter().filter(|zone| zone.outline[0].points.iter().all(|point| point.x < 30_000_000)).collect()
}

fn teardrop_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("(zone") {
        let start = from + at;
        let mut depth = 0;
        let mut end = start;
        for (offset, character) in text[start..].char_indices() {
            match character {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = start + offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if text[start..end].contains("(teardrop") {
            blocks.push(text[start..end].to_string());
        }
        from = end;
    }
    blocks
}

fn pair_batch(near: (&str, &str), far: (&str, &str)) -> Vec<Call> {
    let add = |text: String| call("item.add", json!({ "document": "b.kicad_pcb", "text": text }));
    vec![add(via(near.0, 10.0, 10.0)), add(track(near.1, 10.0, 10.0)), add(via(far.0, 60.0, 60.0)), add(track(far.1, 60.0, 60.0))]
}

#[test]
fn two_translated_pairs_created_together_take_the_priorities_of_kicad_by_their_combined_ids() {
    const LOW: (&str, &str) = ("dddddddd-0000-4000-8000-000000000001", "dddddddd-0000-4000-8000-000000000002");
    const HIGH: (&str, &str) = ("dddddddd-0000-4000-8000-00000000000b", "dddddddd-0000-4000-8000-00000000000c");
    let mut engine = board("teardrop-priorities", "");
    engine.apply_batch(&pair_batch(LOW, HIGH)).unwrap();
    let priorities = |engine: &Engine| {
        let near = near_the_first_via(engine);
        let far: Vec<_> = teardrops(engine).into_iter().filter(|zone| !near.contains(zone)).collect();
        (near[0].priority, far[0].priority)
    };
    assert_eq!(priorities(&engine), (30000, 30001), "the pair with the lower combined id comes first (0x01 ^ 0x02 = 0x03 against 0x0b ^ 0x0c = 0x07)");
    let mut swapped = board("teardrop-priorities-swapped", "");
    swapped.apply_batch(&pair_batch(HIGH, LOW)).unwrap();
    assert_eq!(priorities(&swapped), (30001, 30000), "the far pair now has the lower combined id");
    let ids: Vec<Kiid> = near_the_first_via(&engine).iter().map(|zone| zone.uuid).collect();
    let combined = Kiid::combine(&Kiid::parse(LOW.1).unwrap(), &Kiid::parse(LOW.0).unwrap());
    assert_eq!(ids, vec![combined], "the id of a teardrop is the combination of the ids of its track and via");
}

fn loaded_pairs(name: &str) -> Engine {
    let made = two_pairs();
    let dir = crate::test_ref::scratch(name);
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(made.design().pcb())).unwrap();
    std::fs::write(dir.join("b.kicad_pro"), "{}").unwrap();
    let engine = Engine::open(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    engine
}

const DWGS_LINE: &str = "(gr_line (start 20 20) (end 25 20) (stroke (width 0.1) (type default)) (layer \"Dwgs.User\") (uuid \"dddddddd-0000-4000-8000-0000000000a5\"))";

#[test]
fn a_teardrop_loaded_from_a_file_keeps_its_saved_bytes_when_an_unrelated_drawing_is_added() {
    let mut engine = loaded_pairs("teardrop-loaded-bytes");
    let before = teardrop_blocks(&crate::pcb::write_board(engine.design().pcb()));
    assert_eq!(before.len(), 2);
    add(&mut engine, DWGS_LINE.to_string());
    assert_eq!(teardrop_blocks(&crate::pcb::write_board(engine.design().pcb())), before);
}

#[test]
fn the_teardrop_of_kicads_issue_24649_board_keeps_its_saved_bytes_when_a_dwgs_user_line_is_added() {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let source = std::path::PathBuf::from(reference).join("kicad/qa/data/pcbnew/issue24649.kicad_pcb");
    let dir = crate::test_ref::scratch("teardrop-issue24649");
    let file = dir.join("issue24649.kicad_pcb");
    std::fs::copy(&source, &file).unwrap();
    for extension in ["kicad_pro", "kicad_dru"] {
        let companion = source.with_extension(extension);
        if companion.exists() {
            std::fs::copy(&companion, file.with_extension(extension)).unwrap();
        }
    }
    let mut engine = Engine::open(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let before = teardrop_blocks(&crate::pcb::write_board(engine.design().pcb()));
    assert!(!before.is_empty(), "the board holds the teardrop that the issue is about");
    let line = "(gr_line (start 101 100) (end 105 100) (stroke (width 0.1) (type default)) (layer \"Dwgs.User\") (uuid \"dddddddd-0000-4000-8000-0000000000a6\"))";
    engine.apply_batch(&[call("item.add", json!({ "document": "issue24649.kicad_pcb", "text": line }))]).unwrap();
    assert_eq!(teardrop_blocks(&crate::pcb::write_board(engine.design().pcb())), before);
}

#[test]
fn teardrops_that_board_delete_items_removed_stay_removed_until_their_owners_change() {
    let mut engine = two_pairs();
    assert_eq!(teardrops(&engine).len(), 2);
    engine.apply_batch(&[call("board.delete_items", json!({ "teardrops": true }))]).unwrap();
    assert!(teardrops(&engine).is_empty());
    add(&mut engine, DWGS_LINE.to_string());
    assert!(teardrops(&engine).is_empty(), "an unrelated edit does not bring them back");
    engine.apply_batch(&[call("item.move", json!({ "ids": [VIA], "dx": 0, "dy": 100_000 }))]).unwrap();
    assert_eq!(teardrops(&engine).len(), 1, "moving the via gives its teardrop again, as KiCad's commit does");
}

#[test]
fn the_net_that_connectivity_gives_a_via_after_the_edit_is_the_net_of_its_teardrop() {
    let mut engine = board("teardrop-propagated-net", "");
    add(&mut engine, via(VIA, 10.0, 10.0));
    add(&mut engine, track(TRACK, 10.0, 10.0));
    add(&mut engine, "(segment (start 15 10) (end 60 10) (width 0.2) (layer \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-0000000000e1\"))".to_string());
    assert_eq!(teardrops(&engine).len(), 1);
    add(&mut engine, pad_footprint(0x300, (60.0, 10.0), "circle", 0.9, "N2"));
    let board = engine.design().pcb();
    let via_net = board.tracks.iter().find_map(|track| match track {
        crate::pcb::track::BoardTrack::Via(via) => Some(via.net),
        _ => None,
    });
    let nets: Vec<i32> = teardrops(&engine).iter().map(|zone| zone.net).collect();
    assert_eq!(nets, vec![via_net.unwrap()], "the teardrop follows the net of the via");
    assert_eq!(board.net_name(via_net.unwrap()), "N2", "the pad propagated its net to the tracks and the via");
}

#[test]
fn a_move_after_the_global_teardrop_command_in_the_same_batch_is_seen() {
    let plain = "(via (at 10 10) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000001\"))";
    let batch = |moves: bool| {
        let mut engine = super::pcb_tests::board_with_project("teardrop-batch-move", "");
        add(&mut engine, plain.to_string());
        add(&mut engine, track(TRACK, 10.0, 10.0));
        let mut calls = vec![call("board.edit_teardrops", json!({ "action": "add", "vias": true }))];
        if moves {
            calls.push(call("item.move", json!({ "ids": [VIA], "dx": 0, "dy": 10_000_000 })));
        }
        engine.apply_batch(&calls).unwrap();
        teardrops(&engine).len()
    };
    assert_eq!(batch(false), 1, "the via at the end of the track has a teardrop");
    assert_eq!(batch(true), 0, "the via moved away from the track has none");
}

#[test]
fn a_teardrop_is_unfilled_by_an_unfill_that_follows_the_move_of_its_via_in_the_same_batch() {
    let mut engine = two_pairs();
    engine.apply_batch(&[call("item.move", json!({ "ids": [VIA], "dx": 0, "dy": 100_000 })), call("zone.unfill", json!({}))]).unwrap();
    let near = near_the_first_via(&engine);
    assert_eq!(near.len(), 1);
    assert!(near.iter().all(|zone| !zone.is_filled), "the teardrop that the move gave is unfilled by the unfill after it");
}

#[test]
fn custom_rules_that_are_not_saved_yet_decide_the_edge_clearance_of_a_new_teardrop() {
    let mut engine = board("teardrop-memory-rules", "");
    engine.apply_batch(&[call("drc_rules.set", json!({ "text": "(version 1)\n(rule \"wide\" (constraint edge_clearance (min 0.7mm)))\n" }))]).unwrap();
    add(&mut engine, "(gr_line (start 5 10.9) (end 20 10.9) (stroke (width 0.1) (type default)) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-0000000000a2\"))".to_string());
    add(&mut engine, via(VIA, 10.0, 10.0));
    add(&mut engine, track(TRACK, 10.0, 10.0));
    let narrowed = teardrops(&engine);
    assert_eq!(narrowed.len(), 1);
    assert!(narrowed[0].outline[0].points.iter().all(|point| point.y <= 10_200_000), "the teardrop keeps 0.7 mm from the edge");
}

#[test]
fn a_keepout_for_tracks_changes_the_fillets_of_a_t_and_leaves_an_ordinary_teardrop_as_kicad_does() {
    let outlines = |engine: &Engine, near: bool| {
        let mut all: Vec<_> = copper_teardrops(engine).into_iter().filter(|zone| zone.outline[0].points.iter().all(|point| (point.x < 20_000_000) == near)).map(|zone| (zone.uuid, zone.outline)).collect();
        all.sort_by_key(|(id, _)| *id);
        all
    };
    let keepout = |id: &str, x: f64, y: f64| format!("(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"{id}\") (hatch edge 0.5) (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (polygon (pts (xy {x} {y}) (xy {} {y}) (xy {} {}) (xy {x} {}))))", x + 2.0, x + 2.0, y + 4.0, y + 4.0);
    let mut engine = split_t();
    add(&mut engine, via(VIA, 30.0, 30.0));
    add(&mut engine, track(TRACK, 30.0, 30.0));
    let (t_before, via_before) = (outlines(&engine, true), outlines(&engine, false));
    assert_eq!((t_before.len(), via_before.len()), (2, 1));
    add(&mut engine, keepout("dddddddd-0000-4000-8000-0000000000a1", 10.3, 8.0));
    add(&mut engine, keepout("dddddddd-0000-4000-8000-0000000000a7", 30.7, 28.0));
    assert_ne!(outlines(&engine, true), t_before, "a fillet that reaches the keepout is cut back or gone");
    assert_eq!(outlines(&engine, false), via_before, "the teardrop of the via keeps its copper in the keepout: KiCad regenerates it only for its own copper");
}

#[test]
fn turning_t_junctions_on_and_off_in_board_setup_updates_only_the_fillets_and_undo_restores_them() {
    let mut engine = bare_t("t-setup-toggle");
    add(&mut engine, via(VIA, 60.0, 60.0));
    add(&mut engine, track(TRACK, 60.0, 60.0));
    let before = crate::pcb::write_board(engine.design().pcb());
    assert_eq!(teardrop_blocks(&before).len(), 1);
    let toggle = |enabled: bool| call("teardrops.set", json!({ "t_junction": { "enabled": enabled } }));
    engine.apply_batch(&[toggle(true)]).unwrap();
    let enabled = crate::pcb::write_board(engine.design().pcb());
    assert_eq!(teardrop_blocks(&enabled).len(), 3);
    engine.apply_batch(&[toggle(false)]).unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), enabled);
}

#[test]
fn reopening_a_t_and_editing_an_unrelated_drawing_does_not_duplicate_its_fillets() {
    let made = split_t();
    let dir = crate::test_ref::scratch("teardrop-loaded-t");
    let file = dir.join("b.kicad_pcb");
    let saved = crate::pcb::write_board(made.design().pcb());
    assert_eq!(teardrop_blocks(&saved).len(), 2);
    std::fs::write(&file, &saved).unwrap();
    std::fs::write(dir.join("b.kicad_pro"), made.project.as_ref().unwrap().file.write()).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    add(&mut engine, DWGS_LINE.to_owned());
    assert_eq!(teardrop_blocks(&crate::pcb::write_board(engine.design().pcb())), teardrop_blocks(&saved));
    engine.apply_batch(&[call("teardrops.set", json!({ "t_junction": { "enabled": false } }))]).unwrap();
    assert_eq!(teardrops(&engine).len(), 0);
}
