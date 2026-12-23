// Port of std::sort from libstdc++ bits/stl_algo.h and bits/stl_heap.h (GPL-3.0-or-later WITH GCC-exception-3.1).

const THRESHOLD: usize = 16;

pub fn sort_by<T>(v: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    if v.len() < 2 {
        return;
    }
    introsort_loop(v, 2 * v.len().ilog2(), less);
    let sorted_from_front = v.len().min(THRESHOLD);
    insertion_sort(&mut v[..sorted_from_front], less);
    for last in sorted_from_front..v.len() {
        unguarded_linear_insert(v, last, less);
    }
}

fn introsort_loop<T>(mut v: &mut [T], mut depth_limit: u32, less: &impl Fn(&T, &T) -> bool) {
    while v.len() > THRESHOLD {
        if depth_limit == 0 {
            make_heap(v, less);
            sort_heap(v, less);
            return;
        }
        depth_limit -= 1;
        let cut = unguarded_partition_pivot(v, less);
        let (front, back) = v.split_at_mut(cut);
        introsort_loop(back, depth_limit, less);
        v = front;
    }
}

fn unguarded_partition_pivot<T>(v: &mut [T], less: &impl Fn(&T, &T) -> bool) -> usize {
    move_median_to_first(v, 1, v.len() / 2, v.len() - 1, less);
    let (mut first, mut last) = (1, v.len());
    loop {
        while less(&v[first], &v[0]) {
            first += 1;
        }
        last -= 1;
        while less(&v[0], &v[last]) {
            last -= 1;
        }
        if first >= last {
            return first;
        }
        v.swap(first, last);
        first += 1;
    }
}

fn move_median_to_first<T>(v: &mut [T], a: usize, b: usize, c: usize, less: &impl Fn(&T, &T) -> bool) {
    let median = if less(&v[a], &v[b]) {
        if less(&v[b], &v[c]) {
            b
        } else if less(&v[a], &v[c]) {
            c
        } else {
            a
        }
    } else if less(&v[a], &v[c]) {
        a
    } else if less(&v[b], &v[c]) {
        c
    } else {
        b
    };
    v.swap(0, median);
}

fn insertion_sort<T>(v: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    for i in 1..v.len() {
        if less(&v[i], &v[0]) {
            v[..=i].rotate_right(1);
        } else {
            unguarded_linear_insert(v, i, less);
        }
    }
}

fn unguarded_linear_insert<T>(v: &mut [T], last: usize, less: &impl Fn(&T, &T) -> bool) {
    let mut hole = last;
    while less(&v[last], &v[hole - 1]) {
        hole -= 1;
    }
    v[hole..=last].rotate_right(1);
}

fn adjust_heap<T>(v: &mut [T], mut hole: usize, less: &impl Fn(&T, &T) -> bool) {
    let (top, len) = (hole, v.len());
    let mut child = hole;
    while child < (len - 1) / 2 {
        child = 2 * (child + 1);
        if less(&v[child], &v[child - 1]) {
            child -= 1;
        }
        v.swap(hole, child);
        hole = child;
    }
    if len % 2 == 0 && child == (len - 2) / 2 {
        child = 2 * child + 1;
        v.swap(hole, child);
        hole = child;
    }
    while hole > top && less(&v[(hole - 1) / 2], &v[hole]) {
        v.swap(hole, (hole - 1) / 2);
        hole = (hole - 1) / 2;
    }
}

fn make_heap<T>(v: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    for parent in (0..=(v.len() - 2) / 2).rev() {
        adjust_heap(v, parent, less);
    }
}

fn sort_heap<T>(v: &mut [T], less: &impl Fn(&T, &T) -> bool) {
    for last in (1..v.len()).rev() {
        v.swap(0, last);
        adjust_heap(&mut v[..last], 0, less);
    }
}

#[cfg(test)]
mod tests {
    use super::{make_heap, sort_by, sort_heap};

    #[test]
    fn pins_at_one_position_come_in_the_order_gcc_leaves_them() {
        let pins = [
            ("A1", 0, -22_860), ("A4", 15_240, 15_240), ("A5", 15_240, 10_160), ("A6", 15_240, -2_540), ("A7", 15_240, 2_540), ("A8", 15_240, -12_700),
            ("A9", 15_240, 15_240), ("A12", 0, -22_860), ("B1", 0, -22_860), ("B4", 15_240, 15_240), ("B5", 15_240, 7_620), ("B6", 15_240, -5_080),
            ("B7", 15_240, 0), ("B8", 15_240, -15_240), ("B9", 15_240, 15_240), ("B12", 0, -22_860), ("SH", -7_620, -22_860),
        ];
        let mut sorted = pins.to_vec();
        sort_by(&mut sorted, &|a, b| if a.1 != b.1 { a.1 < b.1 } else { -a.2 < -b.2 });
        let names: Vec<&str> = sorted.iter().map(|pin| pin.0).collect();
        assert_eq!(names, ["SH", "B1", "B12", "A1", "A12", "A9", "B4", "B9", "A4", "A5", "B5", "A7", "B7", "A6", "B6", "A8", "B8"]);
    }

    #[test]
    fn long_lists_with_ties_come_in_the_order_gcc_leaves_them() {
        let expected = [(10, 2_233_207_589_833_241_209), (17, 11_568_835_645_075_201_482), (40, 8_137_091_597_480_804_480), (500, 15_895_294_581_964_626_018), (5000, 3_330_136_322_037_837_870_u64)];
        for (count, hash) in expected {
            let mut values: Vec<(u32, u32)> = (0..count).map(|i| (i * 7919 % 31, i)).collect();
            sort_by(&mut values, &|a, b| a.0 < b.0);
            assert_eq!(values.iter().fold(0_u64, |h, v| h.wrapping_mul(1_000_003).wrapping_add(u64::from(v.1))), hash, "{count} values");
        }
    }

    #[test]
    fn the_heap_sort_of_deep_partitions_orders_odd_and_even_counts() {
        for count in 2..40_u32 {
            let mut values: Vec<u32> = (0..count).map(|i| i * 7919 % 31).collect();
            let mut expected = values.clone();
            expected.sort_unstable();
            make_heap(&mut values, &|a, b| a < b);
            sort_heap(&mut values, &|a, b| a < b);
            assert_eq!(values, expected);
        }
    }
}
