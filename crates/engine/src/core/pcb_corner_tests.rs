use serde_json::json;

use crate::geom::V2;
use crate::pcb::item::Drawing;

use super::Engine;
use super::pcb_tests::{board, call, line, line_id};

const ZONE: &str = "eeeeeeee-0000-4000-8000-000000000020";

fn zone() -> String {
    format!(
        "(zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"{ZONE}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) \
         (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) \
         (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))"
    )
}

fn corners(engine: &Engine) -> Vec<V2> {
    engine.design().pcb().zones[0].outline[0].points.clone()
}

fn mm(x: i32, y: i32) -> V2 {
    V2::new(x * 1_000_000, y * 1_000_000)
}

#[test]
fn remove_corner_keeps_three_corners() {
    let mut engine = board("corner-remove", &zone());
    engine.apply_batch(&[call("board_item.remove_corner", json!({ "id": ZONE, "corner": [10_000_000, 10_000_000] }))]).unwrap();
    assert_eq!(corners(&engine), vec![mm(0, 0), mm(10, 0), mm(0, 10)]);
    assert!(engine.apply_batch(&[call("board_item.remove_corner", json!({ "id": ZONE, "corner": [0, 0] }))]).is_err());
    assert!(engine.apply_batch(&[call("board_item.remove_corner", json!({ "id": ZONE, "corner": [1, 0] }))]).is_err());
}

#[test]
fn add_corner_splits_a_line_into_two() {
    let mut engine = board("corner-line", &line(1, 0.0, 10.0, 0.0));
    engine.apply_batch(&[call("board_item.add_corner", json!({ "id": line_id(1), "at": [4_000_000, 1_000_000] }))]).unwrap();
    let ends: Vec<(V2, V2)> = engine
        .design()
        .pcb()
        .drawings
        .iter()
        .map(|drawing| match drawing {
            Drawing::Shape(shape) => (shape.base.start, shape.base.end),
            _ => panic!("a line"),
        })
        .collect();
    assert_eq!(ends, vec![(mm(0, 0), mm(4, 0)), (mm(4, 0), mm(10, 0))]);
    assert_eq!(engine.design().pcb().drawings[0].uuid().to_string(), line_id(1));
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(1)], "mode": "lock" }))]).unwrap();
    assert!(engine.apply_batch(&[call("board_item.add_corner", json!({ "id": line_id(1), "at": [1_000_000, 0] }))]).is_err());
}

#[test]
fn a_zone_takes_the_inherited_pad_connection_and_writes_it_as_thermal() {
    let mut engine = board("zone-inherited", &zone());
    let thermal = engine.design().render(super::design::DocId::Board);
    engine.apply_batch(&[call("item.set", json!({ "id": ZONE, "property": "Pad Connections", "value": "Inherited" }))]).unwrap();
    assert_eq!(engine.design().pcb().zones[0].pad_connection, crate::pcb::zone::ZoneConnection::Inherited);
    assert_eq!(engine.design().render(super::design::DocId::Board), thermal);
}

#[test]
fn the_vertex_list_of_a_zone_is_edited_whole_and_the_zone_loses_its_fill() {
    let mut engine = board("corner-vertices", &zone());
    let listed = engine.query("board_item.vertices", &json!({ "id": ZONE })).unwrap();
    assert_eq!(listed["vertices"], json!([[0, 0], [10_000_000, 0], [10_000_000, 10_000_000], [0, 10_000_000]]));
    engine.apply_batch(&[call("board_item.set_vertices", json!({ "id": ZONE, "vertices": [[0, 0], [12_000_000, 0], [10_000_000, 10_000_000], [0, 10_000_000]] }))]).unwrap();
    assert_eq!(corners(&engine), vec![mm(0, 0), mm(12, 0), mm(10, 10), mm(0, 10)]);
    assert!(engine.apply_batch(&[call("board_item.set_vertices", json!({ "id": ZONE, "vertices": [[0, 0], [1, 1]] }))]).is_err(), "the list needs one point for each corner");
    engine.undo().unwrap();
    assert_eq!(corners(&engine), vec![mm(0, 0), mm(10, 0), mm(10, 10), mm(0, 10)]);
}

