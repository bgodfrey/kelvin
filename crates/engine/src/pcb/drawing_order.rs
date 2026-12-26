// Port of KiCad 10.0.8 pcbnew/footprint.cpp (FOOTPRINT::cmp_drawings).

use super::item::Drawing;
use super::parser::FpFrame;
use super::shape::{ShapeType, poly_set_total_vertices, poly_set_vertices};
use super::trigo::rotate_point;
use crate::geom::V2;

pub(crate) fn cmp_drawings(a: &Drawing, b: &Drawing, frame: &FpFrame) -> bool {
    if a.kicad_type() != b.kicad_type() {
        return a.kicad_type() < b.kicad_type();
    }
    if a.layer() != b.layer() {
        return a.layer() < b.layer();
    }
    let compatible = crate::backplane::compatible();
    let pt = |p: V2, q: V2| if p.x != q.x { Some(p.x < q.x) } else if p.y != q.y { Some(p.y < q.y) } else { None };
    let size = pt;
    let placed = |p: V2| if compatible { rotate_point(p - frame.pos, -frame.orient) } else { p };
    let pt = |p: V2, q: V2| pt(placed(p), placed(q));
    match (a, b) {
        (Drawing::Shape(sa), Drawing::Shape(sb)) => {
            let (ea, eb) = (&sa.base, &sb.base);
            if ea.shape != eb.shape {
                return ea.shape < eb.shape;
            }
            if ea.shape != ShapeType::Poly {
                if let Some(r) = pt(ea.start, eb.start).or_else(|| pt(ea.end, eb.end)) {
                    return r;
                }
            }
            match ea.shape {
                ShapeType::Arc => {
                    if let Some(r) = if compatible { pt(ea.arc_mid(), eb.arc_mid()) } else { pt(ea.arc_center, eb.arc_center) } {
                        return r;
                    }
                }
                ShapeType::Bezier => {
                    if let Some(r) = pt(ea.bezier_c1, eb.bezier_c1).or_else(|| pt(ea.bezier_c2, eb.bezier_c2)) {
                        return r;
                    }
                }
                ShapeType::Ellipse | ShapeType::EllipseArc => {
                    let (a, b) = (ea.ellipse, eb.ellipse);
                    if let Some(r) = pt(a.center, b.center) {
                        return r;
                    }
                    let tenths = |degrees: f64| (degrees * 10.0).round() as i32;
                    let mut keys = vec![(a.major, b.major), (a.minor, b.minor), (tenths(a.rotation), tenths(b.rotation))];
                    if ea.shape == ShapeType::EllipseArc {
                        keys.extend([(tenths(a.start), tenths(b.start)), (tenths(a.end), tenths(b.end))]);
                    }
                    if let Some(&(x, y)) = keys.iter().find(|(x, y)| x != y) {
                        return x < y;
                    }
                }
                ShapeType::Poly => {
                    let (na, nb) = (poly_set_total_vertices(&ea.poly), poly_set_total_vertices(&eb.poly));
                    if na != nb {
                        return na < nb;
                    }
                    for (p, q) in poly_set_vertices(&ea.poly).zip(poly_set_vertices(&eb.poly)) {
                        if let Some(r) = pt(p, q) {
                            return r;
                        }
                    }
                }
                _ => {}
            }
            if ea.stroke.width != eb.stroke.width {
                return ea.stroke.width < eb.stroke.width;
            }
        }
        (Drawing::Text(ta), Drawing::Text(tb)) => {
            let (ea, eb) = (&ta.base, &tb.base);
            if let Some(r) = pt(ea.pos, eb.pos) {
                return r;
            }
            if ea.angle != eb.angle {
                return ea.angle < eb.angle;
            }
            if let Some(r) = size(ea.size, eb.size) {
                return r;
            }
            if ea.stroke_width != eb.stroke_width {
                return ea.stroke_width < eb.stroke_width;
            }
            if ea.bold != eb.bold {
                return !ea.bold;
            }
            if ea.italic != eb.italic {
                return !ea.italic;
            }
            if ea.mirrored != eb.mirrored {
                return !ea.mirrored;
            }
            if ea.line_spacing != eb.line_spacing {
                return ea.line_spacing < eb.line_spacing;
            }
            if ea.text != eb.text {
                return ea.text < eb.text;
            }
        }
        _ => {}
    }
    a.uuid() < b.uuid()
}
