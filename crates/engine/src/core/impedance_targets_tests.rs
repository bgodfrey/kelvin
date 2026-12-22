use serde_json::{json, Value};

use crate::geom::V2;
use crate::pcb::impedance::track_impedance;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::polyline::LineChain;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;
use crate::project::local_settings::LocalSettings;

use super::super::pcb_tests::{board_with_project, call};
use super::super::Engine;
use super::{copper, layer_rows};

const HERE: V2 = V2 { x: 20_000_000, y: 15_000_000 };

fn plane(layer: &str) -> Zone {
    let mut zone = Zone::new();
    zone.net = 1;
    zone.layers = Lset::of(&[PcbLayerId::name_to_layer(layer).expect("a copper layer")]);
    zone.outline = vec![LineChain { points: vec![V2::new(0, 0), V2::new(60_000_000, 0), V2::new(60_000_000, 40_000_000), V2::new(0, 40_000_000)], closed: true, ..LineChain::default() }];
    zone
}

fn stackup(name: &str, preset: &str, text: &str) -> Engine {
    let mut engine = board_with_project(name, text);
    engine.apply_batch(&[call("board_stackup.apply_preset", json!({ "preset": preset })), call("net_classes.merge", json!({ "classes": [{ "name": "USB" }, { "name": "Power", "track_width": 1_000_000 }] }))]).unwrap();
    engine
}

fn targets(engine: &mut Engine, planes: &[&str]) -> Value {
    let targets = json!([{ "netclass": "Default", "ohms": 50 }, { "netclass": "USB", "ohms": 90, "type": "differential" }, { "netclass": "Power", "ohms": 50 }]);
    let applied = engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": targets, "planes": planes }))]).unwrap();
    applied.output.last().cloned().expect("the command reports what it wrote")
}

fn checked(engine: &Engine, report: &Value, planes: &[&str]) -> Vec<(String, String, f64, f64)> {
    let mut board = engine.design().pcb().clone();
    board.zones.extend(planes.iter().map(|layer| plane(layer).into()));
    let mut rows = Vec::new();
    for target in report["targets"].as_array().unwrap() {
        let ohms = if target["profile"].as_str().unwrap().ends_with("differential") { 90.0 } else { 50.0 };
        for row in target["layers"].as_array().unwrap() {
            let layer = PcbLayerId::name_to_layer(row["signal_layer"].as_str().unwrap()).unwrap();
            let gap = Some(row["diff_pair_gap"].as_i64().unwrap() as i32).filter(|gap| *gap > 0);
            let found = track_impedance(&board, layer, row["width"].as_i64().unwrap() as i32, gap, HERE).expect("a plane under the track");
            assert!(!found.planes_assumed);
            rows.push((target["profile"].as_str().unwrap().to_owned(), layer.name(), row["width"].as_f64().unwrap() / 1e6, found.ohms));
            assert!((found.ohms - ohms).abs() / ohms < 0.03, "{} on {}: {:.2} ohm", target["profile"], layer.name(), found.ohms);
        }
    }
    rows
}

