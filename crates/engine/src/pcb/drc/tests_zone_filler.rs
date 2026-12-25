// Port of KiCad 10.0.8 qa/tests/pcbnew/test_zone_filler.cpp (BasicZoneFills, RegressionNetTie, RegressionCoincidentPadClearance, NotchedZones, RegressionZoneFillTests, RegressionSliverZoneFillTests, RegressionTeardropFill, RegressionZoneClearanceWithIterativeRefill (both modes), RegressionZonePriorityIsolatedIslands, RegressionViaFlashingUnreachableZone, RegressionViaZoneNetShort, HatchZoneThermalConnectivity, RegressionShallowArcZoneFill, RegressionIterativeRefillRespectsKeepouts, RegressionTHPadInnerLayerFlashing, RegressionThermalReliefAnnularRing45, RegressionRoundRectTeardropGeometry, RegressionTeardropSpike, RegressionTeardropCustomPadAnchor, RegressionTeardropArcAnchor, OvalPadTeardropGeometry, LargeCircleTeardropGeometry, ZoneViaNetClearance, RegressionZoneFillMinWidthAfterKnockout, RegressionSameNetOverlappingZones, RegressionDiffNetOverlappingZones, RegressionThermalReliefsToNowhere, OffCenterTeardropSymmetry, ElongatedPadTeardropContainment, TwoSegmentAngledTeardropNoSelfIntersection, OffCenterTwoSegmentTeardropNoSpike, MultiTrackSharedInsideJunctionNoSelfIntersection, CloseViaShortRadialTrackTeardrop, RegressionKeepoutBoundaryMissingFill, RegressionNonCopperZoneKeepoutIslands, RegressionCascadingIslandRefill, IterativeRefillConvergenceLimit, RegressionZoneFillNarrowBridge, RegressionIterativeRefillFullWidthBridge, RegressionHatchedZonePriorityRefill, SameNetBorderIdenticalAcrossFillModes, RegressionSameNetMergeAroundHigherPriorityZone, RegressionSameNetZoneFillScheduler, RegressionHatchBorderAroundOverlap, RegressionSameNetTouchingZonesCorner, RegressionIterativeRefillKeepsClearanceHoles, RegressionApiSubsetFillPanelized, ZoneFillDependencyKnockoutMargin, HatchZoneViaConnectionRespectsSetting, HatchZoneFullViaStaysConnected, CrossingTrackTeardropOnViaStaysOnTrack, CrossingTrackTeardropOnPadStaysOnTrack).

use super::super::layer::F_CU;
use super::super::teardrop::update_teardrops;
use super::super::zone_fill::{fill, with_board_rules, FillReport, FillRules};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ARC_HIGH_DEF;
use super::geometry::zone_outline_poly_set;
use super::job::DrcBoard;
use crate::pcb::units::mm_to_iu;
use super::tests::{fill_zones, qa_board};

fn update_board_teardrops(drc: &mut DrcBoard) {
    let path = std::path::absolute(&drc.path).expect("a test board path is absolute");
    with_board_rules(&mut drc.board, &path, |board, rules| {
        update_teardrops(board, rules).expect("the test rules compile");
        FillReport::done(true, Vec::new())
    });
}

fn teardrop_zones(drc: &DrcBoard) -> Vec<usize> {
    (0..drc.board.zones.len()).filter(|&index| drc.board.zones[index].is_teardrop_area()).collect()
}

#[test]
fn iterative_refill_convergence_limit() {
    let mut drc = qa_board("zone_refill_convergence_limit");
    let path = std::path::absolute(&drc.path).expect("a test board path is absolute");
    let report = with_board_rules(&mut drc.board, &path, super::super::zone_fill::fill_all_zones);
    assert!(!report.refill_converged, "the iterative refill should hit its iteration limit on this board");
}

