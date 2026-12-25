use serde_json::json;

use crate::geom::V2;
use crate::pcb::item::Drawing;

use super::Engine;
use super::pcb_tests::{board, call, footprint, line, line_id};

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
fn add_corner_splits_the_nearest_side() {
    let mut engine = board("corner-add", &zone());
    engine.apply_batch(&[call("board_item.add_corner", json!({ "id": ZONE, "at": [5_000_000, -1_000_000] }))]).unwrap();
    assert_eq!(corners(&engine), vec![mm(0, 0), mm(5, 0), mm(10, 0), mm(10, 10), mm(0, 10)]);
    engine.apply_batch(&[call("board_item.add_corner", json!({ "id": ZONE, "at": [-1_000_000, 4_000_000] }))]).unwrap();
    assert_eq!(corners(&engine)[0], mm(0, 4));
    engine.apply_batch(&[call("board_item.add_corner", json!({ "id": ZONE, "at": [20_000_000, 10_000_000] }))]).unwrap();
    assert_eq!(corners(&engine)[4], mm(10, 5));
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
fn chamfer_corner_sets_back_a_quarter_of_the_sides() {
    let mut engine = board("corner-chamfer", &zone());
    engine.apply_batch(&[call("board_item.chamfer_corner", json!({ "id": ZONE, "at": [-1_000_000, -1_000_000] }))]).unwrap();
    assert_eq!(corners(&engine), vec![V2::new(0, 2_500_000), V2::new(2_500_000, 0), mm(10, 0), mm(10, 10), mm(0, 10)]);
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

const SHAPE: &str = "dddddddd-0000-4000-8000-000000000050";

fn graphic(text: &str) -> String {
    format!("{text} (stroke (width 0.2) (type solid)) (layer \"F.SilkS\") (uuid \"{SHAPE}\"))")
}

fn shape(engine: &Engine) -> crate::pcb::shape::EdaShape {
    match &engine.design().pcb().drawings[0] {
        Drawing::Shape(shape) => shape.base.clone(),
        _ => panic!("a graphic shape"),
    }
}

fn move_point(engine: &mut Engine, handle: serde_json::Value) {
    let mut args = json!({ "id": SHAPE });
    args.as_object_mut().unwrap().extend(handle.as_object().unwrap().clone());
    engine.apply_batch(&[call("board_item.move_point", args)]).unwrap();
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
fn a_zone_side_moves_both_its_corners_and_unfills_the_zone() {
    let mut engine = board("point-zone", &zone());
    engine.apply_batch(&[call("board_item.move_point", json!({ "id": ZONE, "line": 0, "to": [5_000_000, -2_000_000] }))]).unwrap();
    assert_eq!(corners(&engine), vec![mm(0, -2), mm(10, -2), mm(10, 10), mm(0, 10)]);
    assert!(!engine.design().pcb().zones[0].is_filled);
    engine.apply_batch(&[call("board_item.move_point", json!({ "id": ZONE, "point": 2, "to": [12_000_000, 12_000_000] }))]).unwrap();
    assert_eq!(corners(&engine)[2], mm(12, 12));
}

#[test]
fn a_rectangle_corner_stays_a_mil_inside_the_opposite_corner() {
    let mut engine = board("point-rect", &graphic("(gr_rect (start 0 0) (end 10 10) (fill no)"));
    let points = engine.query("board_item.edit_points", &json!({ "id": SHAPE })).unwrap();
    assert_eq!(points["points"].as_array().unwrap().len(), 6);
    assert_eq!(points["lines"][0]["center"], json!([5_000_000, 0]));

    move_point(&mut engine, json!({ "point": 2, "to": [4_000_000, 3_000_000] }));
    assert_eq!((shape(&engine).start, shape(&engine).end), (mm(0, 0), mm(4, 3)));
    move_point(&mut engine, json!({ "point": 0, "to": [20_000_000, 20_000_000] }));
    assert_eq!(shape(&engine).start, V2::new(4_000_000 - 25_400, 3_000_000 - 25_400));
    move_point(&mut engine, json!({ "line": 0, "to": [9_000_000, -5_000_000] }));
    assert_eq!((shape(&engine).start, shape(&engine).end), (V2::new(4_000_000 - 25_400, -5_000_000), mm(4, 3)));
}

#[test]
fn an_arc_keeps_its_centre_or_moves_whole_in_the_default_mode() {
    let mut engine = board("point-arc", &graphic("(gr_arc (start 10 0) (mid 0 10) (end -10 0)"));
    move_point(&mut engine, json!({ "point": 0, "to": [20_000_000, 0] }));
    let arc = shape(&engine);
    assert_eq!((arc.start, arc.end, arc.arc_center), (mm(20, 0), mm(-20, 0), mm(0, 0)));
    move_point(&mut engine, json!({ "point": 3, "to": [1_000_000, 1_000_000] }));
    let arc = shape(&engine);
    assert_eq!(arc.arc_center, mm(1, 1));
    let mut ends = [arc.start, arc.end];
    ends.sort();
    assert_eq!(ends, [mm(-19, 1), mm(21, 1)]);
    assert!(engine.apply_batch(&[call("board_item.move_point", json!({ "id": SHAPE, "line": 0, "to": [0, 0] }))]).is_err(), "an indicator side does not move");
}

const HALF_CIRCLE: &str = "(gr_arc (start 10 0) (mid 0 10) (end -10 0)";

fn near(a: V2, b: V2) -> bool {
    (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2
}

#[test]
fn the_keep_centre_mode_moves_an_endpoint_to_the_cursor_and_the_other_end_follows_the_radius() {
    let mut engine = board("arc-keep-center", &graphic(HALF_CIRCLE));
    move_point(&mut engine, json!({ "point": 0, "to": [0, -30_000_000], "arc_mode": "keep_center_adjust_angle_radius" }));
    let arc = shape(&engine);
    assert_eq!(arc.arc_center, mm(0, 0), "the centre stays");
    assert!(near(arc.start, mm(0, -30)), "the endpoint goes to the cursor: {:?}", arc.start);
    let radius = |p: V2| f64::from(p.x).hypot(f64::from(p.y));
    assert!((radius(arc.end) - 30_000_000.0).abs() < 4.0, "the other end takes the new radius: {:?}", arc.end);
}

#[test]
fn the_keep_radius_mode_slides_an_endpoint_along_the_circle_towards_the_cursor() {
    let mut engine = board("arc-keep-radius", &graphic(HALF_CIRCLE));
    move_point(&mut engine, json!({ "point": 0, "to": [0, -30_000_000], "arc_mode": "keep_center_ends_adjust_angle" }));
    let arc = shape(&engine);
    assert_eq!(arc.arc_center, mm(0, 0), "the centre stays");
    assert!(near(arc.start, mm(0, -10)), "the endpoint stays on the circle in the direction of the cursor: {:?}", arc.start);
    assert!(near(arc.end, mm(-10, 0)), "the other end stays: {:?}", arc.end);
}

#[test]
fn the_keep_endpoints_mode_moves_the_centre_along_the_bisector_and_keeps_both_ends() {
    let mut engine = board("arc-keep-endpoints", &graphic(HALF_CIRCLE));
    move_point(&mut engine, json!({ "point": 3, "to": [4_000_000, 5_000_000], "arc_mode": "keep_endpoints_or_start_direction" }));
    let arc = shape(&engine);
    let mut ends = [arc.start, arc.end];
    ends.sort();
    assert_eq!(ends, [mm(-10, 0), mm(10, 0)], "both ends stay");
    assert_eq!(arc.arc_center.x, 0, "the centre stays on the bisector of the ends");
    assert_ne!(arc.arc_center, mm(0, 0), "and follows the cursor along it");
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

fn text_box(angle: i32) -> String {
    format!(
        "(gr_text_box \"Note\" (start 0 0) (end 10 5) (angle {angle}) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))) \
         (stroke (width 0.2) (type solid)) (uuid \"{SHAPE}\"))"
    )
}

fn drawn_text_box(engine: &Engine) -> crate::pcb::textbox::TextBox {
    match &engine.design().pcb().drawings[0] {
        Drawing::TextBox(text_box) => (**text_box).clone(),
        _ => panic!("a text box"),
    }
}

#[test]
fn a_text_box_has_the_rectangle_handles_and_its_corner_stops_at_the_height_of_its_text() {
    let mut engine = board("point-text-box", &text_box(0));
    let points = engine.query("board_item.edit_points", &json!({ "id": SHAPE })).unwrap();
    assert_eq!(points["points"].as_array().unwrap().len(), 6);
    move_point(&mut engine, json!({ "point": 2, "to": [4_000_000, 6_000_000] }));
    let moved = drawn_text_box(&engine);
    assert_eq!((moved.shape.start, moved.shape.end), (mm(0, 0), mm(4, 6)));
    move_point(&mut engine, json!({ "point": 2, "to": [2_000_000, 100_000] }));
    let pinned = drawn_text_box(&engine);
    let min = crate::pcb::item_bbox::textbox_min_size(engine.design().pcb(), None, &pinned);
    assert!(min.y > 1_000_000 && min.y < 6_000_000 && min.x == 0, "the text and its margins need a height: {min:?}");
    assert_eq!(pinned.shape.end, V2::new(2_000_000, min.y), "the corner stops where the text still fits");
    move_point(&mut engine, json!({ "point": 4, "to": [3_000_000, 5_000_000] }));
    let centred = drawn_text_box(&engine);
    assert_eq!(centred.shape.start - pinned.shape.start, centred.text.pos - pinned.text.pos, "the text goes with the box");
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

#[test]
fn the_crossbar_handle_of_an_orthogonal_dimension_turns_it_when_the_cursor_leaves_the_box_of_its_points() {
    use crate::pcb::dimension::DimensionKind;
    let mut engine = board("point-dim-orthogonal", "");
    engine.apply_batch(&[call("board.add_dimension_orthogonal", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [3_000_000, 4_000_000], "height": 1_000_000, "vertical": true }))]).unwrap();
    drag(&mut engine, 3, [-2_000_000, 2_000_000]);
    assert!(matches!(dimension(&engine).kind, DimensionKind::Orthogonal { height, vertical: true, .. } if height == -2_000_000), "{:?}", dimension(&engine).kind);
    drag(&mut engine, 3, [1_500_000, -3_000_000]);
    assert!(matches!(dimension(&engine).kind, DimensionKind::Orthogonal { height, vertical: false, .. } if height == -3_000_000), "{:?}", dimension(&engine).kind);
}

#[test]
fn the_handles_of_a_radial_a_leader_and_a_center_dimension_keep_their_text_and_directions() {
    use crate::pcb::dimension::DimensionKind;
    let mut engine = board("point-dim-other", "");
    engine.apply_batch(&[call("board.add_dimension_radial", json!({ "layer": "Cmts.User", "center": [0, 0], "end": [3_000_000, 0] }))]).unwrap();
    assert_eq!(handles(&engine).len(), 4);
    let before = dimension(&engine);
    drag(&mut engine, 3, [20_000_000, 5_000_000]);
    let after = dimension(&engine);
    assert!(matches!(after.kind, DimensionKind::Radial { leader_length } if leader_length == 17_000_000), "{:?}", after.kind);
    assert_eq!(after.text.base.pos - before.text.base.pos, V2::new(17_000_000 - 3_810_000, 0), "the text follows the knee");

    engine.apply_batch(&[call("board.add_dimension_leader", json!({ "layer": "Cmts.User", "start": [5_000_000, 0], "end": [0, 2_000_000] }))]).unwrap();
    assert_eq!(handles(&engine).len(), 3);
    let leader = dimension(&engine);
    drag(&mut engine, 1, [1_000_000, 3_000_000]);
    let moved = dimension(&engine);
    assert_eq!((moved.end, moved.text.base.pos - leader.text.base.pos), (mm(1, 3), mm(1, 1)), "the text goes with the end of the leader");

    engine.apply_batch(&[call("board.add_dimension_center", json!({ "layer": "Cmts.User", "center": [0, 0], "end": [5_000_000, 0] }))]).unwrap();
    assert_eq!(handles(&engine).len(), 2);
    drag(&mut engine, 1, [5_000_000, 1_000_000]);
    assert_eq!(dimension(&engine).end, mm(5, 0), "the end stays on a 45 degree line from the center");
}

fn last_barcode(engine: &Engine) -> crate::pcb::barcode::Barcode {
    match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Barcode(barcode) => barcode.clone(),
        other => panic!("not a barcode: {other:?}"),
    }
}

#[test]
fn the_corners_of_a_barcode_resize_it_and_a_square_code_stays_square_while_a_turned_one_keeps_its_axes() {
    let mut engine = board("point-barcode", "");
    engine.apply_batch(&[call("board.add_barcode", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "AB" }))]).unwrap();
    assert_eq!(handles(&engine), vec![mm(-20, -20), mm(20, -20), mm(20, 20), mm(-20, 20), mm(0, 0), V2::new(20_000_000, -20_000_000)]);
    drag(&mut engine, 2, [30_000_000, 25_000_000]);
    let square = last_barcode(&engine);
    assert_eq!(square.width, square.height, "a QR code stays square");
    assert_eq!(square.pos - mm(-20, -20), V2::new(square.width / 2, square.height / 2), "the top left corner stays");

    engine.apply_batch(&[call("board.add_barcode", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "ABC", "kind": "code_39", "width": 40_000_000, "height": 20_000_000 }))]).unwrap();
    let id = last_barcode(&engine).uuid.to_string();
    engine.apply_batch(&[call("board.edit_barcode", json!({ "id": id, "orientation": 90 }))]).unwrap();
    assert_eq!(handles(&engine)[..4], [mm(-10, -20), mm(10, -20), mm(10, 20), mm(-10, 20)], "a turned barcode shows the box it is drawn in");
    drag(&mut engine, 2, [15_000_000, 25_000_000]);
    let turned = last_barcode(&engine);
    assert_eq!((turned.width, turned.height, turned.pos), (45_000_000, 25_000_000, V2::new(2_500_000, 2_500_000)));
    engine.apply_batch(&[call("board.edit_barcode", json!({ "id": id, "orientation": 30 }))]).unwrap();
    let listed = engine.query("board_item.edit_points", &json!({ "id": id }));
    assert!(listed.is_err(), "a barcode that is not turned by a multiple of 90 degrees has no handles");
}

