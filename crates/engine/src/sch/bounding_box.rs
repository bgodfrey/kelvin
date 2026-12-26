// Port of KiCad 10.0.8 the bounding boxes of the schematic items: GetBoundingBox and GetBodyBoundingBox of
// eeschema/sch_symbol.cpp, sch_field.cpp, sch_text.cpp, sch_label.cpp (with CreateGraphicShape), sch_sheet.cpp,
// sch_line.cpp, sch_junction.cpp, sch_no_connect.cpp, sch_bus_entry.cpp, sch_table.cpp and sch_group.cpp;
// eeschema/lib_symbol.cpp (GetBodyBoundingBox); eeschema/pin_layout_cache.cpp (GetPinBoundingBox without the
// electrical type) and eeschema/sch_pin.cpp (PinDrawOrient, FormatStackedPinForDisplay); common/eda_shape.cpp
// (getBoundingBox, computeArcBBox, buildBezierToSegmentsPointsList); common/reference_image.cpp; and the drawing
// settings of eeschema/schematic_settings.cpp.

use crate::font::{self, Angle, Metrics, TextAttributes, TextItem};
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::{ANGLE_90, ANGLE_180, EdaAngle};
use crate::geom::trigo::{get_rotated, rotate_point_around};
use crate::geom::util::ki_round;
use crate::geom::{V2, V2L};

use super::common::{EdaText, FillType, unescape_string};
use super::connectivity::items::transform_coordinate;
use super::field::{Field, FieldId};
use super::format::mils_to_iu;
use super::items::{Bitmap, BusEntry, Junction, Line, LineLayer, NoConnect, Table};
use super::label::{Label, LabelKind, LabelShape, SpinStyle, spin_style};
use super::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType};
use super::shape::{Shape, ShapeKind, normalize_degrees};
use super::sheet::{Sheet, SheetPin};
use super::symbol::{Symbol, Transform};
use super::text::TextBox;

const DANGLING_SYMBOL_SIZE: f64 = 12.0;
const TARGET_PIN_RADIUS: f64 = 15.0;
const JUNCTION_SIZE_MULT: [f64; 6] = [0.0, 1.7, 4.0, 6.0, 9.0, 12.0];

#[derive(Debug, Clone, PartialEq)]
pub struct DrawingSettings {
    pub default_line_width: i32,
    pub default_text_size: i32,
    pub text_offset_ratio: f64,
    pub label_size_ratio: f64,
    pub junction_size_choice: usize,
    pub intersheets_ref_show: bool,
    pub template_field_names: Vec<(String, bool)>,
    pub global_template_fields: Vec<(String, bool)>,
    pub max_error: i32,
    pub wire_width: i32,
    pub bus_width: i32,
}

impl Default for DrawingSettings {
    fn default() -> DrawingSettings {
        DrawingSettings {
            default_line_width: mils_to_iu(6.0),
            default_text_size: mils_to_iu(50.0),
            text_offset_ratio: 0.15,
            label_size_ratio: 0.375,
            junction_size_choice: 3,
            intersheets_ref_show: false,
            template_field_names: Vec::new(),
            global_template_fields: Vec::new(),
            max_error: 200,
            wire_width: mils_to_iu(6.0),
            bus_width: mils_to_iu(12.0),
        }
    }
}

impl DrawingSettings {
    pub fn from_project(get: impl Fn(&str) -> Option<f64>) -> DrawingSettings {
        let mut settings = DrawingSettings::default();
        let ranged = |key: &str, min: f64, max: f64| get(key).filter(|value| (min..=max).contains(value));
        if let Some(mils) = ranged("schematic.drawing.default_line_thickness", 5.0, 1000.0) {
            settings.default_line_width = mils_to_iu(mils);
        }
        if let Some(mils) = ranged("schematic.drawing.default_text_size", 5.0, 1000.0) {
            settings.default_text_size = mils_to_iu(mils);
        }
        if let Some(ratio) = ranged("schematic.drawing.text_offset_ratio", 0.0, 2.0) {
            settings.text_offset_ratio = ratio;
        }
        if let Some(ratio) = ranged("schematic.drawing.label_size_ratio", 0.0, 2.0) {
            settings.label_size_ratio = ratio;
        }
        if let Some(choice) = ranged("schematic.drawing.junction_size_choice", 0.0, 5.0) {
            settings.junction_size_choice = choice as usize;
        }
        settings
    }

