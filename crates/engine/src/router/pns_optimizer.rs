// Port of KiCad 10.0.8 pcbnew/router/pns_optimizer.h and pns_optimizer.cpp.

use std::f64::consts::SQRT_2;

use crate::geom::box2::Box2I;
use crate::geom::direction45::{AngleType, CornerMode, Direction45};
use crate::geom::eda_angle::{EdaAngle, ANGLE_45, ANGLE_90};
use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::trigo::{rotate_point, rotate_point_around};
use crate::geom::V2;

use super::pns_item::{ItemId, ItemRef, NetHandle, ANY_T, SOLID_T, VIA_T};
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_node::{NodeId, World};
use super::pns_pad_entry;
use super::pns_segment::Segment;
use super::pns_utils::approximate_segment_as_rect;

pub const MERGE_SEGMENTS: i32 = 0x01;
pub const SMART_PADS: i32 = 0x02;
pub const MERGE_OBTUSE: i32 = 0x04;
pub const FANOUT_CLEANUP: i32 = 0x08;
pub const KEEP_TOPOLOGY: i32 = 0x10;
pub const PRESERVE_VERTEX: i32 = 0x20;
pub const RESTRICT_VERTEX_RANGE: i32 = 0x40;
pub const MERGE_COLINEAR: i32 = 0x80;
pub const RESTRICT_AREA: i32 = 0x100;
pub const LIMIT_CORNER_COUNT: i32 = 0x200;
pub const ORTHO_PAD_EXITS: i32 = 0x2000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CostEstimator {
    length_cost: f64,
    corner_cost: i32,
}

impl CostEstimator {
    pub fn corner_cost_segs(a: &Seg, b: &Seg) -> i32 {
        let dir_a = Direction45::from_seg(a, false);
        let dir_b = Direction45::from_seg(b, false);
        match dir_a.angle(&dir_b) {
            AngleType::Obtuse => 10,
            AngleType::Straight => 5,
            AngleType::Acute => 50,
            AngleType::Right => 30,
            AngleType::HalfFull => 60,
            AngleType::Undefined => 100,
        }
    }

    pub fn corner_cost_chain(line: &ShapeLineChain) -> i32 {
        let mut total = 0;
        for i in 0..line.segment_count() - 1 {
            total += CostEstimator::corner_cost_segs(&line.csegment(i), &line.csegment(i + 1));
        }
        total
    }

    pub fn corner_cost(line: &Line) -> i32 {
        CostEstimator::corner_cost_chain(&line.line)
    }

    pub fn add(&mut self, line: &Line) {
        self.length_cost += line.line.length() as f64;
        self.corner_cost += CostEstimator::corner_cost(line);
    }

    pub fn remove(&mut self, line: &Line) {
        self.length_cost -= line.line.length() as f64;
        self.corner_cost -= CostEstimator::corner_cost(line);
    }

    pub fn replace(&mut self, old_line: &Line, new_line: &Line) {
        self.length_cost -= old_line.line.length() as f64;
        self.corner_cost -= CostEstimator::corner_cost(old_line);
        self.length_cost += new_line.line.length() as f64;
        self.corner_cost += CostEstimator::corner_cost(new_line);
    }

}

#[derive(Clone, Debug, PartialEq)]
pub enum OptConstraint {
    Area { allowed_area: Box2I },
    KeepTopology { world: NodeId },
    PreserveVertex { v: V2 },
    RestrictVertexRange,
    CornerCountLimit,
}

impl OptConstraint {
    pub fn check(
        &self,
        world: &World<'_>,
        vertex1: i32,
        vertex2: i32,
        origin_line: &Line,
        current_path: &ShapeLineChain,
        replacement: &ShapeLineChain,
    ) -> bool {
        match self {
            OptConstraint::Area { allowed_area } => {
                area_check(allowed_area, vertex1, vertex2, current_path, replacement)
            }
            OptConstraint::KeepTopology { world: node } => {
                keep_topology_check(world, *node, vertex1, vertex2, origin_line, replacement)
            }
            OptConstraint::PreserveVertex { v } => preserve_vertex_check(*v, vertex1, vertex2, current_path, replacement),
            OptConstraint::RestrictVertexRange => true,
            OptConstraint::CornerCountLimit => true,
        }
    }
}

