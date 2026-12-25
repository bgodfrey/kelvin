// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_collisions.cpp.

use super::seg::{Ecoord, Seg};
use super::shape::ShapeRef;
use super::shape_arc::ShapeArc;
use super::shape_circle::ShapeCircle;
use super::shape_line_chain::ShapeLineChain;
use super::shape_line_chain_base::LineChainBase;
use super::shape_rect::ShapeRect;
use super::shape_segment::ShapeSegment;
use super::stl_sort::sort_by;
use super::util::ki_round;
use super::vector2d::{ECOORD_MAX, V2};

fn collide_circle_circle(
    a: &ShapeCircle,
    b: &ShapeCircle,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    let min_dist = Ecoord::from(clearance.wrapping_add(a.radius()).wrapping_add(b.radius()));
    let min_dist_sq = min_dist.wrapping_mul(min_dist);
    let delta = b.center() - a.center();
    let dist_sq = delta.squared_euclidean_norm();
    if dist_sq == 0 || dist_sq < min_dist_sq {
        if let Some(act) = actual {
            *act = 0.max(((dist_sq as f64).sqrt() as i32).wrapping_sub(a.radius()).wrapping_sub(b.radius()));
        }
        if let Some(l) = location {
            *l = (a.center() + b.center()) / 2.0;
        }
        if let Some(m) = mtv {
            *m = delta.resize((min_dist as f64 - (dist_sq as f64).sqrt() + 3.0) as i32);
        }
        return true;
    }
    false
}

fn collide_rect_circle(
    a: &ShapeRect,
    b: &ShapeCircle,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if a.radius() > 0 {
        debug_assert!(mtv.is_none());
        let outline = a.outline();
        return collide_shapes(ShapeRef::LineChain(&outline), ShapeRef::Circle(b), clearance, actual, location, None);
    }
    let c = b.center();
    let p0 = a.get_position();
    let size = a.get_size();
    let r = b.radius();
    let min_dist = clearance + r;
    let min_dist_sq = Seg::square(min_dist);
    let vts = [
        V2::new(p0.x, p0.y),
        V2::new(p0.x, p0.y + size.y),
        V2::new(p0.x + size.x, p0.y + size.y),
        V2::new(p0.x + size.x, p0.y),
        V2::new(p0.x, p0.y),
    ];
    let mut nearest_side_dist_sq = ECOORD_MAX;
    let mut nearest = V2::ZERO;
    let inside = c.x >= p0.x && c.x <= p0.x + size.x && c.y >= p0.y && c.y <= p0.y + size.y;
    if inside && actual.is_none() && location.is_none() && mtv.is_none() {
        return true;
    }
    for i in 0..4 {
        let side = Seg::new(vts[i], vts[i + 1]);
        let pn = side.nearest_point(c);
        let side_dist_sq = (pn - c).squared_euclidean_norm();
        if side_dist_sq < nearest_side_dist_sq {
            nearest = pn;
            nearest_side_dist_sq = side_dist_sq;
            if mtv.is_some() {
                continue;
            }
            if nearest_side_dist_sq == 0 {
                break;
            }
            if nearest_side_dist_sq < min_dist_sq && actual.is_none() {
                break;
            }
        }
    }
    if inside || nearest_side_dist_sq == 0 || nearest_side_dist_sq < min_dist_sq {
        if let Some(l) = location {
            *l = nearest;
        }
        let side_dist = (nearest_side_dist_sq as f64).sqrt();
        if let Some(act) = actual {
            *act = 0.max(side_dist as i32 - r);
        }
        if let Some(m) = mtv {
            let delta = c - nearest;
            *m = if inside {
                -delta.resize((f64::from(min_dist + 1) + side_dist).abs() as i32 + 1)
            } else {
                delta.resize((f64::from(min_dist + 1) - side_dist).abs() as i32 + 1)
            };
        }
        return true;
    }
    false
}

struct Closest {
    dist: i32,
    at: V2,
    want_actual: bool,
    want_location: bool,
}

impl Closest {
    fn new(actual: &Option<&mut i32>, location: &Option<&mut V2>) -> Closest {
        Closest { dist: i32::MAX, at: V2::ZERO, want_actual: actual.is_some(), want_location: location.is_some() }
    }

    fn touch(&mut self, at: V2) {
        self.dist = 0;
        self.at = at;
    }

