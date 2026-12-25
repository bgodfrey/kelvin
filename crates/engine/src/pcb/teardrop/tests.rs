// Port of KiCad 10.0.8 qa/tests/pcbnew/test_teardrop_uuid.cpp and qa/tests/pcbnew/test_teardrop_shorts.cpp.

use std::path::PathBuf;

use crate::geom::shape::ErrorLoc;
use crate::geom::V2;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::layer::F_CU;
use crate::pcb::units::mm_to_iu;
use crate::pcb::teardrop::update_teardrops;
use crate::pcb::zone_fill::{fill_board_zones, with_board_rules, FillReport};
use crate::project::project_file::ProjectFile;

#[test]
fn no_teardrop_on_zone_connected_thermal_pad() {
    let root = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml"));
    let path = root.join("kicad/qa/data/pcbnew/teardrop_qfn_thermal_pad_zone.kicad_pcb");
    let text = std::fs::read_to_string(&path).expect("the board exists");
    let mut board = crate::pcb::parse_board(&text).expect("the board parses");
    fill_board_zones(&mut board, &path);
    let project = std::fs::read_to_string(path.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::parse(&text).ok());
    with_board_rules(&mut board, &path, |board, rules| {
        update_teardrops(board, rules).expect("the test rules compile");
        FillReport::done(true, Vec::new())
    });

    let max_error = BoardDesignSettings::load(project.as_ref(), &board).max_error;
    let exposed = board
        .footprints
        .iter()
        .filter(|footprint| footprint.reference() == "U2")
        .flat_map(|footprint| footprint.pads.iter())
        .filter(|pad| pad.number == "33" && pad.padstack.copper_layer(F_CU).shape.size.x > mm_to_iu(3.0))
        .last()
        .expect("U2 has the exposed pad");
    let mut pad_poly = ShapePolySet::new();
    exposed.transform_shape_to_polygon(&mut pad_poly, F_CU, 0, max_error, ErrorLoc::Inside, max_error);

    let on_pad = board
        .zones
        .iter()
        .filter(|zone| zone.is_teardrop_area() && zone.first_layer() == F_CU)
        .filter(|zone| {
            let mut overlap = zone_outline_poly_set(zone);
            overlap.boolean_intersection(&pad_poly);
            !overlap.is_empty()
        })
        .count();
    assert_eq!(on_pad, 0);
}

