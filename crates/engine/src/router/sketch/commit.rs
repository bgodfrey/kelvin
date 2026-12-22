// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::fieldsChanged, ripUp,
// isRouteShapeValid, insideCorridor, optimizeRun, roundCorners and commitPath).

use std::f64::consts::PI;

use crate::geom::box2::Box2I;
use crate::geom::direction45::CornerMode;
use crate::geom::shape::MIN_PRECISION_IU;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::{V2, V2D};
use crate::router::pns_item::{ItemId, ItemRef};
use crate::router::pns_line::Line;
use crate::router::pns_node::{NodeId, World};
use crate::router::pns_optimizer::{Optimizer, MERGE_COLINEAR, MERGE_OBTUSE, MERGE_SEGMENTS};
use crate::router::pns_via::Via;

use super::geometry::{diagonal, direction_of, exits_respected, mitered, sample_segment, simplify_exact, turn_allowed, turn_steps};
use super::search::{line_blocked, via_holes_clear};
use super::{Connection, FieldChange, Routed, SketchExit, SketchRouter};

pub(super) struct ActiveCorridor<'a> {
    pub path: &'a ShapeLineChain,
    pub half_width: i32,
    pub start_room: i32,
    pub end_room: i32,
}

pub(super) struct Track {
    pub width: i32,
    pub clearance: i32,
    pub hole_to_hole: i32,
}

pub(super) struct FoundRoute<'a> {
    pub runs: &'a [ShapeLineChain],
    pub run_layers: &'a [i32],
    pub vias: Vec<Via>,
    pub start_exits: &'a [SketchExit],
    pub end_exits: &'a [SketchExit],
    pub corridor: Option<ActiveCorridor<'a>>,
}

struct Run<'a> {
    layer: i32,
    start_exits: Option<&'a [SketchExit]>,
    end_exits: Option<&'a [SketchExit]>,
    corridor: Option<&'a ActiveCorridor<'a>>,
}

impl ActiveCorridor<'_> {
    fn contains(&self, chain: &ShapeLineChain) -> bool {
        let square = |v: i32| i64::from(v) * i64::from(v);
        let (limit, start_limit, end_limit) = (square(self.half_width), square(self.start_room), square(self.end_room));
        let (first, last) = (self.path.cpoint(0), self.path.clast_point());
        let spacing = (self.half_width / 2).max(1000);
        let inside = |pt: V2| {
            (pt - first).squared_euclidean_norm() <= start_limit
                || (pt - last).squared_euclidean_norm() <= end_limit
                || (0..self.path.segment_count()).any(|i| self.path.csegment(i).squared_distance(pt) <= limit)
        };
        (0..chain.segment_count()).all(|i| {
            let seg = chain.csegment(i);
            let samples = i64::from((seg.length() / spacing).max(1));
            (0..=samples).all(|j| inside(sample_segment(&seg, j, samples)))
        })
    }
}

fn inside_corridor(corridor: Option<&ActiveCorridor<'_>>, chain: &ShapeLineChain) -> bool {
    corridor.is_none_or(|corridor| corridor.contains(chain))
}

fn straight_length(exits: Option<&[SketchExit]>, chain: &ShapeLineChain, at_start: bool) -> f64 {
    if chain.segment_count() < 1 {
        return 0.0;
    }
    let out = if at_start { chain.csegment(0) } else { chain.csegment(-1).reversed() };
    let dir = direction_of(out.b - out.a);
    let exit = exits.unwrap_or_default().iter().find(|exit| Some(exit.dir) == dir);
    exit.map_or(0.0, |exit| f64::from(exit.min_length()))
}

fn round_corner(prev: V2D, v: V2D, next: V2D, tangent_limit: impl Fn(f64, f64) -> f64, width: i32) -> Option<ShapeArc> {
    let u_in = (v - prev) / (v - prev).euclidean_norm();
    let u_out = (next - v) / (next - v).euclidean_norm();
    let cross = u_in.cross(u_out);
    let theta = cross.abs().atan2(u_in.dot(u_out));
    if !(0.01..=PI / 2.0 + 0.01).contains(&theta) {
        return None;
    }

    let tangent = tangent_limit((v - prev).euclidean_norm(), (next - v).euclidean_norm());
    let radius = tangent / (theta / 2.0).tan();
    if tangent < 2.0 * f64::from(MIN_PRECISION_IU) || radius < f64::from(width) / 2.0 {
        return None;
    }

    let p1 = v - u_in * tangent;
    let p2 = v + u_out * tangent;
    let normal = if cross > 0.0 { V2D::new(-u_in.y, u_in.x) } else { V2D::new(u_in.y, -u_in.x) };
    let center = p1 + normal * radius;
    let mid = center + ((p1 + p2) / 2.0 - center).resize(radius);
    Some(ShapeArc::new(p1.round(), mid.round(), p2.round(), 0))
}

