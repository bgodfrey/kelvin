use std::path::PathBuf;
use super::*;

mod agent;
mod identities;
mod coverage;
mod library;
mod paging;
mod saved;
mod grid;
mod spatial;
pub(crate) mod narrow;
mod scoped;
mod wires;
mod holes;
mod shapes;
mod stale;

fn copied(project: &str, stem: &str) -> PathBuf {
    copied_from(&format!("demos/{project}"), stem, project)
}

fn qa(stem: &str) -> PathBuf {
    copied_from("qa/data/pcbnew", stem, &format!("qa-{stem}"))
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Vec<Scratch>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn scratch(name: &str) -> PathBuf {
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("main").rsplit("::").next().unwrap_or("main");
    let dir = crate::test_ref::scratch(&format!("ax-{test}-{name}"));
    SCRATCH.with(|held| held.borrow_mut().push(Scratch(dir.clone())));
    dir
}

fn changed(board: &std::path::Path, name: &str, added: &str, rules: &str) -> PathBuf {
    let dir = scratch(name);
    let stem = board.file_stem().unwrap().to_str().unwrap();
    let text = std::fs::read_to_string(board).unwrap();
    let end = text.trim_end().rfind(')').unwrap();
    std::fs::write(dir.join(format!("{stem}.kicad_pcb")), format!("{}{added}\n)\n", &text[..end])).unwrap();
    std::fs::copy(board.with_extension("kicad_pro"), dir.join(format!("{stem}.kicad_pro"))).unwrap();
    std::fs::write(dir.join(format!("{stem}.kicad_dru")), rules).unwrap();
    dir.join(format!("{stem}.kicad_pcb"))
}

fn copied_from(folder: &str, stem: &str, name: &str) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad").join(folder);
    let dir = scratch(name);
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        let path = entry.path();
        let wanted = path.file_stem().is_some_and(|name| name == stem) && path.extension().is_some_and(|ext| ext == "kicad_pcb" || ext == "kicad_pro" || ext == "kicad_dru");
        if wanted {
            std::fs::copy(&path, dir.join(entry.file_name())).unwrap();
        }
    }
    dir.join(format!("{stem}.kicad_pcb"))
}

#[test]
fn a_check_without_library_tables_says_that_the_library_checks_were_skipped() {
    let dir = scratch("no-lib-tables");
    for name in ["sym-lib-table", "fp-lib-table"] {
        std::fs::write(dir.join(name), format!("({} (version 7))", name.replace('-', "_"))).unwrap();
    }
    assert_eq!(super::check::library_line_at(Some(&dir), None, false), "skipped (no library table)");
    let with_table = scratch("one-lib-table");
    std::fs::write(with_table.join("sym-lib-table"), "(sym_lib_table\n\t(version 7)\n\t(lib (name \"Mine\") (type \"KiCad\") (uri \"libs\") (options \"\") (descr \"Mine d\"))\n)\n").unwrap();
    assert_eq!(super::check::library_line_at(Some(&dir), Some(&with_table), true), "ran against 1 symbol and 0 footprint libraries");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let engine = Engine::open(&file).unwrap();
    let report = checked(&engine, CheckArgs::default());
    let expected = super::check::library_line_at(crate::project::user_settings_dir().as_deref(), Some(&dir), false);
    assert_eq!(report.library_checks, Some(expected));
}

fn checked(engine: &Engine, args: CheckArgs) -> Report {
    engine.ax().check(&CheckArgs { per_rule: Some(usize::MAX), ..args }).unwrap().run()
}

fn items_of(report: &Report, rule: &str) -> Vec<String> {
    report.rules.iter().filter(|group| group.rule == rule).flat_map(|group| group.violations.iter().map(|spot| spot.items.clone())).collect()
}

fn spots(report: &Report, rules: &[&str]) -> Vec<(String, String, i64, i64)> {
    let mut spots: Vec<_> = report
        .rules
        .iter()
        .filter(|group| rules.contains(&group.rule))
        .flat_map(|group| group.violations.iter().map(move |spot| (group.rule.to_owned(), spot.items.clone(), (spot.x * 1e4).round() as i64, (spot.y * 1e4).round() as i64)))
        .collect();
    spots.sort();
    spots
}

fn inside(spots: &[(String, String, i64, i64)], [x1, y1, x2, y2]: [f64; 4]) -> Vec<(String, String, i64, i64)> {
    let within = |value: i64, low: f64, high: f64| (low * 1e4).round() as i64 <= value && value <= (high * 1e4).round() as i64;
    spots.iter().filter(|(_, _, x, y)| within(*x, x1, x2) && within(*y, y1, y2)).cloned().collect()
}

fn whole_project(project: &str) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos").join(project);
    let dir = scratch(project);
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    dir.join(format!("{project}.kicad_pro"))
}

fn renamed(engine: &mut Engine, args: serde_json::Value) -> Result<Edited, AxError> {
    edit(engine, &[Call { command: "field.set".into(), args }], false, Author::Agent { name: "test".into() })
}

#[test]
fn a_reference_edit_on_a_shared_sheet_acts_on_the_named_instance() {
    let mut engine = Engine::open(&whole_project("complex_hierarchy")).unwrap();
    let sheet_of = |engine: &Engine, reference: &str| engine.ax().names().symbols(reference).unwrap()[0].sheet;
    let (first, second) = (sheet_of(&engine, "R201"), sheet_of(&engine, "R301"));
    assert_ne!(first, second, "R201 and R301 are one symbol on two sheets");
    renamed(&mut engine, serde_json::json!({ "id": "R301", "field": "Reference", "text": "R399" })).unwrap();
    let is_symbol = |engine: &Engine, reference: &str| engine.ax().names().is_symbol(reference);
    assert!(is_symbol(&engine, "R399") && is_symbol(&engine, "R201") && !is_symbol(&engine, "R301"));
    let uuid = engine.ax().names().symbols("R201").unwrap()[0].uuid;
    let page = engine.design().schematic.as_ref().unwrap().hierarchy[second].page_number.clone();
    renamed(&mut engine, serde_json::json!({ "id": format!("id:{uuid}"), "field": "Reference", "text": "R398", "page": page })).unwrap();
    assert!(is_symbol(&engine, "R398") && is_symbol(&engine, "R201") && !is_symbol(&engine, "R399"));
    let refused = renamed(&mut engine, serde_json::json!({ "id": format!("id:{uuid}"), "field": "Reference", "text": "R397", "page": "99" })).unwrap_err();
    assert!(refused.cause.contains("page number"), "{refused:?}");
}

