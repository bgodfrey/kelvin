use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item_bbox::{pad_bbox, track_bbox};
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CRTYD, B_CU, EDGE_CUTS, F_CRTYD};
use crate::pcb::shape::ShapeType;
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::{EdaAngle, rotate_point_about};
use crate::pcb::units::mm_to_iu;

use super::super::FabError;
use super::{Side, Source, invalid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub quarters: u32,
    pub delta: V2,
}

impl Turn {
    pub fn degrees(self) -> f64 {
        f64::from(self.quarters % 4) * 90.0
    }

    pub fn point(self, point: V2) -> V2 {
        rotate_point_about(point, V2::ZERO, EdaAngle(self.degrees())) + self.delta
    }

    pub fn back(self, point: V2) -> V2 {
        rotate_point_about(point - self.delta, V2::ZERO, EdaAngle(-self.degrees()))
    }

    pub fn rect(self, rect: &Box2I) -> Box2I {
        Box2I::by_corners(self.point(rect.origin()), self.point(rect.end()))
    }

    pub fn back_rect(self, rect: &Box2I) -> Box2I {
        Box2I::by_corners(self.back(rect.origin()), self.back(rect.end()))
    }

    pub fn poly(self, poly: &ShapePolySet) -> ShapePolySet {
        let mut turned = poly.clone();
        if !self.quarters.is_multiple_of(4) {
            turned.rotate(GeomAngle::degrees(self.degrees()), V2::ZERO);
        }
        turned.move_by(self.delta);
        turned
    }
}

#[derive(Debug, Clone)]
pub(super) struct Obstacle {
    pub copper: bool,
    pub bbox: Box2I,
    segment: Option<(V2, V2, i32)>,
    drill: Option<(V2, i32)>,
    pub label: String,
}

