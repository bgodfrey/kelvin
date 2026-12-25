use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use crate::pcb::connectivity::ConnectivityData;

use super::*;

type Edge = (i32, (i32, i32), (i32, i32));

fn edges(data: &ConnectivityData) -> Vec<Edge> {
    let mut edges: Vec<Edge> = data
        .unconnected_edges()
        .into_iter()
        .map(|e| {
            let (a, b) = ((e.source_pos.x, e.source_pos.y), (e.target_pos.x, e.target_pos.y));
            (e.net, a.min(b), a.max(b))
        })
        .collect();
    edges.sort();
    edges
}

pub(super) fn corpus_board(relative: &str) -> Engine {
    corpus_board_with(relative, &[])
}

pub(super) fn corpus_board_with(relative: &str, companions: &[(&str, &str)]) -> Engine {
    static COPIES: AtomicUsize = AtomicUsize::new(0);
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let source = Path::new(&reference).join("kicad").join(relative);
    let copy = COPIES.fetch_add(1, Ordering::Relaxed);
    let dir = crate::test_ref::scratch(&format!("connectivity-{copy}"));
    let file = dir.join(source.file_name().unwrap());
    std::fs::copy(&source, &file).unwrap();
    for (extension, text) in companions {
        std::fs::write(file.with_extension(extension), text).unwrap();
    }
    Engine::open(&file).unwrap()
}

fn named_edges(board: &crate::pcb::board::Board, data: &ConnectivityData) -> Vec<String> {
    let mut edges: Vec<String> = data
        .unconnected_edges()
        .into_iter()
        .map(|e| {
            let a = (board.item_uuid(e.source).to_string(), e.source_pos.x, e.source_pos.y);
            let b = (board.item_uuid(e.target).to_string(), e.target_pos.x, e.target_pos.y);
            format!("{} {:?} {:?}", e.net, a.clone().min(b.clone()), a.max(b))
        })
        .collect();
    edges.sort();
    edges
}

fn fresh_edges(engine: &Engine) -> Vec<Edge> {
    let mut board = engine.design().pcb().clone();
    edges(&ConnectivityData::build(&mut board))
}

fn assert_kept_equals_fresh(engine: &Engine) {
    let kept = edges(engine.design().connectivity().unwrap());
    let mut board = engine.design().pcb().clone();
    let fresh_data = ConnectivityData::build(&mut board);
    let fresh = edges(&fresh_data);
    assert_eq!(kept, fresh);
    assert_eq!(named_edges(engine.design().pcb(), engine.design().connectivity().unwrap()), named_edges(&board, &fresh_data));
}

#[test]
fn a_zone_moved_off_a_pad_leaves_it_unconnected() {
    let mut engine = corpus_board("qa/data/pcbnew/issue25521_zone_names.kicad_pcb");
    let ids = ["abb342e1-416d-4767-957a-5c7bd8834c2c", "089effef-08a7-40f1-9011-fde5e3cdd368"];
    let moved = Call { command: "item.move".to_string(), args: json!({ "ids": ids, "dx": 6_350_000, "dy": -5_080_000 }) };
    engine.apply_batch(&[moved]).unwrap();
    assert_kept_equals_fresh(&engine);
}

#[test]
fn a_zone_moved_by_an_edit_keeps_anchors_that_a_load_does_not_give() {
    let mut engine = corpus_board("qa/data/pcbnew/issue25521_zone_names.kicad_pcb");
    let ids = ["abb342e1-416d-4767-957a-5c7bd8834c2c"];
    let moved = Call { command: "item.move".to_string(), args: json!({ "ids": ids, "dx": 6_350_000, "dy": -1_270_000 }) };
    engine.apply_batch(&[moved]).unwrap();
    let vcc = (1, (122_000_000, 100_000_000), (132_000_000, 100_000_000));
    let kept = edges(engine.design().connectivity().unwrap());
    assert_eq!(kept, [vcc, (2, (118_000_000, 100_000_000), (120_000_000, 100_098_543))]);
    assert_eq!(fresh_edges(&engine), [vcc, (2, (118_000_000, 100_000_000), (126_092_292, 99_874_999))]);
}