#[test]
fn zero_curve_segcount_loads_as_straight_edges_after_a_curved_legacy_option() {
    let curved_track = |count: &str, entry: &str| {
        let text = format!(r#"{{ "board": {{ "design_settings": {{ "teardrop_options": [{{ "td_curve_segcount": {count} }}], "teardrop_parameters": [{entry}] }} }} }}"#);
        let file = ProjectFile::parse(&text).expect("the project parses");
        let settings = BoardDesignSettings::load(Some(&file), &crate::pcb::board::Board::default());
        settings.teardrop_track.curved_edges
    };
    let target = |count: &str| format!(r#"{{ "td_target_name": "td_track_end", "td_curve_segcount": {count} }}"#);
    assert!(!curved_track("1", &target("0")), "an explicit 0 wins over the legacy option");
    assert!(!curved_track("1", &target("0.0")), "an explicit 0.0 reads the same");
    assert!(curved_track("0", &target("1")), "an explicit 1 wins over a legacy 0");
    assert!(curved_track("0", &target("1.0")) && curved_track("0", &target("3")));
    assert!(curved_track("1", r#"{ "td_target_name": "td_track_end" }"#), "a target without a count follows the legacy option");
    assert!(curved_track("1.0", r#"{ "td_target_name": "td_track_end" }"#), "a legacy option of 1.0 reads as 1");
}

const TEARDROP_PARAMETERS: &str = "(teardrops (best_length_ratio 0.5) (max_length 1) (best_width_ratio 1) (max_width 2) (curved_edges no) (filter_ratio 0.9) (enabled yes) (allow_two_segments yes) (prefer_zone_connections yes))";

const BOARD_HEAD: &str = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\")
  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user) (39 \"Margin\" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 \"\") (net 1 \"N1\")";

fn teardrops_of(items: &str, project: &str, rules: Option<&str>) -> Result<crate::pcb::board::Board, crate::pcb::drc::engine::RulesError> {
    let mut board = crate::pcb::parse_board(&format!("{BOARD_HEAD}\n{items})")).expect("the board parses");
    let project = ProjectFile::parse(project).unwrap();
    crate::pcb::zone_fill::update_board_teardrops(&mut board, std::path::Path::new("none.kicad_pcb"), &project, rules, "", &std::collections::BTreeSet::new()).map(|()| board)
}

fn via_and_track_board(extra: &str) -> crate::pcb::board::Board {
    via_and_track_board_with_rules(extra, None)
}

fn via_and_track_board_with_rules(extra: &str, rules: Option<&str>) -> crate::pcb::board::Board {
    let items = format!(
        "(via (at 10 10) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) {TEARDROP_PARAMETERS} (uuid \"dddddddd-0000-4000-8000-000000000001\"))
  (segment (start 10 10) (end 15 10) (width 0.2) (layer \"F.Cu\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000002\"))
{extra}"
    );
    teardrops_of(&items, "{}", rules).expect("the rules compile")
}

fn teardrop_boxes(board: &crate::pcb::board::Board) -> Vec<crate::geom::box2::Box2I> {
    board.zones.iter().filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer()).map(|zone| zone_outline_poly_set(zone).bbox(0)).collect()
}

#[test]
fn a_teardrop_that_would_reach_a_keepout_for_tracks_is_left_out() {
    let keepout = "(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000001\") (hatch edge 0.5) (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (polygon (pts (xy 10.7 8) (xy 13 8) (xy 13 12) (xy 10.7 12))))";
    assert_eq!(teardrop_boxes(&via_and_track_board("")).len(), 1);
    assert_eq!(teardrop_boxes(&via_and_track_board(keepout)).len(), 0);
}

fn edge_line(layer: &str, y: f64, width: f64) -> String {
    format!("(gr_line (start 5 {y}) (end 20 {y}) (stroke (width {width}) (type default)) (layer \"{layer}\") (uuid \"cccccccc-0000-4000-8000-000000000002\"))")
}

fn copper_points(board: &crate::pcb::board::Board) -> Vec<V2> {
    let zones: Vec<_> = board.zones.iter().filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer()).collect();
    assert_eq!(zones.len(), 1, "one copper teardrop");
    zones[0].outline.iter().flat_map(|chain| chain.points.iter().copied()).collect()
}

fn assert_sound_below(board: &crate::pcb::board::Board, limit: f64) {
    let points = copper_points(board);
    assert!(points.iter().all(|point| point.y <= mm_to_iu(limit)), "a corner is below y {limit}: {points:?}");
    assert!(shoelace_area(&points) > 0, "the outline has an area");
    let zone = board.zones.iter().find(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer()).unwrap();
    assert!(!zone_outline_poly_set(zone).is_self_intersecting(), "the outline crosses itself");
}

#[test]
fn a_teardrop_is_narrowed_until_it_keeps_the_copper_to_edge_clearance() {
    let free = via_and_track_board(&edge_line("Edge.Cuts", 40.0, 0.1));
    let near = via_and_track_board(&edge_line("Edge.Cuts", 10.9, 0.1));
    assert!(copper_points(&free).iter().any(|point| point.y > mm_to_iu(10.4)), "the unclipped teardrop reaches below the clearance line");
    assert_sound_below(&near, 10.9 - 0.5);
    let (free_area, near_area) = (outline_areas(&free)[0], outline_areas(&near)[0]);
    assert!(near_area < free_area && near_area * 2 > free_area, "the narrowed teardrop keeps more than half of the free area: {near_area} of {free_area}");
}

#[test]
fn a_margin_line_clips_the_teardrop_by_its_stroke_and_the_clearance_where_an_edge_line_counts_no_stroke() {
    let edge = via_and_track_board(&edge_line("Edge.Cuts", 10.9, 0.1));
    let margin = via_and_track_board(&edge_line("Margin", 10.9, 0.1));
    assert_sound_below(&margin, 10.9 - 0.05 - 0.5);
    assert!(copper_points(&margin).iter().any(|point| point.y == mm_to_iu(10.9 - 0.05 - 0.5)), "the narrowed teardrop touches the limit");
    assert_ne!(copper_outlines(&margin), copper_outlines(&edge));
}

#[test]
fn custom_rules_given_in_memory_decide_the_edge_clearance_of_a_teardrop() {
    let rules = "(version 1)\n(rule \"wide\" (constraint edge_clearance (min 0.7mm)))\n";
    let strict = via_and_track_board_with_rules(&edge_line("Edge.Cuts", 10.9, 0.1), Some(rules));
    assert_sound_below(&strict, 10.9 - 0.7);
    let off = "(version 1)\n(rule \"off\" (constraint edge_clearance (min -1mm)))\n";
    let unclipped = copper_outlines(&via_and_track_board_with_rules(&edge_line("Edge.Cuts", 10.3, 0.1), Some(off)));
    let free = copper_outlines(&via_and_track_board(&edge_line("Edge.Cuts", 40.0, 0.1)));
    assert_eq!(unclipped, free, "a negative constraint is no constraint, as in the DRC");
}

#[test]
fn a_rule_that_tests_the_enclosing_area_is_evaluated_on_the_candidate_and_not_on_the_track() {
    let band = "(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000003\") (name \"Band\") (hatch edge 0.5) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (polygon (pts (xy 9 8) (xy 12.5 8) (xy 12.5 12) (xy 9 12))))";
    let rules = "(version 1)\n(rule \"band\" (constraint edge_clearance (min 0.7mm)) (condition \"B.enclosedByArea('Band')\"))\n";
    let edge = edge_line("Edge.Cuts", 10.9, 0.1);
    let board = via_and_track_board_with_rules(&format!("{band}\n{edge}"), Some(rules));
    assert_sound_below(&board, 10.2);
    let unruled = via_and_track_board_with_rules(&format!("{band}\n{edge}"), None);
    assert!(copper_points(&unruled).iter().any(|point| point.y > mm_to_iu(10.2)), "without the rule the teardrop reaches below 10.2");
}

#[test]
fn rules_that_do_not_compile_leave_the_teardrops_as_they_were() {
    let mut board = via_and_track_board("");
    let before = board.zones.clone();
    assert!(!before.is_empty());
    let project = ProjectFile::parse("{}").unwrap();
    let outcome = crate::pcb::zone_fill::update_board_teardrops(&mut board, std::path::Path::new("none.kicad_pcb"), &project, Some("(version 1)\n(rule \"x\" (constraint clearance (min"), "", &std::collections::BTreeSet::new());
    assert!(outcome.is_err());
    assert_eq!(board.zones, before);
}

#[test]
fn a_refused_update_leaves_every_net_of_the_board_as_it_was() {
    let text = format!(
        "{BOARD_HEAD}
  (via (at 10 10) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) {TEARDROP_PARAMETERS} (uuid \"dddddddd-0000-4000-8000-000000000001\"))
  (segment (start 10 10) (end 15 10) (width 0.2) (layer \"F.Cu\") (net 0) (uuid \"dddddddd-0000-4000-8000-000000000002\")))"
    );
    let mut board = crate::pcb::parse_board(&text).expect("the board parses");
    let before = crate::pcb::write_board(&board);
    let project = ProjectFile::parse("{}").unwrap();
    let outcome = crate::pcb::zone_fill::update_board_teardrops(&mut board, std::path::Path::new("none.kicad_pcb"), &project, Some("(version 1)\n(rule \"x\" (constraint clearance (min"), "", &std::collections::BTreeSet::new());
    assert!(outcome.is_err());
    assert_eq!(crate::pcb::write_board(&board), before, "the track keeps its net 0");
}

const PLAIN_ZONE: &str = "(zone (net 1) (net_name \"N1\") (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-0000000000e1\") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 20 20) (xy 30 20) (xy 30 30) (xy 20 30))))";
const BROKEN_RULES: &str = "(version 1)\n(rule \"tight\" (constraint clearance (min 5mm)))\n(rule \"broken\" (constraint clearance (min";

fn plain_zone_index(board: &crate::pcb::board::Board) -> u32 {
    board.zones.iter().position(|zone| !zone.is_teardrop_area()).expect("the plain zone") as u32
}

fn filled_plain_zone(board: &mut crate::pcb::board::Board, project: &ProjectFile, progress: &crate::progress_reporter::ProgressReporter) {
    let path = std::path::Path::new("none.kicad_pcb");
    let zone = plain_zone_index(board);
    assert!(!board.zones[zone as usize].is_filled, "the zone starts unfilled");
    let report = crate::pcb::zone_fill::fill_board_zones_with_progress(board, path, Some(project), progress, Some("(version 1)\n"), "");
    assert!(report.rules_error.is_none(), "with rules that compile the fill goes through");
    let filled = &board.zones[plain_zone_index(board) as usize];
    assert!(filled.is_filled && filled.fills.values().any(|fill| !fill.outlines.is_empty()), "the zone holds copper now");
}

#[test]
fn a_legacy_board_with_rules_that_do_not_compile_keeps_its_bytes_in_a_full_fill() {
    let text = format!("{}\n{PLAIN_ZONE})", BOARD_HEAD.replace("(general (thickness 1.6))", "(general (thickness 1.6) (legacy_teardrops yes))"));
    let mut board = crate::pcb::parse_board(&text).expect("the board parses");
    assert!(board.legacy_teardrops);
    let project = ProjectFile::parse("{}").unwrap();
    let progress = crate::progress_reporter::ProgressReporter::new(0);
    filled_plain_zone(&mut board, &project, &progress);
    let before = crate::pcb::write_board(&board);
    let report = crate::pcb::zone_fill::fill_board_zones_with_progress(&mut board, std::path::Path::new("none.kicad_pcb"), Some(&project), &progress, Some(BROKEN_RULES), "");
    assert!(report.rules_error.is_some());
    assert_eq!(crate::pcb::write_board(&board), before);
}

fn t_junction_board(project: &str, extra: &str) -> crate::pcb::board::Board {
    let items = format!(
        "(segment (start 5 10) (end 15 10) (width 0.4) (layer \"F.Cu\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000001\"))
  (segment (start 10 6) (end 10 10) (width 0.2) (layer \"F.Cu\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000002\"))
{extra}"
    );
    teardrops_of(&items, project, None).expect("the rules compile")
}

const STRAIGHT_T_JUNCTION: &str = r#"{ "board": { "design_settings": { "teardrop_t_junction": { "td_enabled": true, "td_curve_segcount": 0 } } } }"#;

fn copper_outlines(board: &crate::pcb::board::Board) -> Vec<Vec<(i32, i32)>> {
    let mut outlines: Vec<Vec<(i32, i32)>> = board
        .zones
        .iter()
        .filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer())
        .map(|zone| {
            let mut points: Vec<(i32, i32)> = zone.outline.iter().flat_map(|chain| chain.points.iter()).map(|p| (p.x, p.y)).collect();
            points.sort();
            points
        })
        .collect();
    outlines.sort();
    outlines
}

fn shoelace_area(points: &[V2]) -> i128 {
    let twice: i128 = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)).sum();
    twice.abs() / 2
}

fn outline_areas(board: &crate::pcb::board::Board) -> Vec<i128> {
    let mut areas: Vec<i128> = board.zones.iter().filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer()).map(|zone| shoelace_area(&zone.outline.iter().flat_map(|chain| chain.points.iter().copied()).collect::<Vec<_>>())).collect();
    areas.sort();
    areas
}

fn mm_points(points: &[(f64, f64)]) -> Vec<(i32, i32)> {
    let mut points: Vec<(i32, i32)> = points.iter().map(|&(x, y)| (mm_to_iu(x), mm_to_iu(y))).collect();
    points.sort();
    points
}

fn nm(points: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut points = points.to_vec();
    points.sort();
    points
}

fn sorted_outlines(mut outlines: Vec<Vec<(i32, i32)>>) -> Vec<Vec<(i32, i32)>> {
    outlines.sort();
    outlines
}

#[test]
fn a_straight_t_junction_fillet_has_the_five_hand_computed_corners_and_a_positive_simple_area() {
    let board = t_junction_board(STRAIGHT_T_JUNCTION, "");
    let left = mm_points(&[(10.0, 10.0), (10.0, 9.4), (9.9, 9.4), (9.4, 9.8), (9.4, 10.0)]);
    let right = mm_points(&[(10.0, 10.0), (10.0, 9.4), (10.1, 9.4), (10.6, 9.8), (10.6, 10.0)]);
    assert_eq!(copper_outlines(&board), sorted_outlines(vec![left, right]));
    assert_eq!(outline_areas(&board), vec![260_000_000_000, 260_000_000_000]);
    for zone in board.zones.iter().filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer()) {
        assert!(!zone_outline_poly_set(zone).is_self_intersecting());
    }
}

#[test]
fn a_curved_t_junction_fillet_has_the_area_of_the_straight_one_minus_the_parabola_segment() {
    let project = r#"{ "board": { "design_settings": { "teardrop_t_junction": { "td_enabled": true, "td_curve_segcount": 1 } } } }"#;
    let areas = outline_areas(&t_junction_board(project, ""));
    assert_eq!(areas.len(), 2);
    let expected = 0.26 - 0.1 * 2.0 / 3.0;
    for area in areas {
        let mm2 = area as f64 / 1e12;
        assert!((mm2 - expected).abs() < 0.0015, "the curved fillet has {mm2} mm2, expected {expected}");
    }
}

#[test]
fn the_four_corners_of_a_junction_and_their_masks_get_eight_distinct_ids() {
    let tracks = "(segment (start 5 10) (end 10 10) (width 0.4) (layers \"F.Cu\" \"F.Mask\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000010\"))
  (segment (start 10 10) (end 15 10) (width 0.4) (layers \"F.Cu\" \"F.Mask\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000011\"))
  (segment (start 10 6) (end 10 10) (width 0.4) (layers \"F.Cu\" \"F.Mask\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000012\"))
  (segment (start 10 10) (end 10 14) (width 0.4) (layers \"F.Cu\" \"F.Mask\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000013\"))";
    let board = teardrops_of(tracks, STRAIGHT_T_JUNCTION, None).expect("the rules compile");
    assert_eq!(board.zones.len(), 8, "four copper fillets and four masks");
    let ids: std::collections::BTreeSet<_> = board.zones.iter().map(|zone| zone.uuid).collect();
    assert_eq!(ids.len(), 8);
    for zone in board.zones.iter().filter(|zone| zone.is_on_copper_layer()) {
        let mut mask = zone.uuid;
        mask.increment();
        assert!(board.zones.iter().any(|other| other.uuid == mask && !other.is_on_copper_layer()), "the mask of a fillet has the next id");
    }
}

#[test]
fn a_t_junction_fillet_shrinks_to_stay_out_of_a_keepout_for_tracks() {
    let keepout = "(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000001\") (hatch edge 0.5) (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (polygon (pts (xy 10.3 8) (xy 12 8) (xy 12 12) (xy 10.3 12))))";
    let board = t_junction_board(STRAIGHT_T_JUNCTION, keepout);
    let left = mm_points(&[(10.0, 10.0), (10.0, 9.4), (9.9, 9.4), (9.4, 9.8), (9.4, 10.0)]);
    let shrunk_right = nm(&[(10_000_000, 10_000_000), (10_000_000, 9_643_750), (10_100_000, 9_643_750), (10_295_313, 9_800_000), (10_295_313, 10_000_000)]);
    assert_eq!(copper_outlines(&board), sorted_outlines(vec![left, shrunk_right]), "five bisections from a quarter of the full size end at 0.390625");
    let shrunk: Vec<V2> = board
        .zones
        .iter()
        .filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer() && zone_outline_poly_set(zone).bbox(0).left() >= mm_to_iu(10.0))
        .flat_map(|zone| zone.outline.iter().flat_map(|chain| chain.points.iter().copied()))
        .collect();
    assert!(shoelace_area(&shrunk) > 0);
    assert!(shrunk.iter().all(|point| point.x <= mm_to_iu(10.3)), "no corner of the shrunk fillet is inside the keepout, which starts at x 10.3");
}