fn read_on_board(engine: &Engine, report: &Value) -> Vec<(String, String, f64, f64)> {
    let mut board = engine.design().pcb().clone();
    for zone in &mut board.zones {
        zone.fills.clear();
        zone.is_filled = false;
    }
    let edges = crate::pcb::board_bbox::board_edges_bbox(&board);
    let (low, size) = (edges.origin(), (edges.width(), edges.height()));
    for name in planes_of(report, "planes") {
        let mut zone = plane(&name);
        let (x0, y0, x1, y1) = (low.x, low.y, low.x + size.0 as i32, low.y + size.1 as i32);
        zone.outline = vec![LineChain { points: vec![V2::new(x0, y0), V2::new(x1, y0), V2::new(x1, y1), V2::new(x0, y1)], closed: true, ..LineChain::default() }];
        board.zones.push(zone.into());
    }
    let points: Vec<V2> = (1..10).flat_map(|i| (1..10).map(move |j| (i, j))).map(|(i, j)| V2::new(low.x + (size.0 * i / 10) as i32, low.y + (size.1 * j / 10) as i32)).collect();
    let mut read = Vec::new();
    for target in report["targets"].as_array().unwrap() {
        let profile = target["profile"].as_str().unwrap();
        let ohms: f64 = profile.split(' ').next().unwrap().parse().unwrap();
        for row in target["layers"].as_array().unwrap() {
            let layer = PcbLayerId::name_to_layer(row["signal_layer"].as_str().unwrap()).unwrap();
            let gap = Some(row["diff_pair_gap"].as_i64().unwrap() as i32).filter(|gap| *gap > 0);
            let width = row["width"].as_i64().unwrap() as i32;
            let wanted: Vec<&str> = [row["top_reference_layer"].as_str().unwrap(), row["bottom_reference_layer"].as_str().unwrap()].into_iter().filter(|name| *name != "UNDEFINED").collect();
            let found = points
                .iter()
                .filter_map(|at| track_impedance(&board, layer, width, gap, *at).ok())
                .find(|found| found.references.iter().map(|reference| reference.name()).collect::<Vec<_>>() == wanted)
                .unwrap_or_else(|| panic!("{profile} on {}: no point of the board has the references {wanted:?}", layer.name()));
            assert!((found.ohms - ohms).abs() / ohms < 0.03, "{profile} on {}: the HUD reads {:.2} ohm over {wanted:?}", layer.name(), found.ohms);
            read.push((profile.to_owned(), layer.name(), f64::from(width) / 1e6, found.ohms));
        }
    }
    read
}

fn table(rows: &[(String, String, f64, f64)]) -> String {
    rows.iter().map(|(profile, layer, width, ohms)| format!("{profile:<20} {layer:<7} {width:.4} mm {ohms:.2} ohm")).collect::<Vec<_>>().join("\n")
}

fn demo(name: &str, project: &str) -> Engine {
    let from = crate::test_ref::reference(&format!("kicad/demos/{name}"));
    static COPIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let copy = COPIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::test_ref::scratch(&format!("impedance-{name}-{copy}"));
    for entry in std::fs::read_dir(&from).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    Engine::open(&dir.join(project)).unwrap()
}