#[test]
#[ignore = "release: corpus boards, threaded rebuilds and 40-step random edits vs fresh connectivity"]
fn a_ratsnest_rebuilt_on_its_thread_after_each_edit_equals_the_ratsnest_rebuilt_in_the_commit() {
    let mut inline = corpus_board("demos/pic_programmer/pic_programmer.kicad_pcb");
    let mut later = corpus_board("demos/pic_programmer/pic_programmer.kicad_pcb");
    later.set_ratsnest_later(true);
    let board = inline.design().pcb();
    let footprint = board.footprints.iter().max_by_key(|footprint| footprint.pads.len()).unwrap().uuid.to_string();
    let track = board.tracks[0].uuid().to_string();
    let steps = [
        ("item.move", json!({ "ids": [footprint], "dx": 2_540_000, "dy": 1_270_000 })),
        ("board_item.rotate", json!({ "ids": [footprint], "angle": 90.0 })),
        ("board_item.flip", json!({ "ids": [footprint], "direction": "top_bottom" })),
        ("undo", json!({})),
        ("redo", json!({})),
        ("board_item.lock", json!({ "ids": [footprint], "mode": "toggle" })),
        ("board_item.lock", json!({ "ids": [footprint], "mode": "toggle" })),
        ("item.delete", json!({ "ids": [footprint] })),
        ("undo", json!({})),
        ("item.delete", json!({ "ids": [track] })),
    ];
    for (command, args) in steps {
        for engine in [&mut inline, &mut later] {
            match command {
                "undo" => assert!(engine.undo().is_some()),
                "redo" => assert!(engine.redo().is_some()),
                _ => {
                    engine.apply_batch(&[Call { command: command.to_string(), args: args.clone() }]).unwrap();
                }
            }
        }
        let lines = |engine: &Engine| named_edges(engine.design().pcb(), engine.design().connectivity().unwrap());
        assert_eq!(lines(&later), lines(&inline), "{command}");
        assert_eq!(crate::pcb::write_board(later.design().pcb()), crate::pcb::write_board(inline.design().pcb()), "{command}");
    }
}

#[test]
#[ignore = "release: corpus boards, threaded rebuilds and 40-step random edits vs fresh connectivity"]
fn a_ratsnest_built_on_its_thread_at_the_open_equals_the_ratsnest_of_an_eager_build() {
    for relative in ["demos/pic_programmer/pic_programmer.kicad_pcb", "demos/video/video.kicad_pcb", "demos/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb"] {
        let engine = corpus_board(relative);
        let file = engine.design().board.as_ref().unwrap().0.clone();
        let mut eager = crate::pcb::parse_board(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let data = ConnectivityData::build(&mut eager);
        let opened = engine.design().connectivity().unwrap();
        assert_eq!(named_edges(engine.design().pcb(), opened), named_edges(&eager, &data), "{relative}");
        assert_eq!((opened.net_count(), opened.unconnected_count(false)), (data.net_count(), data.unconnected_count(false)), "{relative}");
        assert_eq!(crate::pcb::write_board(engine.design().pcb()), crate::pcb::write_board(&eager), "{relative}");
    }
}

#[test]
#[ignore = "release: corpus boards, threaded rebuilds and 40-step random edits vs fresh connectivity"]
fn zones_filled_and_taken_back_leave_the_connectivity_of_a_fresh_build_and_bounded_lists() {
    let mut inline = corpus_board("demos/pic_programmer/pic_programmer.kicad_pcb");
    let mut later = corpus_board("demos/pic_programmer/pic_programmer.kicad_pcb");
    later.set_ratsnest_later(true);
    let footprints = &inline.design().pcb().footprints;
    let (x, y) = (footprints.iter().map(|footprint| footprint.pos.x as i64).sum::<i64>() / footprints.len() as i64, footprints.iter().map(|footprint| footprint.pos.y as i64).sum::<i64>() / footprints.len() as i64);
    let corner = |dx: i64, dy: i64| json!([x + dx * 15_000_000, y + dy * 15_000_000]);
    let zone = Call { command: "board.add_zone".to_string(), args: json!({ "layer": "B.Cu", "net": "GND", "points": [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)] }) };
    let fill = Call { command: "zone.fill_dirty".to_string(), args: json!({}) };
    let bounded = |engine: &Engine, step: usize| {
        let list = &engine.design().connectivity().unwrap().algo.list;
        let live_anchors = list.anchors.iter().filter(|anchor| anchor.item.is_some()).count();
        assert!(list.items.len() <= 2 * list.order.len(), "step {step}: {} items for {} in use", list.items.len(), list.order.len());
        assert!(list.anchors.len() <= 2 * live_anchors, "step {step}: {} anchors for {live_anchors} in use", list.anchors.len());
    };
    for step in 0..12 {
        for engine in [&mut inline, &mut later] {
            engine.apply_batch(&[zone.clone(), fill.clone()]).unwrap();
            bounded(engine, step);
            assert!(engine.undo().is_some());
            assert_kept_equals_fresh(engine);
            bounded(engine, step);
        }
    }
}