#[test]
fn the_corners_of_a_reference_image_scale_it_about_its_origin_and_the_origin_handle_moves_it() {
    let mut engine = board("point-reference-image", &footprint(""));
    let dir = engine.design().dir.clone();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ref.png"), super::pcb_image_tests::png_header(40, 20)).unwrap();
    engine.apply_batch(&[call("board.add_reference_image", json!({ "layer": "F.SilkS", "at": [0, 0], "file": "ref.png" }))]).unwrap();
    let image = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
        Drawing::ReferenceImage(image) => image.clone(),
        other => panic!("not a reference image: {other:?}"),
    };
    let listed = handles(&engine);
    assert_eq!((listed.len(), listed[4]), (5, V2::ZERO));
    let corner = listed[2];
    drag(&mut engine, 2, [corner.x as i64 * 2, corner.y as i64 * 2]);
    let doubled = image(&engine);
    assert!((doubled.scale - 2.0).abs() < 1e-3, "{}", doubled.scale);
    assert_eq!(doubled.pos, V2::ZERO);
    drag(&mut engine, 4, [1_000_000, 500_000]);
    let moved = image(&engine);
    assert_eq!((moved.transform_origin_offset, moved.pos), (V2::new(1_000_000, 500_000), V2::ZERO));
    let top_left = handles(&engine)[0];
    drag(&mut engine, 0, [top_left.x as i64 * -9, top_left.y as i64 * -9]);
    let clamped = image(&engine);
    assert!(clamped.scale < doubled.scale, "a corner dragged across the origin shrinks the image to its minimum: {}", clamped.scale);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_edge_handles_of_a_table_cell_set_the_width_of_its_column_and_the_height_of_its_row_and_undo_in_one_step() {
    let mut engine = board("point-table-cell", "");
    engine.apply_batch(&[call("board.add_table", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [60_000_000, 12_000_000] }))]).unwrap();
    let table = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Table(table) => table.clone(),
        other => panic!("not a table: {other:?}"),
    };
    let before = table(&engine);
    let cell = before.cells[5].textbox.uuid.to_string();
    let listed = engine.query("board_item.edit_points", &json!({ "id": cell })).unwrap();
    let end = before.cells[5].textbox.shape.end;
    let start = before.cells[5].textbox.shape.start;
    assert_eq!(listed["points"], json!([[end.x, (start.y + end.y) / 2], [(start.x + end.x) / 2, end.y]]));
    engine.apply_batch(&[call("board_item.move_point", json!({ "id": cell, "point": 0, "to": [end.x + 2_000_000, (start.y + end.y) / 2] }))]).unwrap();
    let wider = table(&engine);
    assert_eq!(wider.col_width(1), before.col_width(1) + 2_000_000);
    assert_eq!(wider.row_height(1), before.row_height(1));
    assert_eq!(wider.cells[6].textbox.shape.start.x, before.cells[6].textbox.shape.start.x + 2_000_000);
    assert_eq!(wider.cells[5].textbox.shape.end.x, end.x + 2_000_000);
    let moved = wider.cells[5].textbox.shape.end;
    engine.apply_batch(&[call("board_item.move_point", json!({ "id": cell, "point": 1, "to": [(start.x + moved.x) / 2, moved.y - 1_000_000] }))]).unwrap();
    let shorter = table(&engine);
    assert_eq!(shorter.row_height(1), before.row_height(1) - 1_000_000);
    assert_eq!(shorter.cells[9].textbox.shape.start.y, before.cells[9].textbox.shape.start.y - 1_000_000);
    engine.undo().unwrap();
    assert_eq!(table(&engine), wider);
    engine.undo().unwrap();
    assert_eq!(table(&engine), before);
}