#[test]
fn a_reference_edit_on_shared_sheets_with_one_page_number_acts_on_the_named_instance() {
    let mut engine = Engine::open(&whole_project("complex_hierarchy")).unwrap();
    let path_of = |engine: &Engine, reference: &str| {
        let sheet = engine.ax().names().symbols(reference).unwrap()[0].sheet;
        engine.design().schematic.as_ref().unwrap().hierarchy[sheet].clone()
    };
    let (first, second) = (path_of(&engine, "R201"), path_of(&engine, "R301"));
    let sheet_symbol = second.path.0.last().unwrap().to_string();
    engine.apply_batch(&[Call { command: "sheet.set_page_number".into(), args: serde_json::json!({ "id": sheet_symbol, "page": first.page_number }) }]).unwrap();
    assert_eq!(path_of(&engine, "R301").page_number, first.page_number, "both instances are on one page number");
    let reply = renamed(&mut engine, serde_json::json!({ "id": "R301", "field": "Reference", "text": "R399" })).unwrap();
    let listed: Vec<&str> = reply.items.iter().map(|changed| changed.item.as_str()).collect();
    assert_eq!(listed, ["R301"], "the reply names the instance that the call named");
    assert_eq!(path_of(&engine, "R399").path, second.path, "the named instance is renamed");
    assert_eq!(path_of(&engine, "R201").path, first.path, "the other instance keeps its reference");
    let uuid = engine.ax().names().symbols("R201").unwrap()[0].uuid;
    let refused = renamed(&mut engine, serde_json::json!({ "id": format!("id:{uuid}"), "field": "Reference", "text": "R397", "page": first.page_number })).unwrap_err();
    assert!(refused.cause.contains("sheet path") && refused.cause.contains(&second.path.as_string()), "{refused:?}");
    renamed(&mut engine, serde_json::json!({ "id": format!("id:{uuid}"), "field": "Reference", "text": "R398", "page": second.path.as_string() })).unwrap();
    assert_eq!(path_of(&engine, "R398").path, second.path);
    assert_eq!(path_of(&engine, "R201").path, first.path);
}

#[test]
fn every_schematic_command_with_a_page_refuses_a_page_number_two_sheets_share() {
    let mut engine = Engine::open(&whole_project("complex_hierarchy")).unwrap();
    let path_of = |engine: &Engine, reference: &str| {
        let sheet = engine.ax().names().symbols(reference).unwrap()[0].sheet;
        engine.design().schematic.as_ref().unwrap().hierarchy[sheet].clone()
    };
    let (first, second) = (path_of(&engine, "R201"), path_of(&engine, "R301"));
    let sheet_symbol = second.path.0.last().unwrap().to_string();
    engine.apply_batch(&[Call { command: "sheet.set_page_number".into(), args: serde_json::json!({ "id": sheet_symbol, "page": first.page_number }) }]).unwrap();
    let clear = |page: String| Call { command: "annotation.clear".into(), args: serde_json::json!({ "scope": "sheet", "document": "ampli_ht.kicad_sch", "page": page, "recursive": false }) };
    let refused = format!("{:?}", engine.apply_batch(&[clear(first.page_number.clone())]).unwrap_err());
    assert!(refused.contains(&first.path.as_string()) && refused.contains(&second.path.as_string()), "{refused}");
    for (command, args) in [
        ("schematic.annotate", serde_json::json!({ "scope": "sheet", "document": "ampli_ht.kicad_sch", "page": first.page_number, "reset": true })),
        ("symbol.fields_table", serde_json::json!({ "scope": "sheet", "document": "ampli_ht.kicad_sch", "page": first.page_number })),
    ] {
        let answer = match crate::core::find_command(command) {
            Some(_) => format!("{:?}", engine.apply_batch(&[Call { command: command.into(), args }]).unwrap_err()),
            None => format!("{:?}", engine.query(command, &args).unwrap_err()),
        };
        assert!(answer.contains(&second.path.as_string()), "{command}: {answer}");
    }
    engine.apply_batch(&[clear(second.path.as_string())]).unwrap();
    let names = engine.ax();
    assert!(names.names().is_symbol("R201") && !names.names().is_symbol("R301"), "only the instance on {} is cleared", second.path.as_string());
}

type Marker = (&'static str, i32, i32, Vec<crate::kiid::Kiid>, String);

fn markers(scene: &super::scene::Scene) -> Vec<Marker> {
    let mut markers: Vec<Marker> = scene.global.iter().chain(&scene.local).map(|found| (found.code, found.position.x, found.position.y, found.uuids.clone(), found.detail.clone())).collect();
    markers.sort();
    markers
}

fn in_mm(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Number(number) => serde_json::Value::String(format!("{number}mm")),
        serde_json::Value::Array(items) => serde_json::Value::Array(items.into_iter().map(in_mm).collect()),
        other => other,
    }
}

fn edited(engine: &mut Engine, mut calls: serde_json::Value) {
    for call in calls.as_array_mut().unwrap() {
        for arg in call["args"].as_object_mut().unwrap().values_mut() {
            *arg = in_mm(arg.take());
        }
    }
    let calls: Vec<crate::core::Call> = serde_json::from_value(calls).unwrap();
    let resolved = engine.ax().resolve(&calls).unwrap();
    engine.apply(crate::core::Transaction { label: "scripted".to_owned(), author: crate::core::Author::Human, calls: resolved }).unwrap();
}

fn near_track(engine: &Engine, part: &str, skip: usize) -> String {
    let ax = engine.ax();
    let board = ax.board().unwrap();
    let around = ax.names().whole_boxes(board)[ax.names().part(part).unwrap() as usize].inflated_by(3_000_000);
    let track = board
        .tracks
        .iter()
        .zip(ax.names().track_boxes(board))
        .filter(|(track, bbox)| matches!(track, crate::pcb::track::BoardTrack::Track(_)) && bbox.intersects(&around))
        .nth(skip)
        .unwrap_or_else(|| panic!("a track near {part}"));
    format!("id:{}", track.0.uuid())
}

fn any_via(engine: &Engine) -> Option<String> {
    let ax = engine.ax();
    let via = ax.board().unwrap().tracks.iter().find(|track| matches!(track, crate::pcb::track::BoardTrack::Via(_)))?;
    Some(format!("id:{}", via.uuid()))
}

fn step_equals_full(engine: &mut Engine, base: &super::scene::Scene, about: &str, calls: Option<serde_json::Value>) -> super::scene::Scene {
    use super::scene::Scene;
    match calls {
        Some(calls) => edited(engine, calls),
        None => {
            engine.undo().expect("the history has an entry");
        }
    }
    let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(base));
    let full = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert!(updated.dirty().is_some_and(|boxes| boxes > 0), "{about}: the scene was rebuilt whole: {updated:?}");
    let (updated_markers, full_markers) = (markers(&updated), markers(&full));
    let only_updated: Vec<_> = updated_markers.iter().filter(|marker| !full_markers.contains(marker)).collect();
    let only_full: Vec<_> = full_markers.iter().filter(|marker| !updated_markers.contains(marker)).collect();
    assert!(updated_markers == full_markers, "{about}: only in the update {only_updated:#?}; only in the full run {only_full:#?}");
    updated
}

fn updated_equals_full(project: &str, stem: &str, parts: [&str; 2]) {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied(project, stem)).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let track = near_track(&engine, parts[0], 0);
    let deleted = near_track(&engine, parts[0], 1);
    let via = any_via(&engine);
    let steps: Vec<(&str, Option<serde_json::Value>)> = vec![
        ("move a part", Some(serde_json::json!([{ "command": "item.move", "args": { "ids": [parts[0]], "dx": 0.3, "dy": 0.2 } }]))),
        ("move another part", Some(serde_json::json!([{ "command": "item.move", "args": { "ids": [parts[1]], "dx": -0.5, "dy": 0.0 } }]))),
        ("move a track", Some(serde_json::json!([{ "command": "item.move", "args": { "ids": [track], "dx": 0.1, "dy": 0.1 } }]))),
        ("delete a track", Some(serde_json::json!([{ "command": "item.delete", "args": { "ids": [deleted] } }]))),
        ("undo the delete", None),
    ];
    let steps = steps.into_iter().chain(via.map(|via| ("move a via", Some(serde_json::json!([{ "command": "item.move", "args": { "ids": [via], "dx": 0.2, "dy": -0.2 } }])))));
    for (step, calls) in steps {
        base = step_equals_full(&mut engine, &base, &format!("{project}, {step}"), calls);
    }
}

