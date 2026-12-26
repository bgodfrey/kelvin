// Port of KiCad 10.0.8 eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy_lib_cache.cpp (Save, SaveSymbol, saveArc, saveBezier, saveCircle,
// saveField, savePin, savePolyLine, saveRectangle and saveText) and common/string_utils.cpp (EscapedUTF8).

use std::fmt::Write;

use crate::geom::eda_angle::EdaAngle;
use crate::sch::common::{FillType, HAlign, VAlign};
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType, PowerKind, SymbolLib};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

const LIB_VERSION_MAJOR: i32 = 2;
const LIB_VERSION_MINOR: i32 = 4;

pub(crate) fn iu_to_mils(iu: i32) -> i32 {
    crate::ctext::iu_to_mils(iu)
}

pub(crate) fn escaped_utf8(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 2);
    escaped.push('"');
    for c in text.chars() {
        match c {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}

fn fill_letter(kind: FillType) -> char {
    match kind {
        FillType::Outline => 'F',
        FillType::Background => 'f',
        _ => 'N',
    }
}

fn horizontal_letter(align: HAlign) -> char {
    match align {
        HAlign::Left => 'L',
        HAlign::Right => 'R',
        _ => 'C',
    }
}

fn vertical_letter(align: VAlign) -> char {
    match align {
        VAlign::Bottom => 'B',
        VAlign::Top => 'T',
        _ => 'C',
    }
}

pub fn write_library(library: &SymbolLib) -> String {
    let mut sorted: Vec<&LibSymbol> = library.symbols.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = String::new();
    let _ = writeln!(out, "EESchema-LIBRARY Version {LIB_VERSION_MAJOR}.{LIB_VERSION_MINOR}");
    out.push_str("#encoding utf-8\n");
    for symbol in sorted.iter().filter(|symbol| !symbol.is_derived) {
        let aliases: Vec<&str> = sorted.iter().filter(|other| other.is_derived && other.parent_name == symbol.name).map(|other| other.name.as_str()).collect();
        save_symbol(&mut out, symbol, &aliases);
    }
    out.push_str("#\n#End Library\n");
    out
}

pub(super) fn save_symbol(out: &mut String, symbol: &LibSymbol, alias_names: &[&str]) {
    let text_of = |id: FieldId| symbol.field(id).map(|field| field.text.text.clone()).unwrap_or_default();
    let value = text_of(FieldId::Value);
    let _ = write!(out, "#\n# {value}\n#\nDEF {value}");
    let reference = text_of(FieldId::Reference);
    if reference.is_empty() {
        out.push_str(" ~");
    } else {
        let _ = write!(out, " {reference}");
    }
    let _ = writeln!(
        out,
        " {} {} {} {} {} {} {}",
        0,
        iu_to_mils(symbol.pin_name_offset),
        if symbol.show_pin_numbers { 'Y' } else { 'N' },
        if symbol.show_pin_names { 'Y' } else { 'N' },
        symbol.unit_count,
        if symbol.units_locked { 'L' } else { 'F' },
        if symbol.power == PowerKind::Global { 'P' } else { 'N' }
    );
    for (legacy_field_id, field) in symbol.ordered_fields().into_iter().enumerate() {
        save_field(out, field, legacy_field_id as i32);
    }
    if !alias_names.is_empty() {
        let _ = writeln!(out, "ALIAS {}", alias_names.join(" "));
    }
    if !symbol.fp_filters.is_empty() {
        out.push_str("$FPLIST\n");
        for filter in &symbol.fp_filters {
            let _ = writeln!(out, " {filter}");
        }
        out.push_str("$ENDFPLIST\n");
    }
    let mut sorted = symbol.clone();
    sorted.sort_items();
    if !sorted.items.is_empty() {
        out.push_str("DRAW\n");
        for item in &sorted.items {
            match item {
                LibItem::Pin(pin) => save_pin(out, pin),
                LibItem::Text(text) => save_text(out, text),
                LibItem::Shape(shape) => match shape.kind {
                    ShapeKind::Arc => save_arc(out, shape),
                    ShapeKind::Bezier => save_bezier(out, shape),
                    ShapeKind::Circle => save_circle(out, shape),
                    ShapeKind::Poly => save_poly_line(out, shape),
                    ShapeKind::Rectangle => save_rectangle(out, shape),
                    ShapeKind::Ellipse | ShapeKind::EllipseArc => {}
                },
                LibItem::TextBox(_) => {}
            }
        }
        out.push_str("ENDDRAW\n");
    }
    out.push_str("ENDDEF\n");
}

fn save_arc(out: &mut String, arc: &Shape) {
    let (start_of_arc, end_of_arc) = arc.calc_arc_angles();
    let end_angle = EdaAngle::degrees(start_of_arc).normalized180();
    let start_angle = EdaAngle::degrees(end_of_arc).normalized180();
    let _ = writeln!(
        out,
        "A {} {} {} {} {} {} {} {} {} {} {} {} {}",
        iu_to_mils(arc.arc_center.x),
        iu_to_mils(-arc.arc_center.y),
        iu_to_mils(arc.radius()),
        start_angle.as_tenths_of_a_degree(),
        end_angle.as_tenths_of_a_degree(),
        arc.unit,
        arc.body_style,
        iu_to_mils(arc.stroke.width),
        fill_letter(arc.fill.kind),
        iu_to_mils(arc.start.x),
        iu_to_mils(-arc.start.y),
        iu_to_mils(arc.end.x),
        iu_to_mils(-arc.end.y)
    );
}

fn save_bezier(out: &mut String, bezier: &Shape) {
    let _ = writeln!(
        out,
        "B 4 {} {} {} {} {} {} {} {} {} {} {} {}",
        bezier.unit,
        bezier.body_style,
        iu_to_mils(bezier.stroke.width),
        iu_to_mils(bezier.start.x),
        iu_to_mils(-bezier.start.y),
        iu_to_mils(bezier.bezier_c1.x),
        iu_to_mils(-bezier.bezier_c1.y),
        iu_to_mils(bezier.bezier_c2.x),
        iu_to_mils(-bezier.bezier_c2.y),
        iu_to_mils(bezier.end.x),
        iu_to_mils(-bezier.end.y),
        fill_letter(bezier.fill.kind)
    );
}

fn save_circle(out: &mut String, circle: &Shape) {
    let _ = writeln!(
        out,
        "C {} {} {} {} {} {} {}",
        iu_to_mils(circle.start.x),
        iu_to_mils(-circle.start.y),
        iu_to_mils(circle.radius()),
        circle.unit,
        circle.body_style,
        iu_to_mils(circle.stroke.width),
        fill_letter(circle.fill.kind)
    );
}

fn save_field(out: &mut String, field: &Field, legacy_field_id: i32) {
    let text = &field.text;
    let _ = write!(
        out,
        "F{} {} {} {} {} {} {} {} {}{}{}",
        legacy_field_id,
        escaped_utf8(&text.text),
        iu_to_mils(text.pos.x),
        iu_to_mils(-text.pos.y),
        iu_to_mils(text.size.x),
        if EdaAngle::degrees(text.angle).is_horizontal() { 'H' } else { 'V' },
        if text.visible { 'V' } else { 'I' },
        horizontal_letter(text.h_align),
        vertical_letter(text.v_align),
        if text.italic { 'I' } else { 'N' },
        if text.bold { 'B' } else { 'N' }
    );
    if !field.id.is_mandatory() && !field.name.is_empty() && field.name != format!("Field{legacy_field_id}") {
        let _ = write!(out, " {}", escaped_utf8(&field.name));
    }
    out.push('\n');
}

fn save_pin(out: &mut String, pin: &Pin) {
    let kind = match pin.kind {
        PinType::Input => 'I',
        PinType::Output => 'O',
        PinType::Bidi => 'B',
        PinType::TriState => 'T',
        PinType::Passive => 'P',
        PinType::Unspecified => 'U',
        PinType::PowerIn => 'W',
        PinType::PowerOut => 'w',
        PinType::OpenCollector => 'C',
        PinType::OpenEmitter => 'E',
        PinType::Nc => 'N',
        PinType::Nic => 'I',
    };
    let orientation = match pin.orientation {
        PinOrientation::Right => 'R',
        PinOrientation::Left => 'L',
        PinOrientation::Up => 'U',
        PinOrientation::Down => 'D',
    };
    let name = if pin.name.is_empty() { "~" } else { &pin.name };
    let number = if pin.number.is_empty() { "~" } else { &pin.number };
    let _ = write!(
        out,
        "X {name} {number} {} {} {} {orientation} {} {} {} {} {kind}",
        iu_to_mils(pin.position.x),
        iu_to_mils(-pin.position.y),
        iu_to_mils(pin.length),
        iu_to_mils(pin.number_text_size),
        iu_to_mils(pin.name_text_size),
        pin.unit,
        pin.body_style
    );
    if pin.shape != PinShape::Line || !pin.visible {
        out.push(' ');
    }
    if !pin.visible {
        out.push('N');
    }
    out.push_str(match pin.shape {
        PinShape::Line => "",
        PinShape::Inverted => "I",
        PinShape::Clock => "C",
        PinShape::InvertedClock => "IC",
        PinShape::InputLow => "L",
        PinShape::ClockLow => "CL",
        PinShape::OutputLow => "V",
        PinShape::FallingEdgeClock => "F",
        PinShape::NonLogic => "X",
    });
    out.push('\n');
}

fn save_poly_line(out: &mut String, poly_line: &Shape) {
    let _ = write!(out, "P {} {} {} {}", poly_line.points.len(), poly_line.unit, poly_line.body_style, iu_to_mils(poly_line.stroke.width));
    for point in &poly_line.points {
        let _ = write!(out, " {} {}", iu_to_mils(point.x), -iu_to_mils(point.y));
    }
    let _ = writeln!(out, " {}", fill_letter(poly_line.fill.kind));
}

fn save_rectangle(out: &mut String, rectangle: &Shape) {
    let _ = writeln!(
        out,
        "S {} {} {} {} {} {} {} {}",
        iu_to_mils(rectangle.start.x),
        iu_to_mils(-rectangle.start.y),
        iu_to_mils(rectangle.end.x),
        iu_to_mils(-rectangle.end.y),
        rectangle.unit,
        rectangle.body_style,
        iu_to_mils(rectangle.stroke.width),
        fill_letter(rectangle.fill.kind)
    );
}

fn save_text(out: &mut String, item: &Text) {
    let mut text = item.text.text.clone();
    if text.contains(' ') || text.contains('~') || text.contains('"') {
        text = format!("\"{}\"", text.replace('"', "''"));
    }
    let _ = writeln!(
        out,
        "T {} {} {} {} {} {} {} {} {} {} {} {}",
        EdaAngle::degrees(item.text.angle).as_tenths_of_a_degree(),
        iu_to_mils(item.text.pos.x),
        iu_to_mils(-item.text.pos.y),
        iu_to_mils(item.text.size.x),
        i32::from(!item.text.visible),
        item.unit,
        item.body_style,
        text,
        if item.text.italic { "Italic" } else { "Normal" },
        i32::from(item.text.bold),
        horizontal_letter(item.text.h_align),
        vertical_letter(item.text.v_align)
    );
}