    fn scan<T>(&mut self, items: impl Iterator<Item = T>, collide: impl Fn(&T, Option<&mut i32>, Option<&mut V2>) -> bool) {
        for item in items {
            let (mut dist, mut at) = (0, V2::ZERO);
            let hit = collide(&item, (self.want_actual || self.want_location).then_some(&mut dist), self.want_location.then_some(&mut at));
            if !hit {
                continue;
            }
            if dist < self.dist {
                self.at = at;
                self.dist = dist;
            }
            if self.dist == 0 || !self.want_actual {
                break;
            }
        }
    }

    fn report(&self, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        if self.dist != 0 && self.dist >= clearance {
            return false;
        }
        if let Some(l) = location {
            *l = self.at;
        }
        if let Some(act) = actual {
            *act = self.dist;
        }
        true
    }
}

fn pushout_force(a: &ShapeCircle, b: &Seg, clearance: i32) -> V2 {
    let mut f = V2::ZERO;
    let c = a.center();
    let nearest = b.nearest_point(c);
    let r = a.radius();
    let dist = (nearest - c).euclidean_norm();
    let min_dist = clearance + r;
    if dist < min_dist {
        for corr in 0..5 {
            f = (a.center() - nearest).resize(min_dist - dist + corr);
            if b.distance(c + f) >= min_dist {
                break;
            }
        }
    }
    f
}

fn collide_circle_lcb(
    a: &ShapeCircle,
    b: &dyn LineChainBase,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    let mut closest = Closest::new(&actual, &location);
    let mut closest_mtv_dist = i32::MAX;
    let mut closest_mtv_seg: i32 = -1;
    if b.is_closed_base() && b.point_inside(a.center(), 0, false) {
        closest.touch(a.center());
        if mtv.is_some() {
            for s in 0..b.get_segment_count() {
                let dist = b.get_segment(s as i32).distance(a.center());
                if dist < closest_mtv_dist {
                    closest_mtv_dist = dist;
                    closest_mtv_seg = s as i32;
                }
            }
        }
    } else {
        let segments = (0..b.get_segment_count()).map(|s| b.get_segment(s as i32));
        closest.scan(segments, |seg, dist, at| a.collide_seg(seg, clearance, dist, at));
    }
    if closest.report(clearance, actual, location) {
        if let Some(m) = mtv {
            let mut cmoved = *a;
            let mut f_total = V2::ZERO;
            let mut f = V2::ZERO;
            if closest_mtv_seg >= 0 {
                let cs = b.get_segment(closest_mtv_seg);
                let np = cs.nearest_point(a.center());
                f = (np - a.center()) + (np - a.center()).resize(a.radius());
            }
            cmoved.set_center(cmoved.center() + f);
            f_total += f;
            for s in 0..b.get_segment_count() {
                f = pushout_force(&cmoved, &b.get_segment(s as i32), clearance);
                cmoved.set_center(cmoved.center() + f);
                f_total += f;
            }
            *m = f_total;
        }
        return true;
    }
    false
}

fn collide_circle_segment(
    a: &ShapeCircle,
    seg: &ShapeSegment,
    clearance: i32,
    mut actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if a.collide_seg(seg.get_seg(), clearance.wrapping_add(seg.width() / 2), actual.as_deref_mut(), location) {
        if let Some(m) = mtv {
            *m = -pushout_force(a, seg.get_seg(), clearance + seg.width() / 2);
        }
        if let Some(act) = actual {
            *act = 0.max(*act - seg.width() / 2);
        }
        return true;
    }
    false
}

fn non_arc_segments(chain: &dyn LineChainBase) -> Vec<Seg> {
    let mut segs = Vec::new();
    for ii in 0..chain.get_segment_count() {
        if chain.as_line_chain().is_none_or(|lc| !lc.is_arc_segment(ii)) {
            segs.push(chain.get_segment(ii as i32));
        }
    }
    segs
}