    pub fn junction_size(&self) -> i32 {
        ki_round(f64::from(self.wire_width) * JUNCTION_SIZE_MULT[self.junction_size_choice]).max(1)
    }
}

pub fn text_item(text: &EdaText, shown: &str) -> TextItem {
    TextItem {
        shown_text: shown.to_string(),
        draw_pos: text.pos,
        attributes: TextAttributes {
            font_name: text.font.clone(),
            halign: text.h_align,
            valign: text.v_align,
            angle: Angle::from_degrees(text.angle),
            line_spacing: text.line_spacing,
            stroke_width: text.thickness,
            italic: text.italic,
            bold: text.bold,
            underlined: false,
            mirrored: text.mirrored,
            multiline: text.multiline,
            size: text.size,
            keep_upright: false,
        },
    }
}

pub fn text_box(text: &EdaText, shown: &str) -> Box2I {
    let b = text_item(text, shown).text_box(-1, &Metrics::DEFAULT);
    Box2I::by_corners(b.pos, V2::new(b.right(), b.bottom()))
}

pub fn text_pen_width(text: &EdaText, default_pen_width: i32) -> i32 {
    text_item(text, "").effective_pen_width(default_pen_width)
}

fn corners(a: V2, b: V2) -> Box2I {
    let mut bbox = Box2I::by_corners(a, b);
    bbox.normalize();
    bbox
}

fn rotated(bbox: Box2I, centre: V2, angle: EdaAngle) -> Box2I {
    let (mut begin, mut end) = (bbox.origin(), bbox.end());
    rotate_point_around(&mut begin, centre, angle);
    rotate_point_around(&mut end, centre, angle);
    corners(begin, end)
}

pub fn text_bbox(text: &EdaText, shown: &str) -> Box2I {
    let bbox = text_box(text, shown);
    if text.angle != 0.0 { rotated(bbox, text.pos, EdaAngle::degrees(text.angle)) } else { corners(bbox.origin(), bbox.end()) }
}

pub fn bezier_points(shape: &Shape, max_error: i32) -> Vec<V2> {
    font::bezier::cubic_points([shape.start, shape.bezier_c1, shape.bezier_c2, shape.end], max_error)
}

