// Port of KiCad 10.0.8 eeschema/lib_symbol.cpp (LIB_SYMBOL::Compare with COMPARE_FLAGS::ERC and a reporter) with the
// item descriptions of SCH_SHAPE, SCH_PIN and SCH_FIELD that its messages carry. The compare of the ERC test
// (EQUALITY and ERC, no reporter) is `mismatch::matches`.

use std::cmp::Ordering;

use crate::font::bezier;
use crate::font::strings::unescape_string;
use crate::sch::field::Field;
use crate::sch::lib_symbol::{LibSymbol, Pin};
use crate::sch::shape::{Shape, ShapeKind};

use super::describe::{ellipsize_menu_text, pin_shape_text, pin_type_text, Units};
use super::mismatch::{get_pin, matching_field, pins, shape_cmp, shape_set};

const ARC_LOW_DEF_IU: i32 = 200;

fn shape_description(shape: &Shape) -> String {
    let mm = |iu: i32| Units::Mm.message_text(f64::from(iu));
    match shape.kind {
        ShapeKind::Arc => format!("Arc, radius {}", mm(shape.radius())),
        ShapeKind::Circle => format!("Circle, radius {}", mm(shape.radius())),
        ShapeKind::Rectangle => format!("Rectangle, width {} height {}", mm((shape.start.x - shape.end.x).abs()), mm((shape.start.y - shape.end.y).abs())),
        ShapeKind::Poly => format!("Polyline, {} points", shape.points.len()),
        ShapeKind::Ellipse => format!("Ellipse, {} x {}", mm(shape.ellipse.major), mm(shape.ellipse.minor)),
        ShapeKind::EllipseArc => format!("Elliptical Arc, {} x {}", mm(shape.ellipse.major), mm(shape.ellipse.minor)),
        ShapeKind::Bezier => {
            let points = bezier::cubic_points([shape.start, shape.bezier_c1, shape.bezier_c2, shape.end], ARC_LOW_DEF_IU);
            format!("Bezier Curve, {} points", points.len())
        }
    }
}

fn pin_description(pin: &Pin) -> String {
    let name = unescape_string(&pin.name);
    let (kind, shape) = (pin_type_text(pin.kind), pin_shape_text(pin.shape));
    let hidden = if pin.visible { "Pin" } else { "Hidden pin" };
    if name.is_empty() { format!("{hidden} {} [{kind}, {shape}]", pin.number) } else { format!("{hidden} {} [{name}, {kind}, {shape}]", pin.number) }
}

fn field_description(field: &Field) -> String {
    let name = unescape_string(&field.display_name());
    let content = ellipsize_menu_text(&field.text.text);
    if content.is_empty() { format!("Field {name} (empty)") } else { format!("Field {name} '{content}'") }
}

pub fn compare_with_report(schematic: &LibSymbol, library: &LibSymbol, report: &mut Vec<String>) -> bool {
    let mut diff = false;
    let mut say = |message: String| {
        diff = true;
        report.push(message);
    };
    if schematic.power != library.power {
        say("Power flag differs.".to_string());
    }
    if schematic.unit_count != library.unit_count {
        say("Unit count differs.".to_string());
    }

    let (a_shapes, b_shapes) = (shape_set(schematic), shape_set(library));
    if a_shapes.len() != b_shapes.len() {
        say("Graphic item count differs.".to_string());
    } else {
        for (a, b) in a_shapes.iter().zip(&b_shapes) {
            if shape_cmp(a, b) != Ordering::Equal {
                say(format!("Graphic item differs: {}; {}.", shape_description(a), shape_description(b)));
            }
        }
    }

    for a in pins(schematic) {
        match get_pin(library, &a.number, a.unit, a.body_style) {
            None => say(format!("Extra pin in schematic symbol: {}.", pin_description(a))),
            Some(b) => {
                if a.unit != b.unit || a.body_style != b.body_style || a.position != b.position {
                    say(format!("Pin {} differs: {}; {}", a.number, pin_description(a), pin_description(b)));
                }
            }
        }
    }
    for b in pins(library) {
        if get_pin(schematic, &b.number, b.unit, b.body_style).is_none() {
            say(format!("Missing pin in schematic symbol: {}.", pin_description(b)));
        }
    }

    for a in &schematic.fields {
        match matching_field(library, a) {
            None => say(format!("Extra field in schematic symbol: {}.", field_description(a))),
            Some(b) => {
                if a.private != b.private {
                    say(format!("Field '{}' differs: {}; {}.", a.display_name(), field_description(a), field_description(b)));
                }
            }
        }
    }
    for b in &library.fields {
        if matching_field(schematic, b).is_none() {
            say(format!("Missing field in schematic symbol: {}.", field_description(b)));
        }
    }

    if schematic.fp_filters.len() != library.fp_filters.len() {
        say("Footprint filter count differs.".to_string());
    } else {
        for (a, b) in schematic.fp_filters.iter().zip(&library.fp_filters) {
            if a != b {
                say("Footprint filters differ.".to_string());
            }
        }
    }
    if schematic.keywords != library.keywords {
        say("Symbol keywords differ.".to_string());
    }
    if schematic.pin_name_offset != library.pin_name_offset {
        say("Symbol pin name offsets differ.".to_string());
    }
    diff
}