fn nm(mm: f64) -> i32 {
    (mm * 1e6).round() as i32
}

fn marks(scene: &super::scene::Scene, code: &str, at: [f64; 2]) -> bool {
    markers(scene).iter().any(|marker| marker.0 == code && (marker.1, marker.2) == (nm(at[0]), nm(at[1])))
}

fn track_ending_at(engine: &Engine, at: [f64; 2]) -> crate::kiid::Kiid {
    let ends = |track: &crate::pcb::track::BoardTrack| match track {
        crate::pcb::track::BoardTrack::Track(track) => track.end == crate::geom::V2::new(nm(at[0]), nm(at[1])),
        crate::pcb::track::BoardTrack::Via(via) => via.pos == crate::geom::V2::new(nm(at[0]), nm(at[1])),
    };
    engine.ax().board().unwrap().tracks.iter().find(|track| ends(track)).unwrap_or_else(|| panic!("a track or via at {at:?}")).uuid()
}

const P102: [f64; 2] = [158.75, 135.89];

#[test]
#[ignore = "release: Updated scene keeps hole_to_hole marker on the unmoved hole after via add and delete"]
fn an_updated_scene_follows_a_hole_error_marked_on_the_hole_that_did_not_move() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let at = [P102[0] + 2.5, P102[1]];
    let add = serde_json::json!([{ "command": "board.add_via", "args": { "at": at, "allow_drc_violations": true, "diameter": 0.6, "drill": 0.3 } }]);
    let added = step_equals_full(&mut engine, &base, "a via 2.5 mm beside P102", Some(add));
    assert!(marks(&added, "hole_to_hole", P102), "the whole board marks the via's hole error at P102: {:#?}", markers(&added));
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let via = format!("id:{}", track_ending_at(&engine, at));
    let deleted = step_equals_full(&mut engine, &base, "the via deleted", Some(serde_json::json!([{ "command": "item.delete", "args": { "ids": [via] } }])));
    assert!(!marks(&deleted, "hole_to_hole", P102));
}

#[test]
fn an_updated_scene_follows_a_courtyard_error_marked_on_the_hole_it_covers() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let moved = serde_json::json!([{ "command": "item.move", "args": { "ids": ["P101"], "dx": 87.88, "dy": 0.0 } }]);
    let covered = step_equals_full(&mut engine, &base, "P101's courtyard over P102's hole", Some(moved));
    assert!(marks(&covered, "npth_inside_courtyard", P102), "the whole board marks the covered hole at P102: {:#?}", markers(&covered));
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let uncovered = step_equals_full(&mut engine, &base, "the move undone", None);
    assert!(!marks(&uncovered, "npth_inside_courtyard", P102));
}

#[test]
fn an_updated_scene_follows_a_net_that_reaches_along_a_netless_chain() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let (start, bend, end) = ([123.19, 131.88], [123.19, 126.0], [123.19, 120.93]);
    let chain = serde_json::json!([
        { "command": "board.add_track", "args": { "layer": "B.Cu", "start": start, "end": bend } },
        { "command": "board.add_track", "args": { "layer": "B.Cu", "start": bend, "end": end } },
    ]);
    edited(&mut engine, chain);
    let far = track_ending_at(&engine, end);
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let names_far = |scene: &Scene| markers(scene).iter().any(|marker| marker.3.contains(&far));
    assert!(names_far(&base), "the netless track ends beside U2.4 (GND): {:#?}", markers(&base));
    let onto_chain = serde_json::json!([{ "command": "item.move", "args": { "ids": ["C1"], "dx": start[0] - 85.49, "dy": start[1] - 78.867 } }]);
    let joined = step_equals_full(&mut engine, &base, "C1's GND pad onto the chain", Some(onto_chain));
    assert!(!names_far(&joined), "the chain took GND, so its end beside U2.4 is no error: {:#?}", markers(&joined));
    let board = engine.ax().board().unwrap();
    let far_net = board.tracks.iter().find(|track| track.uuid() == far).map(|track| match track {
        crate::pcb::track::BoardTrack::Track(track) => track.net,
        crate::pcb::track::BoardTrack::Via(via) => via.net,
    });
    assert_eq!(far_net.map(|net| board.net_name(net).to_owned()).as_deref(), Some("GND"), "the commit gives the far track its net, so the scene sees it as changed");
}

fn misnetted(engine: &Engine, track: crate::kiid::Kiid, net: i32) -> super::scene::Input {
    use crate::pcb::track::BoardTrack;
    let mut input = engine.ax().scene_input().unwrap();
    let mut board = (*input.board).clone();
    for item in board.tracks.iter_mut().filter(|item| item.uuid() == track) {
        match item {
            BoardTrack::Track(segment) => segment.net = net,
            BoardTrack::Via(via) => via.net = net,
        }
    }
    input.template = crate::core::checks::DrcInput::with_board(engine, board.clone()).unwrap();
    input.board = std::sync::Arc::new(board);
    input
}

#[test]
fn a_reused_and_an_updated_scene_follow_a_track_that_connectivity_renets() {
    use super::scene::Scene;
    use crate::pcb::track::BoardTrack;
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let start = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert_eq!(start.renetted_items(), Vec::new());
    let board = engine.ax().board().unwrap();
    let track = board.tracks.iter().find_map(|track| match track {
        BoardTrack::Track(segment) if board.net_name(segment.net) == "VCC" => Some(segment.uuid),
        _ => None,
    }).expect("pic_programmer routes VCC");
    let gnd = board.nets.iter().position(|net| net == "GND").expect("pic_programmer has GND") as i32;

    let wrong = Scene::of(misnetted(&engine, track, gnd), Some(&start));
    assert!(wrong.renetted_items().contains(&track), "connectivity gives the track its pad's net back: {:?}", wrong.renetted_items());
    let reused = Scene::of(misnetted(&engine, track, gnd), Some(&wrong));
    assert_eq!((reused.dirty(), reused.renetted_items()), (Some(0), wrong.renetted_items()));
    edited(&mut engine, serde_json::json!([{ "command": "item.move", "args": { "ids": ["C1"], "dx": 0.3, "dy": 0.2 } }]));
    let updated = Scene::of(misnetted(&engine, track, gnd), Some(&reused));
    assert!(updated.dirty().is_some_and(|boxes| boxes > 0), "{updated:?}");
    assert!(updated.renetted_items().contains(&track));
    assert_eq!(markers(&updated), markers(&Scene::of(misnetted(&engine, track, gnd), None)));
}

#[test]
#[ignore = "release: Moving U1 sharing pad uuids with U2 keeps U2 clearance error"]
fn a_scene_after_a_move_keeps_the_errors_of_a_part_that_shares_its_uuids() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied_from("qa/data/pcbnew/issue8629", "issue8629", "qa-issue8629")).unwrap();
    let at = [153.2, 97.0];
    edited(&mut engine, serde_json::json!([{ "command": "board.add_via", "args": { "at": at, "allow_drc_violations": true, "diameter": 0.6, "drill": 0.3 } }]));
    let via = track_ending_at(&engine, at);
    let names_via = |scene: &Scene| markers(scene).iter().any(|marker| marker.0 == "clearance" && marker.3.contains(&via));
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert!(names_via(&base), "the via beside U2's pin 8 is a clearance error: {:#?}", markers(&base));
    edited(&mut engine, serde_json::json!([{ "command": "item.move", "args": { "ids": ["U1"], "dx": 0.1, "dy": 0.0 } }]));
    let after = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
    let full = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert!(names_via(&after), "U1 shares its pad uuids with U2, 35 mm away, so moving U1 keeps U2's error: {:#?}", markers(&after));
    assert_eq!(markers(&after), markers(&full));
}