fn zone_text(net: &str, priority: u32, points: &[(i64, i64)]) -> String {
    let points: String = points.iter().map(|(x, y)| format!("(xy {} {}) ", *x as f64 / 1e6, *y as f64 / 1e6)).collect();
    format!("(zone (net \"{net}\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (priority {priority}) (min_thickness 0.25) (fill yes) (polygon (pts {points})))
", crate::kiid::Kiid::random())
}

#[test]
fn zone_fill_dependency_knockout_margin() {
    let clearance = mm_to_iu(2.0) as i64;
    let extra_margin = mm_to_iu(0.0005) as i64;
    let max_error = mm_to_iu(0.005) as i64;
    let separation = clearance + extra_margin + max_error / 2;
    let ax = mm_to_iu(100.0) as i64 + separation;
    let mm = |value: f64| mm_to_iu(value) as i64;
    let zone_a = zone_text("NET_A", 0, &[(ax, 0), (ax + mm(2.0), 0), (ax + mm(2.0), mm(10.0)), (ax, mm(10.0))]);
    let mut points = vec![(mm(1.0), 0), (mm(100.0), 0), (mm(100.0), mm(100.0)), (mm(1.0), mm(100.0))];
    for tooth in 0..1000 {
        let top = mm(100.0) - tooth * mm(0.1);
        points.push((0, top - mm(0.05)));
        points.push((mm(1.0), top - mm(0.1)));
    }
    let zone_b = zone_text("NET_B", 1, &points);
    let source = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/qa/data/pcbnew/issue23790");
    let mut project: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(source.join("touching_zones.kicad_pro")).expect("the project exists")).expect("the project parses");
    project["net_settings"]["classes"][0]["clearance"] = serde_json::json!(2.0);
    let dir = crate::test_ref::scratch("knockout-margin");
    let board_text = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A2\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0))
{zone_a}{zone_b})
");
    std::fs::write(dir.join("knockout.kicad_pcb"), board_text).expect("the board is written");
    std::fs::write(dir.join("knockout.kicad_pro"), project.to_string()).expect("the project is written");
    let mut drc = DrcBoard::load(&dir.join("knockout.kicad_pcb")).unwrap_or_else(|error| panic!("{error}"));
    fill_zones(&mut drc);
    let _ = std::fs::remove_dir_all(&dir);
    let fill_a = drc.board.zones[0].fill_poly_set(F_CU);
    let fill_b = drc.board.zones[1].fill_poly_set(F_CU);
    assert!(fill_a.outline_count() > 0 && fill_b.outline_count() > 0);
    let mut reach = fill_a.clone_drop_triangulation();
    reach.inflate((clearance + extra_margin + max_error * 3 / 4) as i32, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
    reach.boolean_intersection(&fill_b);
    assert_eq!(reach.outline_count(), 0, "Lower-priority zone filled before the higher-priority knockout was published; the fill depends on thread scheduling.");
}

fn text_board(name: &str, items: &str) -> DrcBoard {
    let dir = crate::test_ref::scratch(&format!("zone-filler-{name}"));
    let board_text = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A3\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0))
{items})
");
    let path = dir.join(format!("{name}.kicad_pcb"));
    std::fs::write(&path, board_text).expect("the board is written");
    let drc = DrcBoard::load(&path).unwrap_or_else(|error| panic!("{error}"));
    let _ = std::fs::remove_dir_all(&dir);
    drc
}

