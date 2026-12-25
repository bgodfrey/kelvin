use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::shape::ShapeType;
use crate::pcb::track::BoardTrack;

use super::pcb_tests::{board, call, line, line_id};

fn ends(engine: &super::Engine, id: u32) -> (V2, V2) {
    let id = Kiid::parse(&line_id(id)).unwrap();
    match engine.design().pcb().drawings.iter().find(|drawing| drawing.uuid() == id) {
        Some(Drawing::Shape(shape)) => (shape.base.start, shape.base.end),
        _ => panic!("no line {id}"),
    }
}

fn corner(locked: &str) -> String {
    format!(
        "{}(gr_line (start 10 0.001) (end 10 10) (stroke (width 0.2) (type solid)) {locked}(layer \"F.SilkS\") (uuid \"{}\"))",
        line(1, 0.0, 9.999, 0.0),
        line_id(2)
    )
}

#[test]
fn heal_shapes_extends_a_corner_to_the_crossing() {
    let mut engine = board("heal", &corner(""));
    let ids = json!([line_id(1), line_id(2)]);
    engine.apply_batch(&[call("board_item.heal_shapes", json!({ "ids": ids }))]).unwrap();
    assert_eq!(ends(&engine, 1), (V2::new(0, 0), V2::new(10_000_000, 0)));
    assert_eq!(ends(&engine, 2), (V2::new(10_000_000, 0), V2::new(10_000_000, 10_000_000)));
    let short = engine.apply_batch(&[call("board_item.heal_shapes", json!({ "ids": ids, "tolerance": 0 }))]);
    assert!(short.is_err());
}

#[test]
fn heal_shapes_refuses_a_locked_shape() {
    let mut engine = board("heal-locked", &corner("(locked yes) "));
    let healed = engine.apply_batch(&[call("board_item.heal_shapes", json!({ "ids": [line_id(1), line_id(2)] }))]);
    assert!(healed.is_err());
    assert_eq!(ends(&engine, 1).1, V2::new(9_999_000, 0));
}

fn segment_text(id: u32, start: (f64, f64), end: (f64, f64)) -> String {
    format!(
        "(gr_line (start {} {}) (end {} {}) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\") (uuid \"{}\"))",
        start.0,
        start.1,
        end.0,
        end.1,
        line_id(id)
    )
}

fn shapes(engine: &super::Engine) -> Vec<(ShapeType, V2, V2)> {
    engine
        .design()
        .pcb()
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) => Some((shape.base.shape, shape.base.start, shape.base.end)),
            _ => None,
        })
        .collect()
}