fn area_check(
    allowed_area: &Box2I,
    vertex1: i32,
    vertex2: i32,
    current_path: &ShapeLineChain,
    replacement: &ShapeLineChain,
) -> bool {
    let p1 = current_path.cpoint(vertex1);
    let p2 = current_path.cpoint(vertex2);
    let p1_in = allowed_area.contains(p1);
    let p2_in = allowed_area.contains(p2);

    if p1_in && p2_in {
        return true;
    }

    if vertex1 < current_path.point_count() - 1
        && !p1_in
        && p2_in
        && allowed_area.contains(current_path.cpoint(vertex1 + 1))
    {
        return replacement.csegment(0).angle(&current_path.csegment(vertex1)).is_horizontal();
    }

    if p1_in && !p2_in && allowed_area.contains(current_path.cpoint(vertex2 - 1)) {
        return replacement.csegment(-1).angle(&current_path.csegment(vertex2 - 1)).is_horizontal();
    }

    false
}

fn preserve_vertex_check(
    v: V2,
    vertex1: i32,
    vertex2: i32,
    current_path: &ShapeLineChain,
    replacement: &ShapeLineChain,
) -> bool {
    let cv = (vertex1..vertex2).any(|i| current_path.csegment(i).squared_distance(v) <= 1);
    if !cv {
        return true;
    }
    (0..replacement.segment_count()).any(|i| replacement.csegment(i).squared_distance(v) <= 1)
}

fn point_inside2(l: &ShapeLineChain, p: V2) -> bool {
    if !l.is_closed() || l.segment_count() < 3 {
        return false;
    }

    let mut result = 0;
    let cnt = l.point_count();
    let mut ip = l.cpoint(0);

    for i in 1..=cnt {
        let ip_next = if i == cnt { l.cpoint(0) } else { l.cpoint(i) };

        if ip_next.y == p.y && (ip_next.x == p.x || (ip.y == p.y && ((ip_next.x > p.x) == (ip.x < p.x)))) {
            return true;
        }

        if (ip.y < p.y) != (ip_next.y < p.y) {
            let cross = || {
                (ip.x as f64 - p.x as f64) * (ip_next.y as f64 - p.y as f64)
                    - (ip_next.x as f64 - p.x as f64) * (ip.y as f64 - p.y as f64)
            };
            if ip.x >= p.x {
                if ip_next.x > p.x {
                    result = 1 - result;
                } else {
                    let d = cross();
                    if d == 0.0 {
                        return true;
                    }
                    if (d > 0.0) == (ip_next.y > ip.y) {
                        result = 1 - result;
                    }
                }
            } else if ip_next.x > p.x {
                let d = cross();
                if d == 0.0 {
                    return true;
                }
                if (d > 0.0) == (ip_next.y > ip.y) {
                    result = 1 - result;
                }
            }
        }
        ip = ip_next;
    }
    result > 0
}

fn keep_topology_check(
    world: &World<'_>,
    node: NodeId,
    vertex1: i32,
    vertex2: i32,
    origin_line: &Line,
    replacement: &ShapeLineChain,
) -> bool {
    let mut enc_poly = origin_line.line.slice(vertex1, vertex2);
    enc_poly.append_chain(&replacement.reverse());
    enc_poly.set_closed(true);

    let bb = enc_poly.bbox(0);
    let joints = world.query_joints(node, &bb, origin_line.base.layers, SOLID_T);

    if joints.is_empty() {
        return true;
    }

    for j in joints {
        if j.net() == origin_line.base.net {
            continue;
        }
        if point_inside2(&enc_poly, j.pos()) {
            let false_positive = (0..enc_poly.point_count()).any(|k| enc_poly.cpoint(k) == j.pos());
            if !false_positive {
                return false;
            }
        }
    }
    true
}

#[derive(Default)]
struct TestedSegments {
    collides: rustc_hash::FxHashMap<(V2, V2), bool>,
}

