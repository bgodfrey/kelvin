// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/include/clipper2/clipper.minkowski.h.
// Clipper2 is copyright Angus Johnson 2010-2023 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use super::core::{FillRule, Path64, Paths64, is_positive};

fn minkowski(pattern: &[super::core::Point64], path: &[super::core::Point64], is_sum: bool, is_closed: bool) -> Paths64 {
    let delta = if is_closed { 0 } else { 1 };
    let (pat_len, path_len) = (pattern.len(), path.len());
    if pat_len == 0 || path_len == 0 {
        return Paths64::new();
    }

    let tmp: Paths64 = path
        .iter()
        .map(|&p| pattern.iter().map(|&pt2| if is_sum { p + pt2 } else { p - pt2 }).collect())
        .collect();

    let mut result = Paths64::with_capacity((path_len - delta) * pat_len);
    let mut g = if is_closed { path_len - 1 } else { 0 };
    let mut h = pat_len - 1;
    for i in delta..path_len {
        for j in 0..pat_len {
            let mut quad: Path64 = vec![tmp[g][h], tmp[i][h], tmp[i][j], tmp[g][j]];
            if !is_positive(&quad) {
                quad.reverse();
            }
            result.push(quad);
            h = j;
        }
        g = i;
    }
    result
}

pub fn minkowski_sum(pattern: &Path64, path: &Path64, is_closed: bool) -> Paths64 {
    super::union_subjects(&minkowski(pattern, path, true, is_closed), FillRule::NonZero)
}

pub fn minkowski_diff(pattern: &Path64, path: &Path64, is_closed: bool) -> Paths64 {
    super::union_subjects(&minkowski(pattern, path, false, is_closed), FillRule::NonZero)
}