fn signal_layers(report: &Value) -> Vec<String> {
    report["targets"][0]["layers"].as_array().unwrap().iter().map(|row| row["signal_layer"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn without_named_planes_the_stackup_planes_stand_and_an_outer_pour_is_no_plane() {
    let mut pic = demo("pic_programmer", "pic_programmer.kicad_pro");
    let default_50 = json!({ "targets": [{ "netclass": "Default", "ohms": 50 }] });
    let applied = pic.apply_batch(&[call("board_stackup.apply_preset", json!({ "preset": "jlcpcb-4-7628" })), call("board_stackup.impedance_targets", default_50.clone())]).unwrap();
    let report = applied.output.last().cloned().unwrap();
    assert_eq!((&report["planes"], &report["planes_without_zone"]), (&json!(["In1.Cu", "In2.Cu"]), &json!(["In1.Cu", "In2.Cu"])), "pic_programmer's B.Cu ground flood is not the reference of F.Cu");
    assert_eq!(signal_layers(&report), ["F.Cu", "B.Cu"]);
    let rows = checked(&pic, &report, &["In1.Cu", "In2.Cu"]);
    assert!(rows.iter().all(|row| (0.3..0.45).contains(&row.2)), "{rows:?}");

    let mut coldfire = demo("kit-dev-coldfire-xilinx_5213", "kit-dev-coldfire-xilinx_5213.kicad_pro");
    let applied = coldfire.apply_batch(&[call("board_stackup.impedance_targets", default_50)]).unwrap();
    let report = applied.output.last().cloned().unwrap();
    assert_eq!(report["planes"], json!(["In1.Cu", "In2.Cu"]), "the routed B.Cu with a pour is a signal layer");
    assert_eq!(report["planes_without_zone"], json!([]));
    assert_eq!(signal_layers(&report), ["F.Cu", "B.Cu"]);
}

fn width_nm(report: &Value, layer: &str) -> i64 {
    report["targets"][0]["layers"].as_array().unwrap().iter().find(|row| row["signal_layer"] == layer).unwrap()["width"].as_i64().unwrap()
}

#[test]
fn four_and_six_layer_widths_hold_the_target_in_the_routing_card_calculator_and_bind_classes_without_their_own_width() {
    let mut four = stackup("impedance-4", "jlcpcb-4-7628", "");
    let report = targets(&mut four, &["In1.Cu", "In2.Cu"]);
    let rows = checked(&four, &report, &["In1.Cu", "In2.Cu"]);
    eprintln!("jlcpcb-4-7628\n{}", table(&rows));
    assert_eq!(rows.len(), 6, "F.Cu and B.Cu for three targets: {rows:?}");
    assert_eq!(report["targets"][2]["kept_own_width_mm"], json!(1.0), "a class with its own width keeps it");
    let classes = four.project.as_ref().unwrap().file.net_settings().classes;
    let profile = |name: &str| classes.iter().find(|class| class.name == name).and_then(|class| class.tuning_profile.clone());
    assert_eq!((profile("Default").as_deref(), profile("USB").as_deref(), profile("Power").as_deref()), (Some("50 ohm"), Some("90 ohm differential"), Some("")));

    let mut six = stackup("impedance-6", "jlcpcb-6-3313", "");
    let report = targets(&mut six, &["In1.Cu", "In4.Cu"]);
    let rows = checked(&six, &report, &["In1.Cu", "In4.Cu"]);
    eprintln!("jlcpcb-6-3313\n{}", table(&rows));
    let layers: Vec<&str> = rows.iter().filter(|row| row.0 == "50 ohm").take(2).map(|row| row.1.as_str()).collect();
    assert_eq!(layers, ["In2.Cu", "In3.Cu"], "the outer 50 ohm width is under the board minimum");
    let skipped: Vec<(&str, i64)> = report["targets"][0]["skipped"].as_array().unwrap().iter().map(|row| (row["layer"].as_str().unwrap(), row["width"].as_i64().unwrap())).collect();
    assert_eq!(skipped.iter().map(|row| row.0).collect::<Vec<_>>(), ["F.Cu", "B.Cu"]);
    assert!(skipped.iter().all(|row| (150_000..200_000).contains(&row.1)), "{skipped:?}");
}

const PADS: &str = "(footprint \"P\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000001\") (at 10 10) \
     (property \"Reference\" \"P1\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000101\") (effects (font (size 1 1) (thickness 0.15)))) \
     (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000201\"))) \
     (footprint \"P\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000002\") (at 30 20) \
     (property \"Reference\" \"P2\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000102\") (effects (font (size 1 1) (thickness 0.15)))) \
     (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000203\")))";

fn width_i32(report: &Value, layer: &str) -> i32 {
    width_nm(report, layer) as i32
}

fn at(x: f64, y: f64) -> Value {
    json!([(x * 1e6) as i64, (y * 1e6) as i64])
}

fn routed(name: &str, auto_track_width: bool, steps: &[(&str, Value)]) -> (Vec<(String, i32)>, Value) {
    let mut engine = stackup(name, "jlcpcb-6-7628", PADS);
    let report = targets(&mut engine, &["In1.Cu", "In4.Cu"]);
    if !auto_track_width {
        let mut local = LocalSettings::new_default(&format!("{name}.kicad_prl"));
        local.set("board.auto_track_width", json!(false));
        engine.project.as_mut().expect("a project").local_settings = Some(local);
    }
    for (step, args) in steps {
        engine.route_step(step, args).unwrap_or_else(|error| panic!("{step}: {error}"));
    }
    let mut widths: Vec<(String, i32)> = engine.design().pcb().tracks.iter().filter_map(|track| if let BoardTrack::Track(t) = track { Some((t.layer.name(), t.width)) } else { None }).collect();
    widths.sort();
    widths.dedup();
    (widths, report)
}

#[test]
fn a_layer_switch_before_the_first_segment_takes_the_width_of_the_new_layer() {
    let (widths, report) = routed(
        "impedance-direct",
        true,
        &[
            ("route.start", json!({ "at": at(30.0, 20.0) })),
            ("route.switch_layer", json!({ "layer": "In2.Cu" })),
            ("route.move", json!({ "at": at(20.0, 10.0) })),
            ("route.fix", json!({ "at": at(20.0, 10.0) })),
            ("route.finish", json!({})),
        ],
    );
    assert_eq!(widths, [("In2.Cu".to_owned(), width_i32(&report, "In2.Cu"))]);
}

#[test]
fn with_automatic_track_width_off_a_via_mid_route_takes_the_width_of_the_new_layer() {
    let steps = [
        ("route.start", json!({ "at": at(10.0, 10.0) })),
        ("route.move", json!({ "at": at(20.0, 10.0) })),
        ("route.switch_layer", json!({ "layer": "In2.Cu" })),
        ("route.fix", json!({ "at": at(20.0, 10.0) })),
        ("route.move", json!({ "at": at(30.0, 20.0) })),
        ("route.fix", json!({ "at": at(30.0, 20.0) })),
    ];
    let (widths, report) = routed("impedance-via", false, &steps);
    assert_eq!(widths, [("F.Cu".to_owned(), width_i32(&report, "F.Cu")), ("In2.Cu".to_owned(), width_i32(&report, "In2.Cu"))]);
    let (widths, report) = routed("impedance-via-auto", true, &steps);
    assert_eq!(widths, [("F.Cu".to_owned(), width_i32(&report, "F.Cu")), ("In2.Cu".to_owned(), width_i32(&report, "F.Cu"))], "KiCad's automatic track width keeps the connected width after the first segment");
}

#[test]
#[ignore = "release: corpus boards through stackup presets and impedance solving; expensive and subtle"]
fn on_pic_programmer_a_track_from_a_pad_takes_the_profile_width_and_holds_the_target_over_the_poured_planes() {
    let mut pic = demo("pic_programmer", "pic_programmer.kicad_pro");
    let applied = pic.apply_batch(&[call("board_stackup.apply_preset", json!({ "preset": "jlcpcb-6-7628" })), call("board_stackup.impedance_targets", json!({ "targets": [{ "netclass": "Default", "ohms": 50 }] }))]).unwrap();
    let report = applied.output.last().cloned().unwrap();
    assert_eq!(report["planes"], json!(["In1.Cu", "In4.Cu"]));
    pic.save().unwrap();
    let project = pic.design().board.as_ref().unwrap().0.with_extension("kicad_pro");
    std::fs::write(project.with_extension("kicad_prl"), r#"{"board": {"auto_track_width": false}, "meta": {"filename": "pic_programmer.kicad_prl", "version": 5}}"#).unwrap();
    let mut pic = Engine::open(&project).unwrap();
    assert_eq!(pic.project.as_ref().and_then(|p| p.local_settings.as_ref()).map(|l| l.board().auto_track_width), Some(false));
    let before = pic.design().pcb().tracks.len();
    for (step, args) in [("route.start", at(118.11, 75.184)), ("route.move", at(118.11, 85.0)), ("route.fix", at(118.11, 85.0)), ("route.finish", json!(null))] {
        let args = match (step, args.is_null()) {
            (_, true) => json!({}),
            ("route.start", _) => json!({ "at": args, "layer": "top_layer", "via": false, "mode": "walkaround", "diff_pair": false }),
            _ => json!({ "at": args }),
        };
        pic.route_step(step, &args).unwrap_or_else(|error| panic!("{step}: {error}"));
    }
    let board = pic.design().pcb();
    let routed: Vec<(String, i32)> = board.tracks[before..].iter().filter_map(|track| if let BoardTrack::Track(t) = track { Some((t.layer.name(), t.width)) } else { None }).collect();
    assert!(!routed.is_empty() && routed.iter().all(|track| *track == ("F.Cu".to_owned(), width_i32(&report, "F.Cu"))), "{routed:?}");
    let rows = checked(&pic, &report, &["In1.Cu", "In4.Cu"]);
    assert_eq!(rows.iter().map(|row| row.1.as_str()).collect::<Vec<_>>(), ["F.Cu", "In2.Cu", "In3.Cu", "B.Cu"]);

    pic.route_step("route.start", &json!({ "at": at(117.8, 73.1), "layer": "top_layer", "via": false, "mode": "walkaround", "diff_pair": false })).unwrap();
    let width = pic.route_meter().expect("a route in empty copper").width;
    pic.route_step("route.cancel", &json!({})).unwrap();
    assert_eq!(width, 500_000, "a route started on no item has no net to bind a profile: KiCad's ImportSizes takes the Default class's own width");
}

fn corpus_targets(name: &str, project: &str, preset: Option<&str>) -> (Engine, Value) {
    let mut engine = demo(name, project);
    let mut calls = Vec::new();
    if let Some(preset) = preset {
        calls.push(call("board_stackup.apply_preset", json!({ "preset": preset })));
    }
    calls.push(call("board_stackup.impedance_targets", json!({ "targets": [{ "netclass": "Default", "ohms": 50 }] })));
    let report = engine.apply_batch(&calls).unwrap().output.last().cloned().unwrap();
    (engine, report)
}

fn planes_of(report: &Value, key: &str) -> Vec<String> {
    report[key].as_array().unwrap().iter().map(|layer| layer.as_str().unwrap().to_owned()).collect()
}

#[test]
#[ignore = "release: corpus boards through stackup presets and impedance solving; expensive and subtle"]
fn a_preset_with_more_layers_takes_the_stackup_planes_and_never_solves_through_other_copper() {
    for (name, project, preset) in [("kit-dev-coldfire-xilinx_5213", "kit-dev-coldfire-xilinx_5213.kicad_pro", "jlcpcb-6-7628"), ("video", "video.kicad_pro", "pcbway-6")] {
        let (engine, report) = corpus_targets(name, project, Some(preset));
        assert_eq!(planes_of(&report, "planes"), ["In1.Cu", "In4.Cu"], "{name}: the old In2.Cu pour is a signal layer of the new stackup");
        assert_eq!(planes_of(&report, "pours_on_signal_layers").first().map(String::as_str), Some("In2.Cu"), "{name}");
        let (layers, too_narrow): (&[&str], &[&str]) = if name == "video" { (&["F.Cu", "In2.Cu", "B.Cu"], &["In3.Cu"]) } else { (&["F.Cu", "In2.Cu", "In3.Cu", "B.Cu"], &[]) };
        assert_eq!(signal_layers(&report), layers, "{name}: In3.Cu is solved against the old In2.Cu pour next to it: {report}");
        let skipped: Vec<&str> = report["targets"][0]["skipped"].as_array().unwrap().iter().filter(|row| row["reason"].as_str().unwrap().contains("minimum track width")).map(|row| row["layer"].as_str().unwrap()).collect();
        assert_eq!(skipped, too_narrow, "{name}");
        assert!(report["targets"][0]["layers"].as_array().unwrap().iter().all(|row| row["width"].as_i64().unwrap() < 1_000_000), "{name}: {report}");
        read_on_board(&engine, &report);
    }
}

#[test]
#[ignore = "release: corpus boards through stackup presets and impedance solving; expensive and subtle"]
fn an_inner_layer_with_tracks_is_a_signal_layer_even_under_a_pour() {
    let (engine, report) = corpus_targets("cm5_minima", "CM5_MINIMA_3.kicad_pro", None);
    assert_eq!(planes_of(&report, "planes"), ["In1.Cu", "In4.Cu"]);
    assert_eq!(signal_layers(&report), ["F.Cu", "In2.Cu", "In3.Cu", "B.Cu"]);
    let read = read_on_board(&engine, &report);
    assert!(read.iter().any(|row| row.1 == "In2.Cu"), "{read:?}");

    let (engine, report) = corpus_targets("royalblue54L_feather", "RoyalBlue54L-Feather.kicad_pro", None);
    assert_eq!(planes_of(&report, "planes"), ["In1.Cu", "In3.Cu", "In6.Cu"]);
    assert_eq!(signal_layers(&report), ["F.Cu", "In2.Cu", "In4.Cu", "In5.Cu", "B.Cu"]);
    let read = read_on_board(&engine, &report);
    assert!(read.iter().any(|row| row.1 == "In4.Cu"), "{read:?}");
}

#[test]
fn an_outer_layer_is_solved_only_over_the_copper_next_to_it() {
    let engine = stackup("impedance-outer", "jlcpcb-6-7628", "");
    let board = engine.design().pcb();
    let stack = copper(board);
    let (rows, skipped) = layer_rows(board, &[stack[2], stack[4]], 50.0, None, 0);
    assert!(rows.iter().all(|row| row["signal_layer"] != "F.Cu"), "{rows:?}");
    assert_eq!(skipped[0]["layer"], "F.Cu");
    assert!(skipped[0]["reason"].as_str().unwrap().starts_with("In1.Cu lies between it and its nearest reference In2.Cu"), "{skipped:?}");
}


fn preset_of(board: &crate::pcb::board::Board) -> &'static crate::fab::stackup::Preset {
    use crate::fab::house::House;
    use crate::fab::stackup::{Dielectric, Preset};
    use crate::pcb::setup::StackupItemType;
    let items = crate::pcb::board_stackup::board_stackup(board).items;
    let copper: Vec<i32> = items.iter().filter(|item| item.item_type == StackupItemType::Copper).map(|item| item.sublayers[0].thickness).collect();
    let between: Vec<Dielectric> = items
        .iter()
        .filter(|item| item.item_type == StackupItemType::Dielectric)
        .map(|item| {
            let thickness: i32 = item.sublayers.iter().map(|layer| layer.thickness).sum();
            let weighted: f64 = item.sublayers.iter().map(|layer| f64::from(layer.thickness) * layer.epsilon_r).sum();
            Dielectric { core: item.type_name == "core", material: "board", thickness, epsilon_r: weighted / f64::from(thickness) }
        })
        .collect();
    Box::leak(Box::new(Preset {
        id: "board",
        name: "board",
        house: House::Jlcpcb,
        copper: Box::leak(copper.into_boxed_slice()),
        between: Box::leak(between.into_boxed_slice()),
        mask: None,
        finish: None,
        source: "",
        note: "",
    }))
}

#[test]
#[ignore = "release: corpus boards through stackup presets and impedance solving; expensive and subtle"]
fn the_stackup_table_gives_the_off_centre_pair_widths_of_the_targets_on_vme_wren() {
    let mut engine = demo("vme-wren", "vme-wren.kicad_pro");
    let applied = engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": [{ "netclass": "Default", "ohms": 90, "type": "differential" }] }))]).unwrap();
    let report = applied.output.last().cloned().unwrap();
    let rows = report["targets"][0]["layers"].as_array().unwrap().clone();
    let gap = rows[0]["diff_pair_gap"].as_i64().unwrap() as i32;
    let board = engine.design().pcb();
    let stack = copper(board);
    let planes: Vec<usize> = planes_of(&report, "planes").iter().map(|name| stack.iter().position(|layer| layer.name() == *name).unwrap()).collect();
    let table = crate::fab::stackup::widths(preset_of(board), &planes, gap);
    let mut compared = 0;
    for row in rows.iter().filter(|row| !matches!(row["signal_layer"].as_str(), Some("F.Cu" | "B.Cu"))) {
        let index = stack.iter().position(|layer| layer.name() == row["signal_layer"].as_str().unwrap()).unwrap();
        let listed = table.iter().find(|layer| layer.index == index).expect("the table has the layer");
        let crate::fab::stackup::Line::Stripline { height_above, height_below, .. } = listed.line else { panic!("{:?}", listed.line) };
        assert_ne!(height_above, height_below, "an off-centre stripline");
        let from_table = listed.differential[0].width.expect("a 90 ohm pair width");
        let target = row["width"].as_i64().unwrap() as f64;
        assert_eq!(f64::from(from_table), target, "{}: one calculation", row["signal_layer"]);
        compared += 1;
    }
    assert_eq!(compared, 4);
}

fn qa(stem: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("impedance-qa-{stem}"));
    for extension in ["kicad_pcb", "kicad_pro"] {
        std::fs::copy(crate::test_ref::reference(&format!("kicad/qa/data/pcbnew/{stem}.{extension}")), dir.join(format!("{stem}.{extension}"))).unwrap();
    }
    Engine::open(&dir.join(format!("{stem}.kicad_pro"))).unwrap()
}

#[test]
fn the_layers_typed_power_are_the_planes_whenever_there_are_any() {
    let mut engine = qa("issue17429");
    let report = engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": [{ "netclass": "Default", "ohms": 50 }] }))]).unwrap().output.last().cloned().unwrap();
    assert_eq!(planes_of(&report, "planes"), ["In1.Cu", "In2.Cu", "In5.Cu"], "{report}");
    let rows = report["targets"][0]["layers"].as_array().unwrap();
    let references = |layer: &str| rows.iter().find(|row| row["signal_layer"] == layer).map(|row| (row["top_reference_layer"].as_str().unwrap().to_owned(), row["bottom_reference_layer"].as_str().unwrap().to_owned()));
    assert_eq!(references("F.Cu"), Some(("UNDEFINED".to_owned(), "In1.Cu".to_owned())));
    assert_eq!(references("In3.Cu"), Some(("In2.Cu".to_owned(), "In5.Cu".to_owned())));
    assert_eq!(references("In4.Cu"), Some(("In2.Cu".to_owned(), "In5.Cu".to_owned())));
    let skipped: Vec<&str> = report["targets"][0]["skipped"].as_array().unwrap().iter().map(|row| row["layer"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["In6.Cu", "B.Cu"], "the In6.Cu pour, typed signal, is no reference: {report}");
    read_on_board(&engine, &report);
}

#[test]
fn a_board_without_planes_is_refused_with_the_way_to_name_them() {
    let mut engine = stackup("impedance-refused", "jlcpcb-6-7628", "");
    let refused = engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": [{ "netclass": "Default", "ohms": 50 }], "planes": ["F.Cu"] }))]).unwrap_err().error.to_string();
    assert!(refused.contains("In1.Cu: ") && !refused.contains('{'), "{refused}");
    assert!(refused.contains("power in Board Setup > Board Editor Layers"), "{refused}");
}

const PROFILE_LIST: &str = "tuning_profiles.tuning_profiles_impedance_geometric";

fn refusal(engine: &mut Engine, targets: Value) -> String {
    engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": targets }))]).expect_err("the targets are refused").error.to_string()
}

fn profiles(engine: &Engine) -> Value {
    engine.project.as_ref().expect("a project").file.get(PROFILE_LIST).cloned().unwrap_or_else(|| json!([]))
}

fn set_profiles(engine: &mut Engine, profiles: Value) {
    engine.project.as_mut().expect("a project").file.set(PROFILE_LIST, profiles);
}

#[test]
fn a_target_with_an_unknown_key_a_wrong_type_or_a_clashing_twin_writes_nothing() {
    let mut engine = stackup("impedance-bad-targets", "jlcpcb-4-7628", "");
    for (targets, cause) in [
        (json!([{ "netclass": "Default", "ohms": 50, "planes": ["In1.Cu"] }]), "not planes"),
        (json!([{ "netclass": "Default", "ohms": 50, "type": 2 }]), "not 2"),
        (json!([{ "netclass": "Default", "ohms": 50, "type": null }]), "not null"),
        (json!([{ "netclass": "Default", "ohms": 50 }, { "netclass": "Default", "ohms": 60 }]), "two targets"),
        (json!([{ "netclass": "Default", "ohms": 90, "type": "differential", "gap": 150_000 }, { "netclass": "USB", "ohms": 90, "type": "differential", "gap": 200_000 }]), "different gaps"),
    ] {
        let refused = refusal(&mut engine, targets);
        assert!(refused.contains(cause), "{cause}: {refused}");
    }
    assert_eq!(profiles(&engine), json!([]));
}

#[test]
fn a_re_solve_keeps_the_via_delays_and_refuses_to_take_over_another_profile_of_the_same_name() {
    let mut engine = stackup("impedance-replace", "jlcpcb-4-7628", "");
    let usb = |ohms: u32, gap: i64| json!([{ "netclass": "USB", "ohms": ohms, "type": "differential", "gap": gap }]);
    engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": usb(90, 150_000) }))]).unwrap();
    let mut kept = profiles(&engine);
    let via = json!([{ "signal_layer_from": "F.Cu", "signal_layer_to": "B.Cu", "via_layer_from": "F.Cu", "via_layer_to": "B.Cu", "delay": 2_000 }]);
    kept[0]["via_prop_delay"] = json!(7_000);
    kept[0]["via_overrides"] = via.clone();
    kept[0]["enable_time_domain_tuning"] = json!(true);
    set_profiles(&mut engine, kept);

    engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": usb(90, 200_000) }))]).unwrap();
    let solved = profiles(&engine);
    assert_eq!((&solved[0]["via_prop_delay"], &solved[0]["via_overrides"], &solved[0]["enable_time_domain_tuning"]), (&json!(7_000), &via, &json!(true)));
    assert_eq!(solved[0]["layer_entries"][0]["diff_pair_gap"], 200_000, "the only user of the profile may change its gap");

    let shared = json!([{ "netclass": "Default", "ohms": 90, "type": "differential", "gap": 150_000 }]);
    let refused = refusal(&mut engine, shared);
    assert!(refused.contains("also used by USB"), "{refused}");
    engine.apply_batch(&[call("board_stackup.impedance_targets", json!({ "targets": [{ "netclass": "Default", "ohms": 90, "type": "differential", "gap": 200_000 }] }))]).unwrap();

    let mut manual = solved.clone();
    manual[0]["layer_entries"][0]["width"] = json!(345_678);
    set_profiles(&mut engine, manual.clone());
    let refused = refusal(&mut engine, usb(90, 200_000));
    assert!(refused.contains("also used by Default"), "{refused}");
    assert_eq!(profiles(&engine), manual);

    for (field, value) in [("target_impedance", json!(75.0)), ("type", json!(0))] {
        let mut other = solved.clone();
        other[0][field] = value;
        set_profiles(&mut engine, other.clone());
        let refused = refusal(&mut engine, usb(90, 200_000));
        assert!(refused.contains("another type or target impedance"), "{field}: {refused}");
        assert_eq!(profiles(&engine), other);
    }
}