impl TestedSegments {
    fn collides(&mut self, world: &World<'_>, node: NodeId, line: &Line, path: &ShapeLineChain) -> bool {
        (0..path.segment_count()).any(|index| {
            let seg = path.csegment(index);
            *self.collides.entry((seg.a, seg.b)).or_insert_with(|| world.check_colliding(node, ItemRef::from(&Segment::from_line(world, line, seg)), ANY_T).is_some())
        })
    }
}

type BreakoutList = Vec<ShapeLineChain>;

#[derive(Clone, Debug)]
pub struct Optimizer {
    constraints: Vec<OptConstraint>,
    world: NodeId,
    effort_level: i32,
    preserved_vertex: V2,
    restrict_area: Box2I,
    corner_mode: CornerMode,
}

impl Optimizer {
    pub fn new(world: NodeId, corner_mode: CornerMode) -> Optimizer {
        Optimizer {
            constraints: Vec::new(),
            world,
            effort_level: MERGE_SEGMENTS,
            preserved_vertex: V2::ZERO,
            restrict_area: Box2I::default(),
            corner_mode,
        }
    }

    pub fn optimize_line(
        line: &mut Line,
        effort_level: i32,
        world: &World<'_>,
        node: NodeId,
        corner_mode: CornerMode,
        v: V2,
    ) -> bool {
        let mut opt = Optimizer::new(node, corner_mode);
        opt.set_effort_level(effort_level);
        if effort_level & PRESERVE_VERTEX != 0 {
            opt.set_preserve_vertex(v);
        }
        let tmp = line.clone();
        opt.optimize(world, &tmp, Some(line), None)
    }

    pub fn set_world(&mut self, node: NodeId) {
        self.world = node;
    }

    pub fn world(&self) -> NodeId {
        self.world
    }

    pub fn set_effort_level(&mut self, effort: i32) {
        self.effort_level = effort;
    }

    pub fn set_preserve_vertex(&mut self, v: V2) {
        self.preserved_vertex = v;
        self.effort_level |= PRESERVE_VERTEX;
    }

    pub fn set_restrict_area(&mut self, area: Box2I) {
        self.restrict_area = area;
        self.effort_level |= RESTRICT_AREA;
    }

    pub fn optimize(&mut self, world: &World<'_>, line: &Line, result: Option<&mut Line>, root: Option<&Line>) -> bool {
        let _phase = super::pns_counters::phase(super::pns_counters::Counter::PairsInOptimizer, super::pns_counters::Counter::NsOptimizer);
        let Some(result) = result else { return false };

        *result = line.clone();
        result.clear_links();

        let has_arcs = line.arc_count() != 0;
        let mut rv = false;

        if self.effort_level & LIMIT_CORNER_COUNT != 0 {
            if root.is_some() {
                self.add_constraint(OptConstraint::CornerCountLimit);
            }
        }

        if self.effort_level & PRESERVE_VERTEX != 0 {
            self.add_constraint(OptConstraint::PreserveVertex { v: self.preserved_vertex });
        }

        if self.effort_level & RESTRICT_VERTEX_RANGE != 0 {
            self.add_constraint(OptConstraint::RestrictVertexRange);
        }

        if self.effort_level & RESTRICT_AREA != 0 {
            self.add_constraint(OptConstraint::Area { allowed_area: self.restrict_area });
        }

        if self.effort_level & KEEP_TOPOLOGY != 0 {
            self.add_constraint(OptConstraint::KeepTopology { world: self.world });
        }

        if !has_arcs && self.effort_level & MERGE_SEGMENTS != 0 {
            rv |= self.merge_full(world, result);
        }

        if !has_arcs && self.effort_level & MERGE_OBTUSE != 0 {
            rv |= self.merge_obtuse(world, result);
        }

        if self.effort_level & MERGE_COLINEAR != 0 {
            rv |= self.merge_colinear(result);
        }

        if !has_arcs && self.effort_level & SMART_PADS != 0 {
            rv |= self.run_smart_pads(world, result);
        }

        if !has_arcs && self.effort_level & FANOUT_CLEANUP != 0 {
            rv |= self.fanout_cleanup(world, result);
        }

        rv
    }