#[test]
fn the_handles_of_a_group_of_shapes_move_it_by_its_centre_and_scale_its_shapes_and_widths_about_the_centre() {
    use crate::pcb::shape::ShapeType;
    let mut engine = board("point-group", &format!("{}\n{}", line(1, 0.0, 10.0, 0.0), line(2, 0.0, 10.0, 10.0)));
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    let group = engine.design().pcb().groups.last().unwrap().uuid.to_string();
    let lines = |engine: &Engine| -> Vec<(V2, V2, i32)> {
        engine
            .design()
            .pcb()
            .drawings
            .iter()
            .filter_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.base.shape == ShapeType::Segment => Some((shape.base.start, shape.base.end, shape.base.stroke.width)),
                _ => None,
            })
            .collect()
    };
    let listed = engine.query("board_item.edit_points", &json!({ "id": group })).unwrap();
    let points: Vec<V2> = listed["points"].as_array().unwrap().iter().map(|point| V2::new(point[0].as_i64().unwrap() as i32, point[1].as_i64().unwrap() as i32)).collect();
    assert_eq!((points.len(), listed["lines"].as_array().unwrap().len()), (5, 4));
    assert!(listed["lines"].as_array().unwrap().iter().all(|line| line["center"].is_null()), "the sides only indicate");
    let (top_left, bot_right, centre) = (points[0], points[2], points[4]);
    assert_eq!((top_left, bot_right), (V2::new(-100_000, -100_000), V2::new(10_100_000, 10_100_000)));
    let original = lines(&engine);
    let drag = |engine: &mut Engine, point: i64, to: V2| {
        engine.apply_batch(&[call("board_item.move_point", json!({ "id": group, "point": point, "to": [to.x, to.y] }))]).unwrap();
    };
    drag(&mut engine, 4, V2::new(centre.x + 5_000_000, centre.y));
    let moved = lines(&engine);
    assert!(moved.iter().zip(&original).all(|(now, before)| now.0 == before.0 + V2::new(5_000_000, 0) && now.1 == before.1 + V2::new(5_000_000, 0) && now.2 == before.2));
    engine.undo().unwrap();
    drag(&mut engine, 2, V2::new(bot_right.x + 10_200_000, bot_right.y + 10_200_000));
    let scaled = lines(&engine);
    for (now, before) in scaled.iter().zip(&original) {
        let about = |p: V2| V2::new(centre.x + (p.x - centre.x) * 2, centre.y + (p.y - centre.y) * 2);
        assert_eq!((now.0, now.1, now.2), (about(before.0), about(before.1), before.2 * 2));
    }
    drag(&mut engine, 0, V2::new(centre.x + 9_000_000, centre.y + 9_000_000));
    let floor = lines(&engine);
    assert!(floor.iter().all(|line| line.2 >= 1 && line.2 < original[0].2), "a corner dragged across the centre shrinks the group to the minimum scale");
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(lines(&engine), original);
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

