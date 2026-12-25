// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_utils.h and src/geometry/shape_utils.cpp.

use super::box2::Box2I;
use super::circle::Circle;
use super::direction45::Directions;
use super::eda_angle::{ANGLE_90, ANGLE_180, EdaAngle, FULL_CIRCLE};
use super::half_line::HalfLine;
use super::point_types::{PT_CENTER, PT_QUADRANT, TypedPoint2I};
use super::seg::Seg;
use super::shape_arc::ShapeArc;
use super::shape_line_chain::ShapeLineChain;
use super::shape_poly_set::ShapePolySet;
use super::shape_rect::ShapeRect;
use super::trigo::get_rotated;
use super::vector2d::{V2, V2D};

pub fn get_other_end(seg: &Seg, p: V2) -> V2 {
    if seg.a == p { seg.b } else { seg.a }
}

pub fn get_shared_endpoint(seg_a: &Seg, seg_b: &Seg) -> Option<V2> {
    if seg_a.a == seg_b.a || seg_a.a == seg_b.b {
        Some(seg_a.a)
    } else if seg_a.b == seg_b.a || seg_a.b == seg_b.b {
        Some(seg_a.b)
    } else {
        None
    }
}

fn box_corners(b: &Box2I) -> [V2; 4] {
    [
        V2::new(b.left(), b.top()),
        V2::new(b.right(), b.top()),
        V2::new(b.right(), b.bottom()),
        V2::new(b.left(), b.bottom()),
    ]
}

pub fn box_to_segs(b: &Box2I) -> [Seg; 4] {
    let c = box_corners(b);
    [Seg::new(c[0], c[1]), Seg::new(c[1], c[2]), Seg::new(c[2], c[3]), Seg::new(c[3], c[0])]
}

pub fn collect_box_corners(b: &Box2I, corners: &mut Vec<V2>) {
    corners.extend_from_slice(&box_corners(b));
}

fn collect_two_points(intersections: impl Iterator<Item = V2>) -> (Option<V2>, Option<V2>) {
    let mut pt_a: Option<V2> = None;
    let mut pt_b: Option<V2> = None;
    for intersection in intersections {
        if pt_a.is_none() || Some(intersection) == pt_a {
            pt_a = Some(intersection);
        } else {
            pt_b = Some(intersection);
        }
    }
    (pt_a, pt_b)
}

pub fn clip_half_line_to_box(ray: &HalfLine, b: &Box2I) -> Option<Seg> {
    let box_segs = box_to_segs(b);
    let (pt_a, pt_b) = collect_two_points(box_segs.iter().filter_map(|s| ray.intersect_seg(s)));
    if let (Some(a), Some(bb)) = (pt_a, pt_b) {
        return Some(Seg::new(a, bb));
    }
    match pt_a {
        Some(a) if a != ray.get_start() => Some(Seg::new(ray.get_start(), a)),
        _ => None,
    }
}

pub fn make_arc_cw90(center: V2, radius: i32, dir: Directions) -> ShapeArc {
    let start = match dir {
        Directions::NW => V2::new(-radius, 0),
        Directions::NE => V2::new(0, -radius),
        Directions::SW => V2::new(0, radius),
        Directions::SE => V2::new(radius, 0),
        _ => return ShapeArc::default(),
    };
    ShapeArc::from_center(center, center + start, ANGLE_90, 0)
}

pub fn make_arc_cw180(center: V2, radius: i32, dir: Directions) -> ShapeArc {
    let start = match dir {
        Directions::N => V2::new(-radius, 0),
        Directions::E => V2::new(0, -radius),
        Directions::S => V2::new(radius, 0),
        Directions::W => V2::new(0, radius),
        _ => return ShapeArc::default(),
    };
    ShapeArc::from_center(center, center + start, ANGLE_180, 0)
}

