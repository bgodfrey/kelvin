// Port of KiCad 10.0.8 qa/tests/pcbnew/drc/ (test_drc_copper_graphics.cpp, test_drc_physical_clearance.cpp,
// test_drc_arc_arc_edge_clearance.cpp, test_drc_issue23469.cpp, test_drc_hole_clearance_issue24355.cpp,
// test_drc_starved_thermal.cpp, test_solder_mask_bridging.cpp, test_drc_solder_mask_npth_bridge.cpp,
// test_drc_multi_netclasses.cpp, test_drc_issue24211.cpp DRCIssue24211BothCustomRulesFire, test_drc_issue24264.cpp,
// test_custom_rule_severities.cpp, test_solder_mask_bridge_all_tracks.cpp, test_solder_mask_track_to_pad.cpp,
// test_drc_solder_mask_expansion.cpp FootprintLevelSolderMaskExpansion), for the providers of part 2.

use crate::libeval::drc_rule::Severity;

use super::cache::DrcCaches;
use super::code::DrcCode;
use super::describe::item_map;
use super::job::DrcBoard;
use super::report::Violation;
use super::tests::{fill_zones, ignore, qa_board, run};

fn only(drc: &mut DrcBoard, code: DrcCode) -> Vec<Violation> {
    ignore(drc, &DrcCode::ALL);
    drc.design.set_severity(code, Severity::Error);
    run(drc).into_iter().filter(|v| v.code == code).collect()
}

#[test]
fn parallel_callers_of_the_item_layers_do_not_wait_on_their_own_thread() {
    use rayon::prelude::*;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let drc = qa_board("issue5102");
        for _ in 0..20 {
            let board = drc.expr_board();
            (0..256).into_par_iter().for_each(|_| {
                board.item_layers();
            });
        }
        sender.send(()).unwrap();
    });
    assert!(receiver.recv_timeout(std::time::Duration::from_secs(120)).is_ok(), "a rayon job waits on the item layers that its own thread builds");
}

#[test]
fn a_lazily_built_non_copper_zone_fill_needs_no_rayon_worker_while_parallel_callers_wait() {
    use super::super::expr::item::ItemId;
    use super::super::layer::F_SILKS;
    let points: String = (0..6_000)
        .map(|index| {
            let angle = index as f64 * std::f64::consts::TAU / 6_000.0;
            format!("(xy {:.4} {:.4}) ", 100.0 + 30.0 * angle.cos(), 100.0 + 30.0 * angle.sin())
        })
        .collect();
    let text = format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (zone (net 0) (net_name "") (layer "F.SilkS") (uuid "cccccccc-0000-4000-8000-0000000000c1") (hatch edge 0.5)
    (connect_pads (clearance 0)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts {points}))
    (filled_polygon (layer "F.SilkS") (pts {points})))
)
"#
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let drc = DrcBoard::from_board(crate::pcb::parse_board(&text).unwrap());
        let board = drc.expr_board();
        rayon::in_place_scope(|scope| {
            for _ in 0..rayon::current_num_threads() {
                scope.spawn(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    board.zone_fill(ItemId::Zone(0), F_SILKS);
                });
            }
            board.zone_fill(ItemId::Zone(0), F_SILKS);
        });
        sender.send(()).unwrap();
    });
    assert!(receiver.recv_timeout(std::time::Duration::from_secs(120)).is_ok(), "the zone fill's initializer waits for a rayon worker while every worker waits on its cell");
}

fn courtyard_footprint(position: Option<(f64, f64)>, size: (f64, f64)) -> crate::pcb::footprint::Footprint {
    use crate::geom::V2;
    use crate::pcb::item::Drawing;
    use crate::pcb::layer::F_CRTYD;
    use crate::pcb::shape::{Shape, ShapeType};
    use crate::pcb::units::mm_to_iu;

    let mut footprint = crate::pcb::footprint::Footprint::default();
    let Some((x, y)) = position else { return footprint };
    let (hx, hy) = (size.0 / 2.0, size.1 / 2.0);
    let corners = [(x - hx, y - hy), (x + hx, y - hy), (x + hx, y + hy), (x - hx, y + hy)];
    for index in 0..4 {
        let (from, to) = (corners[index], corners[(index + 1) % 4]);
        let mut shape = Shape::new(ShapeType::Segment);
        shape.layer = F_CRTYD;
        shape.base.start = V2::new(mm_to_iu(from.0), mm_to_iu(from.1));
        shape.base.end = V2::new(mm_to_iu(to.0), mm_to_iu(to.1));
        shape.base.stroke.width = mm_to_iu(0.1);
        footprint.drawings.push(Drawing::Shape(shape));
    }
    footprint
}

