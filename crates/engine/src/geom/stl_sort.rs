// Port of Microsoft STL stl/inc/algorithm and stl/inc/__msvc_heap_algorithms.hpp (std::sort, std::stable_sort).
// Microsoft STL is licensed under Apache-2.0 WITH LLVM-exception.
// KiCad's reference build uses MSVC, so the order of equal elements must follow MSVC's std::sort.

const ISORT_MAX: usize = 32;

pub fn sort_by<T>(v: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    let len = v.len();
    sort_unchecked(v, 0, len, len as isize, &mut less);
}

pub fn stable_sort_by<T: Clone>(v: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    let len = v.len();
    if len <= ISORT_MAX {
        insertion_sort(v, 0, len, &mut less);
        return;
    }
    let half_ceil = len - len / 2;
    buffered_merge_sort(&mut v[..half_ceil], &mut less);
    buffered_merge_sort(&mut v[half_ceil..], &mut less);
    let merged = merge_move(&v[..half_ceil], &v[half_ceil..], &mut less);
    v.clone_from_slice(&merged);
}

pub fn stable_sort_by_less<T>(items: &mut [T], less: impl Fn(&T, &T) -> bool) {
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && less(&items[j], &items[j - 1]) {
            items.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn buffered_merge_sort<T: Clone>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let len = v.len();
    for start in (0..len).step_by(ISORT_MAX) {
        insertion_sort(v, start, (start + ISORT_MAX).min(len), less);
    }
    let mut chunk = ISORT_MAX;
    while chunk < len {
        let mut merged = Vec::with_capacity(len);
        for start in (0..len).step_by(2 * chunk) {
            let (mid, end) = ((start + chunk).min(len), (start + 2 * chunk).min(len));
            merged.extend(merge_move(&v[start..mid], &v[mid..end], less));
        }
        v.clone_from_slice(&merged);
        chunk *= 2;
    }
}

fn merge_move<T: Clone>(left: &[T], right: &[T], less: &mut impl FnMut(&T, &T) -> bool) -> Vec<T> {
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if less(&right[j], &left[i]) {
            out.push(right[j].clone());
            j += 1;
        } else {
            out.push(left[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&left[i..]);
    out.extend_from_slice(&right[j..]);
    out
}

fn sort_unchecked<T>(v: &mut [T], mut first: usize, mut last: usize, mut ideal: isize, less: &mut impl FnMut(&T, &T) -> bool) {
    loop {
        if last - first <= ISORT_MAX {
            insertion_sort(v, first, last, less);
            return;
        }
        if ideal <= 0 {
            make_heap(&mut v[first..last], less);
            sort_heap(&mut v[first..last], less);
            return;
        }
        let (mid_first, mid_last) = partition_by_median_guess(v, first, last, less);
        ideal = (ideal >> 1) + (ideal >> 2);
        if mid_first - first < last - mid_last {
            sort_unchecked(v, first, mid_first, ideal, less);
            first = mid_last;
        } else {
            sort_unchecked(v, mid_last, last, ideal, less);
            last = mid_first;
        }
    }
}

fn insertion_sort<T>(v: &mut [T], first: usize, last: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    for mid in first + 1..last {
        if less(&v[mid], &v[first]) {
            v[first..=mid].rotate_right(1);
        } else {
            let mut hole = mid;
            while less(&v[mid], &v[hole - 1]) {
                hole -= 1;
            }
            v[hole..=mid].rotate_right(1);
        }
    }
}

fn med3<T>(v: &mut [T], first: usize, mid: usize, last: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    if less(&v[mid], &v[first]) {
        v.swap(mid, first);
    }
    if less(&v[last], &v[mid]) {
        v.swap(last, mid);
        if less(&v[mid], &v[first]) {
            v.swap(mid, first);
        }
    }
}

fn guess_median<T>(v: &mut [T], first: usize, mid: usize, last: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    let count = last - first;
    if 40 < count {
        let step = (count + 1) >> 3;
        let two_step = step << 1;
        med3(v, first, first + step, first + two_step, less);
        med3(v, mid - step, mid, mid + step, less);
        med3(v, last - two_step, last - step, last, less);
        med3(v, first + step, mid, last - step, less);
    } else {
        med3(v, first, mid, last, less);
    }
}

fn partition_by_median_guess<T>(v: &mut [T], first: usize, last: usize, less: &mut impl FnMut(&T, &T) -> bool) -> (usize, usize) {
    let mid = first + ((last - first) >> 1);
    guess_median(v, first, mid, last - 1, less);
    let mut pfirst = mid;
    let mut plast = pfirst + 1;
    while first < pfirst && !less(&v[pfirst - 1], &v[pfirst]) && !less(&v[pfirst], &v[pfirst - 1]) {
        pfirst -= 1;
    }
    while plast < last && !less(&v[plast], &v[pfirst]) && !less(&v[pfirst], &v[plast]) {
        plast += 1;
    }
    let mut gfirst = plast;
    let mut glast = pfirst;
    loop {
        while gfirst < last {
            if less(&v[pfirst], &v[gfirst]) {
            } else if less(&v[gfirst], &v[pfirst]) {
                break;
            } else {
                if plast != gfirst {
                    v.swap(plast, gfirst);
                }
                plast += 1;
            }
            gfirst += 1;
        }
        while first < glast {
            if less(&v[glast - 1], &v[pfirst]) {
            } else if less(&v[pfirst], &v[glast - 1]) {
                break;
            } else {
                pfirst -= 1;
                if pfirst != glast - 1 {
                    v.swap(pfirst, glast - 1);
                }
            }
            glast -= 1;
        }
        if glast == first && gfirst == last {
            return (pfirst, plast);
        }
        if glast == first {
            if plast != gfirst {
                v.swap(pfirst, plast);
            }
            plast += 1;
            v.swap(pfirst, gfirst);
            pfirst += 1;
            gfirst += 1;
        } else if gfirst == last {
            glast -= 1;
            pfirst -= 1;
            if glast != pfirst {
                v.swap(glast, pfirst);
            }
            plast -= 1;
            v.swap(pfirst, plast);
        } else {
            glast -= 1;
            v.swap(gfirst, glast);
            gfirst += 1;
        }
    }
}

fn push_heap_by_index<T>(v: &mut [T], mut hole: usize, top: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    while top < hole {
        let parent = (hole - 1) >> 1;
        if !less(&v[parent], &v[hole]) {
            break;
        }
        v.swap(parent, hole);
        hole = parent;
    }
}

fn pop_heap_hole_by_index<T>(v: &mut [T], mut hole: usize, bottom: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    let top = hole;
    let mut idx = hole;
    let max_non_leaf = (bottom - 1) >> 1;
    while idx < max_non_leaf {
        idx = 2 * idx + 2;
        if less(&v[idx], &v[idx - 1]) {
            idx -= 1;
        }
        v.swap(hole, idx);
        hole = idx;
    }
    if idx == max_non_leaf && bottom % 2 == 0 {
        v.swap(hole, bottom - 1);
        hole = bottom - 1;
    }
    push_heap_by_index(v, hole, top, less);
}

fn make_heap<T>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let bottom = v.len();
    let mut hole = bottom >> 1;
    while hole > 0 {
        hole -= 1;
        pop_heap_hole_by_index(v, hole, bottom, less);
    }
}

fn sort_heap<T>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let mut last = v.len();
    while last >= 2 {
        last -= 1;
        v.swap(0, last);
        pop_heap_hole_by_index(&mut v[..last], 0, last, less);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_matches_key_order() {
        let mut seed: u64 = 12345;
        for n in [0usize, 1, 2, 5, 31, 32, 33, 41, 100, 1000, 5000] {
            let mut v: Vec<(i32, usize)> = (0..n)
                .map(|i| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (((seed >> 33) % 17) as i32, i)
                })
                .collect();
            let mut keys: Vec<i32> = v.iter().map(|p| p.0).collect();
            sort_by(&mut v, |a, b| a.0 < b.0);
            keys.sort();
            assert_eq!(v.iter().map(|p| p.0).collect::<Vec<_>>(), keys);
            let mut ids: Vec<usize> = v.iter().map(|p| p.1).collect();
            ids.sort();
            assert_eq!(ids, (0..n).collect::<Vec<_>>());
        }
    }
}
