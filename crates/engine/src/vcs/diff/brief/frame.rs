use std::collections::{BTreeSet, HashMap};

use crate::geom::V2;
use crate::pcb::trigo::{EdaAngle, rotate_point};
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::EDGE_CUTS;
use crate::pcb::shape::{Shape, ShapeType};

use super::mm;

const GRID: i32 = 1_000;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Frame {
    pub turn: f64,
    pub shift: V2,
}

impl Frame {
    pub const SAME: Frame = Frame { turn: 0.0, shift: V2::ZERO };

    pub fn at(&self, p: V2) -> V2 {
        rotate_point(p, EdaAngle(self.turn)) + self.shift
    }
}

pub(super) fn snap(p: V2) -> (i32, i32) {
    let near = |v: i32| (v + GRID / 2).div_euclid(GRID);
    (near(p.x), near(p.y))
}

pub(super) fn turn_between(from: f64, to: f64) -> f64 {
    let turn = ((to - from) * 100.0).round() / 100.0;
    let turn = turn.rem_euclid(360.0);
    if turn > 180.0 { turn - 360.0 } else { turn }
}

pub(super) type Outline = BTreeSet<(u8, Vec<(i32, i32)>)>;

pub(super) fn geometry(shape: &Shape, frame: Frame) -> (u8, Vec<(i32, i32)>) {
    let base = &shape.base;
    let at = |p: V2| snap(frame.at(p));
    let mut points = match base.shape {
        ShapeType::Rectangle => [base.start, V2::new(base.end.x, base.start.y), base.end, V2::new(base.start.x, base.end.y)].into_iter().map(at).collect(),
        ShapeType::Circle => {
            let radius = (base.end - base.start).euclidean_norm();
            vec![at(base.start), (radius / GRID, 0)]
        }
        ShapeType::Arc => vec![at(base.start), at(base.end), at(base.arc_center)],
        ShapeType::Poly => base.poly.iter().flatten().flat_map(|chain| chain.points.iter().map(|&p| at(p))).collect(),
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            let e = base.ellipse;
            vec![at(e.center), at(base.start), at(base.end), (e.major / GRID, e.minor / GRID)]
        }
        _ => vec![at(base.start), at(base.end)],
    };
    if matches!(base.shape, ShapeType::Rectangle | ShapeType::Segment) {
        points.sort();
    }
    (base.shape as u8, points)
}

pub(super) fn outline(board: &Board, frame: Frame) -> Outline {
    board
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if drawing.layer() == EDGE_CUTS => Some(geometry(shape, frame)),
            _ => None,
        })
        .collect()
}

pub(super) fn outline_size(outline: &Outline) -> Option<String> {
    let points: Vec<(i32, i32)> = outline
        .iter()
        .flat_map(|(kind, points)| {
            if *kind == ShapeType::Circle as u8 {
                let ((x, y), r) = (points[0], points[1].0);
                vec![(x - r, y - r), (x + r, y + r)]
            } else {
                points.clone()
            }
        })
        .collect();
    let x = points.iter().map(|p| p.0);
    let y = points.iter().map(|p| p.1);
    let span = |low: Option<i32>, high: Option<i32>| Some(mm(f64::from((high? - low?) * GRID)));
    Some(format!("{} x {} mm", span(x.clone().min(), x.max())?, span(y.clone().min(), y.max())?))
}

fn corner(outline: &Outline) -> Option<V2> {
    let x = outline.iter().filter_map(|(_, points)| points.first()).map(|p| p.0).min()?;
    let y = outline.iter().filter_map(|(_, points)| points.first()).map(|p| p.1).min()?;
    Some(V2::new(x * GRID, y * GRID))
}

pub(super) struct Found {
    pub frame: Frame,
    pub note: Option<String>,
}

pub(super) fn find(before: &Board, after: &Board, pairs: &[(&Footprint, &Footprint)]) -> Found {
    let mut votes: HashMap<(i64, i32, i32), (usize, Frame)> = HashMap::new();
    for &(was, is) in pairs {
        if was.layer != is.layer {
            continue;
        }
        let turn = turn_between(was.orient.degrees(), is.orient.degrees());
        let turned = Frame { turn, shift: V2::ZERO }.at(was.pos);
        let shift = is.pos - turned;
        let (x, y) = snap(shift);
        votes.entry(((turn * 100.0).round() as i64, x, y)).or_insert((0, Frame { turn, shift })).0 += 1;
    }
    let mut candidates: Vec<(usize, Frame)> = votes.into_values().collect();
    candidates.sort_by_key(|(count, frame)| (std::cmp::Reverse(*count), frame.turn != 0.0, frame.shift != V2::ZERO, frame.shift.x, frame.shift.y));
    let now = outline(after, Frame::SAME);
    let carries = |frame: Frame| !now.is_empty() && outline(before, frame) == now;
    let total = pairs.len();
    let share = |count: usize, percent: usize| count * 100 >= total * percent && (count > 1 || total == 1);
    let with_outline = candidates.iter().find(|(count, frame)| share(*count, 30) && carries(*frame)).copied();
    let majority = candidates.first().copied().filter(|(count, _)| share(*count, 60));
    let chosen = with_outline.or(majority);
    let still = candidates.iter().find(|(_, frame)| frame.turn == 0.0 && snap(frame.shift) == (0, 0));
    let mut frame = match (chosen, still) {
        (Some((count, _)), Some(&(same, frame))) if same >= count => frame,
        (Some((_, frame)), _) => frame,
        (None, _) => Frame::SAME,
    };
    if total == 0 && !now.is_empty() && !carries(Frame::SAME)
        && let (Some(from), Some(to)) = (corner(&outline(before, Frame::SAME)), corner(&now))
        && carries(Frame { turn: 0.0, shift: to - from })
    {
        frame = Frame { turn: 0.0, shift: to - from };
    }
    if frame.turn == 0.0 && snap(frame.shift) == (0, 0) {
        return Found { frame: Frame::SAME, note: None };
    }
    let moved = match (frame.turn == 0.0, snap(frame.shift) == (0, 0)) {
        (true, _) => format!("shifted dx {} dy {} mm", mm(f64::from(frame.shift.x)), mm(f64::from(frame.shift.y))),
        (false, true) => format!("turned {} deg about the page origin", frame.turn),
        (false, false) => format!("turned {} deg about the page origin and shifted dx {} dy {} mm", frame.turn, mm(f64::from(frame.shift.x)), mm(f64::from(frame.shift.y))),
    };
    let count = candidates.iter().find(|(_, other)| *other == frame).map_or(0, |(count, _)| *count);
    let whole = if carries(frame) {
        format!("whole drawing {moved}, outline included")
    } else if now.is_empty() {
        format!("{count} of {total} parts {moved} (no board outline)")
    } else {
        format!("{count} of {total} parts {moved}, but the outline did not move with them")
    };
    Found { frame, note: Some(format!("{whole}; every position below is measured with this removed, in the new file's coordinates")) }
}
