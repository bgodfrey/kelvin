// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_common.cpp, common/stroke_params.cpp
// (STROKE_PARAMS::Format), common/eda_text.cpp (EDA_TEXT::Format) and common/io/kicad/kicad_io_utils.cpp (FormatBool).

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sexpr::Writer;

use super::line_ending::write_line_endings;
use super::common::{Color, EdaText, Fill, FillType, HAlign, Stroke, VAlign};
use super::format::{format_double, format_iu, ki_round};
use super::shape::{Shape, ShapeKind};

pub fn format_bool(w: &mut Writer, key: &str, value: bool) {
    w.open(key).sym(if value { "yes" } else { "no" }).close();
}

pub fn iu(w: &mut Writer, value: i32) {
    w.sym(&format_iu(value));
}

pub fn xy(w: &mut Writer, point: V2, invert_y: bool) {
    iu(w, point.x);
    iu(w, if invert_y { -point.y } else { point.y });
}

fn color(w: &mut Writer, color: Color) {
    w.sym(&ki_round(color.r * 255.0).to_string());
    w.sym(&ki_round(color.g * 255.0).to_string());
    w.sym(&ki_round(color.b * 255.0).to_string());
    w.sym(&format_double(color.a));
}

pub fn write_color(w: &mut Writer, value: Color) {
    w.open("color");
    color(w, value);
    w.close();
}

pub fn write_stroke(w: &mut Writer, stroke: &Stroke) {
    w.open("stroke");
    w.open("width");
    iu(w, stroke.width);
    w.close();
    w.open("type").sym(stroke.style.token()).close();
    if stroke.color != Color::UNSPECIFIED {
        write_color(w, stroke.color);
    }
    w.close();
}

pub fn write_fill(w: &mut Writer, fill: &Fill) {
    let kind = match fill.kind {
        FillType::None => "none",
        FillType::Outline => "outline",
        FillType::Background => "background",
        FillType::Color => "color",
        FillType::Hatch => "hatch",
        FillType::ReverseHatch => "reverse_hatch",
        FillType::CrossHatch => "cross_hatch",
    };
    w.open("fill");
    w.open("type").sym(kind).close();
    if matches!(fill.kind, FillType::Color | FillType::Hatch | FillType::ReverseHatch | FillType::CrossHatch) {
        write_color(w, fill.color);
    }
    w.close();
}

pub fn write_effects(w: &mut Writer, text: &EdaText) {
    w.open("effects");
    w.open("font");
    if !text.font.is_empty() {
        w.open("face").string(&text.font).close();
    }
    w.open("size");
    iu(w, text.size.y);
    iu(w, text.size.x);
    w.close();
    if text.line_spacing != 1.0 {
        w.open("line_spacing").sym(&format_double(text.line_spacing)).close();
    }
    if text.thickness != 0 {
        w.open("thickness");
        iu(w, text.thickness);
        w.close();
    }
    if text.bold {
        format_bool(w, "bold", true);
    }
    if text.italic {
        format_bool(w, "italic", true);
    }
    if text.color != Color::UNSPECIFIED {
        write_color(w, text.color);
    }
    w.close();
    if text.mirrored || text.h_align != HAlign::Center || text.v_align != VAlign::Center {
        w.open("justify");
        match text.h_align {
            HAlign::Left => {
                w.sym("left");
            }
            HAlign::Right => {
                w.sym("right");
            }
            HAlign::Center => {}
        }
        match text.v_align {
            VAlign::Top => {
                w.sym("top");
            }
            VAlign::Bottom => {
                w.sym("bottom");
            }
            VAlign::Center => {}
        }
        if text.mirrored {
            w.sym("mirror");
        }
        w.close();
    }
    if !text.hyperlink.is_empty() {
        w.open("href").string(&text.hyperlink).close();
    }
    w.close();
}

fn finish_shape(w: &mut Writer, shape: &Shape) {
    write_stroke(w, &shape.stroke);
    write_line_endings(w, &shape.endings);
    write_fill(w, &shape.fill);
    if shape.uuid != Kiid::NIL {
        w.open("uuid").string(&shape.uuid.to_string()).close();
    }
    w.close();
}

fn point(w: &mut Writer, name: &str, value: V2, invert_y: bool) {
    w.open(name);
    xy(w, value, invert_y);
    w.close();
}

pub fn write_shape(w: &mut Writer, shape: &Shape, invert_y: bool) {
    let open = |w: &mut Writer, name: &str| {
        w.open(name);
        if shape.private {
            w.sym("private");
        }
    };
    match shape.kind {
        ShapeKind::Arc => {
            open(w, "arc");
            point(w, "start", shape.start, invert_y);
            point(w, "mid", shape.arc_mid(), invert_y);
            point(w, "end", shape.end, invert_y);
        }
        ShapeKind::Circle => {
            open(w, "circle");
            point(w, "center", shape.start, invert_y);
            w.open("radius");
            iu(w, shape.radius());
            w.close();
        }
        ShapeKind::Rectangle => {
            open(w, "rectangle");
            point(w, "start", shape.start, invert_y);
            point(w, "end", shape.end, invert_y);
            if shape.corner_radius > 0 {
                w.open("radius");
                iu(w, shape.corner_radius);
                w.close();
            }
        }
        ShapeKind::Bezier => {
            open(w, "bezier");
            w.open("pts");
            for pt in [shape.start, shape.bezier_c1, shape.bezier_c2, shape.end] {
                point(w, "xy", pt, invert_y);
            }
            w.close();
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            let arc = shape.kind == ShapeKind::EllipseArc;
            let e = shape.ellipse;
            open(w, if arc { "ellipse_arc" } else { "ellipse" });
            point(w, "center", e.center, invert_y);
            for (name, radius) in [("major_radius", e.major), ("minor_radius", e.minor)] {
                w.open(name);
                iu(w, radius);
                w.close();
            }
            let angles = [("rotation_angle", e.rotation), ("start_angle", e.start), ("end_angle", e.end)];
            for (name, degrees) in angles.into_iter().take(if arc { 3 } else { 1 }) {
                w.open(name);
                w.sym(&super::format::format_angle(degrees));
                w.close();
            }
        }
        ShapeKind::Poly => {
            open(w, "polyline");
            w.open("pts");
            for &pt in &shape.points {
                point(w, "xy", pt, invert_y);
            }
            w.close();
        }
    }
    finish_shape(w, shape);
}
