use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::geom::shape::ShapeRef;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::F_CU;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::BoardTrack;
use crate::router::pns_counters::{self, Counter};
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::FieldProbe;

use super::pcb_route::RouterInputs;
use super::pcb_route_field::{CAP, TILE, stamp};
use super::pcb_tests::{board, call};
use super::route_critic_tests::{drc, on_disk};
use super::Engine;

fn fnv(name: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ 0x9e37_79b9_7f4a_7c15;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

fn bench_nets(board: &Board, count: usize) -> BTreeSet<i32> {
    let mut candidates: Vec<(u64, i32)> = Vec::new();
    for (code, name) in board.nets.iter().enumerate().skip(1) {
        let code = code as i32;
        let pads = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.net == code && pad.attribute != PadAttrib::Npth).count();
        let zoned = board.zones.iter().map(|zone| &**zone).chain(board.footprints.iter().flat_map(|footprint| footprint.zones.iter())).any(|zone| zone.net == code);
        let routed = board.tracks.iter().any(|track| track.net() == code && matches!(track, BoardTrack::Track(_)));
        if (2..=8).contains(&pads) && !zoned && routed {
            candidates.push((fnv(name), code));
        }
    }
    candidates.sort();
    candidates.into_iter().take(count).map(|(_, code)| code).collect()
}

fn line(track: &BoardTrack) -> String {
    match track {
        BoardTrack::Track(track) => format!("T {} {} {} {:?} {:?} {:?}", track.net, track.layer.0, track.width, track.start, track.mid, track.end),
        BoardTrack::Via(via) => format!("V {} {:?}", via.net, via.pos),
    }
}

fn others(board: &Board, nets: &BTreeSet<i32>) -> BTreeMap<Kiid, String> {
    board.tracks.iter().filter(|track| !nets.contains(&track.net())).map(|track| (track.uuid(), line(track))).collect()
}

struct Run {
    output: Value,
    left: usize,
    existing_changed: usize,
    collision_pairs: u64,
    vias: usize,
    designer_vias: usize,
    length: f64,
    designer_length: f64,
}

fn length_of(board: &Board, nets: &BTreeSet<i32>) -> (f64, usize) {
    let mut length = 0.0;
    let mut vias = 0;
    for track in board.tracks.iter().filter(|track| nets.contains(&track.net())) {
        match track {
            BoardTrack::Track(track) => length += f64::from(track.end.x - track.start.x).hypot(f64::from(track.end.y - track.start.y)),
            BoardTrack::Via(_) => vias += 1,
        }
    }
    (length / 1e6, vias)
}

fn run(folder: &str, project: &str, pick: Result<usize, &[&str]>, args: Value) -> Run {
    let from = crate::test_ref::reference(folder);
    let dir = crate::test_ref::scratch(&format!("route-field-{}", project.replace('.', "-")));
    for entry in std::fs::read_dir(&from).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    let mut engine = Engine::open(&dir.join(project)).unwrap();
    let board = engine.design().pcb();
    let nets: BTreeSet<i32> = match pick {
        Ok(count) => bench_nets(board, count),
        Err(names) => names.iter().map(|name| board.find_net_by_name(name).unwrap()).collect(),
    };
    let (designer_length, designer_vias) = length_of(board, &nets);
    let ids: Vec<String> = board.tracks.iter().filter(|track| nets.contains(&track.net())).map(|track| track.uuid().to_string()).collect();
    let names: Vec<String> = nets.iter().map(|net| board.nets[*net as usize].clone()).collect();
    engine.apply_batch(&[call("item.delete", json!({ "ids": ids }))]).unwrap();
    let before = others(engine.design().pcb(), &nets);
    let mut args = args;
    args["nets"] = json!(names);
    pns_counters::reset();
    let applied = engine.apply_batch(&[call("board.autoroute", args)]).unwrap();
    let collision_pairs = pns_counters::get(Counter::CollisionPairs);
    let board = engine.design().pcb();
    let after = others(board, &nets);
    let existing_changed = before.iter().filter(|(uuid, text)| after.get(*uuid) != Some(*text)).count() + after.keys().filter(|uuid| !before.contains_key(*uuid)).count();
    let left = engine.design().connectivity().unwrap().unconnected_edges().into_iter().filter(|edge| nets.contains(&edge.net)).count();
    let (length, vias) = length_of(board, &nets);
    let _ = std::fs::remove_dir_all(&dir);
    Run { output: applied.output[0].clone(), left, existing_changed, collision_pairs, vias, designer_vias, length, designer_length }
}