#[test]
fn courtyard_index_matches_a_brute_force_scan() {
    use std::collections::BTreeSet;

    use crate::geom::box2::Box2I;
    use crate::geom::V2;
    use crate::pcb::layer::{B_CU, F_CU};
    use crate::pcb::units::mm_to_iu;

    let mut board = crate::pcb::board::Board::default();
    for (position, size) in [
        (Some((0.0, 0.0)), (2.0, 2.0)),
        (Some((50.0, 0.0)), (2.0, 2.0)),
        (Some((100.0, 100.0)), (2.0, 2.0)),
        (Some((0.0, 50.0)), (60.0, 60.0)),
        (None, (0.0, 0.0)),
    ] {
        board.footprints.push(courtyard_footprint(position, size).into());
    }
    let drc = DrcBoard::from_board(board);
    let expr = drc.expr_board();
    let query = |x: f64, y: f64, width: f64, height: f64| {
        Box2I::from_size(V2::new(mm_to_iu(x), mm_to_iu(y)), V2::new(mm_to_iu(width), mm_to_iu(height)))
    };
    for bbox in [query(-5.0, -5.0, 10.0, 10.0), query(200.0, 200.0, 10.0, 10.0), query(20.0, 40.0, 5.0, 5.0), query(-50.0, -50.0, 250.0, 250.0)] {
        let mut indexed = BTreeSet::new();
        expr.query_courtyard_index(&bbox, |footprint| indexed.insert(footprint));
        let mut scanned = BTreeSet::new();
        for footprint in 0..expr.board.footprints.len() {
            let mut merged: Option<Box2I> = None;
            for side in [F_CU, B_CU] {
                let courtyard = expr.courtyard(footprint, side);
                if courtyard.outline_count() == 0 {
                    continue;
                }
                match &mut merged {
                    Some(merged) => {
                        merged.merge(&courtyard.bbox(0));
                    }
                    None => merged = Some(courtyard.bbox(0)),
                }
            }
            if merged.is_some_and(|merged| merged.intersects(&bbox)) {
                scanned.insert(footprint);
            }
        }
        assert_eq!(indexed, scanned);
    }
    let mut all = BTreeSet::new();
    expr.query_courtyard_index(&query(-50.0, -50.0, 250.0, 250.0), |footprint| all.insert(footprint));
    assert_eq!(all, BTreeSet::from([0, 1, 2, 3]));
}

#[test]
fn interactive_courtyard_conflicts_of_overlapping_footprints() {
    use std::collections::BTreeSet;

    use crate::pcb::expr::item::ItemId;

    let mut board = crate::pcb::board::Board::default();
    for position in [(0.0, 0.0), (1.0, 0.0), (20.0, 0.0), (2.0, 0.0)] {
        board.footprints.push(courtyard_footprint(Some(position), (2.0, 2.0)).into());
    }
    let drc = DrcBoard::from_board(board);
    let expr = drc.expr_board();
    let engine = drc.engine(&expr);
    let conflicts = |moving: &[usize]| super::interactive_courtyard_clearance::interactive_courtyard_conflicts(&engine, &expr, moving);
    let footprints = |indices: &[u32]| indices.iter().map(|&index| ItemId::Footprint(index)).collect::<BTreeSet<_>>();
    assert_eq!(conflicts(&[0]), footprints(&[0, 1]));
    assert_eq!(conflicts(&[2]), BTreeSet::new());
    assert_eq!(conflicts(&[0, 1]), footprints(&[1, 3]));
}

#[test]
fn interactive_courtyard_conflicts_include_every_courtyard_marker_of_a_board() {
    use crate::pcb::expr::item::ItemId;

    let codes = [DrcCode::OverlappingFootprints, DrcCode::PthInCourtyard, DrcCode::NpthInCourtyard];
    let mut drc = qa_board("issue21746/issue21746");
    ignore(&mut drc, &DrcCode::ALL);
    for code in codes {
        drc.design.set_severity(code, Severity::Error);
    }
    let violations: Vec<Violation> = run(&mut drc).into_iter().filter(|v| codes.contains(&v.code)).collect();
    assert!(!violations.is_empty());
    let map = item_map(&drc.board);
    let expr = drc.expr_board();
    let engine = drc.engine(&expr);
    for violation in &violations {
        let owners: Vec<usize> = violation
            .items
            .iter()
            .filter_map(|uuid| match map[uuid] {
                ItemId::Footprint(index) => Some(index as usize),
                other => other.parent_footprint(),
            })
            .collect();
        assert_eq!(owners.len(), 2, "{violation:?}");
        let found = super::interactive_courtyard_clearance::interactive_courtyard_conflicts(&engine, &expr, &owners[..1]);
        assert!(found.contains(&ItemId::Footprint(owners[1] as u32)), "{violation:?}");
    }
}