impl SketchRouter<'_> {
    fn area_changed(&mut self, world: &World<'_>, node: NodeId, change: FieldChange) {
        let max_clearance = world.max_clearance(node);
        for field in self.fields.values_mut() {
            field.changed(max_clearance, &change.area, change.layers);
        }
        self.pass_changes.push(change);
    }

    pub(super) fn item_changed(&mut self, world: &World<'_>, node: NodeId, id: ItemId) {
        if self.fields.is_empty() {
            return;
        }
        let item = world.item(id);
        let layers = item.layers();
        let mut area: Option<Box2I> = None;
        for shape in (layers.start()..=layers.end()).filter_map(|layer| item.shape(layer)) {
            match &mut area {
                Some(area) => {
                    area.merge(&shape.bbox(0));
                }
                None => area = Some(shape.bbox(0)),
            }
        }
        if let Some(area) = area {
            self.area_changed(world, node, FieldChange { area, layers: (layers.start(), layers.end()) });
        }
    }

    pub(super) fn rip_up(&mut self, world: &mut World<'_>, node: NodeId, connection: usize) {
        for id in std::mem::take(&mut self.route_items[connection]) {
            self.item_changed(world, node, id);
            self.item_owner.remove(&id);
            if let Some(hole) = world.item(id).hole().and_then(|hole| hole.id) {
                self.item_owner.remove(&hole);
            }
            world.remove(node, id);
        }
    }

    fn own(&mut self, id: ItemId) {
        self.route_items[self.current].push(id);
        self.item_owner.insert(id, self.current);
    }

    pub(super) fn is_route_shape_valid(&self, chain: &ShapeLineChain) -> bool {
        if chain.point_count() < 2 {
            return false;
        }
        let mut prev = None;
        for i in 0..chain.segment_count() {
            if chain.is_arc_segment(i as usize) {
                prev = None;
                continue;
            }
            let seg = chain.csegment(i);
            if seg.a == seg.b {
                continue;
            }
            let Some(dir) = direction_of(seg.b - seg.a).filter(|dir| !(self.orthogonal && diagonal(*dir))) else { return false };
            if prev.is_some_and(|prev| !turn_allowed(turn_steps(prev, dir), self.orthogonal)) {
                return false;
            }
            prev = Some(dir);
        }
        true
    }

    fn optimize_run(&mut self, world: &World<'_>, node: NodeId, raw: ShapeLineChain, conn: &Connection, width: i32, run: &Run<'_>) -> ShapeLineChain {
        if !self.options.optimize || raw.segment_count() < 2 {
            return raw;
        }
        let local = MERGE_OBTUSE | MERGE_COLINEAR;
        for effort in [local | MERGE_SEGMENTS, local] {
            let mut line = Line::default();
            line.set_shape(raw.clone());
            line.set_width(width);
            line.base.set_layer(run.layer);
            line.base.net = conn.net;
            Optimizer::optimize_line(&mut line, effort, world, node, mitered(self.orthogonal), V2::ZERO);
            if line.arc_count() > 0 {
                continue;
            }

            let result = simplify_exact(&line.line);
            if result.point_count() < 2
                || result.cpoint(0) != raw.cpoint(0)
                || result.clast_point() != raw.clast_point()
                || !self.is_route_shape_valid(&result)
                || !exits_respected(&result, run.start_exits, run.end_exits)
                || !inside_corridor(run.corridor, &result)
            {
                continue;
            }
            self.stats.collision_checks += 1;
            if !line_blocked(world, node, &result, width, run.layer, conn.net) {
                return result;
            }
        }
        raw
    }

    fn round_corners(&mut self, world: &World<'_>, node: NodeId, chain: ShapeLineChain, conn: &Connection, track: &Track, run: &Run<'_>) -> ShapeLineChain {
        if chain.point_count() < 3 {
            return chain;
        }
        let start_straight = straight_length(run.start_exits, &chain, true);
        let end_straight = straight_length(run.end_exits, &chain, false);
        let target = (2.0 * f64::from(track.width)).max(1.5 * f64::from(track.width + track.clearance));
        let last = chain.point_count() - 1;

        for scale in [1.0, 0.5, 0.25] {
            let mut out = ShapeLineChain::new();
            out.append(chain.cpoint(0), false);
            for i in 1..last {
                let (prev, v, next) = (chain.cpoint(i - 1), chain.cpoint(i), chain.cpoint(i + 1));
                if prev == v || v == next {
                    continue;
                }
                let tangent = |len_in: f64, len_out: f64| {
                    let room_in = if i == 1 { len_in - start_straight } else { len_in / 2.0 };
                    let room_out = if i == last - 1 { len_out - end_straight } else { len_out / 2.0 };
                    (target * scale).min(room_in).min(room_out)
                };
                match round_corner(prev.to_v2d(), v.to_v2d(), next.to_v2d(), tangent, track.width) {
                    Some(arc) => out.append_arc(&arc),
                    None => out.append(v, false),
                }
            }
            out.append(chain.clast_point(), false);

            self.stats.collision_checks += 1;
            if inside_corridor(run.corridor, &out) && !line_blocked(world, node, &out, track.width, run.layer, conn.net) {
                return out;
            }
        }
        chain
    }

    fn shape_runs(&mut self, world: &World<'_>, node: NodeId, conn: &Connection, track: &Track, route: &FoundRoute<'_>) -> Option<Vec<Line>> {
        let rounded = matches!(self.options.corner_mode, CornerMode::Rounded45 | CornerMode::Rounded90);
        let mut lines = Vec::new();
        for (raw, layer) in route.runs.iter().zip(route.run_layers) {
            let raw = simplify_exact(raw);
            if raw.point_count() < 2 || raw.length() == 0 {
                continue;
            }
            let run = Run {
                layer: *layer,
                start_exits: (raw.cpoint(0) == conn.start_pos).then_some(route.start_exits),
                end_exits: (raw.clast_point() == conn.end_pos).then_some(route.end_exits),
                corridor: route.corridor.as_ref(),
            };
            let mut shape = self.optimize_run(world, node, raw, conn, track.width, &run);
            if rounded {
                shape = self.round_corners(world, node, shape, conn, track, &run);
            }

            let mut line = Line::default();
            line.set_shape(shape);
            line.set_width(track.width);
            line.base.set_layer(*layer);
            line.base.net = conn.net;
            self.stats.collision_checks += 1;
            if world.check_colliding(node, ItemRef::from(&line), -1).is_some() {
                return None;
            }
            lines.push(line);
        }
        Some(lines)
    }

    pub(super) fn commit_path(&mut self, world: &mut World<'_>, node: NodeId, conn: &Connection, track: &Track, route: FoundRoute<'_>) -> Option<Routed> {
        let mut vias = Vec::new();
        for via in &route.vias {
            let id = world.add_via(node, via.clone());
            self.item_changed(world, node, id);
            vias.push(id);
        }

        let mut clear = true;
        for id in &vias {
            self.stats.collision_checks += 1;
            let item = world.item(*id);
            clear &= world.check_colliding(node, item, -1).is_none() && via_holes_clear(world, node, item, track.hole_to_hole);
        }

        let lines = if clear { self.shape_runs(world, node, conn, track, &route) } else { None };
        let Some(lines) = lines else {
            for id in vias {
                self.item_changed(world, node, id);
                world.remove(node, id);
            }
            return None;
        };

        let mut length = 0;
        for mut line in lines {
            length += line.line.length();
            if !self.fields.is_empty() {
                let mut area = line.line.bbox(0);
                area.inflate_by(line.width() / 2 + 1);
                let layers = line.base.layers;
                self.area_changed(world, node, FieldChange { area, layers: (layers.start(), layers.end()) });
            }
            world.add_line(node, &mut line, false);
            for id in &line.links {
                self.own(*id);
            }
        }
        let count = vias.len();
        for id in vias {
            self.own(id);
            if let Some(hole) = world.item(id).hole().and_then(|hole| hole.id) {
                self.item_owner.insert(hole, self.current);
            }
        }
        Some(Routed { cost: 0.0, vias: count, length, detoured: false })
    }
}