fn clusters(data: &mut ConnectivityData, board: &mut crate::pcb::board::Board) -> std::collections::BTreeSet<std::collections::BTreeSet<crate::pcb::board_connected_item::ItemRef>> {
    let found = data.algo.search_clusters(board, crate::pcb::connectivity::algo::ClusterSearchMode::ConnectivityCheck);
    found.iter().map(|cluster| cluster.items().iter().map(|&id| data.algo.list.items[id].parent).collect()).collect()
}

fn carried_like_fresh(data: ConnectivityData, old: &crate::pcb::board::Board, source: &crate::pcb::board::Board, label: &str) -> ConnectivityData {
    let mut carried_board = source.clone();
    let mut data = super::carry_connectivity(data, old, source).expect("an edit keeps the order of the items it leaves");
    data.propagate_nets_before_ratsnest(&mut carried_board);
    let mut fresh_board = source.clone();
    let (mut fresh, _) = ConnectivityData::build_before_ratsnest(&mut fresh_board);
    assert_eq!(crate::pcb::write_board(&carried_board), crate::pcb::write_board(&fresh_board), "{label}");
    assert_eq!(dangling(&data, &carried_board), dangling(&fresh, &fresh_board), "{label}");
    assert_eq!(clusters(&mut data, &mut carried_board), clusters(&mut fresh, &mut fresh_board), "{label}");
    data
}

fn carry_through(mut engine: Engine, steps: Vec<Option<Vec<Call>>>) {
    let mut old = engine.design().pcb().clone();
    let (mut data, _) = ConnectivityData::build_before_ratsnest(&mut old.clone());
    for (step, calls) in steps.into_iter().enumerate() {
        match calls {
            Some(calls) => {
                engine.apply_batch(&calls).unwrap();
            }
            None => assert!(engine.undo().is_some()),
        }
        let source = engine.design().pcb().clone();
        data = carried_like_fresh(data, &old, &source, &format!("step {step}"));
        old = source;
    }
}

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_string(), args }
}

#[test]
#[ignore = "release: corpus boards, threaded rebuilds and 40-step random edits vs fresh connectivity"]
fn a_connectivity_carried_across_edits_gives_the_nets_and_clusters_of_a_fresh_build() {
    let engine = corpus_board("demos/pic_programmer/pic_programmer.kicad_pcb");
    let board = engine.design().pcb();
    let footprint = board.footprints.iter().max_by_key(|footprint| footprint.pads.len()).unwrap().uuid.to_string();
    let track = board.tracks[0].uuid().to_string();
    let (x, y) = (board.footprints[0].pos.x as i64, board.footprints[0].pos.y as i64);
    let corner = |dx: i64, dy: i64| json!([x + dx * 10_000_000, y + dy * 10_000_000]);
    let steps = vec![
        Some(vec![call("item.move", json!({ "ids": [footprint], "dx": 2_540_000, "dy": 1_270_000 }))]),
        Some(vec![call("item.delete", json!({ "ids": [track] }))]),
        Some(vec![call("board.add_zone", json!({ "layer": "B.Cu", "net": "GND", "points": [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)] })), call("zone.fill_dirty", json!({}))]),
        None,
        None,
        Some(vec![call("board_item.rotate", json!({ "ids": [footprint], "angle": 90.0 }))]),
    ];
    carry_through(engine, steps);
}