#[test]
fn a_check_names_the_part_whose_pad_shares_a_uuid_where_the_error_is_and_edits_by_that_name_reach_it() {
    let mut engine = Engine::open(&copied_from("qa/data/pcbnew/issue8629", "issue8629", "qa-issue8629")).unwrap();
    edited(&mut engine, serde_json::json!([{ "command": "board.add_via", "args": { "at": [153.2, 97.0], "allow_drc_violations": true, "diameter": 0.6, "drill": 0.3 } }]));
    let clearance = items_of(&checked(&engine, CheckArgs::default()), "clearance");
    assert!(clearance.iter().any(|items| items.contains("U2.8")) && !clearance.iter().any(|items| items.contains("U1.8")), "the via is beside U2's pin 8, 35 mm from U1: {clearance:?}");
    let by_name = |engine: &Engine| {
        let calls: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.delete", "args": { "ids": ["U2.8"] } }])).unwrap();
        engine.ax().resolve(&calls).map(|calls| calls[0].args["ids"][0].as_str().unwrap().to_owned())
    };
    let refused = by_name(&engine).unwrap_err();
    assert_eq!(refused.error, super::error::Fault::Ambiguous, "{refused:?}");
    assert!(refused.cause.contains("U1.8") && refused.cause.contains("U2.8"), "{refused:?}");
    edited(&mut engine, serde_json::json!([{ "command": "board.repair_board", "args": {} }]));
    let uuid = crate::kiid::Kiid::parse(&by_name(&engine).unwrap()).unwrap();
    let u2 = engine.ax().names().part("U2").unwrap();
    assert!(matches!(engine.board_item(&uuid), Some(crate::pcb::expr::item::ItemId::Pad { footprint, .. }) if footprint == u2));
}



#[test]
#[ignore = "release: Keepout error marked at far zone anchor survives an unrelated move in the updated scene"]
fn an_updated_scene_keeps_a_keepout_error_marked_at_the_zone_far_from_the_keepout() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("royalblue54L_feather", "RoyalBlue54L-Feather")).unwrap();
    let anchor = [118.06, 91.53];
    edited(&mut engine, serde_json::json!([{ "command": "item.move", "args": { "ids": ["U1"], "dx": -1.239, "dy": -1.032 } }]));
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert!(marks(&base, "items_not_allowed", anchor), "U1's keepout forbids the GND and VDD planes, marked at their anchor: {:#?}", markers(&base));
    let moved = serde_json::json!([{ "command": "item.move", "args": { "ids": ["J3"], "dx": -1.014, "dy": -1.596 } }]);
    let after = step_equals_full(&mut engine, &base, "J3 moved near the planes' anchor", Some(moved));
    assert!(marks(&after, "items_not_allowed", anchor));
}

#[test]
fn a_scene_after_the_last_zone_is_deleted_drops_the_zone_from_its_caches() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let last = format!("id:{}", engine.ax().board().unwrap().zones.last().expect("pic_programmer has zones").uuid);
    edited(&mut engine, serde_json::json!([{ "command": "item.delete", "args": { "ids": [last] } }]));
    let after = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
    let full = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert_eq!(markers(&after), markers(&full));
}

#[test]
fn a_board_without_an_outline_is_named_by_one_id_in_every_scene_of_a_session() {
    use super::scene::Scene;
    let mut engine = Engine::open(&qa("component_classes")).unwrap();
    let outline = |scene: &Scene| -> Vec<(i32, i32, Vec<crate::kiid::Kiid>)> { scene.global.iter().chain(&scene.local).filter(|found| found.code == "invalid_outline").map(|found| (found.position.x, found.position.y, found.uuids.clone())).collect() };
    let spots = |scene: &Scene| -> Vec<(i32, i32)> { outline(scene).into_iter().map(|(x, y, _)| (x, y)).collect() };
    let ids = |scene: &Scene| -> Vec<Vec<crate::kiid::Kiid>> { outline(scene).into_iter().map(|(_, _, uuids)| uuids).collect() };
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert_eq!(outline(&base).len(), 1);
    edited(&mut engine, serde_json::json!([{ "command": "board.add_via", "args": { "at": [40.0, 30.0], "allow_drc_violations": true, "diameter": 0.6, "drill": 0.3 } }]));
    let added = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
    assert_eq!(added.dirty().map(|boxes| boxes > 0), Some(true));
    assert_eq!(spots(&added), spots(&Scene::of(engine.ax().scene_input().unwrap(), None)));
    assert_ne!(spots(&added), spots(&base));
    assert_eq!(ids(&added), ids(&base));
    edited(&mut engine, serde_json::json!([{ "command": "constraints.set", "args": { "min_clearance": 0.15 } }]));
    let ruled = Scene::of(engine.ax().scene_input().unwrap(), Some(&added));
    assert_eq!(ids(&ruled), ids(&base));
}

#[test]
fn a_scene_built_in_the_background_does_not_replace_one_that_a_check_stored_meanwhile() {
    use super::scene::{Scene, State};
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let scene = std::sync::Arc::new(Scene::of(engine.ax().scene_input().unwrap(), None));
    let slots = std::sync::Arc::default();
    let mut state = State::default();
    let taken = state.stores();
    state.store(&slots, 8, scene.clone());
    state.store_unless_stored_since(&slots, taken, 7, scene.clone());
    assert_eq!(state.built_revision(), Some(8));
    let taken = state.stores();
    state.store_unless_stored_since(&slots, taken, 9, scene);
    assert_eq!(state.built_revision(), Some(9));
}

#[test]
fn a_preview_that_takes_the_revision_back_replaces_the_newer_built_scene() {
    use super::scene::{Scene, State};
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let scene = std::sync::Arc::new(Scene::of(engine.ax().scene_input().unwrap(), None));
    let slots = std::sync::Arc::default();
    let mut state = State::default();
    state.store(&slots, 8, scene.clone());
    state.store(&slots, 7, scene);
    assert_eq!(state.built_revision(), Some(7));
}