fn report(name: &str, run: &Run) {
    println!(
        "FIELD {name}: routed {}/{} left {} vias {} (designer {}) length {:.2} mm (designer {:.2}) collision_pairs {} existing_changed {} floor {} field {} failed {}",
        run.output["routed"], run.output["connections"], run.left, run.vias, run.designer_vias, run.length, run.designer_length, run.collision_pairs, run.existing_changed, run.output["floor"], run.output["field"], run.output["failed"]
    );
}

#[test]
#[ignore = "routes corpus boards: minutes in a debug build"]
fn the_field_search_routes_the_bench_boards_without_moving_existing_copper() {
    let only = std::env::var("FIELD_BOARD").unwrap_or_default();
    let field_only = json!({ "variants": std::env::var("FIELD_VARIANTS").is_ok(), "field": std::env::var("FIELD_OFF").is_err(), "pairs": std::env::var("FIELD_PAIRS").is_ok(), "via_cost": std::env::var("FIELD_VIA").ok().and_then(|text| text.parse::<i64>().ok()).unwrap_or(30_000_000) });
    let cases: [(&str, &str, &str, Result<usize, &[&str]>); 6] = [
        ("ecc83", "kicad/demos/ecc83", "ecc83-pp.kicad_pro", Ok(8)),
        ("pic", "kicad/demos/pic_programmer", "pic_programmer.kicad_pro", Ok(8)),
        ("multichannel", "kicad/demos/multichannel", "multichannel_mixer.kicad_pro", Ok(12)),
        ("cm5", "kicad/demos/cm5_minima", "CM5_MINIMA_3.kicad_pro", Ok(12)),
        ("stickhub", "kicad/demos/stickhub", "StickHub.kicad_pro", Err(&["/D+", "/D-"])),
        ("jetson", "kicad/demos/jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard.kicad_pro", Ok(8)),
    ];
    for (name, folder, project, pick) in cases {
        if !only.is_empty() && !only.split(',').any(|wanted| wanted == name) {
            continue;
        }
        let started = std::time::Instant::now();
        let result = run(folder, project, pick, field_only.clone());
        report(name, &result);
        println!("FIELD {name}: {:.1} s passes {}", started.elapsed().as_secs_f64(), result.output["passes"]);
        assert_eq!(result.existing_changed, 0, "{name}");
        if matches!(name, "pic" | "multichannel" | "cm5") {
            assert_eq!(result.left, 0, "{name}");
        }
    }
}

#[test]
fn a_stamp_holds_the_distance_to_a_polygon_inside_its_clearance() {
    let corners = [V2::new(800_000, 400_000), V2::new(1_200_000, 800_000), V2::new(800_000, 1_200_000), V2::new(400_000, 800_000)];
    let pad = ShapeSimple::from_line_chain(&ShapeLineChain::from_points(&corners, true));
    let reach = 200_000;
    let mut cells = vec![i32::MAX; 32 * 32];
    stamp(&mut cells, V2::new(0, 0), 50_000, &ShapeRef::Simple(&pad), reach);
    let slack = |x: usize, y: usize| cells[y * 32 + x];
    assert!((slack(9, 9) - 12_132).abs() <= 1, "50 um outside the clearance: {}", slack(9, 9));
    assert!((slack(10, 10) + 58_579).abs() <= 1, "inside the clearance: {}", slack(10, 10));
    assert_eq!(slack(16, 16), -reach, "inside the pad");
    assert_eq!(slack(4, 4), i32::MAX, "out of reach");
}