fn collide_lcb_lcb(
    a_ref: ShapeRef<'_>,
    b_ref: ShapeRef<'_>,
    clearance: i32,
    mut actual: Option<&mut i32>,
    mut location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    debug_assert!(mtv.is_none());
    let a = a_ref.as_line_chain_base().expect("line chain base");
    let b = b_ref.as_line_chain_base().expect("line chain base");
    let mut closest = Closest::new(&actual, &location);
    if b.is_closed_base() && a.get_point_count() > 0 && b.point_inside(a.get_point(0), 0, false) {
        closest.touch(a.get_point(0));
    } else if a.is_closed_base() && b.get_point_count() > 0 && a.point_inside(b.get_point(0), 0, false) {
        closest.touch(b.get_point(0));
    } else {
        let mut a_segs = non_arc_segments(a);
        let mut b_segs = non_arc_segments(b);
        let seg_sort = |a: &Seg, b: &Seg| a.a.x < b.a.x || (a.a.x == b.a.x && a.a.y < b.a.y);
        sort_by(&mut a_segs, seg_sort);
        sort_by(&mut b_segs, seg_sort);
        let want_dist = actual.is_some() || location.is_some();
        for a_seg in &a_segs {
            for b_seg in &b_segs {
                let mut dist = 0;
                if a_seg.collide(b_seg, clearance, if want_dist { Some(&mut dist) } else { None }) {
                    if dist < closest.dist {
                        closest.at = a_seg.nearest_point_seg(b_seg);
                        closest.dist = dist;
                    }
                    if closest.dist == 0 {
                        break;
                    }
                    if actual.is_none() {
                        break;
                    }
                }
            }
        }
    }
    if (actual.is_none() && location.is_none()) || closest.dist > 0 {
        let shapes = [a_ref, b_ref];
        for ii in 0..2 {
            let Some(chain) = shapes[ii].as_line_chain_base().and_then(|c| c.as_line_chain()) else {
                continue;
            };
            let other = &shapes[(ii + 1) % 2];
            for jj in 0..chain.arc_count() {
                let arc = chain.arc(jj);
                if ShapeRef::Arc(arc).collide(other, clearance, actual.as_deref_mut(), location.as_deref_mut()) {
                    return true;
                }
            }
        }
    }
    closest.report(clearance, actual, location)
}

fn collide_rect_lcb(
    a: &ShapeRect,
    b_ref: ShapeRef<'_>,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if a.radius() > 0 {
        let outline = a.outline();
        return collide_lcb_lcb(ShapeRef::LineChain(&outline), b_ref, clearance, actual, location, mtv);
    }
    debug_assert!(mtv.is_none());
    let b = b_ref.as_line_chain_base().expect("line chain base");
    let mut closest = Closest::new(&actual, &location);
    if b.is_closed_base() && b.point_inside(a.centre(), 0, false) {
        closest.touch(a.centre());
    } else {
        let segments = (0..b.get_segment_count()).map(|s| b.get_segment(s as i32));
        closest.scan(segments, |seg, dist, at| a.collide_seg(seg, clearance, dist, at));
    }
    closest.report(clearance, actual, location)
}

fn collide_segment_segment(
    a: &ShapeSegment,
    b: &ShapeSegment,
    clearance: i32,
    mut actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    debug_assert!(mtv.is_none());
    let rv = a.collide_seg(b.get_seg(), clearance.wrapping_add(b.width() / 2), actual.as_deref_mut(), location);
    if rv {
        if let Some(act) = actual {
            *act = 0.max(*act - b.width() / 2);
        }
    }
    rv
}

fn collide_lcb_segment(
    a: &dyn LineChainBase,
    b: &ShapeSegment,
    clearance: i32,
    mut actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    debug_assert!(mtv.is_none());
    let rv = a.collide_seg(b.get_seg(), clearance.wrapping_add(b.width() / 2), actual.as_deref_mut(), location);
    if rv {
        if let Some(act) = actual {
            *act = 0.max(*act - b.width() / 2);
        }
    }
    rv
}

fn collide_rect_segment(
    a: &ShapeRect,
    b: &ShapeSegment,
    clearance: i32,
    mut actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if a.radius() > 0 {
        return collide_lcb_segment(&a.outline(), b, clearance, actual, location, mtv);
    }
    debug_assert!(mtv.is_none());
    let rv = a.collide_seg(b.get_seg(), clearance.wrapping_add(b.width() / 2), actual.as_deref_mut(), location);
    if rv {
        if let Some(act) = actual {
            *act = 0.max(*act - b.width() / 2);
        }
    }
    rv
}

fn collide_rect_rect(
    a: &ShapeRect,
    b: &ShapeRect,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if clearance != 0 || actual.is_some() || location.is_some() || mtv.is_some() || a.radius() > 0 || b.radius() > 0 {
        let outline_a = a.outline();
        let outline_b = b.outline();
        collide_lcb_lcb(ShapeRef::LineChain(&outline_a), ShapeRef::LineChain(&outline_b), clearance, actual, location, mtv)
    } else {
        a.bbox(0).intersects(&b.bbox(0))
    }
}