#[test]
fn interactive_courtyard_conflicts_with_a_footprint_keepout() {
    use std::collections::BTreeSet;

    use crate::geom::V2;
    use crate::pcb::expr::item::ItemId;
    use crate::pcb::layer::{Lset, F_CU};
    use crate::pcb::polyline::LineChain;
    use crate::pcb::units::mm_to_iu;
    use crate::pcb::zone::Zone;

    let mut board = crate::pcb::board::Board::default();
    for position in [(0.0, 0.0), (20.0, 0.0)] {
        board.footprints.push(courtyard_footprint(Some(position), (2.0, 2.0)).into());
    }
    let mut zone = Zone::new();
    zone.is_rule_area = true;
    zone.do_not_allow_footprints = true;
    zone.layers = Lset::of(&[F_CU]);
    let corner = |x: f64, y: f64| V2::new(mm_to_iu(x), mm_to_iu(y));
    zone.outline = vec![LineChain { points: vec![corner(-5.0, -5.0), corner(5.0, -5.0), corner(5.0, 5.0), corner(-5.0, 5.0)], closed: true, ..LineChain::default() }];
    board.zones.push(zone.into());
    let drc = DrcBoard::from_board(board);
    let expr = drc.expr_board();
    let engine = drc.engine(&expr);
    let conflicts = |moving: &[usize]| super::interactive_courtyard_clearance::interactive_courtyard_conflicts(&engine, &expr, moving);
    assert_eq!(conflicts(&[0]), BTreeSet::from([ItemId::Footprint(0), ItemId::Zone(0)]));
    assert_eq!(conflicts(&[1]), BTreeSet::new());
}

#[test]
fn every_provider_with_progress_ends_the_run_at_a_cancel_and_finishes_when_the_reporter_is_free() {
    use super::provider::{DrcRun, RunOptions};
    use crate::progress_reporter::ProgressReporter;
    type Provider = fn(&mut DrcRun) -> bool;
    let providers: [(&str, &str, Provider); 12] = [
        ("multinetclasses_drc", "connectivity", super::connectivity::run),
        ("multinetclasses_drc", "library_parity", super::library_parity::run),
        ("multinetclasses_drc", "disallow", super::disallow::run),
        ("multinetclasses_drc", "silk_clearance", super::silk_clearance::run),
        ("multinetclasses_drc", "solder_mask", super::solder_mask::run),
        ("multinetclasses_drc", "matched_length", super::matched_length::run),
        ("multinetclasses_drc", "misc", super::misc::run),
        ("keepout_no_clearance/keepout_no_clearance", "zone_connections", super::zone_connections::run),
        ("keepout_no_clearance/keepout_no_clearance", "connection_width", super::connection_width::run),
        ("keepout_no_clearance/keepout_no_clearance", "sliver_checker", super::sliver_checker::run),
        ("keepout_no_clearance/keepout_no_clearance", "physical_clearance", super::physical_clearance::run),
        ("creepage/creepage", "creepage", super::creepage::run),
    ];
    for (name, provider, run_provider) in providers {
        let mut drc = qa_board(name);
        fill_zones(&mut drc);
        let board = drc.expr_board();
        let engine = drc.engine(&board);
        let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: true, test_footprints: true };
        let outcome = |reporter: &ProgressReporter| {
            let caches = DrcCaches::generate(&engine, &board);
            let mut run = DrcRun::new(&engine, &board, &caches, &drc.state, options, Some(reporter));
            run_provider(&mut run)
        };
        let cancelled = ProgressReporter::new(1);
        cancelled.cancel();
        assert!(!outcome(&cancelled), "{provider} ends the run at a cancel");
        assert!(outcome(&ProgressReporter::new(1)), "{provider} finishes with a free reporter");
    }
}