pub fn get_point(rect: &ShapeRect, dir: Directions, outset: i32) -> V2 {
    let nw = rect.get_position();
    let (w, h) = (rect.width(), rect.height());
    let offset = match dir {
        Directions::N => V2::new(w / 2, -outset),
        Directions::E => V2::new(w + outset, h / 2),
        Directions::S => V2::new(w / 2, h + outset),
        Directions::W => V2::new(-outset, h / 2),
        Directions::NW => V2::new(-outset, -outset),
        Directions::NE => V2::new(w + outset, -outset),
        Directions::SW => V2::new(-outset, h + outset),
        Directions::SE => V2::new(w + outset, h + outset),
        Directions::Undefined => return V2::ZERO,
    };
    nw + offset
}

pub fn get_circle_key_points(circle: &Circle, include_center: bool) -> Vec<TypedPoint2I> {
    let mut pts = Vec::new();
    if include_center {
        pts.push(TypedPoint2I::new(V2::new(0, 0), PT_CENTER));
    }
    let r = circle.radius;
    pts.push(TypedPoint2I::new(V2::new(0, r), PT_QUADRANT));
    pts.push(TypedPoint2I::new(V2::new(r, 0), PT_QUADRANT));
    pts.push(TypedPoint2I::new(V2::new(0, -r), PT_QUADRANT));
    pts.push(TypedPoint2I::new(V2::new(-r, 0), PT_QUADRANT));
    for pt in &mut pts {
        pt.point += circle.center;
    }
    pts
}

pub fn rectify_polygon(poly: &ShapeLineChain) -> ShapeLineChain {
    let mut ra_outline = ShapeLineChain::new();
    let mut handle_segment = |seg: Seg| {
        let p0 = V2::new(seg.a.x, seg.b.y);
        let p1 = V2::new(seg.b.x, seg.a.y);
        ra_outline.append(seg.a, false);
        if !poly.point_inside(p0, 0, false) {
            ra_outline.append(p0, false);
        } else {
            ra_outline.append(p1, false);
        }
    };
    for i in 0..poly.segment_count() {
        handle_segment(poly.csegment(i));
    }
    if !poly.is_closed() && poly.point_count() >= 2 {
        handle_segment(Seg::new(poly.clast_point(), poly.cpoint(0)));
    }
    ra_outline.set_closed(true);
    ra_outline.simplify(0);
    ra_outline
}

pub fn add_hole_if_valid(outline: &mut ShapePolySet, hole: ShapeLineChain) -> bool {
    if hole.point_count() < 3 || hole.area(true) == 0.0 {
        return false;
    }
    outline.add_hole(&hole, -1);
    true
}

pub fn make_regular_polygon_points(center: V2, n: usize, pt0: V2) -> Vec<V2> {
    let pt0_from_c = pt0 - center;
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let pt = get_rotated(pt0_from_c, (FULL_CIRCLE / n as f64) * i as f64);
        pts.push((V2D::from(pt) + V2D::from(center)).round());
    }
    pts
}

pub fn make_regular_polygon_points_radius(
    center: V2,
    n: usize,
    radius: i32,
    across_corners: bool,
    angle: EdaAngle,
) -> Vec<V2> {
    let mut radius = radius;
    if !across_corners {
        radius = (f64::from(radius) / (FULL_CIRCLE / (n * 2) as f64).cos()) as i32;
    }
    let pt0 = center + get_rotated(V2::new(radius, 0), angle);
    make_regular_polygon_points(center, n, pt0)
}

pub fn make_cross_segments(center: V2, size: V2, angle: EdaAngle) -> Vec<Seg> {
    let mut segs = Vec::with_capacity(2);
    let pt0 = center - get_rotated(V2::new(size.x / 2, 0), angle);
    segs.push(Seg::new(pt0, center - (pt0 - center)));
    let pt0 = center - get_rotated(V2::new(0, size.y / 2), angle);
    segs.push(Seg::new(pt0, center - (pt0 - center)));
    segs
}