fn effective_line(arc: &ShapeArc) -> ShapeSegment {
    ShapeSegment::new(arc.p0(), arc.p1(), arc.width())
}

fn report_nearest_points(
    pt_a: V2,
    pt_b: V2,
    dist_sq: i64,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if dist_sq == 0 || dist_sq < Seg::square(clearance) {
        if let Some(l) = location {
            *l = (pt_a + pt_b) / 2.0;
        }
        if let Some(act) = actual {
            *act = 0.max(ki_round((dist_sq as f64).sqrt()));
        }
        if let Some(m) = mtv {
            let delta = pt_b - pt_a;
            *m = delta.resize((f64::from(clearance) - (dist_sq as f64).sqrt() + 3.0) as i32);
        }
        return true;
    }
    false
}

fn negate_if(rv: bool, mtv: Option<&mut V2>) -> bool {
    if rv {
        if let Some(m) = mtv {
            *m = -*m;
        }
    }
    rv
}

fn collide_arc_circle(
    a: &ShapeArc,
    b: &ShapeCircle,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mut mtv: Option<&mut V2>,
) -> bool {
    if a.is_effective_line() {
        let tmp = effective_line(a);
        let rv = collide_circle_segment(b, &tmp, clearance, actual, location, mtv.as_deref_mut());
        return negate_if(rv, mtv);
    }
    let (pt_a, pt_b, dist_sq) = a.nearest_points_circle(b);
    report_nearest_points(pt_a, pt_b, dist_sq, clearance, actual, location, mtv)
}

fn collide_arc_line_chain(
    a: &ShapeArc,
    b: &ShapeLineChain,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    debug_assert!(mtv.is_none());
    let mut closest = Closest::new(&actual, &location);
    if b.is_closed() && b.point_inside(a.p0(), 0, false) {
        closest.touch(a.p0());
    } else {
        let segments = (0..b.segment_count()).filter(|&i| !b.is_arc_segment(i as usize)).map(|i| b.get_segment(i));
        closest.scan(segments, |seg, dist, at| a.collide_seg(seg, clearance, dist, at));
        let arcs = (0..b.arc_count()).map(|i| b.arc(i)).inspect(|arc| debug_assert!(arc.width() == 0));
        closest.scan(arcs, |arc, dist, at| ShapeRef::Arc(a).collide(&ShapeRef::Arc(arc), clearance, dist, at));
    }
    closest.report(clearance, actual, location)
}

fn collide_arc_rect(
    a: &ShapeArc,
    b: &ShapeRect,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mut mtv: Option<&mut V2>,
) -> bool {
    if b.radius() > 0 {
        return collide_arc_line_chain(a, &b.outline(), clearance, actual, location, mtv);
    }
    if a.is_effective_line() {
        let tmp = effective_line(a);
        let rv = collide_rect_segment(b, &tmp, clearance, actual, location, mtv.as_deref_mut());
        return negate_if(rv, mtv);
    }
    let (pt_a, pt_b, dist_sq) = a.nearest_points_rect(b);
    report_nearest_points(pt_a, pt_b, dist_sq, clearance, actual, location, mtv)
}

fn collide_arc_segment(
    a: &ShapeArc,
    b: &ShapeSegment,
    clearance: i32,
    mut actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    debug_assert!(mtv.is_none());
    if a.is_effective_line() {
        let tmp = effective_line(a);
        return collide_segment_segment(&tmp, b, clearance, actual, location, mtv);
    }
    let rv = a.collide_seg(b.get_seg(), clearance.wrapping_add(b.width() / 2), actual.as_deref_mut(), location);
    if rv {
        if let Some(act) = actual {
            *act = 0.max(*act - b.width() / 2);
        }
    }
    rv
}

fn collide_arc_lcb(
    a: &ShapeArc,
    b: &dyn LineChainBase,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    if a.is_effective_line() {
        let tmp = effective_line(a);
        return collide_lcb_segment(b, &tmp, clearance, actual, location, mtv);
    }
    debug_assert!(mtv.is_none());
    let mut closest = Closest::new(&actual, &location);
    if b.is_closed_base() && b.point_inside(a.p0(), 0, false) {
        closest.touch(a.p0());
    } else {
        let segments = (0..b.get_segment_count()).map(|s| b.get_segment(s as i32));
        closest.scan(segments, |seg, dist, at| a.collide_seg(seg, clearance, dist, at));
    }
    closest.report(clearance, actual, location)
}