const MEMO_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (net 3 "C")
  (segment (start 100 100) (end 110 100) (width 0.2) (layer "F.Cu") (net 1) (uuid "cccccccc-0000-4000-8000-000000000001"))
  (segment (start 100 100.5) (end 110 100.5) (width 0.2) (layer "F.Cu") (net 2) (uuid "cccccccc-0000-4000-8000-000000000002"))
  (segment (start 100 101) (end 110 101) (width 0.2) (layer "F.Cu") (net 3) (uuid "cccccccc-0000-4000-8000-000000000003"))
  (segment (start 100 101.5) (end 110 101.5) (width 0.2) (layer "B.Cu") (net 1) (uuid "cccccccc-0000-4000-8000-000000000004"))
  (segment (start 100 102) (end 110 102) (width 0.2) (layer "B.Cu") (net 2) (uuid "cccccccc-0000-4000-8000-000000000005"))
  (via (at 105 103) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "cccccccc-0000-4000-8000-000000000006"))
  (via (at 105.5 103) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "cccccccc-0000-4000-8000-000000000007"))
  (via (at 106.4 103) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 3) (uuid "cccccccc-0000-4000-8000-000000000008"))
  (zone (net 1) (net_name "A") (layer "F.Cu") (uuid "cccccccc-0000-4000-8000-0000000000a1") (name "POUR") (hatch edge 0.5)
    (connect_pads (clearance 0.3)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 98 98) (xy 112 98) (xy 112 105) (xy 98 105)))
    (filled_polygon (layer "F.Cu") (pts (xy 98 98) (xy 112 98) (xy 112 105) (xy 98 105))))
)
"#;