#[test]
fn fillet_lines_rounds_a_shared_corner() {
    let text = segment_text(1, (0.0, 0.0), (10.0, 0.0)) + &segment_text(2, (10.0, 0.0), (10.0, 10.0));
    let mut engine = board("fillet", &text);
    engine.apply_batch(&[call("board_item.fillet_lines", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    assert_eq!(ends(&engine, 1), (V2::new(0, 0), V2::new(9_000_000, 0)));
    assert_eq!(ends(&engine, 2), (V2::new(10_000_000, 1_000_000), V2::new(10_000_000, 10_000_000)));
    let arcs: Vec<_> = shapes(&engine).into_iter().filter(|(kind, _, _)| *kind == ShapeType::Arc).collect();
    assert_eq!(arcs.len(), 1);
    let (_, start, end) = arcs[0];
    assert!([start, end].contains(&V2::new(9_000_000, 0)) && [start, end].contains(&V2::new(10_000_000, 1_000_000)), "{arcs:?}");
}

#[test]
fn chamfer_lines_replaces_a_rectangle_by_cut_edges() {
    let rect = format!(
        "(gr_rect (start 0 0) (end 10 10) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.SilkS\") (uuid \"{}\"))",
        line_id(1)
    );
    let mut engine = board("chamfer", &rect);
    engine.apply_batch(&[call("board_item.chamfer_lines", json!({ "ids": [line_id(1)] }))]).unwrap();
    let all = shapes(&engine);
    assert_eq!(all.len(), 8, "{all:?}");
    assert!(all.iter().all(|(kind, _, _)| *kind == ShapeType::Segment));
    let chamfer = (ShapeType::Segment, V2::new(1_000_000, 0), V2::new(0, 1_000_000));
    assert!(all.iter().any(|shape| *shape == chamfer || *shape == (chamfer.0, chamfer.2, chamfer.1)), "{all:?}");
}

#[test]
fn extend_lines_meets_at_the_crossing() {
    let text = segment_text(1, (0.0, 0.0), (5.0, 0.0)) + &segment_text(2, (10.0, 2.0), (10.0, 10.0));
    let mut engine = board("extend", &text);
    engine.apply_batch(&[call("board_item.extend_lines", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    assert_eq!(ends(&engine, 1), (V2::new(0, 0), V2::new(10_000_000, 0)));
    assert_eq!(ends(&engine, 2), (V2::new(10_000_000, 10_000_000), V2::new(10_000_000, 0)));
    let crossing = engine.apply_batch(&[call("board_item.extend_lines", json!({ "ids": [line_id(1), line_id(2)] }))]);
    assert!(crossing.is_err());
}

fn rect_text(id: u32, start: (f64, f64), end: (f64, f64)) -> String {
    format!(
        "(gr_rect (start {} {}) (end {} {}) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.SilkS\") (uuid \"{}\"))",
        start.0,
        start.1,
        end.0,
        end.1,
        line_id(id)
    )
}

fn polygons(engine: &super::Engine) -> Vec<Vec<V2>> {
    engine
        .design()
        .pcb()
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.base.shape == ShapeType::Poly => Some(shape.base.poly[0][0].points.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn merge_and_subtract_polygons_replace_rectangles() {
    let text = rect_text(1, (0.0, 0.0), (10.0, 10.0)) + &rect_text(2, (5.0, 5.0), (15.0, 15.0));
    let mut engine = board("merge", &text);
    engine.apply_batch(&[call("board_item.merge_polygons", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    let merged = polygons(&engine);
    assert_eq!((shapes(&engine).len(), merged.len(), merged[0].len()), (1, 1, 8), "{merged:?}");
    assert!(merged[0].contains(&V2::new(15_000_000, 15_000_000)) && merged[0].contains(&V2::new(10_000_000, 5_000_000)));

    let mut engine = board("subtract", &text);
    engine.apply_batch(&[call("board_item.subtract_polygons", json!({ "ids": [line_id(2), line_id(1)] }))]).unwrap();
    let rest = polygons(&engine);
    assert_eq!((shapes(&engine).len(), rest[0].len()), (1, 6), "{rest:?}");
    assert!(rest[0].contains(&V2::new(5_000_000, 5_000_000)) && !rest[0].contains(&V2::new(15_000_000, 15_000_000)));
}

fn segment(id: u32, start: (f64, f64), end: (f64, f64)) -> String {
    format!(
        "(segment (start {} {}) (end {} {}) (width 0.25) (layer \"F.Cu\") (uuid \"{}\"))",
        start.0,
        start.1,
        end.0,
        end.1,
        line_id(id)
    )
}

fn tracks(engine: &super::Engine) -> Vec<(V2, Option<V2>, V2)> {
    engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) => Some((track.start, track.mid, track.end)),
            BoardTrack::Via(_) => None,
        })
        .collect()
}

#[test]
fn fillet_tracks_rounds_a_free_corner_only() {
    let corner = segment(1, (0.0, 0.0), (10.0, 0.0)) + &segment(2, (10.0, 0.0), (10.0, 10.0));
    let ids = json!([line_id(1), line_id(2)]);
    let mut engine = board("fillet-tracks", &corner);
    engine.apply_batch(&[call("board_item.fillet_tracks", json!({ "ids": ids, "radius": 1_000_000 }))]).unwrap();
    let all = tracks(&engine);
    assert!(all.contains(&(V2::new(0, 0), None, V2::new(9_000_000, 0))), "{all:?}");
    assert!(all.contains(&(V2::new(10_000_000, 1_000_000), None, V2::new(10_000_000, 10_000_000))), "{all:?}");
    let arcs: Vec<_> = all.iter().filter(|(_, mid, _)| mid.is_some()).collect();
    assert_eq!(arcs.len(), 1, "{all:?}");
    assert!([arcs[0].0, arcs[0].2].contains(&V2::new(9_000_000, 0)), "{arcs:?}");

    let mut engine = board("fillet-tracks-tee", &(corner + &segment(3, (10.0, 0.0), (20.0, 0.0))));
    let tee = engine.apply_batch(&[call("board_item.fillet_tracks", json!({ "ids": ids, "radius": 1_000_000 }))]);
    assert!(tee.is_err());
}

#[test]
fn simplify_polygons_drops_a_point_near_the_line_in_a_polygon_and_a_zone() {
    let pts = "(pts (xy 0 0) (xy 5 0.001) (xy 10 0) (xy 10 10) (xy 0 10))";
    let text = format!(
        "(gr_poly {pts} (stroke (width 0.1) (type solid)) (fill no) (layer \"F.SilkS\") (uuid \"{}\")) \
         (zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) \
         (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {pts}))",
        line_id(1),
        line_id(2)
    );
    let mut engine = board("simplify", &text);
    engine.apply_batch(&[call("board_item.simplify_polygons", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    let simple = vec![V2::new(0, 0), V2::new(10_000_000, 0), V2::new(10_000_000, 10_000_000), V2::new(0, 10_000_000)];
    assert_eq!(polygons(&engine), vec![simple.clone()]);
    assert_eq!(engine.design().pcb().zones[0].outline[0].points, simple);
}

#[test]
fn outset_draws_a_stadium_round_a_segment_and_a_box_round_a_rectangle() {
    let mut engine = board("outset", &segment_text(1, (0.0, 0.0), (10.0, 0.0)));
    engine.apply_batch(&[call("board_item.outset", json!({ "ids": [line_id(1)] }))]).unwrap();
    let new: Vec<_> = shapes(&engine).into_iter().skip(1).collect();
    assert_eq!(new.iter().filter(|(kind, _, _)| *kind == ShapeType::Arc).count(), 2, "{new:?}");
    let sides: Vec<_> = new.iter().filter(|(kind, _, _)| *kind == ShapeType::Segment).collect();
    assert_eq!(sides.len(), 2, "{new:?}");
    for (_, start, end) in sides {
        assert!(start.y == end.y && start.y.abs() == 1_000_000 && start.x.min(end.x) == 0 && start.x.max(end.x) == 10_000_000, "{new:?}");
    }

    let mut engine = board("outset-rect", &rect_text(1, (0.0, 0.0), (10.0, 10.0)));
    let square = json!({ "ids": [line_id(1)], "round_corners": false });
    engine.apply_batch(&[call("board_item.outset", square)]).unwrap();
    let new = shapes(&engine)[1];
    assert_eq!(new, (ShapeType::Rectangle, V2::new(-1_000_000, -1_000_000), V2::new(11_000_000, 11_000_000)));
}

#[test]
fn convert_to_arc_makes_a_bulging_arc_from_a_segment_and_a_straight_track() {
    let mut engine = board("convert-arc-line", &segment_text(1, (0.0, 0.0), (10.0, 0.0)));
    engine.apply_batch(&[call("board_item.convert_to_arc", json!({ "ids": [line_id(1)] }))]).unwrap();
    let arc = shapes(&engine).into_iter().find(|(kind, _, _)| *kind == ShapeType::Arc).expect("an arc is added");
    assert_eq!((arc.1, arc.2), (V2::new(0, 0), V2::new(10_000_000, 0)));
    assert_eq!(shapes(&engine).len(), 2);

    let mut engine = board("convert-arc-track", &segment(1, (0.0, 0.0), (10.0, 0.0)));
    engine.apply_batch(&[call("board_item.convert_to_arc", json!({ "ids": [line_id(1)] }))]).unwrap();
    let all = tracks(&engine);
    assert!(all.contains(&(V2::new(0, 0), Some(V2::new(5_000_000, 1_000_000)), V2::new(10_000_000, 0))), "{all:?}");
    assert_eq!(all.len(), 2);
}

#[test]
fn convert_to_arc_refuses_a_rectangle_and_ignores_a_polygon() {
    let mut engine = board("convert-arc-rect", &rect_text(1, (0.0, 0.0), (10.0, 10.0)));
    assert!(engine.apply_batch(&[call("board_item.convert_to_arc", json!({ "ids": [line_id(1)] }))]).is_err());

    let poly = format!(
        "(gr_poly (pts (xy 0 0) (xy 5 0) (xy 5 5)) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.SilkS\") (uuid \"{}\")) ",
        line_id(2)
    );
    let mut engine = board("convert-arc-poly", &poly);
    let before = shapes(&engine).len();
    let _ = engine.apply_batch(&[call("board_item.convert_to_arc", json!({ "ids": [line_id(2)] }))]);
    assert_eq!(shapes(&engine).len(), before);
}

#[test]
fn convert_lines_cases() {
    let cases: [(&str, fn()); 2] = [("convert_to_lines_and_tracks_split_a_rectangle_into_its_edges", || {
                let mut engine = board("convert-lines", &rect_text(1, (0.0, 0.0), (10.0, 5.0)));
                engine.apply_batch(&[call("board_item.convert_to_lines", json!({ "ids": [line_id(1)], "layer": "F.SilkS" }))]).unwrap();
                let all = shapes(&engine);
                assert_eq!(all.len(), 4, "{all:?}");
                assert!(all.iter().all(|(kind, _, _)| *kind == ShapeType::Segment));
                assert!(all.iter().any(|(_, a, b)| [*a, *b].contains(&V2::new(10_000_000, 5_000_000)) && [*a, *b].contains(&V2::new(10_000_000, 0))));

                let mut engine = board("convert-tracks", &rect_text(1, (0.0, 0.0), (10.0, 5.0)));
                engine.apply_batch(&[call("board_item.convert_to_tracks", json!({ "ids": [line_id(1)] }))]).unwrap();
                assert_eq!(tracks(&engine).len(), 4);
                assert!(shapes(&engine).is_empty());

                let mut engine = board("convert-tracks-silk", &rect_text(1, (0.0, 0.0), (10.0, 5.0)));
                let silk = engine.apply_batch(&[call("board_item.convert_to_tracks", json!({ "ids": [line_id(1)], "layer": "F.SilkS" }))]);
                assert!(silk.is_err());
                        }),
        ("convert_to_lines_keeps_the_originals_on_request", || {
                let mut engine = board("convert-keep", &rect_text(1, (0.0, 0.0), (10.0, 5.0)));
                let keep = json!({ "ids": [line_id(1)], "layer": "F.SilkS", "delete_originals": false });
                engine.apply_batch(&[call("board_item.convert_to_lines", keep)]).unwrap();
                assert_eq!(shapes(&engine).len(), 5);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

fn square_of_segments() -> String {
    segment_text(1, (0.0, 0.0), (10.0, 0.0))
        + &segment_text(2, (10.0, 0.0), (10.0, 10.0))
        + &segment_text(3, (10.0, 10.0), (0.0, 10.0))
        + &segment_text(4, (0.0, 10.0), (0.0, 0.0))
}

#[test]
fn convert_to_polygon_closes_a_chain_of_segments_and_a_rectangle() {
    let mut engine = board("convert-poly-chain", &square_of_segments());
    let ids = json!([line_id(1), line_id(2), line_id(3), line_id(4)]);
    engine.apply_batch(&[call("board_item.convert_to_polygon", json!({ "ids": ids }))]).unwrap();
    let outlines = polygons(&engine);
    assert_eq!(outlines.len(), 1, "{outlines:?}");
    assert_eq!(outlines[0].len(), 4, "{outlines:?}");
    assert_eq!(shapes(&engine).len(), 1);

    let mut engine = board("convert-poly-rect", &rect_text(1, (0.0, 0.0), (10.0, 5.0)));
    engine.apply_batch(&[call("board_item.convert_to_polygon", json!({ "ids": [line_id(1)], "delete_originals": false }))]).unwrap();
    assert_eq!(shapes(&engine).len(), 2);
    assert_eq!(polygons(&engine)[0].len(), 4);
}

#[test]
fn convert_to_polygon_refuses_an_open_chain_and_hulls_it_on_request() {
    let open = segment_text(1, (0.0, 0.0), (10.0, 0.0)) + &segment_text(2, (10.0, 0.0), (10.0, 10.0));
    let mut engine = board("convert-poly-open", &open);
    let ids = json!([line_id(1), line_id(2)]);
    let refused = engine.apply_batch(&[call("board_item.convert_to_polygon", json!({ "ids": ids, "strategy": "centerline" }))]);
    assert!(refused.is_err());
    engine.apply_batch(&[call("board_item.convert_to_polygon", json!({ "ids": ids, "strategy": "bounding_hull", "gap": 500_000 }))]).unwrap();
    assert_eq!(polygons(&engine).len(), 1);
    assert_eq!(shapes(&engine).len(), 1);
}

#[test]
fn convert_to_zone_and_rule_area_take_the_outline_of_a_chain() {
    let mut engine = board("convert-zone", &square_of_segments());
    let ids = json!([line_id(1), line_id(2), line_id(3), line_id(4)]);
    engine.apply_batch(&[call("board_item.convert_to_zone", json!({ "ids": ids, "layer": "F.Cu" }))]).unwrap();
    let zones = &engine.design().pcb().zones;
    assert_eq!((zones.len(), zones[0].is_rule_area, zones[0].priority), (1, false, 0));
    assert_eq!(zones[0].outline[0].points.len(), 4);
    assert!(shapes(&engine).is_empty());

    let mut engine = board("convert-rule-area", &rect_text(1, (0.0, 0.0), (10.0, 5.0)));
    engine.apply_batch(&[call("board_item.convert_to_rule_area", json!({ "ids": [line_id(1)] }))]).unwrap();
    assert!(engine.design().pcb().zones[0].is_rule_area);
}