fn collide_arc_arc(
    a: &ShapeArc,
    b: &ShapeArc,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mut mtv: Option<&mut V2>,
) -> bool {
    if a.is_effective_line() {
        let tmp = effective_line(a);
        let rv = collide_arc_segment(b, &tmp, clearance, actual, location, mtv.as_deref_mut());
        return negate_if(rv, mtv);
    }
    if b.is_effective_line() {
        let tmp = effective_line(b);
        return collide_arc_segment(a, &tmp, clearance, actual, location, mtv);
    }
    let (pt_a, pt_b, dist_sq) = a.nearest_points_arc(b);
    report_nearest_points(pt_a, pt_b, dist_sq, clearance, actual, location, mtv)
}

fn lcb<'s>(s: &'s ShapeRef<'_>) -> &'s dyn LineChainBase {
    s.as_line_chain_base().expect("line chain base")
}

fn collide_single_shapes(
    a: ShapeRef<'_>,
    b: ShapeRef<'_>,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mut mtv: Option<&mut V2>,
) -> bool {
    use ShapeRef as S;
    if let S::PolySet(p) = a {
        debug_assert!(mtv.is_none());
        return p.collide_shape(b, clearance, actual, location);
    }
    if let S::PolySet(p) = b {
        debug_assert!(mtv.is_none());
        return p.collide_shape(a, clearance, actual, location);
    }
    let (c, act, loc) = (clearance, actual, location);
    match (a, b) {
        (S::Rect(ra), S::Rect(rb)) => collide_rect_rect(ra, rb, c, act, loc, mtv),
        (S::Rect(ra), S::Circle(cb)) => collide_rect_circle(ra, cb, c, act, loc, mtv),
        (S::Rect(ra), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => collide_rect_lcb(ra, b, c, act, loc, mtv),
        (S::Rect(ra), S::Segment(sb)) => collide_rect_segment(ra, sb, c, act, loc, mtv),
        (S::Rect(ra), S::Arc(ab)) => {
            let rv = collide_arc_rect(ab, ra, c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::Circle(ca), S::Rect(rb)) => {
            let rv = collide_rect_circle(rb, ca, c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::Circle(ca), S::Circle(cb)) => collide_circle_circle(ca, cb, c, act, loc, mtv),
        (S::Circle(ca), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => collide_circle_lcb(ca, lcb(&b), c, act, loc, mtv),
        (S::Circle(ca), S::Segment(sb)) => collide_circle_segment(ca, sb, c, act, loc, mtv),
        (S::Circle(ca), S::Arc(ab)) => {
            let rv = collide_arc_circle(ab, ca, c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::LineChain(_), S::Rect(rb)) => collide_rect_lcb(rb, a, c, act, loc, mtv),
        (S::LineChain(_), S::Circle(cb)) => collide_circle_lcb(cb, lcb(&a), c, act, loc, mtv),
        (S::LineChain(_), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => collide_lcb_lcb(a, b, c, act, loc, mtv),
        (S::LineChain(_), S::Segment(sb)) => collide_lcb_segment(lcb(&a), sb, c, act, loc, mtv),
        (S::LineChain(la), S::Arc(ab)) => {
            let rv = collide_arc_line_chain(ab, la, c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::Segment(sa), S::Rect(rb)) => collide_rect_segment(rb, sa, c, act, loc, mtv),
        (S::Segment(sa), S::Circle(cb)) => {
            let rv = collide_circle_segment(cb, sa, c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::Segment(sa), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => collide_lcb_segment(lcb(&b), sa, c, act, loc, mtv),
        (S::Segment(sa), S::Segment(sb)) => collide_segment_segment(sa, sb, c, act, loc, mtv),
        (S::Segment(sa), S::Arc(ab)) => {
            let rv = collide_arc_segment(ab, sa, c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::Simple(_) | S::Tri(_), S::Rect(rb)) => collide_rect_lcb(rb, a, c, act, loc, mtv),
        (S::Simple(_) | S::Tri(_), S::Circle(cb)) => collide_circle_lcb(cb, lcb(&a), c, act, loc, mtv),
        (S::Simple(_) | S::Tri(_), S::LineChain(_)) => collide_lcb_lcb(b, a, c, act, loc, mtv),
        (S::Simple(_) | S::Tri(_), S::Segment(sb)) => collide_lcb_segment(lcb(&a), sb, c, act, loc, mtv),
        (S::Simple(_) | S::Tri(_), S::Simple(_) | S::Tri(_)) => collide_lcb_lcb(a, b, c, act, loc, mtv),
        (S::Simple(_) | S::Tri(_), S::Arc(ab)) => {
            let rv = collide_arc_lcb(ab, lcb(&a), c, act, loc, mtv.as_deref_mut());
            negate_if(rv, mtv)
        }
        (S::Arc(aa), S::Rect(rb)) => collide_arc_rect(aa, rb, c, act, loc, mtv),
        (S::Arc(aa), S::Circle(cb)) => collide_arc_circle(aa, cb, c, act, loc, mtv),
        (S::Arc(aa), S::LineChain(lb)) => collide_arc_line_chain(aa, lb, c, act, loc, mtv),
        (S::Arc(aa), S::Segment(sb)) => collide_arc_segment(aa, sb, c, act, loc, mtv),
        (S::Arc(aa), S::Simple(_) | S::Tri(_)) => collide_arc_lcb(aa, lcb(&b), c, act, loc, mtv),
        (S::Arc(aa), S::Arc(ab)) => collide_arc_arc(aa, ab, c, act, loc, mtv),
        _ => false,
    }
}

fn collide_shapes(
    a: ShapeRef<'_>,
    b: ShapeRef<'_>,
    clearance: i32,
    actual: Option<&mut i32>,
    location: Option<&mut V2>,
    mtv: Option<&mut V2>,
) -> bool {
    let pairs: Vec<(ShapeRef<'_>, ShapeRef<'_>)> = match (a, b) {
        (ShapeRef::Compound(ca), ShapeRef::Compound(cb)) => ca
            .shapes()
            .iter()
            .flat_map(|ea| cb.shapes().iter().map(move |eb| (ea.as_ref(), eb.as_ref())))
            .collect(),
        (ShapeRef::Compound(ca), _) => ca.shapes().iter().map(|ea| (ea.as_ref(), b)).collect(),
        (_, ShapeRef::Compound(cb)) => cb.shapes().iter().map(|eb| (a, eb.as_ref())).collect(),
        _ => return collide_single_shapes(a, b, clearance, actual, location, mtv),
    };
    let want_dist = actual.is_some() || location.is_some();
    let mut current_actual = i32::MAX;
    let mut current_location = V2::ZERO;
    let mut current_mtv = V2::ZERO;
    let mut colliding = false;
    for (elem_a, elem_b) in pairs {
        let mut sub_actual = 0;
        let mut sub_location = V2::ZERO;
        let mut sub_mtv = V2::ZERO;
        if collide_single_shapes(
            elem_a,
            elem_b,
            clearance,
            if want_dist { Some(&mut sub_actual) } else { None },
            if location.is_some() { Some(&mut sub_location) } else { None },
            if mtv.is_some() { Some(&mut sub_mtv) } else { None },
        ) {
            if sub_actual < current_actual {
                current_actual = sub_actual;
                current_location = sub_location;
            }
            if mtv.is_some() && sub_mtv.squared_euclidean_norm() > current_mtv.squared_euclidean_norm() {
                current_mtv = sub_mtv;
            }
            colliding = true;
            if !(actual.is_some() && current_actual > 0) && mtv.is_none() {
                break;
            }
        }
    }
    if colliding {
        if let Some(l) = location {
            *l = current_location;
        }
        if let Some(act) = actual {
            *act = current_actual;
        }
        if let Some(m) = mtv {
            *m = current_mtv;
        }
    }
    colliding
}

impl ShapeRef<'_> {
    pub fn collide(&self, other: &ShapeRef<'_>, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        if let ShapeRef::PolySet(p) = self {
            return p.collide_shape(*other, clearance, actual, location);
        }
        collide_shapes(*self, *other, clearance, actual, location, None)
    }

    pub fn collide_mtv(&self, other: &ShapeRef<'_>, clearance: i32, mtv: Option<&mut V2>) -> bool {
        collide_shapes(*self, *other, clearance, None, None, mtv)
    }
}
