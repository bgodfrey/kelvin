use std::time::Instant;

use crate::core::Engine;
use crate::core::pcb_tests::{board, call};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::layer::F_CU;
use crate::pcb::track::Track;
use serde_json::json;

use super::*;

fn inputs(engine: &Engine) -> RouterInputs {
    RouterInputs::of(engine.design(), engine.project.as_ref(), None, None)
}

#[test]
fn a_window_never_answers_clean_for_a_whole_board_code() {
    let mut engine = board(
        "window-length",
        r#"
        (segment (start 100 100) (end 125 100) (width 0.2) (layer "F.Cu") (net "A")
            (uuid "55000000-0000-4000-8000-000000000022"))
    "#,
    );
    engine.apply_batch(&[call("drc_rules.set", json!({"text": "(version 1)\n(rule \"short\" (constraint length (max 10mm)))\n"}))]).unwrap();
    let inputs = inputs(&engine);
    let board = engine.design().pcb();
    let codes = [DrcCode::LengthOutOfRange];
    let job = Job::default();
    let whole = violations(inputs.board_file(), inputs.project_file(), inputs.rules(), board.clone(), Some(&codes), &[], &job);
    assert_eq!(whole.len(), 1);
    let window = Window::new(board, &inputs);
    let checked = window.check_window(Box2I::from_size(V2::new(0, 0), V2::new(5_000_000, 5_000_000)), board.enabled_layers, &codes, &job);
    assert_eq!(checked.undecided, codes);
    assert!(checked.violations.is_empty());
    let found = window.check_edit(Box2I::from_size(V2::new(0, 0), V2::new(5_000_000, 5_000_000)), &codes, &job).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code, DrcCode::LengthOutOfRange);
    assert_eq!(found[0].items, whole[0].items);
}

fn keys(issues: &[Violation], rect: Box2I) -> Vec<(DrcCode, Option<i32>, i32, i32, Vec<Kiid>)> {
    let mut keys: Vec<_> = issues
        .iter()
        .filter(|v| rect.contains(v.position))
        .map(|v| {
            let mut ids = v.items.clone();
            ids.sort_unstable();
            let layer = match v.layer {
                MarkerLayer::Board(layer) => Some(layer.0),
                MarkerLayer::DrawingSheet => None,
            };
            (v.code, layer, v.position.x, v.position.y, ids)
        })
        .collect();
    keys.sort_unstable();
    keys
}

fn plant(board: &mut Board, at: V2) {
    for i in 0..12 {
        let y = at.y + (i - 6) * 500_000;
        for (net, y) in [(1, y), (2, y + 220_000)] {
            let track = Track {
                start: V2::new(at.x, y),
                end: V2::new(at.x + 2_000_000, y),
                mid: None,
                width: 200_000,
                layer: F_CU,
                net,
                locked: false,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                uuid: Kiid::from_name(&format!("planted-gap-{i}-{net}")),
            };
            board.tracks.push(BoardTrack::Track(track));
        }
    }
}

#[test]
fn a_window_check_equals_the_full_check_inside_the_window() {
    let mut seed = 1_u64;
    let mut draw = |bound: i32| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 32) % bound.max(1) as u64) as i32
    };
    let mut comparisons = 0;
    let mut costs = Vec::new();
    let measured = std::env::var_os("KELVIN_ROUTE_EVIDENCE").is_some();
    let demos: &[&str] = if measured {
        &["pic_programmer/pic_programmer", "sonde xilinx/sonde xilinx", "stickhub/StickHub", "openair-max/One-Air-Max"]
    } else {
        &["pic_programmer/pic_programmer", "stickhub/StickHub"]
    };
    let windows = if measured { 50 } else { 10 };
    for demo in demos {
        let file = crate::test_ref::reference(&format!("kicad/demos/{demo}.kicad_pcb"));
        let engine = Engine::open(&file).unwrap();
        let inputs = inputs(&engine);
        let mut board = engine.design().pcb().clone();
        let extent = board_edges_bbox(&board);
        let at = extent.centre();
        plant(&mut board, at);
        let job = Job::default();
        let codes: Vec<_> = super::super::PLACEMENT.into_iter().chain(super::super::SIZES).filter(|code| local_code(*code)).collect();
        let filled: Vec<_> = board.zones.iter().enumerate().filter(|(_, z)| z.is_filled).map(|(i, _)| i as u32).collect();
        let whole = violations(&file, inputs.project_file(), inputs.rules(), board.clone(), Some(&codes), &filled, &job);
        let planted = &board.tracks[board.tracks.len() - 24..];
        let gap = planted
            .chunks_exact(2)
            .find_map(|tracks| whole.iter().find(|v| v.code == DrcCode::Clearance && tracks.iter().all(|track| v.items.contains(&track.uuid()))));
        let hit = gap.unwrap_or_else(|| panic!("{demo}: none of the 12 planted gaps violated clearance, {} findings", whole.len())).position;
        let window = Window::new(&board, &inputs);
        for i in 0..windows {
            let side = (3 + draw(18)) * 1_000_000;
            let pos = if i == 0 {
                V2::new(hit.x - side / 2, hit.y - side)
            } else {
                V2::new(extent.left() + draw(extent.width() as i32 - side), extent.top() + draw(extent.height() as i32 - side))
            };
            let rect = Box2I::from_size(pos, V2::new(side, side));
            let local = window.check_window(rect, board.enabled_layers, &codes, &job);
            assert!(local.undecided.is_empty(), "{demo} {:?}", local.undecided);
            assert_eq!(keys(&whole, rect), keys(&local.violations, rect), "{demo} window {i}");
            comparisons += 1;
        }
        if demo.starts_with("openair") {
            for _ in 0..50 {
                let side = 10_000_000;
                let pos = V2::new(extent.left() + draw(extent.width() as i32 - side), extent.top() + draw(extent.height() as i32 - side));
                let rect = Box2I::from_size(pos, V2::new(side, side));
                let start = Instant::now();
                let local = Window::new(&board, &inputs).check_window(rect, board.enabled_layers, &codes, &job);
                costs.push(start.elapsed());
                assert!(local.undecided.is_empty(), "{demo} {:?}", local.undecided);
                assert_eq!(keys(&whole, rect), keys(&local.violations, rect));
            }
        }
    }
    assert_eq!(comparisons, demos.len() * windows);
    if !measured {
        return;
    }
    assert_eq!(costs.len(), 50);
    costs.sort_unstable();
    crate::test_ref::route_evidence("window", &[json!({
        "identity":{"row":"window","quiet":false},
        "window":{"equal_full":comparisons as f64 / 200.0,"comparisons":comparisons,
                  "ms_p95":costs[47].as_secs_f64() * 1000.0,"samples":costs.len(),"side_mm":10,"board":"onair"}
    })]);
}
