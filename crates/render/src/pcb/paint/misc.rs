// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (Draw dispatch, draw FOOTPRINT, PCB_TARGET, PCB_POINT, PCB_BOARD_OUTLINE),
// pcbnew/footprint.cpp (ViewGetLayers, ViewGetLOD), pcbnew/pcb_point.cpp (ViewGetLayers, ViewGetLOD), and the board outline
// that pcbnew/convert_shape_list_to_polygon.cpp chains from Edge.Cuts.

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{F_CU, EDGE_CUTS};
use kelvin_engine::pcb::point::Point;
use kelvin_engine::pcb::shape::{EdaShape, ShapeType};
use kelvin_engine::pcb::target::Target;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::settings::layer_ids::*;

use super::gal::Prim;
use super::geometry::*;
use super::shape::{bezier_points, poly_outlines, rect_corners, rounded_rect_outline};
use super::{deps, ItemId, Painter, LOD_SHOW};
use crate::pcb::color::ItemClass;
use crate::scene::Shape;
use crate::pcb::layers::*;

fn footprint_index(item: ItemId) -> Option<usize> {
    match item {
        ItemId::Footprint(f) | ItemId::FpPad(f, _) | ItemId::FpDrawing(f, _) | ItemId::FpField(f, _) | ItemId::FpZone(f, _) | ItemId::FpPoint(f, _) => Some(f),
        _ => None,
    }
}

pub fn paint_item(painter: &mut Painter, item: ItemId) -> (Vec<Prim>, u8) {
    let board = painter.st.board;
    painter.net_color = 0;
    painter.transparency = footprint_index(item).and_then(|f| painter.st.forced_transparency.get(f)).copied().unwrap_or(0);
    painter.tint = footprint_index(item).and_then(|f| painter.st.footprint_tints.get(f)).copied().unwrap_or(0);
    match item {
        ItemId::Track(i) => match &board.tracks[i] {
            BoardTrack::Track(t) => {
                painter.connected(t.net);
                painter.paint_track(t)
            }
            BoardTrack::Via(v) => {
                painter.connected(v.net);
                painter.paint_via(v)
            }
        },
        ItemId::Drawing(i) => {
            painter.connected_shape(&board.drawings[i]);
            painter.paint_drawing(&board.drawings[i], None)
        }
        ItemId::Zone(i) => {
            painter.connected(board.zones[i].net);
            painter.paint_zone(&board.zones[i], None)
        }
        ItemId::Point(i) => painter.paint_point(&board.points[i]),
        ItemId::Footprint(f) => painter.paint_footprint(&board.footprints[f]),
        ItemId::FpPad(f, i) => {
            let fp = &board.footprints[f];
            painter.connected(fp.pads[i].net);
            painter.paint_pad(&fp.pads[i], fp);
        }
        ItemId::FpDrawing(f, i) => {
            let fp = &board.footprints[f];
            painter.paint_drawing(&fp.drawings[i], Some(fp));
        }
        ItemId::FpField(f, i) => {
            let fp = &board.footprints[f];
            let field = &fp.fields[i];
            painter.paint_text(&field.text, Some(fp), Some(field.id));
        }
        ItemId::FpZone(f, i) => {
            let fp = &board.footprints[f];
            painter.connected(fp.zones[i].net);
            painter.paint_zone(&fp.zones[i], Some(fp));
        }
        ItemId::FpPoint(f, i) => painter.paint_point(&board.footprints[f].points[i]),
        ItemId::BoardOutline => painter.paint_board_outline(),
    }
    painter.take()
}