#[test]
#[ignore = "release: Silk pairs and layer trees carried over many moves on a corpus board; long incremental walk"]
fn an_updated_scene_carries_the_silk_pairs_and_layer_trees_of_unchanged_items_and_equals_a_full_one() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("complex_hierarchy", "complex_hierarchy")).unwrap();
    let is_silk = |found: &&super::check::Found| found.code == "silk_overlap" || found.code == "silk_over_copper";
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let mut parts: Vec<String> = base.global.iter().filter(is_silk).flat_map(|found| found.named.iter().filter_map(|name| name.split(['.', ' ']).next().map(str::to_owned))).collect();
    parts.dedup();
    assert!(!parts.is_empty());
    let others: Vec<String> = engine.ax().board().unwrap().footprints.iter().map(|footprint| footprint.reference().to_owned()).filter(|reference| !parts.contains(reference)).take(3).collect();
    parts.extend(others);
    let back = serde_json::json!([{ "command": "board.add_line", "args": { "layer": "B.SilkS", "start": [10.0, 10.0], "end": [11.0, 10.0] } }]);
    base = step_equals_full(&mut engine, &base, "silk, a line on the back silk", Some(back));
    for (step, part) in parts.iter().enumerate() {
        let calls = serde_json::json!([{ "command": "item.move", "args": { "ids": [part], "dx": 0.4, "dy": -0.3 } }]);
        if step % 2 == 1 {
            base.release_caches();
        }
        base = step_equals_full(&mut engine, &base, &format!("silk, {part} moved"), Some(calls));
        assert!(base.carried_silk(), "step {step}: the silk pass was carried");
        assert!(base.reused_silk_tree_layers() > 0, "step {step}: the layers that the move left alone keep their trees");
        assert!(base.global.iter().any(|found| is_silk(&found)), "step {step}: a silk finding is left");
    }
    let spot = base.global.iter().find(|found| is_silk(found)).expect("a silk finding is left").position;
    let silk_before = base.global.iter().filter(|found| is_silk(found)).count();
    let (x, y) = (spot.x as f64 / 1e6, spot.y as f64 / 1e6);
    let mask = serde_json::json!([{ "command": "board.add_line", "args": { "layer": "F.Mask", "start": [x - 1.0, y], "end": [x + 1.0, y] } }]);
    base = step_equals_full(&mut engine, &base, "silk, a mask line on a silk finding", Some(mask));
    assert!(base.carried_silk());
    assert!(base.global.iter().filter(|found| is_silk(found)).count() > silk_before, "the mask line meets silk that did not change");
    base = step_equals_full(&mut engine, &base, "silk, undo", None);
    assert!(base.carried_silk());
}

#[test]
fn an_updated_scene_equals_a_full_one() {
    updated_equals_full("pic_programmer", "pic_programmer", ["U1", "U2"]);
}

#[test]
#[ignore = "release: three large boards; run in release: cargo test --release -p kelvin-engine --lib -- --ignored an_updated_scene"]
fn an_updated_scene_equals_a_full_one_on_large_boards() {
    updated_equals_full("jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard", ["U1", "U2"]);
    updated_equals_full("cm5_minima", "CM5_MINIMA_3", ["U405", "R704"]);
    updated_equals_full("openair-max", "One-Air-Max", ["C13", "NTC1"]);
}

#[test]
fn an_updated_scene_checks_again_the_items_that_its_own_net_update_moved_to_another_net() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied_from("qa/data/pcbnew/issue23550", "issue23550", "qa-issue23550")).unwrap();
    let steps = serde_json::json!([
        [{ "command": "item.move", "args": { "ids": ["id:bcb0a3ef-105a-4bff-817d-e550b26f9f58"], "dx": -0.571, "dy": 0.855 } }],
        [{ "command": "item.move", "args": { "ids": ["id:72e41427-c38b-4d4d-a904-f2a7c4ede6e4"], "dx": -0.481, "dy": 0.595 } }, { "command": "zone.fill_dirty", "args": {} }],
        [{ "command": "item.set", "args": { "id": "id:694f0df2-9740-43b3-90dd-69d7b5373889", "property": "Layer", "value": "B.Cu" } }]
    ]);
    let without_outline = |scene: &Scene| {
        let mut found = markers(scene);
        found.retain(|marker| marker.0 != "invalid_outline");
        found
    };
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    for (step, calls) in steps.as_array().unwrap().iter().enumerate() {
        edited(&mut engine, calls.clone());
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert!(updated.dirty().is_some_and(|boxes| boxes > 0), "step {step}: the scene was rebuilt whole");
        assert_eq!(without_outline(&updated), without_outline(&full), "step {step}");
        base = updated;
    }
}

fn zone_pair_with_vias(name: &str, vias: &[(f64, f64)]) -> PathBuf {
    let zone = |net: &str, layer: &str, x: i32, uuid: &str| {
        let pts = format!("(pts (xy {x} 20) (xy {} 20) (xy {} 30) (xy {x} 30))", x + 10, x + 10);
        format!("(zone (net \"{net}\") (layer \"{layer}\") (uuid \"{uuid}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {pts}) (filled_polygon (layer \"{layer}\") {pts}))")
    };
    let mut added = vec![zone("VCC", "F.Cu", 300, "cccccccc-0000-4000-8000-0000000000a1"), zone("GND", "B.Cu", 305, "cccccccc-0000-4000-8000-0000000000a2")];
    added.extend(vias.iter().enumerate().map(|(index, (x, y))| format!("(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"GND\") (uuid \"cccccccc-0000-4000-8000-0000000001{index:02}\"))")));
    changed(&copied("pic_programmer", "pic_programmer"), name, &added.join("\n"), "(version 1)\n")
}

fn zone_renamed(engine: &mut Engine) -> Edited {
    let calls: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.set", "args": { "id": "id:cccccccc-0000-4000-8000-0000000000a1", "property": "Name", "value": "renamed" } }])).unwrap();
    edit(engine, &calls, false, crate::core::Author::Human).unwrap()
}

#[test]
fn an_edit_warns_of_a_via_that_a_zone_gave_another_net_though_no_call_named_it() {
    let mut engine = Engine::open(&zone_pair_with_vias("one-via", &[(307.0, 25.0)])).unwrap();
    let reply = zone_renamed(&mut engine);
    assert_eq!(reply.warnings, vec!["via GND (id:cccccccc-0000-4000-8000-000000000100) changed net from GND to VCC, though no call named it".to_owned()]);
    assert!(serde_json::to_string(&reply).unwrap().contains("\"warnings\":[\"via GND"));
}

#[test]
#[ignore = "release: Net-change warnings list the first changes and count the rest beyond the cap"]
fn an_edit_lists_the_first_net_changes_and_counts_the_rest() {
    let vias: Vec<(f64, f64)> = (0..25).map(|index| (305.5 + f64::from(index % 5), 21.0 + f64::from(index / 5) * 2.0)).collect();
    let mut engine = Engine::open(&zone_pair_with_vias("many-vias", &vias)).unwrap();
    let reply = zone_renamed(&mut engine);
    assert_eq!(reply.warnings.len(), LISTED_CHANGES + 1, "{:#?}", reply.warnings);
    assert_eq!(reply.warnings.last().unwrap(), "and 5 more items changed net");
}

#[test]
#[ignore = "release: Pad pairing reaches across the whole board in updated scenes on three qa boards"]
fn an_updated_scene_pairs_pads_as_far_as_the_whole_board_reaches() {
    use super::scene::Scene;
    let without_outline = |scene: &Scene| {
        let mut found = markers(scene);
        found.retain(|marker| marker.0 != "invalid_outline");
        found
    };
    for (stem, pad) in [("issue5102", "40a01c28-e402-418b-bb4d-1c83f98589f5"), ("issue25101", "9f75d03a-af47-4ec9-b9a9-8c34d086dd92"), ("issue5990", "4228750b-9fdc-4fc9-83f8-351df6eade24")] {
        let mut engine = Engine::open(&qa(stem)).unwrap();
        let base = Scene::of(engine.ax().scene_input().unwrap(), None);
        edited(&mut engine, serde_json::json!([{ "command": "item.set", "args": { "id": format!("id:{pad}"), "property": "Pad Number", "value": "2" } }]));
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert!(updated.dirty().is_some_and(|boxes| boxes > 0), "{stem}: the scene was rebuilt whole");
        assert_eq!(without_outline(&updated), without_outline(&full), "{stem}");
    }
}

