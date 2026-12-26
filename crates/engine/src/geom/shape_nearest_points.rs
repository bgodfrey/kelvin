// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_nearest_points.cpp.

use super::box2::Box2I;
use super::seg::Seg;
use super::shape::ShapeRef;
use super::shape_arc::ShapeArc;
use super::shape_circle::ShapeCircle;
use super::shape_line_chain_base::LineChainBase;
use super::shape_poly_set::ShapePolySet;
use super::shape_rect::ShapeRect;
use super::shape_segment::ShapeSegment;
use super::vector2d::V2;

const ROUNDING_SLACK: i32 = 100;
const EDGE_BLOCK: usize = 32;

fn ordered_box(a: V2, b: V2) -> Box2I {
    Box2I::by_corners(V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new(a.x.max(b.x), a.y.max(b.y)))
}

fn np_circle_circle(a: &ShapeCircle, b: &ShapeCircle, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    let delta = b.center() - a.center();
    let dist = delta.euclidean_norm();
    if dist == 0 {
        *pt_a = a.center() + V2::new(a.radius(), 0);
        *pt_b = b.center() + V2::new(b.radius(), 0);
    } else {
        *pt_a = a.center() + delta.resize(a.radius());
        *pt_b = b.center() - delta.resize(b.radius());
    }
    true
}

fn np_circle_rect(circle: &ShapeCircle, rect: &ShapeRect, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    let c = circle.center();
    let p0 = rect.get_position();
    let size = rect.get_size();
    pt_b.x = p0.x.max(c.x.min(p0.x + size.x));
    pt_b.y = p0.y.max(c.y.min(p0.y + size.y));
    if *pt_b == c {
        let dist_to_left = c.x - p0.x;
        let dist_to_right = p0.x + size.x - c.x;
        let dist_to_top = c.y - p0.y;
        let dist_to_bottom = p0.y + size.y - c.y;
        let min_dist = dist_to_left.min(dist_to_right).min(dist_to_top).min(dist_to_bottom);
        if min_dist == dist_to_left {
            *pt_b = V2::new(p0.x, c.y);
            *pt_a = c - V2::new(circle.radius(), 0);
        } else if min_dist == dist_to_right {
            *pt_b = V2::new(p0.x + size.x, c.y);
            *pt_a = c + V2::new(circle.radius(), 0);
        } else if min_dist == dist_to_top {
            *pt_b = V2::new(c.x, p0.y);
            *pt_a = c - V2::new(0, circle.radius());
        } else {
            *pt_b = V2::new(c.x, p0.y + size.y);
            *pt_a = c + V2::new(0, circle.radius());
        }
    } else {
        let dir = (*pt_b - c).resize(circle.radius());
        *pt_a = c + dir;
    }
    true
}

fn np_circle_seg(circle: &ShapeCircle, seg: &Seg, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    *pt_b = seg.nearest_point(circle.center());
    let dir = if *pt_b == circle.center() {
        (seg.b - seg.a).perpendicular().resize(circle.radius())
    } else {
        (*pt_b - circle.center()).resize(circle.radius())
    };
    *pt_a = circle.center() + dir;
    true
}

pub(super) fn keep_nearest(min_dist_sq: &mut i64, a: V2, b: V2, dist_sq: i64, pt_a: &mut V2, pt_b: &mut V2) {
    if dist_sq < *min_dist_sq {
        *min_dist_sq = dist_sq;
        *pt_a = a;
        *pt_b = b;
    }
}

fn keep_nearest_on_chain(
    chain_base: &dyn LineChainBase,
    pt_a: &mut V2,
    pt_b: &mut V2,
    to_seg: impl Fn(&Seg) -> Option<(V2, V2, i64)>,
    to_arc: impl Fn(&ShapeArc) -> (V2, V2, i64),
) -> bool {
    let chain = chain_base.as_line_chain();
    let mut min_dist_sq = i64::MAX;
    for i in 0..chain_base.get_segment_count() {
        if chain.is_some_and(|c| c.is_arc_segment(i)) {
            continue;
        }
        if let Some((a, b, dist_sq)) = to_seg(&chain_base.get_segment(i as i32)) {
            keep_nearest(&mut min_dist_sq, a, b, dist_sq, pt_a, pt_b);
        }
    }
    if let Some(chain) = chain {
        for j in 0..chain.arc_count() {
            let (a, b, dist_sq) = to_arc(chain.arc(j));
            keep_nearest(&mut min_dist_sq, a, b, dist_sq, pt_a, pt_b);
        }
    }
    min_dist_sq < i64::MAX
}