impl Painter<'_> {
    fn connected_shape(&mut self, drawing: &Drawing) {
        if let Drawing::Shape(shape) = drawing
            && shape.layer.is_copper()
        {
            self.connected(shape.net);
        }
    }

    pub fn paint_drawing(&mut self, drawing: &Drawing, fp: Option<&Footprint>) {
        match drawing {
            Drawing::Shape(s) => self.paint_shape(s, fp),
            Drawing::Text(t) => self.paint_text(t, fp, None),
            Drawing::Dimension(d) => self.paint_dimension(d, fp),
            Drawing::Target(t) => self.paint_target(t),
            Drawing::TextBox(t) => self.paint_textbox(t, fp, false),
            Drawing::Table(t) => self.paint_table(t, fp),
            Drawing::Barcode(b) => self.paint_barcode(b, fp),
            Drawing::ReferenceImage(i) => self.paint_reference_image(i, fp),
        }
    }

    fn paint_footprint(&mut self, fp: &Footprint) {
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY;
        if !self.is_layer_visible(fp.layer.0) {
            return;
        }
        let side = if fp.layer == F_CU { LAYER_FOOTPRINTS_FR } else { LAYER_FOOTPRINTS_BK };
        if !self.is_layer_visible(side) {
            return;
        }
        self.on(LAYER_ANCHOR, LAYER_ANCHOR, 1.5);
        self.gal.emit(Shape::Cross { center: fp.pos });
    }

    fn paint_target(&mut self, target: &Target) {
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        let layer = target.layer.0;
        self.on(layer, layer, LOD_SHOW);
        self.set_fill(false, true);
        self.gal.line_width = f64::from(super::shape::line_thickness(target.width));
        let s = f64::from(target.size);
        let (size, radius, angle) = if target.is_x { (2.0 * s / 3.0, s / 2.0, std::f64::consts::FRAC_PI_4) } else { (s / 2.0, s / 3.0, 0.0) };
        let p = |x: f64, y: f64| {
            let (c, si) = (angle.cos(), angle.sin());
            super::gal::v(f64::from(target.pos.x) + x * c - y * si, f64::from(target.pos.y) + x * si + y * c)
        };
        self.gal.draw_line(p(-size, 0.0), p(size, 0.0));
        self.gal.draw_line(p(0.0, -size), p(0.0, size));
        self.gal.draw_circle(target.pos, radius);
    }

    fn paint_point(&mut self, point: &Point) {
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY;
        if !self.is_layer_visible(LAYER_POINTS) || !self.is_layer_visible(point.layer.0) {
            return;
        }
        let view_layer = point_layer_for(point.layer.0);
        let size = f64::from(point.size) / 2.0;
        let c = point.pos;
        let d = size.round() as i32;
        self.on(view_layer, LAYER_POINTS, LOD_SHOW);
        self.set_fill(false, true);
        self.gal.line_width = super::gal::OUTLINE_WIDTH;
        self.gal.draw_line(c + V2::new(-d, -d), c + V2::new(d, d));
        self.gal.draw_line(c + V2::new(d, -d), c + V2::new(-d, d));
        self.gal.paint.layer = point.layer.0;
        self.gal.draw_circle(c, size / 2.0);
    }

    fn paint_board_outline(&mut self) {
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY;
        let loops = board_outline_loops(self.st.board, self.max_error);
        if loops.is_empty() {
            return;
        }
        self.on(LAYER_BOARD_OUTLINE_AREA, LAYER_BOARD_OUTLINE_AREA, LOD_SHOW);
        self.set_fill(true, false);
        for (outline, holes) in nest_loops(loops) {
            self.gal.emit(crate::scene::Shape::Polygon { outline, holes });
        }
    }
}

fn shape_points(shape: &EdaShape, max_error: i32) -> Option<Vec<V2>> {
    match shape.shape {
        ShapeType::Segment => Some(vec![shape.start, shape.end]),
        ShapeType::Arc => {
            let (s, sw) = arc_sweep(shape.arc_center, shape.start, shape.arc_mid(), shape.end);
            let r = len(shape.start - shape.arc_center);
            let n = segments_for(r, sw.abs(), max_error);
            let c = shape.arc_center;
            let mut pts: Vec<V2> = (0..=n)
                .map(|i| {
                    let a = s + sw * i as f64 / n as f64;
                    super::gal::v(f64::from(c.x) + r * a.cos(), f64::from(c.y) + r * a.sin())
                })
                .collect();
            pts[0] = shape.start;
            *pts.last_mut().expect("arc has points") = shape.end;
            Some(pts)
        }
        ShapeType::Bezier => Some(bezier_points(shape, max_error)),
        ShapeType::EllipseArc => Some(shape.ellipse_points(max_error)),
        _ => None,
    }
}