impl Obstacle {
    pub fn meets(&self, rect: &Box2I) -> bool {
        if !self.bbox.intersects(rect) {
            return false;
        }
        let Some((from, to, half)) = self.segment else { return true };
        let wide = rect.inflated_by(half);
        let length = (f64::from(to.x) - f64::from(from.x)).hypot(f64::from(to.y) - f64::from(from.y));
        let steps = (length / f64::from(mm_to_iu(0.1))).ceil().max(1.0) as i32;
        (0..=steps).any(|step| {
            let part = f64::from(step) / f64::from(steps);
            let along = |a: i32, b: i32| (f64::from(a) + (f64::from(b) - f64::from(a)) * part).round() as i32;
            wide.contains(V2::new(along(from.x, to.x), along(from.y, to.y)))
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Overhang {
    pub poly: ShapePolySet,
    pub label: String,
}

pub(super) struct Prepared {
    pub outline: ShapePolySet,
    pub bbox: Box2I,
    pub rectangular: bool,
    pub obstacles: Vec<Obstacle>,
    pub overhangs: Vec<Overhang>,
    pub back_parts: bool,
}

fn rectangle(rect: &Box2I) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    let outline = poly.new_outline();
    for point in [rect.origin(), V2::new(rect.right(), rect.top()), rect.end(), V2::new(rect.left(), rect.bottom())] {
        poly.append(point, outline, -1);
    }
    poly
}

pub(super) fn rectangle_set(rect: &Box2I) -> ShapePolySet {
    rectangle(rect)
}

fn extent(footprint: &Footprint, max_error: i32) -> Option<ShapePolySet> {
    let mut shape = courtyard(footprint, F_CRTYD);
    let back = courtyard(footprint, B_CRTYD);
    if back.outline_count() > 0 {
        shape.boolean_add(&back);
    }
    if shape.outline_count() > 0 {
        return Some(shape);
    }
    let mut pads = footprint.pads.iter().map(|pad| pad_bbox(pad, max_error));
    let mut all = pads.next()?;
    for pad in pads {
        all.merge(&pad);
    }
    Some(rectangle(&all))
}

fn is_rectangle(outline: &ShapePolySet, bbox: &Box2I) -> bool {
    let slack = mm_to_iu(0.01);
    let on_edge = |point: &V2| (point.x - bbox.left()).abs() <= slack || (point.x - bbox.right()).abs() <= slack || (point.y - bbox.top()).abs() <= slack || (point.y - bbox.bottom()).abs() <= slack;
    let corner = |x: i32, y: i32| outline.coutline(0).cpoints().iter().any(|point| (point.x - x).abs() <= slack && (point.y - y).abs() <= slack);
    outline.outline_count() == 1
        && outline.coutline(0).cpoints().iter().all(on_edge)
        && corner(bbox.left(), bbox.top())
        && corner(bbox.right(), bbox.top())
        && corner(bbox.left(), bbox.bottom())
        && corner(bbox.right(), bbox.bottom())
}

fn with_quarters(center: V2, radius: i32, max_error: i32) -> ShapePolySet {
    let mut chain = ShapeLineChain::new();
    let diagonal = (f64::from(radius) * std::f64::consts::FRAC_1_SQRT_2).round() as i32;
    let ends = [V2::new(radius, 0), V2::new(0, radius), V2::new(-radius, 0), V2::new(0, -radius), V2::new(radius, 0)];
    for quarter in ends.windows(2) {
        let middle = V2::new((quarter[0].x + quarter[1].x).signum() * diagonal, (quarter[0].y + quarter[1].y).signum() * diagonal);
        chain.append_arc_with_error(&ShapeArc::new(center + quarter[0], center + middle, center + quarter[1], 0), max_error);
    }
    chain.set_closed(true);
    let mut outline = ShapePolySet::new();
    outline.add_outline(&chain);
    outline
}

fn with_arcs(board: &Board, faceted: ShapePolySet) -> ShapePolySet {
    if faceted.outline_count() != 1 || faceted.hole_count(0) != 0 || board.footprints.iter().any(|footprint| footprint.drawings.iter().any(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.layer == EDGE_CUTS))) {
        return faceted;
    }
    let shapes: Vec<_> = board
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.layer == EDGE_CUTS => Some(&shape.base),
            _ => None,
        })
        .collect();
    if let [circle] = shapes[..]
        && circle.shape == ShapeType::Circle
    {
        return with_quarters(circle.start, circle.radius(), board.design.max_error);
    }
    if shapes.iter().any(|shape| !matches!(shape.shape, ShapeType::Segment | ShapeType::Arc)) || shapes.iter().all(|shape| shape.shape != ShapeType::Arc) {
        return faceted;
    }
    let epsilon = i64::from(mm_to_iu(0.01));
    let near = |a: V2, b: V2| (a - b).squared_euclidean_norm() <= epsilon * epsilon;
    let max_error = board.design.max_error;
    let mut used = vec![false; shapes.len()];
    let mut chain = ShapeLineChain::new();
    let mut here = shapes[0].start;
    chain.append(here, false);
    for _ in 0..shapes.len() {
        let Some(next) = (0..shapes.len()).find(|&index| !used[index] && (near(shapes[index].start, here) || near(shapes[index].end, here))) else {
            return faceted;
        };
        used[next] = true;
        let shape = shapes[next];
        let forward = near(shape.start, here);
        let (from, to) = if forward { (here, shape.end) } else { (here, shape.start) };
        if shape.shape == ShapeType::Arc {
            chain.append_arc_with_error(&ShapeArc::new(from, shape.arc_mid(), to, 0), max_error);
        } else {
            chain.append(to, false);
        }
        here = to;
    }
    if !near(here, shapes[0].start) {
        return faceted;
    }
    chain.set_closed(true);
    let mut outline = ShapePolySet::new();
    outline.add_outline(&chain);
    if outline.bbox(0) != faceted.bbox(0) {
        return faceted;
    }
    outline
}