#[test]
fn the_field_and_the_router_agree_at_every_cell() {
    let items = concat!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000101\") (at 2 2) ",
        "(pad \"1\" smd circle (at 0 0) (size 1.4 1.4) (layers \"F.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-000000000201\")) ",
        "(pad \"2\" smd rect (at 2.4 0 30) (size 1.2 0.6) (layers \"F.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-000000000202\")) ",
        "(pad \"3\" smd oval (at 0 2.4) (size 1.8 0.7) (layers \"F.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-000000000203\")) ",
        "(pad \"4\" smd roundrect (at 2.4 2.4) (size 1.1 1.1) (layers \"F.Cu\") (roundrect_rratio 0.25) (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-000000000204\")) ",
        "(pad \"\" np_thru_hole circle (at 4.4 1.2) (size 0.9 0.9) (drill 0.9) (layers \"*.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000205\"))) ",
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000102\") (at 6 6) ",
        "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"A\") (uuid \"eeeeeeee-0000-4000-8000-000000000206\"))) ",
        "(segment (start 0.5 5.3) (end 3.1 6.4) (width 0.3) (layer \"F.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-000000000301\")) ",
        "(via (at 4.6 4.2) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-000000000302\")) ",
        "(gr_line (start 0 7.4) (end 7 7.4) (stroke (width 0.05) (type default)) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-000000000401\")) "
    );
    let engine = board("field-agrees", items);
    let pcb = engine.design().pcb();
    let net = net_handle(pcb.find_net_by_name("A").unwrap());
    let mut tool = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None).build(pcb).unwrap();
    tool.use_command_settings();
    let layer = crate::pcb::layer::F_CU;
    let (width, pitch) = (200_000, 50_000);
    let half = TILE * pitch / 2;
    let radius = (f64::from(half) * std::f64::consts::SQRT_2).ceil() as i32 + width / 2 + CAP;
    let (mut checked, mut blocked, mut differ) = (0, 0, Vec::new());
    for ty in 0..5 {
        for tx in 0..5 {
            let corner = V2::new(tx * TILE * pitch, ty * TILE * pitch);
            let mut cells = vec![CAP; (TILE * TILE) as usize];
            tool.visit_obstacles(net, None, None, FieldProbe::Track { layer, width }, V2::new(corner.x + half, corner.y + half), radius, &mut |shape, reach, _| {
                stamp(&mut cells, corner, pitch, &shape, reach);
            });
            for iy in 0..TILE {
                for ix in 0..TILE {
                    let slack = cells[(iy * TILE + ix) as usize];
                    if slack.abs() <= 1_000 {
                        continue;
                    }
                    let at = V2::new(corner.x + ix * pitch, corner.y + iy * pitch);
                    let free = tool.segment_free(at, at, layer, net, width);
                    checked += 1;
                    blocked += usize::from(!free);
                    if (slack > 0) != free {
                        differ.push((at.x, at.y, slack, free));
                    }
                }
            }
        }
    }
    assert!(blocked > 1_000 && checked - blocked > 1_000, "{checked} cells, {blocked} blocked");
    assert!(differ.is_empty(), "{} of {checked} cells differ, first {:?}", differ.len(), &differ[..differ.len().min(20)]);
}

fn channel_items(net: &str, gap: f64) -> String {
    let pad = |index: u32, at: (f64, f64), net: &str, kind: &str, size: f64| {
        let (drill, layers) = if kind == "thru_hole" { ("(drill 1)", "*.Cu") } else { ("", "F.Cu") };
        format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"abababab-0001-4000-8000-{index:012}\") (at {} {}) (pad \"1\" {kind} circle (at 0 0) (size {size} {size}) {drill} (layers \"{layers}\") (net \"{net}\") (uuid \"abababab-0002-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    let middle = 100.013;
    [
        pad(1, (96.0, 100.0), net, "smd", 0.8),
        pad(2, (104.0, 100.0), net, "smd", 0.8),
        pad(3, (100.0, middle - 15.0 - gap / 2.0), "P", "thru_hole", 30.0),
        pad(4, (100.0, middle + 15.0 + gap / 2.0), "Q", "thru_hole", 30.0),
    ]
    .concat()
}

fn channel(name: &str, gap: f64) -> Value {
    let items = channel_items("N", gap);
    let rules = "(version 1)\n(rule w (constraint track_width (min 0.8mm) (opt 0.8mm)))\n(rule c (constraint clearance (min 0.4mm)))\n";
    let (mut engine, path) = on_disk(name, &items, rules, "{}");
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["N"], "variants": false }))]).unwrap().output.remove(0);
    engine.save().unwrap();
    assert!(!drc(&path).contains_key("Clearance"), "{name}");
    output
}

