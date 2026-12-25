// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawDimension: the origin, end and height steps, and the motion
// that sets the orientation of an orthogonal dimension and the height of an aligned and an orthogonal one). The
// geometry of the preview comes from the engine's dimension, which is the one that the command commits.

use std::f64::consts::FRAC_PI_2;

use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::geometry_utils::get_vector_snapped45;
use kelvin_engine::pcb::dimension::DimensionKind;
use kelvin_engine::pcb::dimension_geom::{DimShape, dimension_shapes};
use rune::{El, Shape, canvas};
use serde_json::{Value, json};

use super::draw::{Draw, Kind, circle, halo_stroke, layer};
use super::draw_marks;
use super::measure::{dimension_label, units};
use super::{canvas as view_canvas, editor, screen};
use crate::shell::{State, View};

pub fn two_steps(kind: Kind) -> bool {
    matches!(kind, Kind::DimAligned | Kind::DimOrthogonal)
}

pub fn free_height(d: &Draw) -> bool {
    match (d.kind, &d.points[..]) {
        (Kind::DimAligned, [start, end]) => start.x != end.x && start.y != end.y,
        _ => false,
    }
}

pub fn follow(d: &mut Draw, cursor: V2, constrain: bool) {
    let Some(&start) = d.points.first() else { return };
    let Some(&end) = d.points.get(1) else {
        d.end = if d.kind == Kind::DimCenter || constrain { start + get_vector_snapped45(cursor - start, false) } else { cursor };
        if d.kind == Kind::DimOrthogonal {
            let bounds = Box2I::from_size(start, d.end - start);
            d.vertical = bounds.width() < bounds.height();
        }
        return;
    };
    match d.kind {
        Kind::DimAligned => {
            let angle = f64::from(end.y - start.y).atan2(f64::from(end.x - start.x)) + FRAC_PI_2;
            let delta = cursor - end;
            d.height = (f64::from(delta.x) * angle.cos() + f64::from(delta.y) * angle.sin()) as i32;
        }
        Kind::DimOrthogonal => {
            let bounds = Box2I::from_size(start, end - start);
            if !bounds.contains(cursor) {
                let direction = cursor - bounds.centre();
                d.vertical = if bounds.width() == 0 {
                    true
                } else if bounds.height() == 0 {
                    false
                } else if cursor.x > bounds.left() && cursor.x < bounds.right() {
                    false
                } else if cursor.y > bounds.top() && cursor.y < bounds.bottom() {
                    true
                } else {
                    direction.y.abs() < direction.x.abs()
                };
            }
            let offset = cursor - start;
            d.height = if d.vertical { offset.x } else { offset.y };
        }
        _ => {}
    }
}

pub fn command(kind: Kind) -> &'static str {
    match kind {
        Kind::DimAligned => "board.add_dimension_aligned",
        Kind::DimOrthogonal => "board.add_dimension_orthogonal",
        Kind::DimCenter => "board.add_dimension_center",
        Kind::DimLeader => "board.add_dimension_leader",
        _ => "board.add_dimension_radial",
    }
}

fn point(p: V2) -> Value {
    json!([p.x, p.y])
}

pub fn args(d: &Draw) -> Option<Value> {
    let mut args = base_args(d)?;
    if !matches!(d.kind, Kind::DimCenter | Kind::DimLeader) {
        args["arrow_direction"] = json!(if d.inward { "inward" } else { "outward" });
    }
    Some(args)
}

fn base_args(d: &Draw) -> Option<Value> {
    let &start = d.points.first()?;
    Some(match (d.kind, d.points.get(1)) {
        (Kind::DimAligned, Some(&end)) => json!({ "start": point(start), "end": point(end), "height": d.height }),
        (Kind::DimAligned, None) => json!({ "start": point(start), "end": point(d.end), "height": 0 }),
        (Kind::DimOrthogonal, Some(&end)) => json!({ "start": point(start), "end": point(end), "height": d.height, "vertical": d.vertical }),
        (Kind::DimOrthogonal, None) => json!({ "start": point(start), "end": point(d.end), "height": 0, "vertical": d.vertical }),
        (Kind::DimLeader, _) => json!({ "start": point(start), "end": point(d.end) }),
        _ => json!({ "center": point(start), "end": point(d.end) }),
    })
}