impl Prepared {
    pub fn of(source: &Source) -> Result<Prepared, FabError> {
        let board: &Board = source.board;
        let (closed, outline) = board_polygon_outlines(board, false);
        if !closed || outline.outline_count() == 0 {
            return invalid(format!("the outline of {} on Edge.Cuts is not closed", source.name));
        }
        let outline = with_arcs(board, outline);
        let bbox = outline.bbox(0);
        let rectangular = is_rectangle(&outline, &bbox);
        let max_error = board.design.max_error;
        let mut obstacles = Vec::new();
        for track in &board.tracks {
            let net = |code: i32| board.net_name(code).to_string();
            let (segment, drill, label) = match track {
                BoardTrack::Track(track) => (track.mid.is_none().then_some((track.start, track.end, track.width / 2)), None, format!("a track of {}", net(track.net))),
                BoardTrack::Via(via) => (None, Some((via.pos, via.drill_value(&board.legacy, board.net_name(via.net)) / 2)), format!("a via of {}", net(via.net))),
            };
            obstacles.push(Obstacle { copper: true, bbox: track_bbox(board, track), segment, drill, label });
        }
        let mut overhangs = Vec::new();
        let mut back_parts = false;
        for footprint in &board.footprints {
            let reference = footprint.reference().to_string();
            back_parts |= footprint.layer == B_CU && !footprint.pads.is_empty();
            for pad in &footprint.pads {
                let size = pad.padstack.drill.size;
                let drill = (size.x > 0).then(|| (pad.pos, size.x.max(size.y) / 2));
                obstacles.push(Obstacle { copper: true, bbox: pad_bbox(pad, max_error), segment: None, drill, label: format!("pad {} of {reference}", pad.number) });
            }
            let Some(shape) = extent(footprint, max_error) else { continue };
            let reach = shape.bbox(0);
            obstacles.push(Obstacle { copper: false, bbox: reach, segment: None, drill: None, label: reference.clone() });
            if !bbox.contains_box(&reach) {
                overhangs.push(Overhang { poly: shape, label: reference });
            }
        }
        Ok(Prepared { outline, bbox, rectangular, obstacles, overhangs, back_parts })
    }

    pub fn turned_bbox(&self, quarters: u32) -> Box2I {
        Turn { quarters, delta: V2::ZERO }.rect(&self.bbox)
    }

    pub fn drilled_within(&self, turn: Turn, point: V2, reach: i32) -> bool {
        let local = turn.back(point);
        self.obstacles.iter().filter_map(|obstacle| obstacle.drill).any(|(centre, radius)| (f64::from(centre.x) - f64::from(local.x)).hypot(f64::from(centre.y) - f64::from(local.y)) < f64::from(radius) + f64::from(reach))
    }

    pub fn blocking(&self, turn: Turn, rect: &Box2I, copper_only: bool) -> Vec<&str> {
        let local = turn.back_rect(rect);
        self.obstacles.iter().filter(|obstacle| (!copper_only || obstacle.copper) && obstacle.meets(&local)).map(|obstacle| obstacle.label.as_str()).collect()
    }
}

fn crossings(poly: &ShapePolySet, horizontal: bool, at: i32) -> Vec<i32> {
    let mut found = Vec::new();
    for polygon in poly.cpolygons() {
        let Some(chain) = polygon.first() else { continue };
        let points = chain.cpoints();
        for (index, &from) in points.iter().enumerate() {
            let to = points[(index + 1) % points.len()];
            let (a, b, c, d) = if horizontal { (from.y, to.y, from.x, to.x) } else { (from.x, to.x, from.y, to.y) };
            if (a <= at) != (b <= at) {
                let part = (f64::from(at) - f64::from(a)) / (f64::from(b) - f64::from(a));
                found.push((f64::from(c) + (f64::from(d) - f64::from(c)) * part).round() as i32);
            }
        }
    }
    found
}

pub(super) fn outer_edge(outline: &ShapePolySet, side: Side, at: i32) -> Option<i32> {
    let found = crossings(outline, matches!(side, Side::Left | Side::Right), at);
    if matches!(side, Side::Left | Side::Top) { found.into_iter().min() } else { found.into_iter().max() }
}

pub(super) fn first_beyond(outline: &ShapePolySet, side: Side, at: i32, edge: i32) -> Option<i32> {
    let found = crossings(outline, matches!(side, Side::Left | Side::Right), at);
    if matches!(side, Side::Left | Side::Top) { found.into_iter().filter(|&c| c <= edge).max() } else { found.into_iter().filter(|&c| c >= edge).min() }
}