#[test]
fn a_connection_that_fails_only_because_of_an_inferred_width_routes_at_the_class_width_and_says_so() {
    for (name, gap, expected) in [("intent-mid", 1.09, (300_387 + 250_000) / 2), ("intent-relax", 1.065, 250_000)] {
        let items = channel_items("VBUS", gap);
        let rules = "(version 1)\n(rule c (constraint clearance (min 0.4mm)))\n";
        let project = r#"{"net_settings":{"classes":[{"name":"Default","track_width":0.25}],"meta":{"version":5}}}"#;
        let (mut engine, _) = on_disk(name, &items, rules, project);
        let report = engine.apply_batch(&[call("board.autoroute", json!({"nets":["VBUS"], "variants":false, "vias":false}))]).unwrap().output.remove(0);
        assert_eq!(report["routed"], 1, "{report}");
        assert_eq!(report["intent"]["relaxed"][0]["net"], "VBUS", "{report}");
        let widths: BTreeSet<_> = engine.design().pcb().tracks.iter().filter_map(|track| match track {
            BoardTrack::Track(track) => Some(track.width),
            _ => None,
        }).collect();
        assert_eq!(widths, BTreeSet::from([expected]), "{name} {report}");
    }
}

#[test]
fn a_channel_with_no_margin_is_routed_and_a_narrower_one_is_a_proven_neck() {
    for (name, gap) in [("channel-exact", 1.6), ("channel-wide", 1.61)] {
        let output = channel(name, gap);
        assert_eq!(output["routed"], 1, "{name}: {output}");
    }
    let output = channel("channel-narrow", 1.59);
    assert_eq!(output["routed"], 0, "{output}");
    let neck = &output["failed"][0]["neck"];
    assert_eq!(neck["proven"], true, "{output}");
    assert!((4_400..=5_000).contains(&neck["short_nm"].as_i64().unwrap()), "{output}");
}

fn tuned(name: &str, extra: &str) -> (Value, std::path::PathBuf) {
    let pad = |index: u32, at: (f64, f64), net: &str| {
        format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"abababab-0001-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"abababab-0002-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (112.0, 100.0), "N"), extra.to_string()].concat();
    let rules = "(version 1)\n(rule len (condition \"A.NetName == 'N'\") (constraint length (min 29.5mm) (max 30.5mm)))\n";
    let (mut engine, path) = on_disk(name, &items, rules, "{}");
    let before = open_ground(&engine, &path);
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["N"], "vias": false }))]).unwrap().output.remove(0);
    engine.save().unwrap();
    assert_eq!(open_ground(&engine, &path), before, "{output}");
    (output, path)
}

fn open_ground(engine: &Engine, path: &std::path::Path) -> usize {
    let Some(code) = engine.design().pcb().find_net_by_name("GND") else { return 0 };
    let mut filled = crate::pcb::drc::job::DrcBoard::load(path).unwrap();
    filled.refill_zones();
    filled.rebuild_connectivity();
    filled.expr_board().connectivity.unconnected_edges().into_iter().filter(|edge| edge.net == code).count()
}

#[test]
fn a_net_with_a_length_window_is_tuned_into_it() {
    let (output, path) = tuned("tune-open", "");
    assert_eq!(output["routed"], 1, "{output}");
    let found = drc(&path);
    assert!(!found.contains_key("LengthOutOfRange") && !found.contains_key("Clearance") && !found.contains_key("UnconnectedItems"), "{found:?}");
}

#[test]
fn a_meander_that_would_cut_a_pour_is_not_kept() {
    let ground = |index: u32, at: (f64, f64)| {
        format!("(footprint \"G\" (layer \"F.Cu\") (uuid \"abababab-0006-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"GND\") (uuid \"abababab-0007-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    let strip = |index: u32, y: f64| {
        format!(
            "{}{}(zone (net \"GND\") (layer \"F.Cu\") (uuid \"abababab-0008-4000-8000-{index:012}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 92 {}) (xy 120 {}) (xy 120 {}) (xy 92 {})))) ",
            ground(index * 2, (93.0, y)), ground(index * 2 + 1, (119.0, y)), y - 0.15, y - 0.15, y + 0.15, y + 0.15
        )
    };
    let (output, _) = tuned("tune-pour", &[strip(1, 99.1), strip(2, 100.9)].concat());
    assert_eq!(output["routed"], 0, "{output}");
    assert!(output["failed"][0]["reason"].as_str().unwrap().contains("would cut a zone of GND"), "{output}");
}

#[test]
fn a_pair_is_routed_before_a_shorter_single_net() {
    let pad = |index: u32, at: (f64, f64), net: &str, layer: &str| {
        format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"abababab-0009-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd circle (at 0 0) (size 0.5 0.5) (layers \"{layer}\") (net \"{net}\") (uuid \"abababab-000a-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    let items: String = [("S", 100.0, 2.0), ("D_P", 102.0, 10.0), ("D_N", 103.0, 10.0)]
        .iter()
        .enumerate()
        .map(|(index, &(net, y, length))| [pad(index as u32 * 2, (100.0, y), net, "F.Cu"), pad(index as u32 * 2 + 1, (100.0 + length, y), net, "B.Cu")].concat())
        .collect();
    let (mut engine, _) = on_disk("order", &items, "(version 1)\n", "{}");
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "vias": false }))]).unwrap().output.remove(0);
    let taken: Vec<&str> = output["failed"].as_array().unwrap().iter().filter_map(|entry| entry["net"].as_str()).collect();
    assert_eq!(taken, ["D_P", "D_N", "S"], "{output}");
}