fn segments_for(radius: f64, sweep: f64, max_error: i32) -> usize {
    let err = f64::from(max_error.max(1));
    let step = if radius > err { 2.0 * (1.0 - err / radius).acos() } else { std::f64::consts::FRAC_PI_4 };
    ((sweep / step).ceil() as usize).max(2)
}

fn closed_loop(shape: &EdaShape, max_error: i32) -> Option<Vec<V2>> {
    match shape.shape {
        ShapeType::Circle => {
            let r = len(shape.end - shape.start);
            let n = segments_for(r, std::f64::consts::TAU, max_error);
            let c = shape.start;
            Some((0..n).map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                super::gal::v(f64::from(c.x) + r * a.cos(), f64::from(c.y) + r * a.sin())
            }).collect())
        }
        ShapeType::Rectangle if shape.corner_radius > 0 => Some(rounded_rect_outline(shape, max_error)),
        ShapeType::Rectangle => Some(rect_corners(shape).to_vec()),
        ShapeType::Ellipse => Some(shape.ellipse_points(max_error)),
        _ => None,
    }
}

pub fn board_outline_loops(board: &Board, max_error: i32) -> Vec<Vec<V2>> {
    let mut shapes: Vec<&EdaShape> = Vec::new();
    for d in board.drawings.iter().chain(board.footprints.iter().flat_map(|f| f.drawings.iter())) {
        if let Drawing::Shape(s) = d {
            if s.layer == EDGE_CUTS {
                shapes.push(&s.base);
            }
        }
    }
    let mut loops = Vec::new();
    let mut open: Vec<Vec<V2>> = Vec::new();
    for s in shapes {
        if s.shape == ShapeType::Poly {
            loops.extend(poly_outlines(s).into_iter().map(|(o, _)| o));
        } else if let Some(l) = closed_loop(s, max_error) {
            loops.push(l);
        } else if let Some(p) = shape_points(s, max_error) {
            open.push(p);
        }
    }
    let eps = i64::from(mm(0.02)).pow(2);
    let near = |a: V2, b: V2| i64::from(a.x - b.x).pow(2) + i64::from(a.y - b.y).pow(2) <= eps;
    while let Some(mut chain) = open.pop() {
        loop {
            let end = *chain.last().expect("chain has points");
            if chain.len() > 2 && near(end, chain[0]) {
                chain.pop();
                loops.push(chain);
                break;
            }
            let Some(i) = open.iter().position(|o| near(o[0], end) || near(*o.last().expect("points"), end)) else { break };
            let mut next = open.swap_remove(i);
            if !near(next[0], end) {
                next.reverse();
            }
            chain.extend_from_slice(&next[1..]);
        }
    }
    loops
}

fn contains(poly: &[V2], p: V2) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = f64::from(a.x) + (f64::from(p.y) - f64::from(a.y)) * (f64::from(b.x) - f64::from(a.x)) / (f64::from(b.y) - f64::from(a.y));
            if f64::from(p.x) < x {
                inside = !inside;
            }
        }
    }
    inside
}

pub fn nest_loops(loops: Vec<Vec<V2>>) -> Vec<(Vec<V2>, Vec<Vec<V2>>)> {
    let depth: Vec<usize> = loops
        .iter()
        .enumerate()
        .map(|(i, l)| loops.iter().enumerate().filter(|(j, o)| *j != i && contains(o, l[0])).count())
        .collect();
    let mut out: Vec<(usize, Vec<V2>, Vec<Vec<V2>>)> =
        loops.iter().enumerate().filter(|(i, _)| depth[*i] % 2 == 0).map(|(i, l)| (i, l.clone(), Vec::new())).collect();
    for (i, l) in loops.iter().enumerate().filter(|(i, _)| depth[*i] % 2 == 1) {
        if let Some(parent) = out.iter_mut().find(|(p, o, _)| depth[*p] + 1 == depth[i] && contains(o, l[0])) {
            parent.2.push(l.clone());
        }
    }
    out.into_iter().map(|(_, o, h)| (o, h)).collect()
}
