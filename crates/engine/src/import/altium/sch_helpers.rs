// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: the free functions at the top of the file
// (GetRelativePosition, GetColorFromInt, GetPlotDashType, SetSchShapeLine, SetSchShapeFillAndColor, SetLibShapeLine,
// SetLibShapeFillAndColor, SetTextPositioning, AdjustFieldForSymbolOrientation, AdjustTextForSymbolOrientation),
// fixupSymbolPinNameNumbers, and eeschema/lib_symbol.cpp LIB_SYMBOL::FixupDrawItems.

use crate::font::bezier::flatten;
use crate::font::V2D;
use crate::geom::bezier_curves::{transform_ellipse_to_beziers, Bezier};
use crate::geom::eda_angle::{EdaAngle, ANGLE_0};
use crate::geom::ellipse::Ellipse;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D as GeomV2D;
use crate::geom::V2;
use crate::sch::bounding_box::{lib_pin_bbox, shape_bbox, text_bbox, text_box_bbox};
use crate::sch::common::{Color, EdaText, FillType, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::plot::{color4d, inverse_transform, transform_coordinate};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::Transform;
use crate::sch::transform::text_rotate90;
use crate::settings::color4d::{Color4d, EdaColor};

use super::parser_sch::{justification, line_style, orientation, record, AschBorder, AschFill};

pub const DEFAULT_PINNAME_SIZE: f64 = 50.0;
pub const DEFAULT_PINNUM_SIZE: f64 = 50.0;
pub const ARC_LOW_DEF_MM: f64 = 0.02;

pub fn get_relative_position(position: V2, symbol_position: V2, transform: &Transform) -> V2 {
    let inverse = inverse_transform(transform);
    transform_coordinate(&inverse, position - symbol_position)
}

pub fn color_of(color: Color4d) -> Color {
    Color { r: color.r, g: color.g, b: color.b, a: color.a }
}

pub fn get_color_from_int(color: i32) -> Color4d {
    let red = color & 0x0000FF;
    let green = (color & 0x00FF00) >> 8;
    let blue = (color & 0xFF0000) >> 16;
    Color4d::css_rgba(red, green, blue, 1.0)
}

pub fn get_plot_dash_type(style: i32) -> LineStyle {
    match style {
        line_style::SOLID => LineStyle::Solid,
        line_style::DASHED => LineStyle::Dash,
        line_style::DOTTED => LineStyle::Dot,
        line_style::DASH_DOTTED => LineStyle::DashDot,
        _ => LineStyle::Default,
    }
}

pub fn set_sch_shape_line(border: &AschBorder, shape: &mut Shape) {
    shape.stroke = Stroke { width: border.line_width, style: LineStyle::Solid, color: color_of(get_color_from_int(border.color)) };
}

pub fn set_sch_shape_fill_and_color(fill: &AschFill, shape: &mut Shape) {
    if !fill.is_solid {
        shape.fill.kind = FillType::None;
    } else {
        shape.fill.kind = FillType::Color;
        shape.fill.color = color_of(get_color_from_int(fill.area_color));
    }
    if shape.kind == ShapeKind::Circle && shape.stroke.width == 0 && shape.radius() <= mils_to_iu(10.0) {
        shape.fill.kind = FillType::Outline;
    }
}

pub fn set_lib_shape_line(border: &AschBorder, shape: &mut Shape, kind: i32) {
    let alt_default_color = Color4d::from_eda_color(EdaColor::PureBlue);
    let default_color = match kind {
        record::ARC | record::ELLIPSE | record::ELLIPTICAL_ARC | record::LINE | record::POLYGON | record::ROUND_RECTANGLE => {
            Color4d::from_eda_color(EdaColor::PureBlue)
        }
        record::BEZIER => Color4d::from_eda_color(EdaColor::PureRed),
        record::POLYLINE => Color4d::from_eda_color(EdaColor::Black),
        record::RECTANGLE => Color4d::new(0.5, 0.0, 0.0, 1.0),
        _ => Color4d::from_eda_color(EdaColor::PureBlue),
    };
    let mut stroke = Stroke::new(0, LineStyle::Solid);
    stroke.color = color_of(get_color_from_int(border.color));
    if color4d(stroke.color) == default_color || color4d(stroke.color) == alt_default_color {
        stroke.color = Color::UNSPECIFIED;
    }
    stroke.width = if border.line_width == 2540 { 0 } else { border.line_width };
    shape.stroke = stroke;
}

pub fn set_lib_shape_fill_and_color(fill: &AschFill, shape: &mut Shape, kind: i32, stroke_color: i32) {
    let mut bgcolor = get_color_from_int(fill.area_color);
    let default_bgcolor = match kind {
        record::RECTANGLE => get_color_from_int(11599871),
        _ => get_color_from_int(12632256),
    };
    if fill.is_transparent {
        bgcolor = bgcolor.with_alpha(0.5);
    }
    if !fill.is_solid {
        shape.fill.kind = FillType::None;
    } else if fill.area_color == stroke_color {
        bgcolor = color4d(shape.stroke.color);
        shape.fill.kind = FillType::Outline;
    } else if bgcolor.with_alpha(1.0) == default_bgcolor {
        shape.fill.kind = FillType::Background;
    } else {
        shape.fill.kind = FillType::Color;
    }
    shape.fill.color = color_of(bgcolor);
    if fill.area_color == stroke_color && shape.stroke.width == mils_to_iu(1.0) {
        shape.stroke.width = -1;
    }
    if shape.kind == ShapeKind::Circle && shape.stroke.width == 0 && shape.radius() <= mils_to_iu(10.0) {
        shape.fill.kind = FillType::Outline;
    }
}

pub fn set_text_positioning(text: &mut EdaText, justification: i32, orientation: i32) {
    let vertical = match justification {
        justification::CENTER_LEFT | justification::CENTER_CENTER | justification::CENTER_RIGHT => VAlign::Center,
        justification::TOP_LEFT | justification::TOP_CENTER | justification::TOP_RIGHT => VAlign::Top,
        _ => VAlign::Bottom,
    };
    let mut horizontal = match justification {
        justification::BOTTOM_CENTER | justification::CENTER_CENTER | justification::TOP_CENTER => HAlign::Center,
        justification::BOTTOM_RIGHT | justification::CENTER_RIGHT | justification::TOP_RIGHT => HAlign::Right,
        _ => HAlign::Left,
    };
    let angle = match orientation {
        orientation::LEFTWARDS => {
            horizontal = horizontal.flipped();
            0.0
        }
        orientation::UPWARDS => 90.0,
        orientation::DOWNWARDS => {
            horizontal = horizontal.flipped();
            90.0
        }
        _ => 0.0,
    };
    text.v_align = vertical;
    text.h_align = horizontal;
    text.angle = angle;
}

pub fn adjust_field_for_symbol_orientation(text: &mut EdaText, symbol_orientation: i32, is_mirrored: bool) {
    let is_horizontal = text.angle == 0.0;
    if symbol_orientation == 1 {
        if is_horizontal {
            text.h_align = text.h_align.flipped();
        }
        text.angle = if is_horizontal { 90.0 } else { 0.0 };
    } else if symbol_orientation == 2 {
        text.h_align = text.h_align.flipped();
    } else if symbol_orientation == 3 {
        if !is_horizontal {
            text.h_align = text.h_align.flipped();
        }
        text.angle = if is_horizontal { 90.0 } else { 0.0 };
    }
    if is_mirrored {
        text.h_align = text.h_align.flipped();
    }
}

pub fn adjust_text_for_symbol_orientation(text: &mut EdaText, symbol_orientation: i32, is_mirrored: bool) {
    let rotations = symbol_orientation % 4;
    if is_mirrored {
        if text.angle == 0.0 {
            text.h_align = text.h_align.flipped();
        } else {
            text.v_align = text.v_align.flipped();
        }
    }
    for _ in 0..rotations {
        text_rotate90(text, true);
    }
}

pub fn fixup_symbol_pin_name_numbers(symbol: &mut LibSymbol) {
    let mut names_visible = false;
    let mut numbers_visible = false;
    for item in &symbol.items {
        if let LibItem::Pin(pin) = item {
            if pin.name_text_size > 0 && !pin.name.is_empty() {
                names_visible = true;
            }
            if pin.number_text_size > 0 && !pin.number.is_empty() {
                numbers_visible = true;
            }
        }
    }
    if !names_visible {
        for item in &mut symbol.items {
            if let LibItem::Pin(pin) = item {
                pin.name_text_size = mils_to_iu(DEFAULT_PINNAME_SIZE);
            }
        }
        symbol.show_pin_names = false;
    }
    if !numbers_visible {
        for item in &mut symbol.items {
            if let LibItem::Pin(pin) = item {
                pin.number_text_size = mils_to_iu(DEFAULT_PINNUM_SIZE);
            }
        }
        symbol.show_pin_numbers = false;
    }
}

pub fn fixup_draw_items(symbol: &mut LibSymbol, max_error: i32) {
    let bbox_of = |symbol: &LibSymbol, item: &LibItem| match item {
        LibItem::Shape(shape) => shape_bbox(shape, max_error),
        LibItem::Text(text) => text_bbox(&text.text, &text.text.text),
        LibItem::TextBox(text_box) => text_box_bbox(text_box, max_error),
        LibItem::Pin(pin) => lib_pin_bbox(pin, symbol, true),
    };
    let mut top: Vec<usize> = Vec::new();
    let mut bottom: Vec<usize> = Vec::new();
    for (index, item) in symbol.items.iter().enumerate() {
        match item {
            LibItem::Shape(shape) if shape.fill.kind == FillType::Color => top.push(index),
            _ => bottom.push(index),
        }
    }
    let mut changes = Vec::new();
    for index in top {
        let outer = bbox_of(symbol, &symbol.items[index]);
        for &other in &bottom {
            if outer.contains_box(&bbox_of(symbol, &symbol.items[other])) {
                changes.push(index);
                break;
            }
        }
    }
    for index in changes {
        if let LibItem::Shape(shape) = &mut symbol.items[index] {
            shape.fill.kind = FillType::Background;
        }
    }
}

pub fn ellipse_to_beziers(center: V2, major: i32, minor: i32, start: EdaAngle, end: EdaAngle) -> Vec<[V2; 4]> {
    let ellipse = Ellipse {
        center: GeomV2D::new(f64::from(center.x), f64::from(center.y)),
        major_radius: f64::from(major),
        minor_radius: f64::from(minor),
        rotation: ANGLE_0,
        start_angle: start,
        end_angle: end,
    };
    let mut beziers: Vec<Bezier> = Vec::new();
    transform_ellipse_to_beziers(&ellipse, &mut beziers);
    let to_int = |p: GeomV2D| V2::new(p.x as i32, p.y as i32);
    beziers.into_iter().map(|b| [to_int(b.start), to_int(b.c1), to_int(b.c2), to_int(b.end)]).collect()
}

pub fn bezier_poly(points: &[V2]) -> Vec<V2> {
    let control: Vec<V2D> = points.iter().map(|p| V2D::new(f64::from(p.x), f64::from(p.y))).collect();
    flatten(control, 10.0).into_iter().map(|p| V2::new(ki_round(p.x), ki_round(p.y))).collect()
}