fn np_circle_lcb(circle: &ShapeCircle, chain_base: &dyn LineChainBase, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    let to_seg = |seg: &Seg| {
        let (mut a, mut b) = (V2::ZERO, V2::ZERO);
        np_circle_seg(circle, seg, &mut a, &mut b).then(|| (a, b, (b - a).squared_euclidean_norm()))
    };
    let to_arc = |arc: &ShapeArc| {
        let (arc_pt, circle_pt, dist_sq) = arc.nearest_points_circle(circle);
        (circle_pt, arc_pt, dist_sq)
    };
    keep_nearest_on_chain(chain_base, pt_a, pt_b, to_seg, to_arc)
}

fn np_rect_rect(a: &ShapeRect, b: &ShapeRect, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    np_lcb_lcb(&a.outline(), &b.outline(), pt_a, pt_b)
}

fn np_rect_seg(rect: &ShapeRect, seg: &Seg, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    np_seg_lcb(seg, &rect.outline(), pt_b, pt_a)
}

fn np_rect_lcb(rect: &ShapeRect, chain: &dyn LineChainBase, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    np_lcb_lcb(&rect.outline(), chain, pt_a, pt_b)
}

fn np_seg_seg(a: &Seg, b: &Seg, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    *pt_a = a.nearest_point_seg(b);
    *pt_b = b.nearest_point(*pt_a);
    true
}

fn np_seg_lcb(seg: &Seg, chain_base: &dyn LineChainBase, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    let to_seg = |other: &Seg| {
        let (mut a, mut b) = (V2::ZERO, V2::ZERO);
        np_seg_seg(seg, other, &mut a, &mut b).then(|| (a, b, (b - a).squared_euclidean_norm()))
    };
    let to_arc = |arc: &ShapeArc| {
        let (arc_pt, seg_pt, dist_sq) = arc.nearest_points_seg(seg);
        (seg_pt, arc_pt, dist_sq)
    };
    keep_nearest_on_chain(chain_base, pt_a, pt_b, to_seg, to_arc)
}

fn np_lcb_lcb(a: &dyn LineChainBase, b: &dyn LineChainBase, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    let chain_a = a.as_line_chain();
    let chain_b = b.as_line_chain();
    let mut min_dist_sq = i64::MAX;
    for i in 0..a.get_segment_count() {
        if chain_a.is_some_and(|c| c.is_arc_segment(i)) {
            continue;
        }
        for j in 0..b.get_segment_count() {
            if chain_b.is_some_and(|c| c.is_arc_segment(j)) {
                continue;
            }
            let (mut pa, mut pb) = (V2::ZERO, V2::ZERO);
            if np_seg_seg(&a.get_segment(i as i32), &b.get_segment(j as i32), &mut pa, &mut pb) {
                keep_nearest(&mut min_dist_sq, pa, pb, (pb - pa).squared_euclidean_norm(), pt_a, pt_b);
            }
        }
    }
    if let Some(chain_a) = chain_a {
        for i in 0..chain_a.arc_count() {
            let arc_a = chain_a.arc(i);
            if let Some(chain_b) = chain_b {
                for j in 0..chain_b.arc_count() {
                    let (pa, pb, dist_sq) = arc_a.nearest_points_arc(chain_b.arc(j));
                    keep_nearest(&mut min_dist_sq, pa, pb, dist_sq, pt_a, pt_b);
                }
            }
            for j in 0..b.get_segment_count() {
                let (pa, pb, dist_sq) = arc_a.nearest_points_seg(&b.get_segment(j as i32));
                keep_nearest(&mut min_dist_sq, pa, pb, dist_sq, pt_a, pt_b);
            }
        }
    }
    if let (Some(chain_b), None) = (chain_b, chain_a) {
        for j in 0..chain_b.arc_count() {
            let arc_b = chain_b.arc(j);
            for i in 0..a.get_segment_count() {
                let (pb, pa, dist_sq) = arc_b.nearest_points_seg(&a.get_segment(i as i32));
                keep_nearest(&mut min_dist_sq, pa, pb, dist_sq, pt_a, pt_b);
            }
        }
    }
    min_dist_sq < i64::MAX
}

fn np_arc_circle(arc: &ShapeArc, circle: &ShapeCircle, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    (*pt_a, *pt_b, _) = arc.nearest_points_circle(circle);
    true
}