#[test]
fn a_board_part_without_the_barcode_keeps_the_physical_reach_of_the_whole_board() {
    use super::region::{frame, Region, RuleReach, EXACT_REACH};
    use crate::geom::{box2::Box2I, V2};
    use crate::pcb::drc::cache::{max_clearances, DrcCaches};
    use crate::pcb::drc::code::DrcCode;
    let barcode = r#"(barcode (at 220 130 0) (layer "F.SilkS") (size 10 10) (text "kelvin") (text_height 1) (type qr) (ecc_level L) (uuid "cccccccc-0000-4000-8000-0000000000b1"))"#;
    let engine = Engine::open(&changed(&copied("pic_programmer", "pic_programmer"), "barcode-reach", barcode, "(version 1)\n")).unwrap();
    let ax = engine.ax();
    let board = ax.board().unwrap();
    let area = Box2I::by_corners(V2::new(90_000_000, 50_000_000), V2::new(100_000_000, 60_000_000));
    let (sub, _) = Region::around(board, ax.names(), area).sub_board(board, &frame(board), &RuleReach::of(None).named(board), ax.names(), EXACT_REACH);
    let (scoped, prepared) = ax.scene_input().unwrap().template.scoped();
    let whole = scoped.run(prepared, true, &DrcCode::ALL, None, None, None, |_, _| Default::default(), |_, _| Default::default(), |context, checker, _| max_clearances(checker, context.board)).result;
    assert_eq!(whole.physical, 1_000_000);
    let reach = |given| scoped.run(sub.clone(), false, &DrcCode::ALL, None, None, given, |_, _| Default::default(), |_, _| Default::default(), |context, checker, _| DrcCaches::generate(checker, context.board).max_physical_clearance).result;
    assert_eq!(reach(None), 0);
    assert_eq!(reach(Some(whole)), 1_000_000);
}

#[test]
fn a_preview_an_undo_and_a_redo_warn_of_the_net_changes_that_no_call_named() {
    let mut engine = Engine::open(&zone_pair_with_vias("paths", &[(307.0, 25.0)])).unwrap();
    let line = |from: &str, to: &str| vec![format!("via {from} (id:cccccccc-0000-4000-8000-000000000100) changed net from {from} to {to}, though no call named it")];
    let calls: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.set", "args": { "id": "id:cccccccc-0000-4000-8000-0000000000a1", "property": "Name", "value": "renamed" } }])).unwrap();
    assert_eq!(edit(&mut engine, &calls, true, crate::core::Author::Human).unwrap().warnings, line("GND", "VCC"));
    assert_eq!(zone_renamed(&mut engine).warnings, line("GND", "VCC"));
    assert_eq!(undo(&mut engine, false, None, false).unwrap().0.warnings, line("VCC", "GND"));
    assert_eq!(undo(&mut engine, true, None, false).unwrap().0.warnings, line("GND", "VCC"));
    let named: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.set", "args": { "id": "id:cccccccc-0000-4000-8000-000000000100", "property": "Net", "value": "GND" } }])).unwrap();
    let via = |engine: &Engine| super::names::uuid_name(engine, crate::kiid::Kiid::parse("cccccccc-0000-4000-8000-000000000100").unwrap());
    assert_eq!(edit(&mut engine, &named, false, crate::core::Author::Human).unwrap().warnings, Vec::<String>::new());
    assert_eq!(via(&engine), "via GND");
    assert_eq!(undo(&mut engine, false, None, false).unwrap().0.warnings, Vec::<String>::new());
    assert_eq!(via(&engine), "via VCC");
}

#[test]
#[ignore = "release: Documented pad net swap and its undo must not warn of the renets they state"]
fn a_pad_net_swap_does_not_warn_of_the_renets_it_documents() {
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let calls: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "board.swap_pad_nets", "args": { "ids": ["R1.1", "R1.2"], "connected_pads": "ignore" } }])).unwrap();
    let swapped = edit(&mut engine, &calls, false, crate::core::Author::Human).unwrap();
    assert!(swapped.items.iter().any(|item| item.kind == "segment"), "{:?}", swapped.items);
    assert_eq!(swapped.warnings, Vec::<String>::new());
    assert_eq!(undo(&mut engine, false, None, false).unwrap().0.warnings, Vec::<String>::new());
}

#[test]
#[ignore = "release: Pad anchors resolve to uuid:pin form everywhere, by ref, id and colon forms"]
fn a_pad_anchor_takes_the_pad_name_of_the_rest_of_the_surface() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let uuid = |reference: &str| engine.design().board.as_ref().unwrap().1.footprints[engine.ax().names().part(reference).unwrap() as usize].uuid;
    let calls: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "board.route_diff_pair", "args": { "from": "U1.3", "to": format!("id:{}.4", uuid("U1")), "waypoints": ["U2:8", ["10mm", "20mm"]] } }])).unwrap();
    let args = &engine.ax().resolve(&calls).unwrap()[0].args;
    let expected = (serde_json::json!(format!("{}:3", uuid("U1"))), serde_json::json!(format!("{}:4", uuid("U1"))), serde_json::json!([format!("{}:8", uuid("U2")), [10_000_000, 20_000_000]]));
    assert_eq!((&args["from"], &args["to"], &args["waypoints"]), (&expected.0, &expected.1, &expected.2));
    let sized = [Call { command: "board.route_diff_pair".into(), args: serde_json::json!({ "from": [0, 0], "to": ["1mm", "1mm"], "width": "0.2mm", "gap": 150_000 }) }];
    let args = &engine.ax().resolve(&sized).unwrap()[0].args;
    assert_eq!(args["to"], serde_json::json!([1_000_000, 1_000_000]));
    assert_eq!((&args["width"], &args["gap"]), (&serde_json::json!(200_000), &serde_json::json!(150_000)));
}

#[test]
#[ignore = "release: Ambiguous pad ref refused naming both footprints"]
fn a_pad_anchor_on_a_reference_that_two_footprints_hold_is_refused_with_both() {
    let board = copied("pic_programmer", "pic_programmer");
    let text = std::fs::read_to_string(&board).unwrap().replacen("\"Reference\" \"U2\"", "\"Reference\" \"U1\"", 1);
    std::fs::write(&board, text).unwrap();
    let engine = Engine::open(&board).unwrap();
    let route = |from: &str| vec![Call { command: "board.route_diff_pair".into(), args: serde_json::json!({ "from": from, "to": [10_000_000, 20_000_000] }) }];
    let refused = engine.ax().resolve(&route("U1.3")).unwrap_err();
    assert_eq!(refused.error, Fault::Ambiguous, "{refused:?}");
    assert_eq!(refused.choices.len(), 2, "{refused:?}");
    assert!(refused.hint.contains(&format!("{}.3", refused.choices[0])), "{refused:?}");
    let first = refused.choices[0].clone();
    let picked = engine.ax().resolve(&route(&format!("{first}.3"))).unwrap();
    assert_eq!(picked[0].args["from"], serde_json::json!(format!("{}:3", first.trim_start_matches("id:"))));
    let mut engine = engine;
    let direct = engine.apply_batch(&[Call { command: "board.route_diff_pair".into(), args: serde_json::json!({ "from": "U1:3", "to": [10_000_000, 20_000_000] }) }]).unwrap_err();
    assert!(format!("{direct:?}").contains("2 footprints have the reference U1"), "{direct:?}");
}

fn shaped(kind: crate::core::ArgKind, n: i64) -> serde_json::Value {
    use crate::core::ArgKind;
    match kind {
        ArgKind::Point | ArgKind::Anchor => serde_json::json!([n, n]),
        ArgKind::Points | ArgKind::Anchors => serde_json::json!([[n, n], [n, n]]),
        ArgKind::Box => serde_json::json!([n, n, n, n]),
        _ => serde_json::json!(n),
    }
}