    fn add_constraint(&mut self, constraint: OptConstraint) {
        self.constraints.push(constraint);
    }

    fn check_colliding_item(&self, world: &World<'_>, item: ItemRef<'_>) -> bool {
        world.check_colliding(self.world, item, ANY_T).is_some()
    }

    fn check_constraints(
        &self,
        world: &World<'_>,
        vertex1: i32,
        vertex2: i32,
        origin_line: &Line,
        current_path: &ShapeLineChain,
        replacement: &ShapeLineChain,
    ) -> bool {
        self.constraints
            .iter()
            .all(|c| c.check(world, vertex1, vertex2, origin_line, current_path, replacement))
    }

    fn merge_obtuse(&self, world: &World<'_>, line: &mut Line) -> bool {
        let mut tested = TestedSegments::default();
        let mut step = line.point_count() - 3;
        let segs_pre = line.segment_count();

        if step < 0 {
            return false;
        }

        let mut current_path = line.line.clone();

        loop {
            let n_segs = current_path.segment_count();
            let max_step = n_segs - 2;

            if step > max_step {
                step = max_step;
            }

            if step < 2 {
                line.line = current_path;
                return line.segment_count() < segs_pre;
            }

            let mut found_anything = false;

            for n in 0..n_segs - step {
                let s1 = current_path.csegment(n);
                let s2 = current_path.csegment(n + step);

                if !Direction45::from_seg(&s1, false).is_obtuse(&Direction45::from_seg(&s2, false)) {
                    continue;
                }

                let ip = s1.intersect_lines(&s2).expect("obtuse segments are not parallel");
                let s1opt = Seg::new(s1.a, ip);
                let s2opt = Seg::new(ip, s2.b);

                if Direction45::from_seg(&s1opt, false).is_obtuse(&Direction45::from_seg(&s2opt, false)) {
                    let mut opt_path = ShapeLineChain::new();
                    opt_path.append(s1opt.a, false);
                    opt_path.append(s1opt.b, false);
                    opt_path.append(s2opt.b, false);

                    if !tested.collides(world, self.world, line, &opt_path) {
                        current_path.replace_with_point(s1.index + 1, s2.index, ip);
                        found_anything = true;
                        break;
                    }
                }
            }

            if !found_anything {
                if step <= 2 {
                    line.line = current_path;
                    return line.segment_count() < segs_pre;
                }
                step -= 1;
            }
        }
    }

    fn merge_full(&self, world: &World<'_>, line: &mut Line) -> bool {
        let mut step = line.segment_count() - 1;
        let segs_pre = line.segment_count();
        let mut tested = TestedSegments::default();

        line.line.simplify2(true);

        if step < 0 {
            return false;
        }

        let mut current_path = line.line.clone();

        loop {
            let n_segs = current_path.segment_count();
            let max_step = n_segs - 2;

            if step > max_step {
                step = max_step;
            }

            if step < 1 {
                break;
            }

            let found_anything = self.merge_step(world, line, &mut current_path, step, &mut tested);

            if !found_anything {
                step -= 1;
            }

            if step == 0 {
                break;
            }
        }

        let segs_post = current_path.segment_count();
        line.set_shape(current_path);
        segs_post < segs_pre
    }

    fn merge_colinear(&self, line: &mut Line) -> bool {
        let chain = &mut line.line;
        let n_segs = chain.segment_count();

        let mut seg_idx = 0;
        while seg_idx < chain.segment_count() - 1 {
            let s1 = chain.csegment(seg_idx);
            let s2 = chain.csegment(seg_idx + 1);

            if s1.squared_length() != 0
                && s2.squared_length() != 0
                && s1.collinear(&s2)
                && !chain.is_pt_on_arc((seg_idx + 1) as usize)
            {
                chain.remove_one(seg_idx + 1);
            }
            seg_idx += 1;
        }

        chain.segment_count() < n_segs
    }