fn np_arc_rect(arc: &ShapeArc, rect: &ShapeRect, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    (*pt_a, *pt_b, _) = arc.nearest_points_rect(rect);
    true
}

fn np_arc_segment(arc: &ShapeArc, seg: &ShapeSegment, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    (*pt_a, *pt_b, _) = arc.nearest_points_seg(seg.get_seg());
    let dir = (*pt_a - *pt_b).resize(seg.width() / 2);
    *pt_b += dir;
    true
}

fn np_arc_arc(arc_a: &ShapeArc, arc_b: &ShapeArc, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    (*pt_a, *pt_b, _) = arc_a.nearest_points_arc(arc_b);
    true
}

fn np_arc_lcb(arc: &ShapeArc, chain_base: &dyn LineChainBase, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    keep_nearest_on_chain(chain_base, pt_a, pt_b, |seg| Some(arc.nearest_points_seg(seg)), |other| arc.nearest_points_arc(other));
    true
}

fn np_segment_circle(seg: &ShapeSegment, circle: &ShapeCircle, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    if np_circle_seg(circle, seg.get_seg(), pt_b, pt_a) {
        let dir = (*pt_b - *pt_a).resize(seg.width() / 2);
        *pt_a += dir;
        return true;
    }
    false
}

fn np_segment_rect(seg: &ShapeSegment, rect: &ShapeRect, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    if np_rect_seg(rect, seg.get_seg(), pt_b, pt_a) {
        let dir = (*pt_b - *pt_a).resize(seg.width() / 2);
        *pt_a += dir;
        return true;
    }
    false
}

fn np_segment_segment(seg_a: &ShapeSegment, seg_b: &ShapeSegment, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    if np_seg_seg(seg_a.get_seg(), seg_b.get_seg(), pt_a, pt_b) {
        let dir = (*pt_b - *pt_a).resize(seg_a.width() / 2);
        *pt_a += dir;
        let dir = (*pt_a - *pt_b).resize(seg_b.width() / 2);
        *pt_b += dir;
        return true;
    }
    false
}

fn np_segment_lcb(seg: &ShapeSegment, chain: &dyn LineChainBase, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    if np_seg_lcb(seg.get_seg(), chain, pt_a, pt_b) {
        let dir = (*pt_b - *pt_a).resize(seg.width() / 2);
        *pt_a += dir;
        return true;
    }
    false
}

fn np_chain_arc_all_segments(chain: &dyn LineChainBase, arc: &ShapeArc, min_dist_sq: &mut i64, pt_a: &mut V2, pt_b: &mut V2) {
    for i in 0..chain.get_segment_count() {
        let (b, a, dist_sq) = arc.nearest_points_seg(&chain.get_segment(i as i32));
        keep_nearest(min_dist_sq, a, b, dist_sq, pt_a, pt_b);
    }
}

fn lcb<'s>(s: &'s ShapeRef<'_>) -> &'s dyn LineChainBase {
    s.as_line_chain_base().expect("line chain base")
}

fn np_poly_poly(poly_a: &ShapePolySet, poly_b: &ShapePolySet, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    let mut edges = Vec::new();
    let mut it = poly_b.citerate_segments();
    while it.valid() {
        let edge = it.get(poly_b);
        edges.push((ordered_box(edge.a, edge.b), ShapeSegment::from_seg(edge, 0)));
        it.advance(poly_b);
    }
    let blocks: Vec<(Box2I, &[(Box2I, ShapeSegment)])> = edges
        .chunks(EDGE_BLOCK)
        .map(|block| {
            let mut bounds = block[0].0;
            for (edge_box, _) in block {
                bounds.merge(edge_box);
            }
            (bounds, block)
        })
        .collect();
    let mut min_dist_sq = i64::MAX;
    let mut it = poly_a.citerate_segments_with_holes();
    while it.valid() && min_dist_sq > 0 {
        let seg = ShapeSegment::from_seg(it.get(poly_a), 0);
        let reach = ShapeRef::Segment(&seg).bbox(ROUNDING_SLACK);
        for (bounds, block) in &blocks {
            if reach.squared_distance_box(bounds) >= min_dist_sq {
                continue;
            }
            for (edge_box, edge) in *block {
                if reach.squared_distance_box(edge_box) < min_dist_sq {
                    let (mut pa, mut pb) = (V2::ZERO, V2::ZERO);
                    if np_segment_segment(&seg, edge, &mut pa, &mut pb) {
                        keep_nearest(&mut min_dist_sq, pa, pb, (pb - pa).squared_euclidean_norm(), pt_a, pt_b);
                    }
                }
            }
        }
        it.advance(poly_a);
    }
    min_dist_sq < i64::MAX
}