#[test]
fn a_short_left_without_pads_takes_in_a_carried_connectivity_the_net_a_fresh_build_gives_it() {
    let engine = corpus_board("qa/data/pcbnew/issue23550/issue23550.kicad_pcb");
    let far_resistor = json!(["44c9597c-bd12-4a22-8491-986ea6e28d72"]);
    let near_resistor = json!(["72e41427-c38b-4d4d-a904-f2a7c4ede6e4"]);
    let steps = vec![
        Some(vec![call("item.move", json!({ "ids": far_resistor, "dx": 1_000_000, "dy": -2_000_000 }))]),
        Some(vec![call("item.move", json!({ "ids": near_resistor, "dx": -1_000_000, "dy": 1_000_000 }))]),
        Some(vec![call("item.move", json!({ "ids": near_resistor, "dx": 0, "dy": 2_000_000 }))]),
        None,
        None,
        None,
    ];
    carry_through(engine, steps);
}

#[test]
fn an_arc_moved_onto_the_end_of_another_connects_in_a_carried_connectivity_as_in_a_fresh_build() {
    let engine = corpus_board("qa/data/pcbnew/issue8407.kicad_pcb");
    let arc = json!(["f54da3ac-419d-443a-95ad-3a8dcb7023ba"]);
    let steps = vec![Some(vec![call("item.move", json!({ "ids": arc, "dx": -2_000_000, "dy": 1_000_000 }))]), None];
    carry_through(engine, steps);
}

fn dangling(data: &ConnectivityData, board: &crate::pcb::board::Board) -> Vec<Option<crate::geom::V2>> {
    (0..board.tracks.len() as u32).map(|index| data.test_track_endpoint_dangling(board, crate::pcb::board_connected_item::ItemRef::Track(index), true)).collect()
}

#[test]
#[ignore = "release: corpus boards, threaded rebuilds and 40-step random edits vs fresh connectivity"]
fn a_connectivity_carried_across_random_edits_gives_what_a_fresh_build_gives() {
    let mut state = 0x9e3779b97f4a7c15u64;
    let mut next = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for name in ["qa/data/pcbnew/issue8407.kicad_pcb", "qa/data/pcbnew/issue2528.kicad_pcb", "qa/data/pcbnew/issue2568.kicad_pcb", "qa/data/pcbnew/issue5830.kicad_pcb", "qa/data/cli/basic_test/basic_test.kicad_pcb", "demos/pic_programmer/pic_programmer.kicad_pcb"] {
        let mut engine = corpus_board(name);
        let mut old = engine.design().pcb().clone();
        let (mut data, _) = ConnectivityData::build_before_ratsnest(&mut old.clone());
        for step in 0..40 {
            let board = engine.design().pcb();
            let shift = |next: &mut dyn FnMut(usize) -> usize| json!({ "dx": (next(5) as i64 - 2) * 1_000_000, "dy": (next(5) as i64 - 2) * 1_000_000 });
            let calls = match next(5) {
                0 if !board.footprints.is_empty() => {
                    let id = board.footprints[next(board.footprints.len())].uuid.to_string();
                    let mut args = shift(&mut next);
                    args["ids"] = json!([id]);
                    Some(vec![Call { command: "item.move".to_string(), args }])
                }
                1 | 2 if !board.tracks.is_empty() => {
                    let id = board.tracks[next(board.tracks.len())].uuid().to_string();
                    let mut args = shift(&mut next);
                    args["ids"] = json!([id]);
                    Some(vec![Call { command: "item.move".to_string(), args }])
                }
                3 if !board.tracks.is_empty() => Some(vec![Call { command: "item.delete".to_string(), args: json!({ "ids": [board.tracks[next(board.tracks.len())].uuid().to_string()] }) }]),
                4 => None,
                _ => continue,
            };
            match calls {
                Some(calls) => {
                    if engine.apply_batch(&calls).is_err() {
                        continue;
                    }
                }
                None => {
                    if engine.undo().is_none() {
                        continue;
                    }
                }
            }
            let source = engine.design().pcb().clone();
            data = carried_like_fresh(data, &old, &source, &format!("{name} step {step}"));
            old = source;
        }
    }
}
