// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/include/clipper2/clipper.h.
// Clipper2 is copyright Angus Johnson 2010-2025 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

mod add_paths;
mod ael;
mod ael_blocks;
mod build;
pub mod core;
mod engine;
mod heap4;
mod horz_index;
mod intersect;
mod minkowski;
mod offset;
mod polytree;
mod rectclip;
mod scanbeam;
mod schedule;
mod split_scan;
mod stripe;
#[cfg(test)]
mod tests;

pub use build::ClipperD;
#[cfg(any(test, feature = "kernel-oracle"))]
pub use horz_index::{lower_stripe_thresholds_on_this_thread, take_stripe_builds_on_this_thread};
#[cfg(any(test, feature = "kernel-oracle"))]
pub use ael_blocks::take_ael_block_splits_on_this_thread;
pub use core::*;
pub use engine::{ClipType, Clipper64, PathType, ZCallback64, ZCallbackD};
pub use minkowski::{minkowski_diff, minkowski_sum};
pub use offset::{ClipperOffset, DeltaCallback64, EndType, JoinType, ellipse};
pub use polytree::{PolyPath, PolyTree, PolyTree64, PolyTreeD, poly_tree_to_paths64, poly_tree_to_paths_d};
pub use rectclip::{RectClip64, RectClipLines64};
pub use stripe::path2_contains_path1;

#[doc(hidden)]
pub fn msvc_sort_for_oracle<T: Copy, F: FnMut(&T, &T) -> bool>(v: &mut [T], pred: F) {
    super::stl_sort::sort_by(v, pred);
}

pub fn boolean_op(cliptype: ClipType, fillrule: FillRule, subjects: &[Path64], clips: &[Path64]) -> Paths64 {
    let mut result = Paths64::new();
    let mut open = Paths64::new();
    let mut clipper = Clipper64::new();
    clipper.add_subject(subjects);
    clipper.add_clip(clips);
    clipper.execute(cliptype, fillrule, &mut result, &mut open);
    result
}

pub fn boolean_op_tree(cliptype: ClipType, fillrule: FillRule, subjects: &[Path64], clips: &[Path64], solution: &mut PolyTree64) {
    let mut sol_open = Paths64::new();
    let mut clipper = Clipper64::new();
    clipper.add_subject(subjects);
    clipper.add_clip(clips);
    clipper.execute_tree(cliptype, fillrule, solution, &mut sol_open);
}

pub fn boolean_op_d(
    cliptype: ClipType,
    fillrule: FillRule,
    subjects: &[PathD],
    clips: &[PathD],
    precision: i32,
) -> Result<PathsD, ClipperError> {
    let precision = check_precision_range(precision)?;
    let mut result = PathsD::new();
    let mut open = PathsD::new();
    let mut clipper = ClipperD::new(precision)?;
    clipper.add_subject(subjects)?;
    clipper.add_clip(clips)?;
    clipper.execute(cliptype, fillrule, &mut result, &mut open);
    Ok(result)
}

pub fn intersect(subjects: &[Path64], clips: &[Path64], fillrule: FillRule) -> Paths64 {
    boolean_op(ClipType::Intersection, fillrule, subjects, clips)
}

pub fn union(subjects: &[Path64], clips: &[Path64], fillrule: FillRule) -> Paths64 {
    boolean_op(ClipType::Union, fillrule, subjects, clips)
}

pub fn union_subjects(subjects: &[Path64], fillrule: FillRule) -> Paths64 {
    let mut result = Paths64::new();
    let mut open = Paths64::new();
    let mut clipper = Clipper64::new();
    clipper.add_subject(subjects);
    clipper.execute(ClipType::Union, fillrule, &mut result, &mut open);
    result
}

pub fn difference(subjects: &[Path64], clips: &[Path64], fillrule: FillRule) -> Paths64 {
    boolean_op(ClipType::Difference, fillrule, subjects, clips)
}

pub fn xor(subjects: &[Path64], clips: &[Path64], fillrule: FillRule) -> Paths64 {
    boolean_op(ClipType::Xor, fillrule, subjects, clips)
}

pub fn inflate_paths(
    paths: &[Path64],
    delta: f64,
    jt: JoinType,
    et: EndType,
    miter_limit: f64,
    arc_tolerance: f64,
) -> Paths64 {
    if delta == 0.0 {
        return paths.to_vec();
    }
    let mut clip_offset = ClipperOffset::new(miter_limit, arc_tolerance, false, false);
    clip_offset.add_paths(paths, jt, et);
    let mut solution = Paths64::new();
    clip_offset.execute(delta, &mut solution);
    solution
}

