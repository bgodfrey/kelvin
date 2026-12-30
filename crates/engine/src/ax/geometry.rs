use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::vector2d::V2L;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::drawing_bbox;
use crate::pcb::shape::ShapeType;
use crate::pcb::track::Track;

const ARC_ERROR_NM: i32 = 1_000;

pub(super) fn span_box(a: V2, b: V2) -> Box2I {
    let min = V2::new(a.x.min(b.x), a.y.min(b.y));
    let max = V2::new(a.x.max(b.x), a.y.max(b.y));
    Box2I::new(min, V2L::new(i64::from(max.x) - i64::from(min.x), i64::from(max.y) - i64::from(min.y)))
}

pub(super) fn points_box(points: &[V2]) -> Box2I {
    let Some(&first) = points.first() else { return Box2I::default() };
    let (mut min, mut max) = (first, first);
    for &point in &points[1..] {
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
    }
    Box2I::new(min, V2L::new(i64::from(max.x) - i64::from(min.x), i64::from(max.y) - i64::from(min.y)))
}

pub fn point_box_distance(p: V2, target: &Box2I) -> i64 {
    let gap = |low: i32, high: i32, at: i32| (i64::from(low) - i64::from(at)).max(i64::from(at) - i64::from(high)).max(0);
    let (dx, dy) = (gap(target.left(), target.right(), p.x), gap(target.top(), target.bottom(), p.y));
    (dx as f64).hypot(dy as f64).round() as i64
}

pub fn segment_box_distance(a: V2, b: V2, target: &Box2I) -> i64 {
    if target.intersects_segment(a, b) || target.contains(a) {
        return 0;
    }
    let corners = [V2::new(target.left(), target.top()), V2::new(target.right(), target.top()), V2::new(target.right(), target.bottom()), V2::new(target.left(), target.bottom())];
    let to_segment = |p: V2| {
        let (ax, ay, bx, by, px, py) = (f64::from(a.x), f64::from(a.y), f64::from(b.x), f64::from(b.y), f64::from(p.x), f64::from(p.y));
        let (dx, dy) = (bx - ax, by - ay);
        let span = dx * dx + dy * dy;
        let t = if span == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / span).clamp(0.0, 1.0) };
        ((ax + t * dx - px).hypot(ay + t * dy - py)).round() as i64
    };
    let ends = point_box_distance(a, target).min(point_box_distance(b, target));
    corners.into_iter().map(to_segment).fold(ends, i64::min)
}

pub fn arc_points(start: V2, mid: V2, end: V2) -> Vec<V2> {
    ShapeArc::new(start, mid, end, 0).convert_to_polyline(ARC_ERROR_NM, None).cpoints().to_vec()
}

fn line_box_distance(points: &[V2], target: &Box2I) -> i64 {
    match points {
        [one] => point_box_distance(*one, target),
        _ => points.array_windows().map(|&[a, b]| segment_box_distance(a, b, target)).min().unwrap_or(i64::MAX),
    }
}

pub(super) enum TrackReach {
    Line([V2; 2]),
    Arc(Vec<V2>),
}

impl TrackReach {
    pub(super) fn new(track: &Track) -> Self {
        match track.mid {
            None => Self::Line([track.start, track.end]),
            Some(mid) => Self::Arc(arc_points(track.start, mid, track.end)),
        }
    }

    pub(super) fn bounds(&self) -> Box2I {
        match self {
            Self::Line([a, b]) => span_box(*a, *b),
            Self::Arc(points) => points_box(points),
        }
    }

    pub(super) fn distance(&self, width: i32, target: &Box2I) -> i64 {
        let centre = match self {
            Self::Line([a, b]) => segment_box_distance(*a, *b, target),
            Self::Arc(points) => line_box_distance(points, target),
        };
        (centre - i64::from(width / 2)).max(0)
    }
}

pub fn track_box_distance(track: &Track, target: &Box2I) -> i64 {
    TrackReach::new(track).distance(track.width, target)
}

pub fn drawing_meets(board: &Board, footprint: Option<&Footprint>, drawing: &Drawing, area: &Box2I) -> Option<Box2I> {
    let bbox = drawing_bbox(board, footprint, drawing)?;
    if !bbox.intersects(area) {
        return None;
    }
    let Drawing::Shape(shape) = drawing else { return Some(bbox) };
    let half = i64::from(shape.base.stroke.width.max(0) / 2);
    let line = match shape.base.shape {
        ShapeType::Segment => vec![shape.base.start, shape.base.end],
        ShapeType::Arc => arc_points(shape.base.start, shape.base.arc_mid(), shape.base.end),
        ShapeType::EllipseArc => shape.base.ellipse_points(board.design.max_error),
        _ => return Some(bbox),
    };
    (line_box_distance(&line, area) <= half).then_some(bbox)
}