fn nearest_points_single_shapes(a: ShapeRef<'_>, b: ShapeRef<'_>, pt_a: &mut V2, pt_b: &mut V2) -> bool {
    use ShapeRef as S;
    match (a, b) {
        (S::Rect(ra), S::Rect(rb)) => return np_rect_rect(ra, rb, pt_a, pt_b),
        (S::Rect(ra), S::Circle(cb)) => return np_circle_rect(cb, ra, pt_b, pt_a),
        (S::Rect(ra), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => return np_rect_lcb(ra, lcb(&b), pt_a, pt_b),
        (S::Rect(ra), S::Segment(sb)) => return np_segment_rect(sb, ra, pt_b, pt_a),
        (S::Rect(ra), S::Arc(ab)) => return np_arc_rect(ab, ra, pt_b, pt_a),
        (S::Circle(ca), S::Rect(rb)) => return np_circle_rect(ca, rb, pt_a, pt_b),
        (S::Circle(ca), S::Circle(cb)) => return np_circle_circle(ca, cb, pt_a, pt_b),
        (S::Circle(ca), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => return np_circle_lcb(ca, lcb(&b), pt_a, pt_b),
        (S::Circle(ca), S::Segment(sb)) => return np_segment_circle(sb, ca, pt_b, pt_a),
        (S::Circle(ca), S::Arc(ab)) => return np_arc_circle(ab, ca, pt_b, pt_a),
        (S::LineChain(_), S::Rect(rb)) => return np_rect_lcb(rb, lcb(&a), pt_b, pt_a),
        (S::LineChain(_), S::Circle(cb)) => return np_circle_lcb(cb, lcb(&a), pt_b, pt_a),
        (S::LineChain(_), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => return np_lcb_lcb(lcb(&a), lcb(&b), pt_a, pt_b),
        (S::LineChain(_), S::Segment(sb)) => return np_segment_lcb(sb, lcb(&a), pt_b, pt_a),
        (S::LineChain(chain), S::Arc(arc)) => {
            let mut min_dist_sq = i64::MAX;
            np_chain_arc_all_segments(chain, arc, &mut min_dist_sq, pt_a, pt_b);
            for i in 0..chain.arc_count() {
                let (pa, pb, dist_sq) = chain.arc(i).nearest_points_arc(arc);
                keep_nearest(&mut min_dist_sq, pa, pb, dist_sq, pt_a, pt_b);
            }
            return min_dist_sq < i64::MAX;
        }
        (S::Segment(sa), S::Rect(rb)) => return np_segment_rect(sa, rb, pt_a, pt_b),
        (S::Segment(sa), S::Circle(cb)) => return np_segment_circle(sa, cb, pt_a, pt_b),
        (S::Segment(sa), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => return np_segment_lcb(sa, lcb(&b), pt_a, pt_b),
        (S::Segment(sa), S::Segment(sb)) => return np_segment_segment(sa, sb, pt_a, pt_b),
        (S::Segment(sa), S::Arc(ab)) => return np_arc_segment(ab, sa, pt_b, pt_a),
        (S::Simple(_) | S::Tri(_), S::Rect(rb)) => return np_rect_lcb(rb, lcb(&a), pt_b, pt_a),
        (S::Simple(_) | S::Tri(_), S::Circle(cb)) => return np_circle_lcb(cb, lcb(&a), pt_b, pt_a),
        (S::Simple(_) | S::Tri(_), S::LineChain(_)) => return np_lcb_lcb(lcb(&b), lcb(&a), pt_b, pt_a),
        (S::Simple(_) | S::Tri(_), S::Segment(sb)) => return np_segment_lcb(sb, lcb(&a), pt_b, pt_a),
        (S::Simple(_) | S::Tri(_), S::Simple(_) | S::Tri(_)) => return np_lcb_lcb(lcb(&a), lcb(&b), pt_a, pt_b),
        (S::Simple(_) | S::Tri(_), S::Arc(arc)) => {
            let mut min_dist_sq = i64::MAX;
            np_chain_arc_all_segments(lcb(&a), arc, &mut min_dist_sq, pt_a, pt_b);
            return min_dist_sq < i64::MAX;
        }
        (S::Arc(aa), S::Rect(rb)) => return np_arc_rect(aa, rb, pt_a, pt_b),
        (S::Arc(aa), S::Circle(cb)) => return np_arc_circle(aa, cb, pt_a, pt_b),
        (S::Arc(aa), S::LineChain(_) | S::Simple(_) | S::Tri(_)) => return np_arc_lcb(aa, lcb(&b), pt_a, pt_b),
        (S::Arc(aa), S::Segment(sb)) => return np_arc_segment(aa, sb, pt_a, pt_b),
        (S::Arc(aa), S::Arc(ab)) => return np_arc_arc(aa, ab, pt_a, pt_b),
        (S::PolySet(poly_a), S::PolySet(poly_b)) => return np_poly_poly(poly_a, poly_b, pt_a, pt_b),
        (S::PolySet(poly_set), _) => {
            let mut min_dist_sq = i64::MAX;
            let mut it = poly_set.citerate_segments_with_holes();
            while it.valid() {
                let seg = ShapeSegment::from_seg(it.get(poly_set), 0);
                let (mut pa, mut pb) = (V2::ZERO, V2::ZERO);
                if nearest_points_single_shapes(ShapeRef::Segment(&seg), b, &mut pa, &mut pb) {
                    keep_nearest(&mut min_dist_sq, pa, pb, (pb - pa).squared_euclidean_norm(), pt_a, pt_b);
                }
                it.advance(poly_set);
            }
            return min_dist_sq < i64::MAX;
        }
        _ => {}
    }
    if let S::PolySet(poly_set) = b {
        let mut min_dist_sq = i64::MAX;
        let reach = a.bbox(ROUNDING_SLACK);
        let mut it = poly_set.citerate_segments();
        while it.valid() {
            let edge = it.get(poly_set);
            if reach.squared_distance_box(&ordered_box(edge.a, edge.b)) < min_dist_sq {
                let seg = ShapeSegment::from_seg(edge, 0);
                let (mut pa, mut pb) = (V2::ZERO, V2::ZERO);
                if nearest_points_single_shapes(a, ShapeRef::Segment(&seg), &mut pa, &mut pb) {
                    keep_nearest(&mut min_dist_sq, pa, pb, (pb - pa).squared_euclidean_norm(), pt_a, pt_b);
                }
            }
            it.advance(poly_set);
        }
        return min_dist_sq < i64::MAX;
    }
    false
}

impl ShapeRef<'_> {
    pub fn nearest_points(&self, other: &ShapeRef<'_>, pt_this: &mut V2, pt_other: &mut V2) -> bool {
        let pairs: Vec<(ShapeRef<'_>, ShapeRef<'_>)> = match (*self, *other) {
            (ShapeRef::Compound(ca), ShapeRef::Compound(cb)) => ca
                .shapes()
                .iter()
                .flat_map(|ea| cb.shapes().iter().map(move |eb| (ea.as_ref(), eb.as_ref())))
                .collect(),
            (ShapeRef::Compound(ca), b) => ca.shapes().iter().map(|ea| (ea.as_ref(), b)).collect(),
            (a, ShapeRef::Compound(cb)) => cb.shapes().iter().map(|eb| (a, eb.as_ref())).collect(),
            (a, b) => return nearest_points_single_shapes(a, b, pt_this, pt_other),
        };
        let mut min_dist_sq = i64::MAX;
        let mut found = false;
        for (elem_a, elem_b) in pairs {
            let (mut pa, mut pb) = (V2::ZERO, V2::ZERO);
            if nearest_points_single_shapes(elem_a, elem_b, &mut pa, &mut pb) {
                let dist_sq = (pb - pa).squared_euclidean_norm();
                if dist_sq < min_dist_sq {
                    min_dist_sq = dist_sq;
                    *pt_this = pa;
                    *pt_other = pb;
                    found = true;
                }
            }
        }
        found
    }
}

impl ShapeArc {
    pub fn nearest_points_rect(&self, rect: &ShapeRect) -> (V2, V2, i64) {
        let line_chain = rect.outline();
        let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
        ShapeRef::LineChain(&line_chain).nearest_points(&ShapeRef::Arc(self), &mut pt_b, &mut pt_a);
        (pt_a, pt_b, (pt_a - pt_b).squared_euclidean_norm())
    }
}