#[test]
fn every_argument_measured_in_schematic_units_takes_nanometres() {
    use crate::core::{COMMANDS, QUERIES};
    let engine = Engine::open(&whole_project("pic_programmer")).unwrap();
    let ax = engine.ax();
    let mut seen = Vec::new();
    let defs = COMMANDS.iter().map(|def| (def.name, def.args, true)).chain(QUERIES.iter().map(|def| (def.name, def.args, false)));
    for (name, args, command) in defs {
        for arg in args.iter().filter(|arg| units::measure(name, arg) == units::Measure::Sch) {
            let resolved = |given: serde_json::Value| {
                let given = serde_json::json!({ arg.name: given });
                match command {
                    true => ax.resolve(&[Call { command: name.into(), args: given }]).map(|calls| calls[0].args[arg.name].clone()),
                    false => ax.resolve_query(name, &given).map(|args| args[arg.name].clone()),
                }
            };
            let mm_1_27 = shaped(arg.kind, mm_to_nm(1.27));
            assert_eq!(resolved(mm_1_27).unwrap(), shaped(arg.kind, 12_700), "{name}.{}: mm(1.27)", arg.name);
            assert_eq!(resolved(in_mm(shaped(arg.kind, 1))).unwrap(), shaped(arg.kind, 10_000), "{name}.{}: \"1mm\"", arg.name);
            let refused = resolved(shaped(arg.kind, 1_270_050)).unwrap_err();
            assert!(refused.cause.contains("100 nm"), "{name}.{}: {refused:?}", arg.name);
            seen.push(format!("{name}.{}", arg.name));
        }
    }
    for known in ["schematic_formatting.set.default_text_size", "schematic_formatting.set.connection_grid_size", "schematic.connection_at.at", "schematic.connection_at.slop", "table.edit.border_width", "table.edit.separators_width"] {
        assert!(seen.iter().any(|name| name == known), "{known} is measured in schematic units: {seen:?}");
    }
    for (command, arg, fields) in edit::NESTED_SCHEMATIC_LENGTHS {
        for field in fields {
            let given = |value: serde_json::Value| serde_json::json!({ arg: [{ "name": "Default", field: value }] });
            let resolved = ax.resolve(&[Call { command: command.into(), args: given(serde_json::json!(152_400)) }]).unwrap();
            assert_eq!(resolved[0].args[arg][0][field], serde_json::json!(1_524), "{command}.{arg}[].{field}");
            let resolved = ax.resolve(&[Call { command: command.into(), args: given(serde_json::json!("0.1524mm")) }]).unwrap();
            assert_eq!(resolved[0].args[arg][0][field], serde_json::json!(1_524), "{command}.{arg}[].{field}");
            assert!(ax.resolve(&[Call { command: command.into(), args: given(serde_json::json!(152_450)) }]).is_err(), "{command}.{arg}[].{field}");
        }
    }
}