    fn merge_step(&self, world: &World<'_>, line: &Line, current_path: &mut ShapeLineChain, step: i32, tested: &mut TestedSegments) -> bool {
        let n_segs = current_path.segment_count();
        let cost_orig = CostEstimator::corner_cost_chain(current_path);

        if line.segment_count() < 2 {
            return false;
        }

        let corner_mode = self.corner_mode;

        for n in 0..n_segs - step {
            if current_path.is_arc_segment(n as usize) || current_path.is_arc_segment((n + step) as usize) {
                continue;
            }

            let s1 = current_path.csegment(n);
            let s2 = current_path.csegment(n + step);

            let mut path = [ShapeLineChain::new(), ShapeLineChain::new()];
            let mut cost = [i32::MAX; 2];

            for i in 0..2 {
                let bypass = Direction45::default().build_initial_trace(s1.a, s2.b, i != 0, corner_mode);

                let mut shorter = current_path.clone();
                shorter.replace(s1.index, s2.index, &bypass);
                shorter.simplify2(true);
                let cost_new = CostEstimator::corner_cost_chain(&shorter);

                let ok = cost_new < cost_orig
                    && self.check_constraints(world, n, n + step + 1, line, current_path, &bypass)
                    && !tested.collides(world, self.world, line, &bypass);

                if ok {
                    path[i] = shorter;
                    cost[i] = cost_new;
                }
            }

            let picked = if cost[0] < cost_orig && cost[0] < cost[1] {
                Some(0)
            } else if cost[1] < cost_orig {
                Some(1)
            } else {
                None
            };

            if let Some(picked) = picked {
                *current_path = std::mem::take(&mut path[picked]);
                return true;
            }
        }
        false
    }

    fn circle_breakouts(&self, cir: &ShapeCircle) -> BreakoutList {
        let mut breakouts = BreakoutList::new();
        let mut angle = EdaAngle::degrees(0.0);
        while angle.as_degrees() < 360.0 {
            let mut l = ShapeLineChain::new();
            let p0 = cir.center();
            let mut v0 = V2::new((cir.radius() as f64 * SQRT_2) as i32, 0);
            rotate_point(&mut v0, -angle);
            l.append(p0, false);
            l.append(p0 + v0, false);
            breakouts.push(l);
            angle += ANGLE_45;
        }
        breakouts
    }

    fn custom_breakouts(&self, item: ItemRef<'_>, permit_diagonal: bool) -> BreakoutList {
        let mut breakouts = BreakoutList::new();
        let Some(ShapeRef::Simple(convex)) = item.shape(-1) else {
            panic!("custom breakouts need a simple shape");
        };
        let bbox = convex.bbox(0);
        let p0 = item.as_solid().expect("custom breakouts need a solid").pos;
        let length = (std::cmp::max(bbox.width(), bbox.height()) / 2 + 5) as i32;
        let increment = if permit_diagonal { ANGLE_45 } else { ANGLE_90 };

        let mut angle = EdaAngle::degrees(0.0);
        while angle.as_degrees() < 360.0 {
            let mut l = ShapeLineChain::new();
            let mut v0 = p0 + V2::new(length, 0);
            rotate_point_around(&mut v0, p0, -angle);

            let mut intersections = Vec::new();
            let n = convex.vertices().intersect_seg(&Seg::new(p0, v0), &mut intersections);

            if n > 0 {
                l.append(p0, false);
                l.append(intersections[0].p, false);
                breakouts.push(l);
            }
            angle += increment;
        }
        breakouts
    }