fn dimension(engine: &Engine) -> crate::pcb::dimension::Dimension {
    match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Dimension(dimension) => (**dimension).clone(),
        other => panic!("not a dimension: {other:?}"),
    }
}

fn drag(engine: &mut Engine, point: i64, to: [i64; 2]) {
    let id = engine.design().pcb().drawings.last().unwrap().uuid().to_string();
    engine.apply_batch(&[call("board_item.move_point", json!({ "id": id, "point": point, "to": to }))]).unwrap();
}

fn handles(engine: &Engine) -> Vec<V2> {
    let id = engine.design().pcb().drawings.last().unwrap().uuid().to_string();
    let listed = engine.query("board_item.edit_points", &json!({ "id": id })).unwrap();
    listed["points"].as_array().unwrap().iter().map(|point| V2::new(point[0].as_i64().unwrap() as i32, point[1].as_i64().unwrap() as i32)).collect()
}

#[test]
fn the_crossbar_handle_of_an_aligned_dimension_moves_along_its_feature_line_and_sets_the_height() {
    use crate::pcb::dimension::DimensionKind;
    let mut engine = board("point-dim-aligned", "");
    engine.apply_batch(&[call("board.add_dimension_aligned", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [10_000_000, 0], "height": 2_000_000 }))]).unwrap();
    let listed = handles(&engine);
    assert_eq!((listed.len(), listed[0], listed[1], listed[3], listed[4]), (5, mm(0, 0), mm(10, 0), mm(0, 2), mm(10, 2)));
    drag(&mut engine, 3, [3_000_000, 6_000_000]);
    let moved = dimension(&engine);
    assert!(matches!(moved.kind, DimensionKind::Aligned { height, .. } if height == 6_000_000), "{:?}", moved.kind);
    assert_eq!(moved.crossbar().unwrap(), (mm(0, 6), mm(10, 6)), "the crossbar stays parallel and the cursor only sets its distance");
    drag(&mut engine, 1, [12_000_000, 0]);
    let longer = dimension(&engine);
    assert_eq!(longer.end, mm(12, 0));
    assert!(longer.text.base.text.contains("12"), "{}", longer.text.base.text);
    drag(&mut engine, 2, [4_000_000, 9_000_000]);
    let manual = dimension(&engine);
    assert_eq!(manual.text.base.pos, mm(4, 9), "a dragged text stays where it is put");
    engine.undo().unwrap();
    assert_ne!(dimension(&engine).text.base.pos, mm(4, 9));
}

fn zone_with_an_arc_side() -> String {
    format!(
        "(zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"{ZONE}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) \
         (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) \
         (polygon (pts (xy 0 0) (xy 10 0) (arc (start 10 0) (mid 15 5) (end 10 10)) (xy 0 10))))"
    )
}

fn arc_count(engine: &Engine) -> usize {
    engine.design().pcb().zones[0].outline[0].arcs.len()
}

#[test]
fn a_corner_edit_of_an_outline_with_an_arc_keeps_the_arc_unless_it_moves_a_point_of_the_arc() {
    let mut engine = board("corner-vertices-arc", &zone_with_an_arc_side());
    assert_eq!(arc_count(&engine), 1, "the zone has one arc");
    let listed = engine.query("board_item.vertices", &json!({ "id": ZONE })).unwrap();
    let vertices: Vec<[i64; 2]> = serde_json::from_value(listed["vertices"].clone()).unwrap();
    assert!(vertices.len() > 4, "the pane lists the points that the arc is cut into: {}", vertices.len());
    let mut moved = vertices.clone();
    moved[0] = [-2_000_000, 0];
    engine.apply_batch(&[call("board_item.set_vertices", json!({ "id": ZONE, "vertices": moved }))]).unwrap();
    assert_eq!(arc_count(&engine), 1, "a corner that is no point of the arc leaves the arc as it is");
    assert_eq!(corners(&engine)[0], V2::new(-2_000_000, 0));
    let mut moved = vertices.clone();
    moved[3] = [moved[3][0] + 100_000, moved[3][1] + 100_000];
    engine.apply_batch(&[call("board_item.set_vertices", json!({ "id": ZONE, "vertices": moved }))]).unwrap();
    assert_eq!(arc_count(&engine), 0, "a point of the arc that moves turns the arc into corners, as SHAPE_LINE_CHAIN::SetPoint does");
}
