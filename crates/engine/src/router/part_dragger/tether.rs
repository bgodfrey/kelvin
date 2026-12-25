use crate::geom::direction45::{AngleType, CornerMode, Direction45};
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

const REACH: i32 = 8;
const MIN_CORNER_LENGTH: i32 = 100_000;
const DISTURBED: f64 = 0.35;
const COMPASS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

fn turn_cost(turn: AngleType) -> f64 {
    match turn {
        AngleType::Straight => 0.0,
        AngleType::Obtuse => 1.0,
        AngleType::Right => 4.0,
        AngleType::Acute => 30.0,
        AngleType::HalfFull => 300.0,
        AngleType::Undefined => 2.0,
    }
}

fn turns(chain: &ShapeLineChain) -> f64 {
    let direction = |index: i32| Direction45::from_seg(&chain.csegment(index), false);
    (1..chain.segment_count()).map(|index| turn_cost(direction(index - 1).angle(&direction(index)))).sum()
}

fn ray_hit(from: V2, compass: (i32, i32), segment: &Seg) -> Option<V2> {
    let (dx, dy) = (i64::from(compass.0), i64::from(compass.1));
    let (ax, ay) = (i64::from(segment.a.x - from.x), i64::from(segment.a.y - from.y));
    let (sx, sy) = (i64::from(segment.b.x - segment.a.x), i64::from(segment.b.y - segment.a.y));
    let across = dx * sy - dy * sx;
    if across == 0 {
        return None;
    }
    let along = (ax * sy - ay * sx) as f64 / across as f64;
    let share = (ax * dy - ay * dx) as f64 / across as f64;
    let inside = along >= 1.0 && (0.0..=1.0).contains(&share) && along < f64::from(i32::MAX / 4);
    inside.then(|| from + V2::new((along * dx as f64).round() as i32, (along * dy as f64).round() as i32))
}

pub(super) fn rerouted(original: &ShapeLineChain, end: V2, width: i32, held: bool) -> Vec<ShapeLineChain> {
    let corner_length = f64::from(width.max(MIN_CORNER_LENGTH)) * 1.5;
    let last = original.point_count() - 1;
    let mut ways: Vec<(f64, ShapeLineChain)> = Vec::new();
    let mut offer = |lead: &[V2], kept_from: i32, replaced: i64| {
        let mut chain = ShapeLineChain::from_points(lead, false);
        chain.append_chain(&original.slice(kept_from, -1));
        chain.simplify2(true);
        if chain.segment_count() > 0 {
            let cost = chain.length() as f64 + corner_length * turns(&chain) + DISTURBED * replaced as f64;
            ways.push((cost, chain));
        }
    };
    let mut replaced = 0;
    for index in 0..=last.min(if held { 0 } else { REACH }) {
        let corner = original.cpoint(index);
        if index > 0 {
            let segment = original.csegment(index - 1);
            if !original.is_arc_segment((index - 1) as usize) {
                for compass in COMPASS {
                    if let Some(hit) = ray_hit(end, compass, &segment) {
                        offer(&[end, hit], index, replaced + i64::from((hit - segment.a).euclidean_norm()));
                    }
                }
            }
            replaced += i64::from((segment.b - segment.a).euclidean_norm());
        }
        for diagonal_first in [false, true] {
            let lead = Direction45::default().build_initial_trace(end, corner, diagonal_first, CornerMode::Mitered45);
            offer(lead.cpoints(), index, replaced);
        }
    }
    ways.sort_by(|a, b| a.0.total_cmp(&b.0));
    ways.dedup_by(|a, b| a.1.cpoints() == b.1.cpoints());
    ways.into_iter().map(|(_, chain)| chain).collect()
}