#[test]
fn a_group_keeps_the_unrounded_width_of_its_shapes_from_one_drag_step_to_the_next_as_kicad_does() {
    use crate::pcb::shape::ShapeType;
    let thin = |id: u32, y: f64| {
        format!("(gr_line (start 0 {y}) (end 10 {y}) (stroke (width 0.000003) (type solid)) (layer \"F.SilkS\") (uuid \"{}\"))", line_id(id))
    };
    let mut engine = board("point-group-widths", &format!("{}\n{}", thin(1, 0.0), thin(2, 10.0)));
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    let group = engine.design().pcb().groups.last().unwrap().uuid.to_string();
    let width = |engine: &Engine| -> i32 {
        engine
            .design()
            .pcb()
            .drawings
            .iter()
            .find_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.base.shape == ShapeType::Segment => Some(shape.base.stroke.width),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(width(&engine), 3);
    for _ in 0..3 {
        let listed = engine.query("board_item.edit_points", &json!({ "id": group })).unwrap();
        let at = |index: usize| (listed["points"][index][0].as_f64().unwrap(), listed["points"][index][1].as_f64().unwrap());
        let (top_left, bot_right) = (at(0), at(2));
        let to = [top_left.0 + (bot_right.0 - top_left.0) * 1.2, top_left.1 + (bot_right.1 - top_left.1) * 1.2];
        engine.apply_batch(&[call("board_item.move_point", json!({ "id": group, "point": 2, "to": [to[0].round() as i64, to[1].round() as i64] }))]).unwrap();
    }
    assert_eq!(width(&engine), 5, "3 nm scaled by 1.2 three times is 5.184 nm; rounding at each step would give 6");
    engine.undo().unwrap();
    assert_eq!(width(&engine), 4, "an undo puts the width of the step before it back, and the next drag starts from that width");
}