pub fn shape_bbox(shape: &Shape, max_error: i32) -> Box2I {
    let mut bbox = Box2I::default();
    match shape.kind {
        ShapeKind::Rectangle => {
            for p in [shape.start, V2::new(shape.end.x, shape.start.y), shape.end, V2::new(shape.start.x, shape.end.y)] {
                bbox.merge_point(p);
            }
        }
        ShapeKind::Circle => {
            bbox.set_origin(shape.start);
            let radius = shape.radius();
            bbox.inflate(radius, radius);
        }
        ShapeKind::Arc => arc_bbox(shape, &mut bbox),
        ShapeKind::Poly => {
            for &p in &shape.points {
                bbox.merge_point(p);
            }
        }
        ShapeKind::Bezier => {
            for p in bezier_points(shape, max_error) {
                bbox.merge_point(p);
            }
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => bbox = shape.ellipse.bounding_box(shape.kind == ShapeKind::EllipseArc),
    }
    let half = shape.stroke.width.max(0) / 2;
    bbox.inflate(half, half);
    bbox.normalize();
    if let Some(ends) = shape.endings_bounding_box(shape.stroke.width) {
        bbox.merge(&ends);
    }
    bbox
}

fn arc_bbox(shape: &Shape, bbox: &mut Box2I) {
    bbox.set_origin(shape.start);
    bbox.merge_point(shape.end);
    if shape.fill.kind != FillType::None {
        bbox.merge_point(shape.arc_center);
    }
    let radius = shape.radius();
    let (t1, t2) = shape.calc_arc_angles();
    let (t1, t2) = (normalize_degrees(t1), normalize_degrees(t2));
    let c = shape.arc_center;
    let points = [(0.0, V2::new(c.x + radius, c.y)), (90.0, V2::new(c.x, c.y + radius)), (180.0, V2::new(c.x - radius, c.y)), (270.0, V2::new(c.x, c.y - radius))];
    for (angle, point) in points {
        let crosses = if t2 > t1 { t1 < angle && t2 > angle } else { t1 < angle || t2 > angle };
        if crosses {
            bbox.merge_point(point);
        }
    }
}

fn text_box_shape(text_box: &TextBox) -> Shape {
    let mut shape = Shape::new(ShapeKind::Rectangle, text_box.uuid);
    shape.start = text_box.start;
    shape.end = text_box.end;
    shape.stroke = text_box.stroke;
    shape
}

pub fn text_box_bbox(text_box: &TextBox, max_error: i32) -> Box2I {
    shape_bbox(&text_box_shape(text_box), max_error)
}

pub fn pin_draw_orient(orientation: PinOrientation, transform: &Transform) -> PinOrientation {
    let end = match orientation {
        PinOrientation::Up => V2::new(0, -1),
        PinOrientation::Down => V2::new(0, 1),
        PinOrientation::Left => V2::new(-1, 0),
        PinOrientation::Right => V2::new(1, 0),
    };
    let end = transform_coordinate(transform,end);
    if end.x == 0 {
        if end.y > 0 { PinOrientation::Down } else { PinOrientation::Up }
    } else if end.x < 0 {
        PinOrientation::Left
    } else {
        PinOrientation::Right
    }
}

pub fn pin_root(pin: &Pin) -> V2 {
    match pin.orientation {
        PinOrientation::Right => pin.position + V2::new(pin.length, 0),
        PinOrientation::Left => pin.position + V2::new(-pin.length, 0),
        PinOrientation::Up => pin.position + V2::new(0, -pin.length),
        PinOrientation::Down => pin.position + V2::new(0, pin.length),
    }
}

fn shown_pin_text(text: &str) -> &str {
    if text == "~" { "" } else { text }
}

fn pin_text_extents(text: &str, size: i32) -> V2 {
    let face = font::get_font("", false, false, &[]);
    face.string_boundary_limits(text, V2::new(size, size), font::text::pen_size_for_normal(size), false, false, &Metrics::DEFAULT)
}

fn format_stacked_pin_for_display(number: &str, length: i32, size: i32) -> String {
    if !number.starts_with('[') || !number.ends_with(']') || number.len() < 2 {
        return number.to_string();
    }
    if pin_text_extents(number, size).x <= length.max(mils_to_iu(50.0)) {
        return number.to_string();
    }
    let parts: Vec<&str> = number[1..number.len() - 1].split(',').map(str::trim).collect();
    format!("[{}]", parts.join("\n"))
}

fn pin_number_extents(number: &str, length: i32, size: i32) -> V2 {
    let number = format_stacked_pin_for_display(number, length, size);
    let number = number.as_str();
    if number.starts_with('[') && number.ends_with(']') && number.contains('\n') {
        let lines: Vec<&str> = number[1..number.len() - 1].split('\n').collect();
        if lines.len() > 1 {
            let max_width = lines.iter().map(|line| pin_text_extents(line.trim(), size).x).max().unwrap_or(0);
            let total_height = size + (lines.len() as i32 - 1) * ki_round(f64::from(size) * 1.3) + size / 3;
            return V2::new(max_width + size / 3 * 4, total_height);
        }
    }
    pin_text_extents(number, size)
}

fn pin_text_offset() -> i32 {
    mils_to_iu(f64::from(ki_round(24.0 * 0.15)))
}

fn transform_box_for_pin(pin: &Pin, mut bbox: Box2I) -> Box2I {
    match pin_draw_orient(pin.orientation, &Transform::IDENTITY) {
        PinOrientation::Up => {
            let mut c1 = V2::new(bbox.left(), bbox.top());
            let mut c2 = V2::new(bbox.right(), bbox.bottom());
            rotate_point_around(&mut c1, V2::ZERO, ANGLE_90);
            rotate_point_around(&mut c2, V2::ZERO, ANGLE_90);
            bbox = Box2I::by_corners(c1, c2);
        }
        PinOrientation::Down => {
            let mut c1 = V2::new(bbox.left(), bbox.top());
            let mut c2 = V2::new(bbox.right(), bbox.bottom());
            rotate_point_around(&mut c1, V2::ZERO, -ANGLE_90);
            rotate_point_around(&mut c2, V2::ZERO, -ANGLE_90);
            c1.x = -c1.x;
            c2.x = -c2.x;
            bbox = Box2I::by_corners(c1, c2);
        }
        PinOrientation::Left => bbox.move_by(V2::new(-bbox.center().x * 2, 0)),
        PinOrientation::Right => {}
    }
    bbox.move_by(pin.position);
    bbox
}

fn decoration_box(pin: &Pin) -> Option<Box2I> {
    let deco = pin.number_text_size / 2;
    let int_deco = if pin.name_text_size != 0 { pin.name_text_size / 2 } else { pin.number_text_size / 2 };
    let invert = || Box2I::by_center(V2::new(-deco, 0), V2L::new(2 * i64::from(deco), 2 * i64::from(deco)));
    let low = || Box2I::by_corners(V2::new(-deco * 2, -deco * 2), V2::ZERO);
    let clock = || Box2I::by_corners(V2::new(0, -int_deco), V2::new(int_deco, int_deco));
    let merged = |mut a: Box2I, b: Box2I| {
        a.merge(&b);
        a
    };
    let bbox = match pin.shape {
        PinShape::Inverted => invert(),
        PinShape::Clock => clock(),
        PinShape::InvertedClock => merged(invert(), clock()),
        PinShape::InputLow => low(),
        PinShape::FallingEdgeClock | PinShape::ClockLow => merged(low(), clock()),
        PinShape::NonLogic => Box2I::by_center(V2::ZERO, V2L::new(2 * i64::from(deco), 2 * i64::from(deco))),
        PinShape::Line | PinShape::OutputLow => return None,
    };
    Some(bbox.with_offset(V2::new(pin.length, 0)))
}

pub fn lib_pin_bbox(pin: &Pin, lib: &LibSymbol, include_name_and_number: bool) -> Box2I {
    let name = shown_pin_text(&pin.name);
    let number = shown_pin_text(&pin.number);
    let visible = pin.visible;
    let include_name = include_name_and_number && !name.is_empty() && visible && lib.show_pin_names;
    let include_number = include_name_and_number && !number.is_empty() && visible && lib.show_pin_numbers;
    let mut bbox = Box2I::by_corners(V2::ZERO, V2::new(pin.length, 0));
    if let Some(deco) = decoration_box(pin) {
        bbox.merge(&deco);
    }
    let name_offset = if lib.show_pin_names { lib.pin_name_offset } else { 0 };
    if include_name {
        let extents = pin_text_extents(name, pin.name_text_size);
        let size = V2L::new(i64::from(extents.x), i64::from(extents.y));
        let name_box = if name_offset > 0 {
            Box2I::by_center(V2::new(pin.length, 0), size).with_offset(V2::new(extents.x / 2 + name_offset, 0))
        } else {
            Box2I::by_center(V2::new(pin.length / 2, 0), size).with_offset(V2::new(0, -extents.y / 2 - pin_text_offset()))
        };
        bbox.merge(&name_box);
    }
    if include_number {
        let extents = pin_number_extents(number, pin.length, pin.number_text_size);
        let number_box = Box2I::by_center(V2::new(pin.length / 2, 0), V2L::new(i64::from(extents.x), i64::from(extents.y)));
        let both = name_offset == 0 && !name.is_empty() && lib.show_pin_names;
        let offset = extents.y / 2 + pin_text_offset();
        let position = if both { offset } else { -offset };
        bbox.merge(&number_box.with_offset(V2::new(0, position)));
    }
    let mut bbox = transform_box_for_pin(pin, bbox);
    if !matches!(pin.kind, PinType::Nc | PinType::Nic) {
        let radius = mils_to_iu(TARGET_PIN_RADIUS);
        bbox.merge(&Box2I::by_center(pin.position, V2L::new(2 * i64::from(radius), 2 * i64::from(radius))));
    }
    bbox.normalize();
    bbox.inflate(1, 1);
    bbox
}

pub(super) fn lib_item_selected(unit: i32, body_style: i32, item_unit: i32, item_body_style: i32) -> bool {
    !(item_unit > 0 && unit > 0 && unit != item_unit) && !(item_body_style > 0 && body_style > 0 && body_style != item_body_style)
}

pub fn lib_body_bbox(lib: &LibSymbol, unit: i32, body_style: i32, include_pins: bool, max_error: i32) -> Box2I {
    let mut bbox = Box2I::default();
    for item in &lib.items {
        if !lib_item_selected(unit, body_style, item.unit(), item.body_style()) {
            continue;
        }
        match item {
            LibItem::Shape(shape) if !shape.private => {
                bbox.merge(&shape_bbox(shape, max_error));
            }
            LibItem::Text(text) if !text.private => {
                bbox.merge(&text_bbox(&text.text, &unescape_string(&text.text.text)));
            }
            LibItem::TextBox(text_box) if !text_box.private => {
                bbox.merge(&text_box_bbox(text_box, max_error));
            }
            LibItem::Pin(pin) if pin.visible => {
                if include_pins {
                    bbox.merge(&lib_pin_bbox(pin, lib, false));
                } else {
                    bbox.merge_point(pin_root(pin));
                }
            }
            _ => {}
        }
    }
    bbox
}

fn dummy_body_bbox(max_error: i32) -> Box2I {
    let mut square = Shape::new(ShapeKind::Rectangle, crate::kiid::Kiid::default());
    square.start = V2::new(-mils_to_iu(200.0), mils_to_iu(200.0));
    square.end = V2::new(mils_to_iu(200.0), -mils_to_iu(200.0));
    let mut bbox = shape_bbox(&square, max_error);
    let mut text = EdaText::new("??");
    text.size = V2::new(mils_to_iu(150.0), mils_to_iu(150.0));
    bbox.merge(&text_bbox(&text, "??"));
    bbox
}

pub(crate) fn transform_box(transform: &Transform, bbox: Box2I) -> Box2I {
    corners(transform_coordinate(transform,bbox.origin()), transform_coordinate(transform,bbox.end()))
}

pub fn symbol_body_bbox(symbol: &Symbol, lib: Option<&LibSymbol>, include_pins: bool, max_error: i32) -> Box2I {
    let body = match lib {
        Some(lib) => lib_body_bbox(lib, symbol.unit, symbol.body_style, include_pins, max_error),
        None => dummy_body_bbox(max_error),
    };
    transform_box(&symbol.transform, body).with_offset(symbol.position)
}

pub fn symbol_pin_bbox(symbol: &Symbol, lib: &LibSymbol, pin: &Pin) -> Box2I {
    transform_box(&symbol.transform, lib_pin_bbox(pin, lib, true)).with_offset(symbol.position)
}

fn inverse(t: &Transform) -> Transform {
    let det = t.x1 * t.y2 - t.y1 * t.x2;
    Transform::new(t.y2 / det, -t.y1 / det, -t.x2 / det, t.x1 / det)
}

pub fn field_text_pos(symbol: &Symbol, drawn: V2) -> V2 {
    transform_coordinate(&inverse(&symbol.transform), drawn - symbol.position) + symbol.position
}

pub fn field_drawn_pos(symbol: &Symbol, text_pos: V2) -> V2 {
    transform_coordinate(&symbol.transform, text_pos - symbol.position) + symbol.position
}

pub fn field_shown_text(field: &Field, resolved: &str) -> String {
    let mut text = resolved.to_string();
    if field.show_name {
        text = format!("{}: {text}", field.display_name());
    }
    if field.id == FieldId::SheetFilename && !field.show_name {
        text = format!("File: {text}");
    }
    text
}

pub fn field_bbox(field: &Field, shown: &str, text_pos: V2, origin: V2, transform: &Transform) -> Box2I {
    let mut text = field.text.clone();
    text.pos = text_pos;
    let bbox = text_box(&text, shown);
    let pos = text_pos - origin;
    let angle = EdaAngle::degrees(field.text.angle);
    let mut begin = bbox.origin() - origin;
    let mut end = bbox.end() - origin;
    rotate_point_around(&mut begin, pos, angle);
    rotate_point_around(&mut end, pos, angle);
    corners(transform_coordinate(transform,begin) + origin, transform_coordinate(transform,end) + origin)
}

pub fn symbol_field_bbox(symbol: &Symbol, field: &Field, shown: &str) -> Box2I {
    field_bbox(field, shown, field_text_pos(symbol, field.text.pos), symbol.position, &symbol.transform)
}

pub fn symbol_bbox(symbol: &Symbol, lib: Option<&LibSymbol>, max_error: i32, shown: &dyn Fn(&Field) -> String) -> Box2I {
    let mut bbox = symbol_body_bbox(symbol, lib, true, max_error);
    for field in symbol.fields.iter().filter(|field| field.text.visible) {
        bbox.merge(&symbol_field_bbox(symbol, field, &shown(field)));
    }
    bbox
}

pub fn text_offset(text: &EdaText, settings: &DrawingSettings) -> i32 {
    ki_round(settings.text_offset_ratio * f64::from(text.size.y))
}

pub fn label_box_expansion(text: &EdaText, settings: &DrawingSettings) -> i32 {
    ki_round(settings.label_size_ratio * f64::from(text.size.y))
}

pub fn label_pen_width(label: &Label, settings: &DrawingSettings) -> i32 {
    let default = if label.kind == LabelKind::Directive { settings.default_line_width } else { 0 };
    text_pen_width(&label.text, default)
}

pub fn spin_rotate(p: V2, spin: SpinStyle) -> V2 {
    match spin {
        SpinStyle::Left => p,
        SpinStyle::Up => get_rotated(p, -ANGLE_90),
        SpinStyle::Right => get_rotated(p, ANGLE_180),
        SpinStyle::Bottom => get_rotated(p, ANGLE_90),
    }
}

fn global_label_shape(label: &Label, shown: &str, settings: &DrawingSettings) -> Vec<V2> {
    let text_width = text_box(&label.text, shown).width() as i32;
    global_label_outline(label, text_width, label_box_expansion(&label.text, settings), label_pen_width(label, settings))
}

pub fn global_label_outline(label: &Label, text_width: i32, margin: i32, line_width: i32) -> Vec<V2> {
    let half_size = label.text.size.y / 2 + margin;
    let symbol_length = text_width + 2 * margin;
    let x = symbol_length + line_width + 3;
    let y = half_size + line_width + 3;
    let mut points = vec![V2::new(0, 0), V2::new(0, -y), V2::new(-x, -y), V2::new(-x, 0), V2::new(-x, y), V2::new(0, y)];
    let mut x_offset = 0;
    match label.shape {
        LabelShape::Input => {
            x_offset = -half_size;
            points[0].x += half_size;
        }
        LabelShape::Output => points[3].x -= half_size,
        LabelShape::Bidi | LabelShape::TriState => {
            x_offset = -half_size;
            points[0].x += half_size;
            points[3].x -= half_size;
        }
        _ => {}
    }
    let spin = spin_style(&label.text);
    for point in &mut points {
        point.x += x_offset;
        *point = spin_rotate(*point, spin) + label.text.pos;
    }
    points.push(points[0]);
    points
}

pub fn directive_shape(label: &Label) -> Vec<V2> {
    let symbol = mils_to_iu(20.0);
    let pin = label.pin_length;
    let points: Vec<V2> = match label.shape {
        LabelShape::Dot | LabelShape::Round => {
            let size = if label.shape == LabelShape::Dot { ki_round(f64::from(symbol) * 0.7) } else { symbol };
            vec![V2::new(0, 0), V2::new(0, pin - size), V2::new(0, pin), V2::new(-symbol, pin), V2::new(0, pin), V2::new(symbol, pin + size)]
        }
        LabelShape::Diamond => vec![
            V2::new(0, 0),
            V2::new(0, pin - symbol),
            V2::new(-2 * symbol, pin),
            V2::new(0, pin + symbol),
            V2::new(2 * symbol, pin),
            V2::new(0, pin - symbol),
            V2::new(0, 0),
        ],
        LabelShape::Rectangle => {
            let size = ki_round(f64::from(symbol) * 0.8);
            vec![
                V2::new(0, 0),
                V2::new(0, pin - size),
                V2::new(-2 * size, pin - size),
                V2::new(-2 * size, pin + size),
                V2::new(2 * size, pin + size),
                V2::new(2 * size, pin - size),
                V2::new(0, pin - size),
                V2::new(0, 0),
            ]
        }
        _ => Vec::new(),
    };
    let spin = spin_style(&label.text);
    points.into_iter().map(|p| spin_rotate(p, spin) + label.text.pos).collect()
}

pub fn hier_body_bbox(text: &EdaText, shown: &str, settings: &DrawingSettings) -> Box2I {
    hier_body_bbox_around(text, text_box(text, shown), text_offset(text, settings))
}

pub(super) fn hier_body_bbox_around(text: &EdaText, text_box: Box2I, margin: i32) -> Box2I {
    let pen_width = text_pen_width(text, 0);
    let (mut x, mut y) = (text.pos.x, text.pos.y);
    let height = text.size.y + pen_width + margin;
    let length = text_box.width() as i32 + height;
    let dangling = mils_to_iu(DANGLING_SYMBOL_SIZE);
    let (dx, dy) = match spin_style(text) {
        SpinStyle::Left => {
            x += dangling;
            y -= height / 2;
            (-length, height)
        }
        SpinStyle::Up => {
            x -= height / 2;
            y += dangling;
            (height, -length)
        }
        SpinStyle::Right => {
            x -= dangling;
            y -= height / 2;
            (length, height)
        }
        SpinStyle::Bottom => {
            x -= height / 2;
            y -= dangling;
            (height, length)
        }
    };
    let mut bbox = Box2I::new(V2::new(x, y), V2L::new(i64::from(dx), i64::from(dy)));
    bbox.normalize();
    bbox
}

pub fn label_body_bbox(label: &Label, shown: &str, settings: &DrawingSettings) -> Box2I {
    let points = match label.kind {
        LabelKind::Local => {
            let mut rect = text_box(&label.text, shown).with_offset(V2::new(0, -text_offset(&label.text, settings)));
            let pen = text_pen_width(&label.text, 0);
            rect.inflate(pen, pen);
            if label.text.angle != 0.0 {
                rect = rotated(rect, label.text.pos, EdaAngle::degrees(label.text.angle));
            }
            rect.merge_point(label.text.pos);
            return rect;
        }
        LabelKind::Hierarchical => return hier_body_bbox(&label.text, shown, settings),
        LabelKind::Global => global_label_shape(label, shown, settings),
        LabelKind::Directive => directive_shape(label),
    };
    let mut bbox = Box2I::default();
    for point in points {
        bbox.merge_point(point);
    }
    let pen = text_pen_width(&label.text, 0) / 2;
    bbox.inflate(pen, pen);
    bbox.normalize();
    bbox
}

fn local_label_text_offset(label: &Label, settings: &DrawingSettings) -> V2 {
    let dist = text_offset(&label.text, settings) + label_pen_width(label, settings);
    match spin_style(&label.text) {
        SpinStyle::Up | SpinStyle::Bottom => V2::new(-dist, 0),
        SpinStyle::Left | SpinStyle::Right => V2::new(0, -dist),
    }
}

fn global_label_text_offset(label: &Label, settings: &DrawingSettings) -> V2 {
    let mut horiz = label_box_expansion(&label.text, settings);
    let vert = (f64::from(label.text.size.y) * 0.0715) as i32;
    if matches!(label.shape, LabelShape::Input | LabelShape::Bidi | LabelShape::TriState) {
        horiz += label.text.size.y * 3 / 4;
    }
    match spin_style(&label.text) {
        SpinStyle::Left => V2::new(-horiz, vert),
        SpinStyle::Up => V2::new(vert, -horiz),
        SpinStyle::Right => V2::new(horiz, vert),
        SpinStyle::Bottom => V2::new(vert, horiz),
    }
}

pub fn label_bbox(label: &Label, shown: &str, settings: &DrawingSettings, field_shown: &dyn Fn(&Field) -> String) -> Box2I {
    let mut bbox = label_body_bbox(label, shown, settings);
    for field in label.fields.iter().filter(|field| field.text.visible && !field.text.text.is_empty()) {
        bbox.merge(&label_field_bbox(label, field, &field_shown(field), settings));
    }
    bbox.normalize();
    bbox
}

pub fn label_field_bbox(label: &Label, field: &Field, shown: &str, settings: &DrawingSettings) -> Box2I {
    let mut field_box = field_bbox(field, shown, field.text.pos, label.text.pos, &Transform::IDENTITY);
    match label.kind {
        LabelKind::Local => field_box.offset(local_label_text_offset(label, settings)),
        LabelKind::Global => field_box.offset(global_label_text_offset(label, settings)),
        _ => {}
    }
    field_box
}

pub fn sheet_field_bbox(sheet: &Sheet, field: &Field, shown: &str) -> Box2I {
    field_bbox(field, shown, field.text.pos, sheet.position, &Transform::IDENTITY)
}

pub fn sheet_pin_bbox(pin: &SheetPin, settings: &DrawingSettings) -> Box2I {
    hier_body_bbox(&pin.text, &unescape_string(&pin.text.text), settings)
}

pub fn sheet_pen_width(sheet: &Sheet, settings: &DrawingSettings) -> i32 {
    if sheet.border_width > 0 { sheet.border_width } else { settings.default_line_width }
}

pub fn sheet_body_bbox(sheet: &Sheet, settings: &DrawingSettings) -> Box2I {
    let mut bbox = Box2I::new(sheet.position, V2L::new(i64::from(sheet.size.x), i64::from(sheet.size.y)));
    bbox.set_end(V2::new(sheet.size.x.max(0), sheet.size.y) + sheet.position);
    let half = sheet_pen_width(sheet, settings) / 2;
    bbox.inflate(half, half);
    bbox
}

pub fn sheet_bbox(sheet: &Sheet, settings: &DrawingSettings, field_shown: &dyn Fn(&Field) -> String) -> Box2I {
    let mut bbox = sheet_body_bbox(sheet, settings);
    for field in &sheet.fields {
        bbox.merge(&sheet_field_bbox(sheet, field, &field_shown(field)));
    }
    bbox
}

pub fn line_pen_width(line: &Line, settings: &DrawingSettings) -> i32 {
    if line.stroke.width > 0 {
        return line.stroke.width;
    }
    match line.layer {
        LineLayer::Wire => settings.wire_width,
        LineLayer::Bus => settings.bus_width,
        LineLayer::Notes => settings.default_line_width,
    }
}

pub fn line_bbox(line: &Line, settings: &DrawingSettings) -> Box2I {
    line_bbox_of_width(line, line_pen_width(line, settings))
}

pub(super) fn line_bbox_of_width(line: &Line, width: i32) -> Box2I {
    let width = width / 2;
    let xmin = line.start.x.min(line.end.x) - width;
    let ymin = line.start.y.min(line.end.y) - width;
    let xmax = line.start.x.max(line.end.x) + width + 1;
    let ymax = line.start.y.max(line.end.y) + width + 1;
    let mut bbox = Box2I::new(V2::new(xmin, ymin), V2L::new(i64::from(xmax - xmin), i64::from(ymax - ymin)));
    if let Some(ends) = line.endings_bounding_box(width * 2) {
        bbox.merge(&ends);
    }
    bbox
}

pub fn junction_radius(junction: &Junction, settings: &DrawingSettings) -> i32 {
    let mut diameter = if junction.diameter != 0 { junction.diameter } else { settings.junction_size() };
    if diameter != 1 {
        diameter = diameter.max((f64::from(settings.wire_width) * 1.7) as i32);
    }
    (diameter / 2).max(1)
}

pub fn junction_bbox(junction: &Junction, settings: &DrawingSettings) -> Box2I {
    let radius = junction_radius(junction, settings);
    Box2I::new(junction.position, V2L::new(0, 0)).inflated(radius, radius)
}

pub fn no_connect_bbox(no_connect: &NoConnect, settings: &DrawingSettings) -> Box2I {
    let delta = (settings.default_line_width.max(1) + mils_to_iu(48.0)) / 2;
    Box2I::new(no_connect.position, V2L::new(0, 0)).inflated(delta, delta)
}

pub fn bus_entry_bbox(entry: &BusEntry, settings: &DrawingSettings) -> Box2I {
    let pen = if entry.stroke.width > 0 { entry.stroke.width } else { settings.wire_width };
    let mut bbox = Box2I::new(entry.position, V2L::new(0, 0));
    bbox.set_end(entry.position + entry.size);
    bbox.normalize();
    bbox.inflate(pen / 2 + 1, pen / 2 + 1);
    bbox
}

pub fn png_size(data: &[u8]) -> Option<V2> {
    let header = crate::sch::wx_image::header(data)?;
    Some(V2::new(header.width as i32, header.height as i32))
}

pub fn bitmap_size(bitmap: &Bitmap) -> V2L {
    let pixels = png_size(&bitmap.data).unwrap_or(V2::ZERO);
    let scaling = 254000.0 / f64::from(bitmap.ppi) * bitmap.scale;
    V2L::new(ki_round(f64::from(pixels.x) * scaling) as i64, ki_round(f64::from(pixels.y) * scaling) as i64)
}

pub fn bitmap_bbox(bitmap: &Bitmap) -> Box2I {
    Box2I::by_center(bitmap.position, bitmap_size(bitmap))
}

pub fn table_bbox(table: &Table, max_error: i32) -> Box2I {
    let (Some(first), Some(last)) = (table.cells.first(), table.cells.last()) else { return Box2I::default() };
    let mut bbox = text_box_bbox(first, max_error);
    bbox.merge(&text_box_bbox(last, max_error));
    bbox
}