#[test]
fn field_tiles_are_kept_only_when_no_clearance_rule_reads_more_than_the_tile_key_holds() {
    let reused = |name: &str, constraint: &str, condition: &str| {
        let rules = format!("(version 1)\n(rule r (condition \"{condition}\") (constraint {constraint} (min 0.3mm)))\n");
        let pad = "(footprint \"P\" (layer \"F.Cu\") (uuid \"abababab-000b-4000-8000-000000000001\") (at 100 100) (pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N\") (uuid \"abababab-000c-4000-8000-000000000001\"))) ";
        let (engine, _) = on_disk(name, pad, &rules, "{}");
        let tool = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None).build(engine.design().pcb()).unwrap();
        tool.clearances_read_only_item_classes()
    };
    for (index, condition) in ["A.NetClass == 'Default'", "A.NetName == 'N'", "A.Type == 'Via'", "A.Layer == 'F.Cu'", "A.inDiffPair('*')"].iter().enumerate() {
        assert!(reused(&format!("reuse-{index}"), "clearance", condition), "{condition}");
    }
    for (index, constraint) in ["clearance", "hole_clearance", "hole_to_hole", "edge_clearance", "physical_clearance", "physical_hole_clearance"].iter().enumerate() {
        for (other, condition) in ["A.insideArea('x')", "A.intersectsCourtyard('U1')", "A.Width > 0.1mm"].iter().enumerate() {
            assert!(!reused(&format!("noreuse-{index}-{other}"), constraint, condition), "{constraint} {condition}");
        }
    }
}

fn probe_smd(index: u32, at: (f64, f64), net: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"eeeeeeee-0001-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"eeeeeeee-0002-4000-8000-{index:012}\"))) ",
        at.0, at.1
    )
}

#[test]
fn a_via_probe_sees_the_wide_back_side_of_a_via_with_one_size_per_layer() {
    let items = [
        probe_smd(1, (100.0, 100.0), "A"),
        "(via (at 110 106) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (padstack (mode front_inner_back) (layer \"B.Cu\" (size 3))) (net \"C\") (uuid \"eeeeeeee-0000-4000-8000-000000000302\")) ".to_string(),
    ]
    .concat();
    let (engine, _) = on_disk("probe-stack", &items, "", "{}");
    let board = engine.design().pcb();
    let mut tool = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None).build(board).unwrap();
    tool.use_command_settings();
    let net = net_handle(board.find_net_by_name("A").unwrap());
    let (diameter, pitch) = (600_000, 50_000);
    let at = V2::new(111_500_000, 106_000_000);
    let corner = V2::new(at.x - TILE / 2 * pitch, at.y - TILE / 2 * pitch);
    let mut cells = vec![CAP; (TILE * TILE) as usize];
    tool.visit_obstacles(net, None, None, FieldProbe::Via { diameter, drill: 300_000 }, at, 3_000_000, &mut |shape, reach, _| {
        stamp(&mut cells, corner, pitch, &shape, reach);
    });
    assert!(cells[(TILE / 2 * TILE + TILE / 2) as usize] < 0, "a 0.6 mm via 1.5 mm from a 3 mm annulus overlaps it");
}

fn probe_outline() -> &'static str {
    "(gr_rect (start 90 80) (end 130 115) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-000000000401\")) "
}