fn mm_to_nm(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

#[test]
fn the_schematic_formatting_page_answers_in_nanometres() {
    let mut engine = Engine::open(&whole_project("pic_programmer")).unwrap();
    let page = serde_json::json!({ "page": "schematic_formatting" });
    let read = |engine: &Engine| answer("setup", &page, engine.query("setup", &page).unwrap());
    assert_eq!(read(&engine)["default_text_size"], serde_json::json!(1_270_000));
    let calls = [Call { command: "schematic_formatting.set".into(), args: serde_json::json!({ "default_text_size": mm_to_nm(1.524) }) }];
    let resolved = engine.ax().resolve(&calls).unwrap();
    assert_eq!(resolved[0].args["default_text_size"], serde_json::json!(15_240));
    engine.apply(crate::core::Transaction { label: "formatting".to_owned(), author: Author::Human, calls: resolved }).unwrap();
    assert_eq!(read(&engine)["default_text_size"], serde_json::json!(1_524_000));
}

#[test]
fn every_argument_stored_in_millimetres_takes_nanometres() {
    use crate::core::{COMMANDS, QUERIES};
    let engine = Engine::open(&whole_project("pic_programmer")).unwrap();
    let ax = engine.ax();
    let mut seen = Vec::new();
    let defs = COMMANDS.iter().map(|def| (def.name, def.args, true)).chain(QUERIES.iter().map(|def| (def.name, def.args, false)));
    for (name, args, command) in defs {
        for arg in args.iter().filter(|arg| units::measure(name, arg) == units::Measure::Mm) {
            let resolved = |given: serde_json::Value| {
                let given = serde_json::json!({ arg.name: given });
                match command {
                    true => ax.resolve(&[Call { command: name.into(), args: given }]).map(|calls| calls[0].args[arg.name].clone()),
                    false => ax.resolve_query(name, &given).map(|args| args[arg.name].clone()),
                }
            };
            assert_eq!(resolved(serde_json::json!(mm_to_nm(1.27))).unwrap(), serde_json::json!(1.27), "{name}.{}: mm(1.27)", arg.name);
            assert_eq!(resolved(serde_json::json!("2.54mm")).unwrap(), serde_json::json!(2.54), "{name}.{}: \"2.54mm\"", arg.name);
            assert!(resolved(serde_json::json!(1.5)).is_err(), "{name}.{}: a fraction of a nanometre", arg.name);
            seen.push(format!("{name}.{}", arg.name));
        }
    }
    for known in ["ds_item.move.dx", "ds_item.move.dy", "ds_item.set_point.x", "ds_item.set_point.y", "board.set_page_settings.width", "schematic.set_page_settings.height"] {
        assert!(seen.iter().any(|name| name == known), "{known} is stored in millimetres: {seen:?}");
    }
    let doc = engine_docs().into_iter().find(|doc| doc.name == "ds_item.move").unwrap();
    assert!(doc.args.iter().filter(|arg| arg.name.starts_with('d')).all(|arg| arg.kind == "nm" && arg.about.contains("in nanometres")), "{:?}", doc.args);
}

#[test]
fn a_pad_asked_by_id_is_that_pad_when_its_name_stands_for_others() {
    let id = |k: u32| format!("aaaaaaaa-0000-4000-8000-{k:012}");
    let pad = |k: u32, number: &str, x: i32| format!(r#"(pad "{number}" smd rect (at {x} 0) (size 1 1) (layers "F.Cu") (uuid "{}"))"#, id(k));
    let footprint = |k: u32, reference: &str, y: u32, pads: String| format!(r#"(footprint "t:pads" (layer "F.Cu") (uuid "{}") (at 250 {y}) (property "Reference" "{reference}" (at 0 0) (layer "F.SilkS") (uuid "{}")) {pads})"#, id(k), id(k + 1));
    let added = [
        footprint(10, "TP9", 50, pad(12, "1", -2) + &pad(13, "1", 2)),
        footprint(20, "TP9", 60, pad(22, "1", -2) + &pad(23, "1", 2)),
        footprint(30, "TP10", 70, pad(32, "1", -2) + &pad(33, "2", 2)),
    ]
    .concat();
    let engine = Engine::open(&changed(&copied("pic_programmer", "pic_programmer"), "shared-pads", &added, "(version 1)\n")).unwrap();
    let ax = engine.ax();
    let asked = |target: &str| {
        let (found, next) = ax.inspect(target).unwrap();
        let Inspected::Pad(pad) = found else { panic!("{target} is a pad") };
        let near = next[0].args.iter().find(|(name, _)| *name == "near").unwrap().1.as_str().unwrap().to_owned();
        ax.place_box(&Place::Name(near.clone())).unwrap();
        (pad.pad, pad.x, pad.y, near)
    };
    for (k, reference, x, y) in [(12, "TP9", 248.0, 50.0), (13, "TP9", 252.0, 50.0), (22, "TP9", 248.0, 60.0), (23, "TP9", 252.0, 60.0)] {
        let target = format!("id:{}", id(k));
        assert_eq!(asked(&target), (format!("{reference}.1"), x, y, target.clone()));
        assert_eq!(asked(&id(k)), (format!("{reference}.1"), x, y, id(k)));
    }
    assert_eq!(asked(&format!("id:{}", id(33))), ("TP10.2".to_owned(), 252.0, 70.0, "TP10.2".to_owned()));
    assert_eq!(asked("TP10.1"), ("TP10.1".to_owned(), 248.0, 70.0, "TP10.1".to_owned()));
}

fn drc_status(engine: &Engine) -> Option<(u64, usize, usize)> {
    match engine.ax().summary().board.unwrap().drc {
        super::summary::Status::Known(totals) => Some((totals.revision, totals.errors, totals.warnings)),
        super::summary::Status::Unknown(_) => None,
    }
}

#[test]
fn a_check_inside_a_draft_leaves_the_committed_report_in_place() {
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let committed = checked(&engine, CheckArgs::default());
    let status = drc_status(&engine).expect("the whole-board check gives a status");
    let moved: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.move", "args": { "ids": ["U1"], "dx": 5_000_000 } }])).unwrap();

    let mut draft = engine.begin_draft().unwrap();
    let calls = engine.ax().resolve(&moved).unwrap();
    engine.extend_draft(&mut draft, &calls).unwrap();
    let drafted = checked(&engine, CheckArgs::default());
    assert_ne!(drafted.revision, committed.revision);
    assert_eq!(engine.ax().last_check(Checked::Drc).expect("the draft reads its own report").revision, drafted.revision);
    assert_eq!(drc_status(&engine).map(|status| status.0), Some(drafted.revision));
    assert!(engine.ax().violation(1, Checked::Drc).is_ok());
    engine.abort_draft(draft);

    assert_eq!(engine.ax().last_check(Checked::Drc).map(|report| report.revision), Some(committed.revision));
    assert_eq!(drc_status(&engine), Some(status));
    assert_eq!(engine.ax().violation(1, Checked::Drc).ok().map(|violation| violation.at), Some(committed.spots[0].at));
}

#[test]
fn a_check_inside_a_draft_that_is_applied_stays_the_report_of_the_applied_design() {
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    checked(&engine, CheckArgs::default());
    let moved: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.move", "args": { "ids": ["U1"], "dx": 5_000_000 } }])).unwrap();
    let mut draft = engine.begin_draft().unwrap();
    let calls = engine.ax().resolve(&moved).unwrap();
    engine.extend_draft(&mut draft, &calls).unwrap();
    let drafted = checked(&engine, CheckArgs::default());
    engine.commit_draft(draft, "move U1", crate::core::Author::Human);
    assert_eq!(engine.ax().last_check(Checked::Drc).map(|report| report.revision), Some(drafted.revision));
    assert_eq!(drc_status(&engine), Some((drafted.revision, drafted.errors, drafted.warnings)));
}

#[test]
fn a_scene_built_inside_a_draft_is_not_served_for_the_committed_design() {
    use super::scene::Scene;
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let area = || CheckArgs { parts: vec!["U1".to_owned(), "U2".to_owned()], per_rule: Some(usize::MAX), ..CheckArgs::default() };
    let before = checked(&engine, area());
    let moved: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.move", "args": { "ids": ["U1"], "dx": 5_000_000 } }])).unwrap();
    let mut draft = engine.begin_draft().unwrap();
    let calls = engine.ax().resolve(&moved).unwrap();
    engine.extend_draft(&mut draft, &calls).unwrap();
    let inside = checked(&engine, area());
    let drafted_revision = engine.revision();
    engine.abort_draft(draft);

    assert!(engine.revision() < drafted_revision);
    let after = checked(&engine, area());
    assert_eq!(after.revision, engine.revision());
    assert_ne!(spots(&inside, &["clearance", "shorting_items", "courtyards_overlap", "hole_clearance", "silk_overlap", "silk_over_copper"]), spots(&before, &["clearance", "shorting_items", "courtyards_overlap", "hole_clearance", "silk_overlap", "silk_over_copper"]));
    let all: Vec<&str> = before.rules.iter().chain(&after.rules).map(|group| group.rule).collect();
    assert_eq!(spots(&after, &all), spots(&before, &all));
    let served = super::scene::scene(&engine.ax_cache.0, engine.ax().scene_input().unwrap());
    assert_eq!(markers(&served), markers(&Scene::of(engine.ax().scene_input().unwrap(), None)));
}

#[test]
fn shape_cache_release_cases() {
    let cases: [(&str, fn()); 2] = [("the_shape_caches_of_a_scene_are_released_when_the_session_is_idle_and_the_next_check_agrees", || {
                let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
                engine.ax().prepare_check();
                let area = || CheckArgs { parts: vec!["U1".to_owned(), "U2".to_owned()], per_rule: Some(usize::MAX), ..CheckArgs::default() };
                let before = checked(&engine, area());
                let held = || super::scene::scene(&engine.ax_cache.0, engine.ax().scene_input().unwrap()).cached_entries();
                assert!(held() > 0);
                std::thread::sleep(std::time::Duration::from_millis(900));
                assert_eq!(engine.ax_cache.0.scenes.built().map(|scene| scene.cached_entries()), Some(0));
                assert!(!engine.ax_cache.0.scenes.watching(), "the watcher ends after the release");
                let all: Vec<&str> = before.rules.iter().map(|group| group.rule).collect();
                let after = checked(&engine, area());
                assert_eq!(spots(&after, &all), spots(&before, &all));
                assert!(engine.ax_cache.0.scenes.watching(), "a check served by the built scene starts the watcher again");
                assert_eq!(engine.ax_cache.0.scenes.built().map(|scene| scene.cached_entries()), Some(0), "a served check builds nothing");
                std::thread::sleep(std::time::Duration::from_millis(900));
                assert!(!engine.ax_cache.0.scenes.watching());
                let id = engine.design().pcb().footprints[0].uuid.to_string();
                let moved: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "item.move", "args": { "ids": [id], "dx": 1_000_000 } }])).unwrap();
                engine.apply_batch(&moved).unwrap();
                engine.ax().prepare_check();
                assert!(engine.ax_cache.0.scenes.watching(), "the next request starts the watcher again");
                        }),
        ("a_scene_that_only_a_check_built_is_watched_and_its_shape_caches_are_released", || {
                let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
                checked(&engine, CheckArgs { parts: vec!["U1".to_owned()], ..CheckArgs::default() });
                let held = || engine.ax_cache.0.scenes.built().map(|scene| scene.cached_entries());
                assert!(engine.ax_cache.0.scenes.watching(), "the store of the scene starts the watcher");
                assert!(held() > Some(0));
                std::thread::sleep(std::time::Duration::from_millis(900));
                assert_eq!(held(), Some(0));
                assert!(!engine.ax_cache.0.scenes.watching(), "the watcher ends after the release");
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}
