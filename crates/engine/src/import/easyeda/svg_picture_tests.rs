use crate::geom::vector2d::V2D;
use crate::sch::common::FillType;
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::SchItem;
use crate::sch::shape::ShapeKind;

use super::svg_picture::{data_url, mirror_horizontally, parse_image_transform, rotate_clockwise, sheet_items, symbol_items};

const RED_SQUARE: &str = r##"<svg width="10mm" height="10mm" viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="#ff0000"/></svg>"##;
const SQUARE_EDGE: i32 = 25_400;

fn square_points(items: &[LibItem]) -> Vec<(i32, i32)> {
    let [LibItem::Shape(shape)] = items else { panic!("one shape expected, got {}", items.len()) };
    assert_eq!(shape.kind, ShapeKind::Poly);
    assert_eq!(shape.fill.kind, FillType::Color);
    assert_eq!((shape.fill.color.r, shape.fill.color.g, shape.fill.color.b), (1.0, 0.0, 0.0));
    assert_eq!(shape.unit, 0);
    shape.points.iter().map(|point| (point.x, point.y)).collect()
}

#[test]
fn svg_symbol_picture_cases() {
    let cases: &[(&str, fn())] = &[
        ("an_svg_picture_of_a_symbol_is_scaled_to_the_size_of_the_picture_and_placed_at_its_offset", || {
    let points = square_points(&symbol_items(RED_SQUARE.as_bytes(), V2D::new(10.0, 10.0), V2D::new(1000.0, 2000.0), false));
    assert_eq!(points.len(), 5);
    assert_eq!(points.first(), points.last());
    assert_eq!(points.iter().map(|point| point.0).min(), Some(1000));
    assert_eq!(points.iter().map(|point| point.0).max(), Some(1000 + SQUARE_EDGE));
    assert_eq!(points.iter().map(|point| point.1).min(), Some(2000));
    assert_eq!(points.iter().map(|point| point.1).max(), Some(2000 + SQUARE_EDGE));
}),
        ("an_upside_down_picture_of_a_symbol_is_mirrored_in_y", || {
    let points = square_points(&symbol_items(RED_SQUARE.as_bytes(), V2D::new(10.0, 10.0), V2D::new(0.0, 0.0), true));
    assert_eq!(points.iter().map(|point| point.1).min(), Some(-SQUARE_EDGE));
    assert_eq!(points.iter().map(|point| point.1).max(), Some(0));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn a_picture_of_a_sheet_turns_clockwise_and_mirrors_about_a_point() {
    let mut items = sheet_items(RED_SQUARE.as_bytes(), V2D::new(10.0, 10.0), V2D::new(0.0, 0.0));
    let [SchItem::Shape(shape)] = items.as_slice() else { panic!("one shape expected") };
    assert_eq!(shape.points.len(), 5);
    let original: Vec<(i32, i32)> = shape.points.iter().map(|point| (point.x, point.y)).collect();
    let mut item = items.remove(0);
    mirror_horizontally(&mut item, 0);
    let SchItem::Shape(mirrored) = &item else { unreachable!() };
    assert_eq!(mirrored.points.iter().map(|point| (point.x, point.y)).collect::<Vec<_>>(), original.iter().map(|&(x, y)| (-x, y)).collect::<Vec<_>>());
    mirror_horizontally(&mut item, 0);
    rotate_clockwise(&mut item, crate::geom::V2::new(0, 0));
    let SchItem::Shape(turned) = &item else { unreachable!() };
    let turned: Vec<(i32, i32)> = turned.points.iter().map(|point| (point.x, point.y)).collect();
    assert_eq!(turned, original.iter().map(|&(x, y)| (-y, x)).collect::<Vec<_>>());
}

#[test]
fn an_image_transform_lists_its_commands_from_the_last_to_the_first() {
    let commands = parse_image_transform("translate(10, 20) rotate(90,5,6) SCALE(-1,1)");
    assert_eq!(
        commands,
        vec![("scale".to_string(), vec![-1.0, 1.0]), ("rotate".to_string(), vec![90.0, 5.0, 6.0]), ("translate".to_string(), vec![10.0, 20.0])]
    );
    assert!(parse_image_transform("").is_empty());
}

#[test]
fn a_data_url_gives_the_mime_type_and_the_data_only_for_the_data_scheme() {
    assert_eq!(data_url("data:image/svg+xml;base64,AAAA"), ("image/svg+xml".to_string(), "AAAA".to_string()));
    assert_eq!(data_url("blob:abc"), (String::new(), String::new()));
    assert_eq!(data_url("no scheme"), (String::new(), String::new()));
}