#[test]
fn a_net_does_not_route_across_its_own_existing_branch() {
    let branch = "(segment (start 100 100) (end 120 100) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"eeeeeeee-0000-4000-8000-000000000303\")) ".to_string();
    let items = [probe_outline().to_string(), probe_smd(1, (100.0, 100.0), "A"), probe_smd(2, (120.0, 100.0), "A"), probe_smd(3, (110.0, 97.0), "A"), probe_smd(4, (110.0, 103.0), "A"), branch].concat();
    let (mut engine, _) = on_disk("probe-own-net", &items, "", "{}");
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["A"] }))]).unwrap().output[0].clone();
    assert_eq!(output["routed"], output["connections"], "{output}");
    let net = engine.design().pcb().find_net_by_name("A").unwrap();
    let laid: Vec<Seg> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) if track.net == net && track.layer == F_CU => Some(Seg::new(track.start, track.end)),
            _ => None,
        })
        .collect();
    let side = |a: V2, b: V2, c: V2| (i64::from(b.x - a.x) * i64::from(c.y - a.y) - i64::from(b.y - a.y) * i64::from(c.x - a.x)).signum();
    for (index, one) in laid.iter().enumerate() {
        for other in &laid[index + 1..] {
            let proper = side(one.a, one.b, other.a) * side(one.a, one.b, other.b) < 0 && side(other.a, other.b, one.a) * side(other.a, other.b, one.b) < 0;
            assert!(!proper, "{one:?} crosses {other:?}");
        }
    }
}

fn uuid(group: u32, index: u32) -> String {
    format!("(uuid \"eeeeeeee-{group:04}-4000-8000-{index:012}\")")
}

fn area_pad(index: u32, at: (f64, f64), layer: &str) -> String {
    format!("(footprint \"P\" (layer \"F.Cu\") {} (at {} {}) (pad \"1\" smd rect (at 0 0) (size 0.3 0.3) (layers \"{layer}\") (net \"A\") {})) ", uuid(11, index), at.0, at.1, uuid(12, index))
}

fn named_area(from: (f64, f64), to: (f64, f64)) -> String {
    format!(
        "(zone (layers \"F.Cu\" \"B.Cu\") {0} (name \"zone1\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (polygon (pts (xy {1} {2}) (xy {3} {2}) (xy {3} {4}) (xy {1} {4})))) ",
        uuid(13, 1),
        from.0,
        from.1,
        to.0,
        to.1,
    )
}

fn around() -> String {
    format!("(gr_rect (start 94 90) (end 112 110) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") {}) ", uuid(14, 1))
}

const FINE: &str = r#"{"net_settings":{"classes":[{"name":"Default","clearance":0.075,"track_width":0.15,"via_diameter":0.6,"via_drill":0.3}],"meta":{"version":4}},"board":{"design_settings":{"rules":{"min_clearance":0.0,"min_hole_clearance":0.0,"min_hole_to_hole":0.0,"min_track_width":0.1,"min_via_diameter":0.3,"min_through_hole_diameter":0.2,"min_via_annular_width":0.05}}}}"#;

#[test]
fn a_rule_area_that_asks_for_a_smaller_via_sizes_the_search_and_the_laid_via() {
    let mut items = vec![around(), named_area((98.0, 98.0), (106.0, 102.0)), area_pad(1, (100.0, 100.0), "F.Cu"), area_pad(2, (104.0, 100.0), "B.Cu")];
    let walls = [((99.0, 99.6), (105.0, 99.6)), ((99.0, 100.4), (105.0, 100.4)), ((99.0, 99.6), (99.0, 100.4)), ((105.0, 99.6), (105.0, 100.4))];
    for (index, (layer, (from, to))) in ["F.Cu", "B.Cu"].into_iter().flat_map(|layer| walls.map(|wall| (layer, wall))).enumerate() {
        items.push(format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"{layer}\") (net \"W\") {}) ", from.0, from.1, to.0, to.1, uuid(15, index as u32)));
    }
    let rules = "(version 1)\n(rule \"small_via_here\" (constraint via_diameter (min 0.4mm)) (constraint hole_size (min 0.2mm)) (condition \"A.intersectsArea('zone1')\"))\n";
    let above_the_rule = FINE.replace("\"min_through_hole_diameter\":0.2", "\"min_through_hole_diameter\":0.3");
    let (mut engine, _) = on_disk("area-via", &items.concat(), rules, &above_the_rule);
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["A"] }))]).unwrap().output.remove(0);
    assert_eq!(output["routed"], 1, "{output}");
    let sizes: Vec<(i32, i32)> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Via(via) => Some((via.width(via.top_layer()), via.padstack.drill.size.x)),
            BoardTrack::Track(_) => None,
        })
        .collect();
    assert_eq!(sizes, [(400_000, 200_000)]);
}