    fn rect_breakouts(&self, width: i32, rect: &ShapeRect, permit_diagonal: bool) -> BreakoutList {
        let s = rect.get_size();
        let c = rect.get_position() + V2::new(s.x / 2, s.y / 2);
        let mut breakouts = BreakoutList::with_capacity(12);

        let d_offset = V2::new(
            if s.x > s.y { (s.x - s.y) / 2 } else { 0 },
            if s.x < s.y { (s.y - s.x) / 2 } else { 0 },
        );

        let d_vert = V2::new(0, s.y / 2 + width);
        let d_horiz = V2::new(s.x / 2 + width, 0);

        let chain = |pts: &[V2]| ShapeLineChain::from_points(pts, false);

        breakouts.push(chain(&[c, c + d_horiz]));
        breakouts.push(chain(&[c, c - d_horiz]));
        breakouts.push(chain(&[c, c + d_vert]));
        breakouts.push(chain(&[c, c - d_vert]));

        if permit_diagonal {
            let l = width + std::cmp::min(s.x, s.y) / 2;

            if s.x >= s.y {
                breakouts.push(chain(&[c, c + d_offset, c + d_offset + V2::new(l, l)]));
                breakouts.push(chain(&[c, c + d_offset, c + d_offset - V2::new(-l, l)]));
                breakouts.push(chain(&[c, c - d_offset, c - d_offset + V2::new(-l, l)]));
                breakouts.push(chain(&[c, c - d_offset, c - d_offset - V2::new(l, l)]));
            } else {
                breakouts.push(chain(&[c, c + d_offset, c + d_offset + V2::new(l, l)]));
                breakouts.push(chain(&[c, c - d_offset, c - d_offset - V2::new(-l, l)]));
                breakouts.push(chain(&[c, c + d_offset, c + d_offset + V2::new(-l, l)]));
                breakouts.push(chain(&[c, c - d_offset, c - d_offset - V2::new(l, l)]));
            }
        }
        breakouts
    }

    fn compute_breakouts(&self, width: i32, item: ItemRef<'_>, permit_diagonal: bool) -> BreakoutList {
        if let Some(via) = item.as_via() {
            let Some(ShapeRef::Circle(cir)) = via.shape(0) else {
                panic!("via shape is a circle");
            };
            return self.circle_breakouts(cir);
        }

        if item.as_solid().is_some() {
            match item.shape(-1) {
                Some(ShapeRef::Rect(rect)) => return self.rect_breakouts(width, rect, permit_diagonal),
                Some(ShapeRef::Segment(seg)) => {
                    let rect = approximate_segment_as_rect(seg);
                    return self.rect_breakouts(width, &rect, permit_diagonal);
                }
                Some(ShapeRef::Circle(cir)) => return self.circle_breakouts(cir),
                Some(ShapeRef::Simple(_)) => return self.custom_breakouts(item, permit_diagonal),
                _ => {}
            }
        }

        BreakoutList::new()
    }

    fn find_pad_or_via(&self, world: &World<'_>, layer: i32, net: NetHandle, p: V2) -> Option<ItemId> {
        let jt = world.find_joint(self.world, p, layer, net)?;
        jt.link_list().iter().copied().find(|item| world.item(*item).of_kind(VIA_T | SOLID_T))
    }

