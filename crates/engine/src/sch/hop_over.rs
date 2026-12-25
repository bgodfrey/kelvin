// Port of KiCad 10.0.8 eeschema/sch_line.cpp (SCH_LINE::ShouldHopOver, SCH_LINE::BuildWireWithHopShape).

use std::f64::consts::PI;

use crate::geom::seg::Seg;
use crate::geom::{V2, V2D};
use crate::sch::items::{Line, LineLayer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HopPiece {
    Segment { start: V2, end: V2 },
    Arc { start: V2, mid: V2, end: V2 },
}

fn is_wire_or_bus(line: &Line) -> bool {
    matches!(line.layer, LineLayer::Wire | LineLayer::Bus)
}

pub fn should_hop_over(me: &Line, candidate: &Line) -> bool {
    let me_vertical = me.end.x == me.start.x;
    let candidate_vertical = candidate.end.x == candidate.start.x;
    if me_vertical && !candidate_vertical {
        return false;
    }
    if candidate_vertical && !me_vertical {
        return true;
    }
    let slope_me = f64::from(me.end.y - me.start.y) / f64::from(me.end.x - me.start.x);
    let slope_candidate = f64::from(candidate.end.y - candidate.start.y) / f64::from(candidate.end.x - candidate.start.x);
    if slope_me.abs() == slope_candidate.abs() {
        return slope_me < slope_candidate;
    }
    slope_me.abs() < slope_candidate.abs()
}

pub fn build_wire_with_hop_shape<'a>(line: &Line, screen_lines: impl IntoIterator<Item = &'a Line>, arc_radius: f64) -> Vec<HopPiece> {
    if !is_wire_or_bus(line) {
        return vec![HopPiece::Segment { start: line.start, end: line.end }];
    }
    let is_end_point = |l: &Line, p: V2| p == l.start || p == l.end;
    let current = Seg::new(line.start, line.end);
    let mut intersections: Vec<V2> = Vec::new();
    for existing in screen_lines.into_iter().filter(|l| is_wire_or_bus(l)) {
        if existing.start == line.start && existing.end == line.end {
            continue;
        }
        if !should_hop_over(line, existing) {
            continue;
        }
        if let Some(intersect) = current.intersect(&Seg::new(existing.start, existing.end), true, false) {
            if is_end_point(line, intersect) || is_end_point(existing, intersect) {
                continue;
            }
            if intersections.last() != Some(&intersect) {
                intersections.push(intersect);
            }
        }
    }
    if intersections.is_empty() {
        return vec![HopPiece::Segment { start: line.start, end: line.end }];
    }
    let distance = |a: V2, b: V2| (f64::from(a.x - b.x).powi(2) + f64::from(a.y - b.y).powi(2)).sqrt();
    intersections.sort_by(|a, b| distance(line.start, *a).total_cmp(&distance(line.start, *b)));
    let mut pieces = Vec::new();
    let mut current_start = line.start;
    let r = arc_radius;
    for hop_mid in intersections {
        let line_angle = f64::from(line.end.y - line.start.y).atan2(f64::from(line.end.x - line.start.x));
        let mut arc_angle = line_angle;
        if arc_angle < 0.0 {
            arc_angle += PI;
        } else if arc_angle >= PI {
            arc_angle -= PI;
        }
        let arc_mid = V2::new(hop_mid.x + (r * arc_angle.sin()) as i32, hop_mid.y - (r * arc_angle.cos()) as i32);
        let step = V2D::new((r * line_angle.cos()).round(), (r * line_angle.sin()).round()).to_v2();
        let before_hop = hop_mid - step;
        let after_hop = hop_mid + step;
        pieces.push(HopPiece::Segment { start: current_start, end: before_hop });
        pieces.push(HopPiece::Arc { start: before_hop, mid: arc_mid, end: after_hop });
        current_start = after_hop;
    }
    pieces.push(HopPiece::Segment { start: current_start, end: line.end });
    pieces
}