pub fn overlay(s: &State, d: &Draw, mut out: Vec<El>) -> Vec<El> {
    let Some((name, _)) = layer(s, d) else { return out };
    let Some(mut args) = args(d) else { return out };
    args["layer"] = json!(name);
    let footprint = s.ui.view == View::Footprint;
    if footprint {
        args["document"] = json!(s.footprint_editor.open);
    }
    let c = &s.theme.c;
    let scale = view_canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let halo = rune::Color { a: 0.7, ..c.ground };
    let ink = s.layer_color(s.doc.active_layer).alpha(1.0);
    let ends: Vec<[f32; 2]> = d.points.iter().chain(std::iter::once(&d.end)).map(|&p| to_screen(p)).collect();
    let fallback = |out: Vec<El>| {
        let Some(&start) = d.points.first() else { return out };
        let measured = f64::from(d.end.x - start.x).hypot(f64::from(d.end.y - start.y));
        let shape = if d.points.len() > 1 && d.height != 0 {
            let (dx, dy) = (f64::from(d.end.x - start.x), f64::from(d.end.y - start.y));
            let length = dx.hypot(dy).max(1.0);
            let off = V2::new((-dy / length * f64::from(d.height)) as i32, (dx / length * f64::from(d.height)) as i32);
            let (a, b) = (start + off, d.end + off);
            let shape = halo_stroke(Shape::new(), vec![to_screen(start), to_screen(a)], false, draw_marks::PREVIEW_OUTLINE, ink, halo);
            let shape = halo_stroke(shape, vec![to_screen(d.end), to_screen(b)], false, draw_marks::PREVIEW_OUTLINE, ink, halo);
            halo_stroke(shape, vec![to_screen(a), to_screen(b)], false, draw_marks::PREVIEW_OUTLINE, ink, halo)
        } else {
            halo_stroke(Shape::new(), vec![to_screen(start), to_screen(d.end)], false, draw_marks::PREVIEW_OUTLINE, ink, halo)
        };
        let shape = draw_marks::markers(shape, &ends, ink, halo);
        let mut out = out;
        out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
        let [at_x, at_y] = to_screen(d.end);
        out.push(draw_marks::value_pill(s, dimension_label("", measured, units(s), true), [at_x + 10.0, at_y - 22.0]));
        out
    };
    let Some(engine) = s.engine.as_ref() else { return fallback(out) };
    let Ok(dimension) = engine.dimension_preview(command(d.kind), &args) else { return fallback(out) };
    let board = if footprint { s.footprint_editor.board.as_ref() } else { engine.design().board.as_ref().map(|(_, board)| &**board) };
    let Some(board) = board else { return fallback(out) };
    let stroke = draw_marks::stroke(dimension.line_thickness as f32, scale);
    let mut shape = Shape::new();
    let mut drawn = false;
    for part in dimension_shapes(board, None, &dimension) {
        drawn = true;
        shape = match part {
            DimShape::Segment(segment) => halo_stroke(shape, vec![to_screen(segment.a), to_screen(segment.b)], false, stroke, ink, halo),
            DimShape::Circle(center, radius) => halo_stroke(shape, circle(to_screen(center), radius as f32 * scale), true, stroke, ink, halo),
        };
    }
    if !drawn {
        return fallback(out);
    }
    shape = draw_marks::markers(shape, &ends, ink, halo);
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    if !matches!(dimension.kind, DimensionKind::Center) {
        let label = dimension.text.base.text;
        let [at_x, at_y] = to_screen(dimension.text.base.pos);
        let half = label.chars().count() as f32 * 3.4;
        out.push(draw_marks::value_pill(s, label, [at_x - half, at_y - 18.0]));
    }
    out
}
