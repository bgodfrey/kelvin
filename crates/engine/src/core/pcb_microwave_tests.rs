use serde_json::json;

use crate::geom::V2;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::padstack::PadShape;

use super::pcb_tests::{board, call};
use super::Engine;

const AT: [i64; 2] = [10_000_000, 10_000_000];

fn added(engine: &mut Engine, command: &str, args: serde_json::Value) -> Footprint {
    engine.apply_batch(&[call(command, args)]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
    crate::pcb::footprint::Footprint::clone(engine.design().pcb().footprints.last().expect("the command adds a footprint"))
}

fn refused(engine: &mut Engine, command: &str, args: serde_json::Value) -> String {
    format!("{:?}", engine.apply_batch(&[call(command, args)]).expect_err(command))
}

fn size(pad: &crate::pcb::pad::Pad) -> V2 {
    pad.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size
}

#[test]
fn a_gap_is_two_square_pads_with_the_gap_between_them_centred_on_the_point_and_one_undo_removes_it() {
    let mut engine = board("microwave-gap", "");
    let footprint = added(&mut engine, "board.add_microwave_gap", json!({ "at": AT, "size": 300_000 }));
    assert_eq!(footprint.fpid.item, "muwave_gap");
    assert_eq!(footprint.value(), "muwave_gap");
    assert_eq!(footprint.pads.len(), 2);
    assert_eq!((footprint.pads[0].pos, footprint.pads[1].pos), (V2::new(9_750_000, 10_000_000), V2::new(10_250_000, 10_000_000)));
    assert_eq!(size(&footprint.pads[0]), V2::new(200_000, 200_000), "the pads take the width of the default net class");
    let (left, right) = (footprint.pads[0].pos.x + 100_000, footprint.pads[1].pos.x - 100_000);
    assert_eq!(right - left, 300_000, "the edges of the pads are the size of the gap apart");
    assert_eq!(footprint.pads.iter().map(|pad| pad.number.as_str()).collect::<Vec<_>>(), ["1", "2"]);
    assert_eq!(footprint.attributes & (crate::pcb::footprint::FP_EXCLUDE_FROM_POS_FILES | crate::pcb::footprint::FP_EXCLUDE_FROM_BOM), 12);
    let before = engine.design().pcb().footprints.len();
    engine.undo().unwrap();
    assert_eq!(engine.design().pcb().footprints.len(), before - 1);
}

#[test]
fn a_stub_is_a_square_pad_and_a_pad_of_the_stub_size_that_touches_it() {
    let mut engine = board("microwave-stub", "");
    let footprint = added(&mut engine, "board.add_microwave_stub", json!({ "at": AT, "size": 500_000, "track_width": 200_000 }));
    assert_eq!(footprint.fpid.item, "muwave_stub");
    assert_eq!(size(&footprint.pads[1]), V2::new(200_000, 500_000));
    assert_eq!((footprint.pads[0].pos, footprint.pads[1].pos), (V2::new(10_000_000, 10_000_000), V2::new(10_000_000, 9_650_000)));
    assert_eq!(footprint.pads[1].pos.y + 250_000, footprint.pads[0].pos.y - 100_000, "the stub ends on the edge of the first pad");
}

#[test]
fn an_arc_stub_is_one_custom_pad_with_a_fan_of_points_on_the_radius_and_the_angle_is_clamped() {
    let mut engine = board("microwave-arc", "");
    let footprint = added(&mut engine, "board.add_microwave_stub_arc", json!({ "at": AT, "radius": 1_000_000, "angle": 90.0 }));
    assert_eq!(footprint.fpid.item, "muwave_arcstub");
    assert_eq!(footprint.pads.len(), 1);
    let layer = footprint.pads[0].padstack.copper_layer(crate::pcb::layer::F_CU);
    assert_eq!((layer.shape.shape, layer.shape.anchor_shape), (PadShape::Custom, PadShape::Rectangle));
    let outline = &layer.custom_shapes[0].shape.base.poly[0][0].points;
    assert_eq!(outline.len(), 21, "90 degrees in steps of 5 give 19 arc points between the apex and the closing point");
    assert_eq!((outline[0], outline[20]), (V2::ZERO, V2::ZERO));
    assert!(outline[1..20].iter().all(|point| ((f64::from(point.x)).hypot(f64::from(point.y)) - 1_000_000.0).abs() <= 1.0));
    assert!((outline[1].x + outline[19].x).abs() <= 1 && outline[1].y == outline[19].y, "the fan is symmetric about the axis");
    assert!(outline[1].x > 0 && outline[19].x < 0 && outline[1].y < 0, "the fan starts at minus half the angle, which RotatePoint turns to the right of the axis");

    let wide = added(&mut engine, "board.add_microwave_stub_arc", json!({ "at": AT, "radius": 1_000_000, "angle": -400.0 }));
    let wide = &wide.pads[0].padstack.copper_layer(crate::pcb::layer::F_CU).custom_shapes[0].shape.base.poly[0][0].points;
    assert_eq!(wide.len(), 180 / 5 + 3 + 1 - 1, "a negative angle is taken as its absolute value and an angle over 180 as 180");
}

const SHAPE_FILE: &str = "# a shape\nUnit=MM\nXScale=10\nYScale=2\n\n$COORD\n0 0.5\n0.5 1\n1 0.5\n$ENDCOORD\n";

fn shape_file(name: &str, text: &str) -> std::path::PathBuf {
    let path = crate::test_ref::scratch(&format!("microwave-{name}")).join(format!("microwave-{name}.txt"));
    std::fs::write(&path, text).unwrap();
    path
}

fn polygon_points(footprint: &Footprint) -> Vec<V2> {
    let Some(Drawing::Shape(shape)) = footprint.drawings.last() else { panic!("the footprint has a shape") };
    shape.base.poly[0][0].points.clone()
}

#[test]
fn a_function_shape_reads_the_scales_and_points_of_the_file_and_places_the_pads_at_both_ends() {
    let file = shape_file("normal", SHAPE_FILE);
    let mut engine = board("microwave-polygon", "");
    let at = [0, 0];
    let normal = added(&mut engine, "board.add_microwave_polygon", json!({ "at": at, "file": file.to_string_lossy() }));
    assert_eq!(normal.fpid.item, "muwave_polygon");
    assert_eq!((normal.pads[0].pos.x, normal.pads[1].pos.x), (-5_000_000, 5_000_000), "the anchor is the middle of the length");
    let points = polygon_points(&normal);
    assert_eq!(points, [V2::new(-5_000_000, 0), V2::new(-5_000_000, -1_000_000), V2::new(0, -2_000_000), V2::new(5_000_000, -1_000_000), V2::new(5_000_000, 0)]);

    let symmetrical = added(&mut engine, "board.add_microwave_polygon", json!({ "at": at, "file": file.to_string_lossy(), "shape": "symmetrical" }));
    let both = polygon_points(&symmetrical);
    assert_eq!(both.len(), 9, "the mirror of the last point is the last point and is not added twice");
    assert_eq!(both[5], V2::new(5_000_000, 1_000_000), "the second half is the first one mirrored about the axis");
    assert_eq!(both[8], V2::new(-5_000_000, 0));

    let mirrored = added(&mut engine, "board.add_microwave_polygon", json!({ "at": at, "file": file.to_string_lossy(), "shape": "mirrored" }));
    assert_eq!(polygon_points(&mirrored)[2], V2::new(0, 2_000_000));

    assert!(refused(&mut engine, "board.add_microwave_polygon", json!({ "at": at, "file": "no-such-shape.txt" })).contains("File not found"));
    let empty = shape_file("empty", "Unit=MM\nXScale=1\nYScale=1\n");
    assert!(refused(&mut engine, "board.add_microwave_polygon", json!({ "at": at, "file": empty.to_string_lossy() })).contains("Shape has no points."));
    let flat = shape_file("flat", "Unit=MM\nXScale=0\nYScale=1\n$COORD\n0 0\n$ENDCOORD\n");
    assert!(refused(&mut engine, "board.add_microwave_polygon", json!({ "at": at, "file": flat.to_string_lossy() })).contains("Shape has a null size."), "a scale of zero is a null size");
    for path in [file, empty, flat] {
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn an_inductor_is_an_s_shaped_coil_of_the_requested_length_between_two_pads_and_bad_lengths_are_refused() {
    let mut engine = board("microwave-inductor", "");
    let (start, end) = ([0, 0], [0, 10_000_000]);
    let footprint = added(&mut engine, "board.add_microwave_inductor", json!({ "start": start, "end": end, "length": 17_000_000, "name": "L1" }));
    assert_eq!((footprint.fpid.library.as_str(), footprint.fpid.item.as_str()), ("", "mw_inductor"));
    assert_eq!(footprint.value(), "L1");
    assert_eq!((footprint.pads[0].number.as_str(), footprint.pads[0].pos), ("1", V2::new(0, 10_000_000)));
    assert_eq!((footprint.pads[1].number.as_str(), footprint.pads[1].pos), ("2", V2::ZERO));
    assert_eq!(footprint.pads[0].padstack.copper_layer(crate::pcb::layer::F_CU).shape.shape, PadShape::Circle);
    let segments: Vec<(V2, V2)> = footprint
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) => Some((shape.base.start, shape.base.end)),
            _ => None,
        })
        .collect();
    assert_eq!(segments[0].0, V2::ZERO, "the track starts on the first pad");
    assert_eq!(segments.last().unwrap().1, V2::new(0, 10_000_000), "and ends on the second");
    assert!(segments.windows(2).all(|pair| pair[0].1 == pair[1].0), "the segments form one path");
    let length: f64 = segments.iter().map(|(from, to)| f64::from(to.x - from.x).hypot(f64::from(to.y - from.y))).sum();
    assert!((length - 17_000_000.0).abs() < 600_000.0, "the path is about the requested length, {length}");

    assert!(refused(&mut engine, "board.add_microwave_inductor", json!({ "start": start, "end": end, "length": 9_000_000 })).contains("Requested length < minimum length"));
    assert!(refused(&mut engine, "board.add_microwave_inductor", json!({ "start": start, "end": end, "length": 900_000_000 })).contains("Requested length too large"));
    assert!(refused(&mut engine, "board.add_microwave_inductor", json!({ "start": start, "end": end, "length": 17_000_000, "name": "" })).contains("component value is empty"));
}

#[test]
fn an_inductor_whose_pads_cannot_hold_any_coil_is_refused_where_kicad_loops_until_its_counter_overflows() {
    let mut engine = board("microwave-inductor-degenerate", "");
    assert!(refused(&mut engine, "board.add_microwave_inductor", json!({ "start": [0, 0], "end": [0, 0], "length": 1_000_000, "name": "L1" })).contains("start and end are the same point"));
    assert!(refused(&mut engine, "board.add_microwave_inductor", json!({ "start": [0, 0], "end": [0, 1], "length": 1_000_000, "name": "L1" })).contains("Requested length too large"));
}
