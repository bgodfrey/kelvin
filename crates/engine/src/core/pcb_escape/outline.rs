use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_outline::update_board_outline;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outline {
    Disc { at: V2, radius: i32 },
    Capsule { a: V2, b: V2, radius: i32 },
    Polygon { points: Vec<V2>, radius: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub(crate) low: V2,
    pub(crate) high: V2,
}

impl Bounds {
    pub(crate) fn whole(board: &Board) -> Bounds {
        let outline = Some(update_board_outline(board).bbox(0)).filter(|bbox| bbox.width() > 0);
        let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).map(|pad| pad.pos);
        Bounds::of(outline.into_iter().flat_map(|bbox| [bbox.origin(), bbox.end()]).chain(pads)).unwrap_or(Bounds { low: V2::new(0, 0), high: V2::new(0, 0) })
    }

    pub(crate) fn of(points: impl IntoIterator<Item = V2>) -> Option<Bounds> {
        let mut points = points.into_iter();
        let first = points.next()?;
        Some(points.fold(Bounds { low: first, high: first }, |found, at| Bounds {
            low: V2::new(found.low.x.min(at.x), found.low.y.min(at.y)),
            high: V2::new(found.high.x.max(at.x), found.high.y.max(at.y)),
        }))
    }

    pub(crate) fn grown(self, by: i32) -> Bounds {
        Bounds { low: V2::new(self.low.x - by, self.low.y - by), high: V2::new(self.high.x + by, self.high.y + by) }
    }

    pub(crate) fn meets(self, other: Bounds) -> bool {
        self.low.x <= other.high.x && other.low.x <= self.high.x && self.low.y <= other.high.y && other.low.y <= self.high.y
    }

    pub(crate) fn holds(self, at: V2) -> bool {
        self.low.x <= at.x && at.x <= self.high.x && self.low.y <= at.y && at.y <= self.high.y
    }
}

fn vector(from: V2, to: V2) -> (f64, f64) {
    (f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y))
}

pub(crate) fn point_to_segment(at: V2, a: V2, b: V2) -> f64 {
    let (dx, dy) = vector(a, b);
    let (px, py) = vector(a, at);
    let square = dx * dx + dy * dy;
    let along = if square == 0.0 { 0.0 } else { ((px * dx + py * dy) / square).clamp(0.0, 1.0) };
    let (x, y) = (px - along * dx, py - along * dy);
    (x * x + y * y).sqrt()
}

fn side(a: V2, b: V2, at: V2) -> f64 {
    let (dx, dy) = vector(a, b);
    let (px, py) = vector(a, at);
    dx * py - dy * px
}

pub(crate) fn segment_to_segment(a: V2, b: V2, c: V2, d: V2) -> f64 {
    let crossed = side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0;
    if crossed {
        return 0.0;
    }
    point_to_segment(a, c, d).min(point_to_segment(b, c, d)).min(point_to_segment(c, a, b)).min(point_to_segment(d, a, b))
}

fn inside(points: &[V2], at: V2) -> bool {
    let mut within = false;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        if (a.y > at.y) != (b.y > at.y) && (side(*a, *b, at) > 0.0) == (b.y > a.y) {
            within = !within;
        }
    }
    within
}

impl Outline {
    pub(crate) fn bounds(&self) -> Bounds {
        let around = |points: &[V2], radius: i32| Bounds::of(points.iter().copied()).expect("an outline has a point").grown(radius);
        match self {
            Outline::Disc { at, radius } => around(&[*at], *radius),
            Outline::Capsule { a, b, radius } => around(&[*a, *b], *radius),
            Outline::Polygon { points, radius } => around(points, *radius),
        }
    }

    pub(crate) fn distance(&self, a: V2, b: V2) -> f64 {
        match self {
            Outline::Disc { at, radius } => point_to_segment(*at, a, b) - f64::from(*radius),
            Outline::Capsule { a: c, b: d, radius } => segment_to_segment(a, b, *c, *d) - f64::from(*radius),
            Outline::Polygon { points, radius } => {
                if inside(points, a) {
                    return -f64::from(*radius);
                }
                let edges = points.iter().zip(points.iter().cycle().skip(1));
                edges.map(|(&c, &d)| segment_to_segment(a, b, c, d)).fold(f64::INFINITY, f64::min) - f64::from(*radius)
            }
        }
    }
}