#[allow(clippy::too_many_arguments)]
pub fn inflate_paths_d(
    paths: &[PathD],
    delta: f64,
    jt: JoinType,
    et: EndType,
    miter_limit: f64,
    precision: i32,
    arc_tolerance: f64,
) -> Result<PathsD, ClipperError> {
    let precision = check_precision_range(precision)?;
    if delta == 0.0 {
        return Ok(paths.to_vec());
    }
    let scale = 10f64.powf(f64::from(precision));
    let mut clip_offset = ClipperOffset::new(miter_limit, arc_tolerance * scale, false, false);
    clip_offset.add_paths(&scale_paths_64_from_d(paths, scale, scale)?, jt, et);
    let mut solution = Paths64::new();
    clip_offset.execute(delta * scale, &mut solution);
    scale_paths_d_from_64(&solution, 1.0 / scale, 1.0 / scale)
}

pub fn rect_clip(rect: &Rect64, paths: &[Path64]) -> Paths64 {
    if rect.is_empty() || paths.is_empty() {
        return Paths64::new();
    }
    RectClip64::new(*rect).execute(paths)
}

pub fn rect_clip_lines(rect: &Rect64, lines: &[Path64]) -> Paths64 {
    if rect.is_empty() || lines.is_empty() {
        return Paths64::new();
    }
    RectClipLines64::new(*rect).execute(lines)
}

fn get_next(mut current: usize, high: usize, flags: &[bool]) -> usize {
    current += 1;
    while current <= high && flags[current] {
        current += 1;
    }
    if current <= high {
        return current;
    }
    current = 0;
    while flags[current] {
        current += 1;
    }
    current
}

fn get_prior(mut current: usize, high: usize, flags: &[bool]) -> usize {
    if current == 0 {
        current = high;
    } else {
        current -= 1;
    }
    while current > 0 && flags[current] {
        current -= 1;
    }
    if !flags[current] {
        return current;
    }
    current = high;
    while flags[current] {
        current -= 1;
    }
    current
}

pub fn simplify_path(path: &[Point64], epsilon: f64, is_closed_path: bool) -> Path64 {
    let len = path.len();
    let eps_sqr = sqr(epsilon);
    if len < 4 {
        return path.to_vec();
    }
    let high = len - 1;

    let mut flags = vec![false; len];
    let mut dist_sqr = vec![0.0; len];
    let mut curr = 0;
    if is_closed_path {
        dist_sqr[0] = perpendic_dist_from_line_sqrd(path[0], path[high], path[1]);
        dist_sqr[high] = perpendic_dist_from_line_sqrd(path[high], path[0], path[high - 1]);
    } else {
        dist_sqr[0] = MAX_DBL;
        dist_sqr[high] = MAX_DBL;
    }
    for i in 1..high {
        dist_sqr[i] = perpendic_dist_from_line_sqrd(path[i], path[i - 1], path[i + 1]);
    }

    loop {
        if dist_sqr[curr] > eps_sqr {
            let start = curr;
            loop {
                curr = get_next(curr, high, &flags);
                if !(curr != start && dist_sqr[curr] > eps_sqr) {
                    break;
                }
            }
            if curr == start {
                break;
            }
        }

        let mut prior = get_prior(curr, high, &flags);
        let mut next = get_next(curr, high, &flags);
        if next == prior {
            break;
        }

        let prior2;
        if dist_sqr[next] < dist_sqr[curr] {
            prior2 = prior;
            prior = curr;
            curr = next;
            next = get_next(next, high, &flags);
        } else {
            prior2 = get_prior(prior, high, &flags);
        }

        flags[curr] = true;
        curr = next;
        next = get_next(next, high, &flags);

        if is_closed_path || (curr != high && curr != 0) {
            dist_sqr[curr] = perpendic_dist_from_line_sqrd(path[curr], path[prior], path[next]);
        }
        if is_closed_path || (prior != 0 && prior != high) {
            dist_sqr[prior] = perpendic_dist_from_line_sqrd(path[prior], path[prior2], path[curr]);
        }
    }
    path.iter().zip(&flags).filter(|(_, f)| !**f).map(|(p, _)| *p).collect()
}

pub fn simplify_paths(paths: &[Path64], epsilon: f64, is_closed_path: bool) -> Paths64 {
    paths.iter().map(|p| simplify_path(p, epsilon, is_closed_path)).collect()
}