#[test]
fn memoised_clearance_cases() {
    let cases: [(&str, fn()); 2] = [
        ("a_memoised_clearance_lookup_equals_the_rule_machine_for_every_pair", || {
            use super::super::expr::item::ItemId;
            use super::super::layer::{B_CU, F_CU};
            use super::engine::DrcEngine;
            use crate::libeval::drc_rule::DrcConstraintType;

            let drc = DrcBoard::from_board(crate::pcb::parse_board(MEMO_BOARD).unwrap());
            let expr = drc.expr_board();
            let rules = "(version 1)\n\
        (rule zone_only (condition \"(A.NetName == 'A') && (B.Type == 'Zone')\") (constraint clearance (min 0.8mm)))\n\
        (rule names (condition \"A.NetName == 'A' && B.NetName == 'B'\") (constraint clearance (min 0.45mm)))\n\
        (rule via_track (condition \"A.Type == 'Via' && B.Type == 'Track' && A.Layer == 'F.Cu'\") (constraint clearance (min 0.35mm)))\n\
        (rule inside (condition \"A.intersectsArea('POUR')\") (constraint clearance (min 0.6mm)))\n\
        (rule wide (layer \"B.Cu\") (condition \"A.Width > 0.1mm && B.NetName == 'C'\") (constraint clearance (min 0.55mm)))\n\
        (rule b_only (layer \"B.Cu\") (condition \"A.NetName == 'B'\") (constraint clearance (min 0.5mm)))\n\
        (rule holes (condition \"A.Type == 'Via' && A.NetName != 'C'\") (constraint hole_clearance (min 0.4mm)))";
            let (memoised, error) = DrcEngine::with_rules_text(&expr, Some(rules), "");
            assert!(error.is_none());
            assert!(memoised.conditions_on_items(DrcConstraintType::Clearance).is_some_and(|read| read.len() == 2) && memoised.conditions_on_items(DrcConstraintType::HoleClearance).is_some());
            let (plain, _) = DrcEngine::with_rules_text(&expr, Some(rules), "");
            let plain = plain.without_memo();
            let mut items: Vec<ItemId> = (0..drc.board.tracks.len() as u32).map(ItemId::Track).collect();
            items.push(ItemId::Zone(0));
            let mut compared = 0;
            for _ in 0..2 {
                for &a in &items {
                    for &b in &items {
                        for layer in [F_CU, B_CU] {
                            for ty in [DrcConstraintType::Clearance, DrcConstraintType::HoleClearance] {
                                assert_eq!(memoised.eval_rules(&expr, ty, Some(a), Some(b), layer), plain.eval_rules(&expr, ty, Some(a), Some(b), layer), "{a:?} {b:?} {layer:?} {ty:?}");
                                compared += 1;
                            }
                        }
                    }
                }
            }
            assert!(compared > 500);
        }),
        ("a_memoised_clearance_tells_apart_pads_of_front_and_back_footprints", || {
            use super::engine::DrcEngine;
            use super::provider::RunOptions;
            use super::run::run_tests;
            use crate::libeval::units::EdaUnits;

            let pad = |n: u32, x: u32, side: &str| {
                format!(
                    "(footprint \"X\" (layer \"{side}\") (uuid \"bbbbbbbb-0000-4000-8000-{n:012}\") (at {x} 100)\n\
             (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net 1 \"A\") (uuid \"bbbbbbbb-0000-4000-8000-{:012}\")))\n",
                    n + 1
                )
            };
            let track = |n: u32, x: u32| format!("(segment (start {} 101.6) (end {} 101.6) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"bbbbbbbb-0000-4000-8000-{n:012}\"))\n", x - 2, x + 2);
            let rules = "(version 1)\n(rule backside (condition \"A.Type == 'Pad' && A.Layer == 'B.Cu'\") (constraint clearance (min 2mm)))";
            for (first, second) in [("F.Cu", "B.Cu"), ("B.Cu", "F.Cu")] {
                let board = format!(
                    "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\")\n\
             (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0))\n\
             (net 0 \"\") (net 1 \"A\") (net 2 \"B\")\n{}{}{}{})",
                    pad(10, 100, first),
                    pad(20, 120, second),
                    track(901, 100),
                    track(902, 120)
                );
                let drc = DrcBoard::from_board(crate::pcb::parse_board(&board).unwrap());
                let expr = drc.expr_board();
                let clearances = |memo: bool| {
                    let (mut engine, error) = DrcEngine::with_rules_text(&expr, Some(rules), "");
                    assert!(error.is_none(), "{error:?}");
                    if !memo {
                        engine = engine.without_memo();
                    }
                    engine.report_every_error();
                    let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
                    let mut found: Vec<String> = run_tests(&engine, &expr, &drc.state, options, None)
                        .into_iter()
                        .filter(|violation| violation.code == DrcCode::Clearance)
                        .map(|violation| format!("{:?} {}", violation.items, violation.message))
                        .collect();
                    found.sort();
                    found
                };
                let plain = clearances(false);
                assert_eq!(plain.len(), 1, "{first} then {second}: {plain:?}");
                assert_eq!(clearances(true), plain, "{first} then {second}");
            }
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn a_zone_fill_far_from_a_nearly_straight_edge_arc_collides_as_kicad_does() {
    let mut drc = DrcBoard::from_board(crate::pcb::parse_board(include_str!("../../../tests/data/weird/wide_edge_arc.kicad_pcb")).unwrap());
    assert_eq!(only(&mut drc, DrcCode::EdgeClearance).len(), 1);
}

#[test]
fn a_rule_on_edge_clearance_sees_the_edge_without_its_line_width_as_kicad_does() {
    let mut drc = DrcBoard::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/arc_edge_rule.kicad_pcb")).unwrap();
    assert_eq!(only(&mut drc, DrcCode::EdgeClearance).len(), 1);
}

#[test]
fn a_zero_length_track_inside_the_box_of_another_track_crosses_it_as_kicad_reports() {
    let mut drc = DrcBoard::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/point_track_crossing.kicad_pcb")).unwrap();
    assert_eq!(run(&mut drc).iter().filter(|violation| violation.code == DrcCode::TracksCrossing).count(), 1);
}

#[test]
fn unassigned_copper_graphics_report_shorts_and_clearance_against_unassigned_pads() {
    let text = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (footprint "U" (layer "F.Cu") (uuid "aaaaaaaa-0000-4000-8000-000000000001") (at 100 100)
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "aaaaaaaa-0000-4000-8000-000000000002"))
    (pad "2" smd rect (at 0 -3) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "aaaaaaaa-0000-4000-8000-000000000003")))
  (gr_line (start 100.5 100) (end 101 100) (stroke (width 0.2) (type solid)) (layer "F.Cu") (uuid "bbbbbbbb-0000-4000-8000-000000000001"))
  (gr_line (start 100 100.75) (end 101 100.75) (stroke (width 0.2) (type solid)) (layer "F.Cu") (uuid "bbbbbbbb-0000-4000-8000-000000000002"))
)
"#;
    let mut drc = DrcBoard::from_board(crate::pcb::parse_board(text).unwrap());
    let violations = run(&mut drc);
    let shorts: Vec<_> = violations.iter().filter(|v| v.code == DrcCode::ShortingItems).map(|v| v.message.as_str()).collect();
    assert_eq!(shorts, ["Items shorting two nets (nets <no net> and <no net>)"], "{violations:?}");
    assert_eq!(violations.iter().filter(|v| v.code == DrcCode::Clearance).count(), 1, "{violations:?}");
}