    fn smart_pads_single(&self, world: &World<'_>, line: &mut Line, pad: ItemId, end: bool, end_vertex: i32) -> i32 {
        let dir = Direction45::default();
        let forbidden_angles = AngleType::Acute as i32
            | AngleType::Right as i32
            | AngleType::HalfFull as i32
            | AngleType::Undefined as i32;

        let mut variants: Vec<(i32, i64, ShapeLineChain)> = Vec::new();
        let pad_ref = world.item(pad);
        let solid = pad_ref.as_solid();

        if solid.is_some_and(|solid| solid.offset != V2::ZERO) {
            return -1;
        }

        if pad_ref.as_via().is_some() {
            return -1;
        }

        let chain = if end { line.line.reverse() } else { line.line.clone() };
        let breakouts = if self.effort_level & ORTHO_PAD_EXITS != 0 {
            pns_pad_entry::breakouts(pad_ref, line.base.layers.start(), chain.cpoint(0), line.width())
        } else {
            self.compute_breakouts(line.width(), pad_ref, true)
        };
        let p_end = std::cmp::min(end_vertex, std::cmp::min(3, chain.point_count() - 1));

        for p in 1..=p_end {
            if solid.is_some() {
                if let Some(shape) = pad_ref.shape(-1) {
                    if !shape.collide_seg(&Seg::new(chain.cpoint(0), chain.cpoint(p)), line.width() / 2, None, None) {
                        continue;
                    }
                }
            }

            for breakout in &breakouts {
                for diag in 0..2 {
                    let connect =
                        dir.build_initial_trace(breakout.clast_point(), chain.cpoint(p), diag == 0, CornerMode::Mitered45);

                    let dir_bkout = Direction45::from_seg(&breakout.csegment(-1), false);

                    if connect.segment_count() == 0 {
                        continue;
                    }

                    let ang1 = dir_bkout.angle(&Direction45::from_seg(&connect.csegment(0), false)) as i32;

                    if ang1 & forbidden_angles != 0 {
                        continue;
                    }

                    if breakout.length() > chain.length() {
                        continue;
                    }

                    let mut v = breakout.clone();
                    v.append_chain(&connect);

                    for i in p + 1..chain.point_count() {
                        v.append(chain.cpoint(i), false);
                    }

                    let tmp = Line::from_base(line, v.clone());
                    let cc = tmp.count_corners(forbidden_angles);

                    if cc == 0 {
                        let mut shape = if end { v.reverse() } else { v };
                        shape.simplify2(true);
                        variants.push((p, breakout.length(), shape));
                    }
                }
            }
        }

        let mut min_cost = CostEstimator::corner_cost(line);
        let mut max_length: i64 = 0;
        let mut found = false;
        let mut p_best = -1;
        let mut l_best = ShapeLineChain::new();

        for (vp_p, len, shape) in &variants {
            let tmp = Line::from_base(line, shape.clone());
            let cost = CostEstimator::corner_cost_chain(shape);

            if !self.check_colliding_item(world, ItemRef::from(&tmp))
                && (cost < min_cost || (cost == min_cost && *len > max_length))
            {
                l_best = shape.clone();
                p_best = *vp_p;
                found = true;

                if cost <= min_cost {
                    max_length = std::cmp::max(*len as i32, max_length as i32) as i64;
                }

                min_cost = std::cmp::min(cost, min_cost);
            }
        }

        if found {
            line.set_shape(l_best);
            return p_best;
        }
        -1
    }

    fn run_smart_pads(&self, world: &World<'_>, line: &mut Line) -> bool {
        if line.point_count() < 3 {
            return false;
        }

        let p_start = line.cpoint(0);
        let p_end = line.clast_point();
        let layer = line.base.layers.start();
        let net = line.base.net;

        let start_pad = self.find_pad_or_via(world, layer, net, p_start);
        let end_pad = self.find_pad_or_via(world, layer, net, p_end);

        let mut vtx = -1;

        if let Some(start_pad) = start_pad {
            vtx = self.smart_pads_single(world, line, start_pad, false, 3);
        }

        if let Some(end_pad) = end_pad {
            let end_vertex = if vtx < 0 { line.point_count() - 1 } else { line.point_count() - 1 - vtx };
            self.smart_pads_single(world, line, end_pad, true, end_vertex);
        }

        line.line.simplify2(true);
        true
    }

    fn fanout_cleanup(&self, world: &World<'_>, line: &mut Line) -> bool {
        if line.point_count() < 3 {
            return false;
        }

        let corner_mode = self.corner_mode;
        let p_start = line.cpoint(0);
        let p_end = line.clast_point();
        let layer = line.base.layers.start();
        let net = line.base.net;

        let start_pad = self.find_pad_or_via(world, layer, net, p_start);
        let end_pad = self.find_pad_or_via(world, layer, net, p_end);

        let thr = line.width() * 10;
        let len = line.line.length() as i32;

        let Some(start_pad) = start_pad else { return false };

        let start_match = world.item(start_pad).of_kind(VIA_T | SOLID_T);
        let end_match = match end_pad {
            Some(end_pad) => world.item(end_pad).of_kind(VIA_T | SOLID_T),
            None => line.ends_with_via(),
        };

        if start_match && end_match && len < thr {
            for i in 0..2 {
                let l2 = Direction45::default().build_initial_trace(p_start, p_end, i != 0, corner_mode);
                let repl = Line::from_base(line, l2);

                if world.check_colliding(self.world, ItemRef::from(&repl), ANY_T).is_none() {
                    line.set_shape(repl.line);
                    return true;
                }
            }
        }
        false
    }
}