#[test]
fn a_rule_that_bans_tracks_in_an_area_keeps_the_route_out_of_it() {
    let items = [around(), named_area((101.0, 97.0), (103.0, 103.0)), area_pad(1, (99.0, 100.0), "F.Cu"), area_pad(2, (105.0, 100.0), "F.Cu")].concat();
    let rules = "(version 1)\n(rule \"no_tracks_here\" (layer \"F.Cu\") (constraint disallow track) (condition \"A.intersectsArea('zone1')\"))\n";
    let (mut engine, _) = on_disk("area-ban", &items, rules, FINE);
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["A"], "vias": false }))]).unwrap().output.remove(0);
    assert_eq!(output["routed"], 1, "{output}");
    let inside = |at: (f64, f64)| at.0 > 101.0e6 && at.0 < 103.0e6 && at.1 > 97.0e6 && at.1 < 103.0e6;
    for track in &engine.design().pcb().tracks {
        let BoardTrack::Track(track) = track else { continue };
        let at = |part: f64| (f64::from(track.start.x) + part * f64::from(track.end.x - track.start.x), f64::from(track.start.y) + part * f64::from(track.end.y - track.start.y));
        assert!((0..=100).all(|step| !inside(at(f64::from(step) / 100.0))), "{:?}-{:?} runs through the banned area", track.start, track.end);
    }
}

#[test]
fn a_track_takes_each_layers_rule_width_after_a_via() {
    let wall = format!("(segment (start 102 90) (end 102 110) (width 0.2) (layer \"F.Cu\") (net \"W\") {}) ", uuid(15, 0));
    let items = [around(), wall, area_pad(1, (99.0, 100.0), "F.Cu"), area_pad(2, (105.0, 100.0), "F.Cu")].concat();
    let rules = "(version 1)\n(rule \"front\" (layer \"F.Cu\") (constraint track_width (opt 0.25mm)))\n(rule \"back\" (layer \"B.Cu\") (constraint track_width (opt 0.15mm)))\n";
    let (mut engine, _) = on_disk("layer-width", &items, rules, FINE);
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["A"] }))]).unwrap().output.remove(0);
    assert_eq!(output["routed"], 1, "{output}");
    let wall = engine.design().pcb().find_net_by_name("W").unwrap();
    assert!(engine.design().pcb().tracks.iter().any(|item| matches!(item, BoardTrack::Track(t)
        if t.net == wall && t.layer == F_CU && t.width == 200_000
            && t.start == V2::new(102_000_000, 90_000_000) && t.end == V2::new(102_000_000, 110_000_000))), "{output}");
    let widths: BTreeSet<_> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) if track.net != wall => Some((track.layer.0, track.width)),
            _ => None,
        })
        .collect();
    assert_eq!(widths, BTreeSet::from([(F_CU.0, 250_000), (crate::pcb::layer::B_CU.0, 150_000)]), "{output}");
}

#[test]
fn a_track_narrows_inside_a_rule_area_and_nowhere_else() {
    let items = [around(), named_area((100.0, 90.0), (106.0, 110.0)), area_pad(1, (96.0, 100.0), "F.Cu"), area_pad(2, (110.0, 100.0), "F.Cu")].concat();
    let rules = "(version 1)\n(rule \"thin_here\" (constraint track_width (opt 0.15mm)) (condition \"A.intersectsArea('zone1')\"))\n";
    let wide = FINE.replace("\"track_width\":0.15", "\"track_width\":0.25");
    let (mut engine, _) = on_disk("area-width", &items, rules, &wide);
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["A"] }))]).unwrap().output.remove(0);
    assert_eq!(output["routed"], 1, "{output}");
    let runs: Vec<(i32, i32, i32)> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) => Some((track.start.x.min(track.end.x), track.start.x.max(track.end.x), track.width)),
            BoardTrack::Via(_) => None,
        })
        .collect();
    assert!(runs.iter().any(|&(_, _, width)| width == 150_000), "{runs:?}");
    assert!(runs.iter().all(|&(from, to, width)| width == 250_000 || (from >= 100_000_000 && to <= 106_000_000)), "{runs:?}");
    assert!(runs.iter().any(|&(from, _, width)| width == 250_000 && from <= 96_100_000), "{runs:?}");
    assert!(runs.iter().any(|&(_, to, width)| width == 250_000 && to >= 109_900_000), "{runs:?}");
}