fn gnd_via(x: f64, y: f64, diameter: f64, drill: f64) -> String {
    format!("(via (at {x} {y}) (size {diameter}) (drill {drill}) (layers \"F.Cu\" \"B.Cu\") (net \"GND\") (uuid \"{}\"))
", crate::kiid::Kiid::random())
}

fn gnd_hatch_zone(connect: &str, min_thickness: f64, hatch_gap: f64, hatch_thickness: f64, low: f64, high: f64) -> String {
    format!(
        "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads {connect} (clearance 0.2)) (min_thickness {min_thickness}) (fill yes (mode hatch) (thermal_gap 0.5) (thermal_bridge_width 0.5) (hatch_thickness {hatch_thickness}) (hatch_gap {hatch_gap}) (hatch_orientation 0)) (polygon (pts (xy {low} {low}) (xy {high} {low}) (xy {high} {high}) (xy {low} {high}))))
",
        crate::kiid::Kiid::random()
    )
}

fn total_fill_area(drc: &DrcBoard) -> f64 {
    let fill = drc.board.zones[0].fill_poly_set(F_CU);
    (0..fill.outline_count()).map(|index| fill.coutline(index).area(true).abs()).sum()
}

#[test]
fn a_hatched_zone_whose_hole_grid_does_not_end_keeps_its_fill_and_the_other_zones_are_filled() {
    for hatch_gap in [-0.3, -1.0] {
        let bad = gnd_hatch_zone("yes", 0.2, hatch_gap, 0.3, 1.0, 9.0);
        let bad = bad.trim_end().strip_suffix(')').expect("a zone ends with a parenthesis");
        let bad = format!("{bad} (filled_polygon (layer \"F.Cu\") (pts (xy 2 2) (xy 8 2) (xy 8 8) (xy 2 8))))\n");
        let good = gnd_hatch_zone("yes", 0.2, 0.5, 0.3, 11.0, 19.0);
        let mut drc = text_board("hatch-without-an-end", &format!("{bad}{good}"));
        let kept = drc.board.zones[0].fills.clone();
        assert!(!kept[&F_CU].outlines.is_empty(), "the zone starts with a fill");
        fill_zones(&mut drc);
        assert_eq!(drc.board.zones[0].fills, kept, "gap {hatch_gap}: the previous fill stays");
        assert!(drc.board.zones[1].fills.get(&F_CU).is_some_and(|fill| !fill.outlines.is_empty()), "gap {hatch_gap}: the other zone is filled");
        let path = std::path::absolute(&drc.path).expect("a test board path is absolute");
        let report = with_board_rules(&mut drc.board, &path, |board, rules| fill(board, rules, &[0, 1]));
        assert_eq!(report.refused, [drc.board.zones[0].uuid], "gap {hatch_gap}: the report names the zone");
        let report = with_board_rules(&mut drc.board, &path, |board, rules| fill(board, &FillRules { prototype_zone_fill: true, ..*rules }, &[0, 1]));
        assert_eq!(report.refused, [], "gap {hatch_gap}: a prototype fill hatches no copper zone, so none is refused");
    }
}

#[test]
fn hatch_zone_via_connection_respects_setting() {
    let via = gnd_via(10.0, 10.0, 2.0, 1.0);
    let area = |connect: &str| {
        let mut drc = text_board("hatch-via-setting", &format!("{via}{}", gnd_hatch_zone(connect, 0.2, 0.5, 0.3, 1.0, 19.0)));
        fill_zones(&mut drc);
        assert!(drc.board.zones[0].fills.contains_key(&F_CU), "Zone should have fill on F.Cu with {connect} connection");
        total_fill_area(&drc)
    };
    let full = area("yes");
    let thermal = area("");
    let threshold = 0.2 * 1e12;
    assert!(thermal > full + threshold, "THERMAL connection fill area ({:.2} sq mm) should be larger than FULL fill area ({:.2} sq mm) by at least 0.2 sq mm (issue 23516).", thermal / 1e12, full / 1e12);
}

#[test]
#[ignore = "release: 64 synthetic fills: FULL-connection via must stay connected (issue24559)"]
fn hatch_zone_full_via_stays_connected() {
    let steps = 8;
    let step = 2.3 / steps as f64;
    let mut isolated = 0;
    for ix in 0..steps {
        for iy in 0..steps {
            let (x, y) = (9.0 + ix as f64 * step, 9.0 + iy as f64 * step);
            let mut drc = text_board("hatch-via-full", &format!("{}{}", gnd_via(x, y, 0.4, 0.2), gnd_hatch_zone("yes", 0.2, 2.0, 0.3, 0.0, 20.0)));
            fill_zones(&mut drc);
            assert!(drc.board.zones[0].fills.contains_key(&F_CU));
            let fill = drc.board.zones[0].fill_poly_set(F_CU);
            if !fill.collide_point(crate::geom::V2::new(mm_to_iu(x), mm_to_iu(y)), mm_to_iu(0.2), None, None) {
                isolated += 1;
            }
        }
    }
    assert_eq!(isolated, 0, "{isolated} of {} FULL-connection via positions were left isolated from the hatch fill (issue 24559).", steps * steps);
}

const TEARDROP_DEFAULTS: &str = "(teardrops (best_length_ratio 0.5) (max_length 1) (best_width_ratio 1) (max_width 2) (curved_edges no) (filter_ratio 0.9) (enabled yes) (allow_two_segments yes) (prefer_zone_connections yes))";

fn check_crossing_track_teardrops_stay_on_copper(name: &str, crossed: &str) {
    let track = format!("(segment (start 0 0) (end 0 20) (width 0.3) (layer \"F.Cu\") (net \"N1\") (uuid \"{}\"))
", crate::kiid::Kiid::random());
    let mut drc = text_board(name, &format!("{track}{crossed}"));
    update_board_teardrops(&mut drc);
    let tolerance = i64::from(drc.design.max_error.max(mm_to_iu(0.001)));
    let (track_half_width, crossed_radius) = (i64::from(mm_to_iu(0.15)), i64::from(mm_to_iu(0.5)));
    let center = (i64::from(mm_to_iu(0.1)), i64::from(mm_to_iu(10.0)));
    let mut teardrops = 0;
    for index in teardrop_zones(&drc) {
        teardrops += 1;
        let outline = zone_outline_poly_set(&drc.board.zones[index]);
        let chain = outline.coutline(0);
        for i in 0..chain.point_count() {
            let point = chain.cpoint(i);
            let on_track = i64::from(point.x).abs() <= track_half_width + tolerance && (-tolerance..=i64::from(mm_to_iu(20.0)) + tolerance).contains(&i64::from(point.y));
            let (dx, dy) = (i64::from(point.x) - center.0, i64::from(point.y) - center.1);
            let on_crossed = ((dx * dx + dy * dy) as f64).sqrt() <= (crossed_radius + tolerance) as f64;
            assert!(on_track || on_crossed, "Teardrop corner ({:.3}, {:.3}) mm lies outside both the track and the crossed item", point.x as f64 / 1e6, point.y as f64 / 1e6);
        }
    }
    assert_eq!(teardrops, 2);
}

#[test]
fn crossing_track_teardrop_on_via_stays_on_track() {
    let via = format!("(via (at 0.1 10) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") {TEARDROP_DEFAULTS} (uuid \"{}\"))
", crate::kiid::Kiid::random());
    check_crossing_track_teardrops_stay_on_copper("crossing-via", &via);
}