#[test]
#[ignore = "release: routes three partial boards from the KiCad corpus"]
fn a_failure_is_never_reported_without_a_blocker_or_a_stated_reason_for_none() {
    let byte = ["/DDR4-PS.DQ0", "/DDR4-PS.DQ1", "/DDR4-PS.DQ2", "/DDR4-PS.DQ3", "/DDR4-PS.DQ4", "/DDR4-PS.DQ5", "/DDR4-PS.DQ6", "/DDR4-PS.DQ7", "/DDR4-PS.DM0"];
    let mut evidence = Vec::new();
    for (folder, project, pick) in [
        ("kicad/demos/stickhub", "StickHub.kicad_pro", Ok(12)),
        ("kicad/demos/vme-wren", "vme-wren.kicad_pro", Err(byte.as_slice())),
        ("kicad/demos/openair-max", "One-Air-Max.kicad_pro", Ok(48)),
    ] {
        let result = run(folder, project, pick, json!({"shove":false,"max_seconds":60}));
        let mut count = 0;
        for row in ["failed","skipped","not_tried"].iter().flat_map(|&key| result.output[key].as_array().unwrap()) {
            let kind = row["kind"].as_str().unwrap();
            count += 1;
            assert!(!kind.is_empty(), "{row}");
            assert!(["blocker","blocker_reason"].iter().any(|&key| row[key].as_str().is_some_and(|s| !s.is_empty())), "{row}");
            assert!(["fix","fix_reason"].iter().any(|&key| row[key].as_str().is_some_and(|s| !s.is_empty())), "{row}");
            if kind == "blocked_channel" {
                assert!(row["gap_um"].is_i64() && row["need_um"].is_i64(), "{row}");
            }
        }
        assert!(count > 0, "no open rows on {project}");
        evidence.push(json!({"identity":{"row":project},"kelvin":result.output}));
    }
    crate::test_ref::route_evidence("partial", &evidence);
}

#[test]
fn named_areas_keep_both_parents_and_recheck_swapped_temporary_tracks() {
    use crate::core::design::RulesText;
    use crate::libeval::drc_rule::DrcConstraintType;
    use crate::pcb::expr::item::ItemId;
    use crate::pcb::layer::{B_CU, Lset};
    use crate::router::pns_kicad_iface::{BoardRules, DummyKind, DummyUpdate, RuleItem};

    let items = [named_area((100.0, 100.0), (102.0, 102.0)), probe_smd(1, (90.0, 90.0), "A"), probe_smd(2, (91.0, 90.0), "B")].concat();
    let mut pcb = board("temporary-area", &items).design().pcb().clone();
    pcb.zones[0].layers = Lset::of(&[F_CU]);
    let mut local = crate::pcb::zone::Zone::clone(&pcb.zones[0]);
    local.uuid = Kiid::random();
    local.layers = Lset::of(&[B_CU]);
    pcb.footprints[0].zones.push(local);
    let text = r#"(version 1)
(rule "base" (constraint clearance (min 0.4mm)))
(rule "area" (condition "A.intersectsArea('zone1')") (constraint clearance (min 0.9mm)))
"#;
    let rules = BoardRules::new(&pcb, None, Some(&RulesText { text: Some(text.into()), name: "temporary-area.kicad_dru".into() }));
    rules.with(|expr| {
        assert!(expr.zone_names.is_some());
        let ids = [ItemId::Zone(0), ItemId::FpZone { footprint: 0, zone: 0 }];
        assert_eq!(expr.zones_named("zone1"), ids);
        assert_eq!(expr.zones_named("zone?"), ids);
        assert!(expr.zones_named("Zone1").is_empty());
    });
    let ask = |layer, x, width| {
        let track = |index, net, x, width| RuleItem::Dummy(DummyUpdate {
            kind: DummyKind::Track, index, layer, net, start: V2::new(x, 100_500_000), end: Some(V2::new(x, 101_500_000)), width, via: None,
        });
        let a = track(0, 1, 95_000_000, Some(200_000));
        let b = track(1, 2, x, width);
        rules.eval(DrcConstraintType::Clearance, Some(a), Some(b), layer).value.min()
    };
    assert_eq!(ask(F_CU, 99_800_000, Some(100_000)), 400_000);
    assert_eq!(ask(F_CU, 99_800_000, Some(600_000)), 900_000);
    assert_eq!(ask(F_CU, 99_800_000, None), 900_000);
    assert_eq!(ask(F_CU, 98_000_000, None), 400_000);
    assert_eq!(ask(F_CU, 101_000_000, None), 900_000);
    assert_eq!(ask(B_CU, 101_000_000, None), 900_000);
}
