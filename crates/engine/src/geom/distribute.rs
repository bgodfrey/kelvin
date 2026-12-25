// Port of KiCad 10.0.8 libs/kimath/src/geometry/distribute.cpp and include/geometry/distribute.h.

use super::util::ki_round;

pub fn get_deltas_for_distribute_by_gaps(item_extents: &[(i32, i32)]) -> Vec<i32> {
    let mut deltas = vec![0; item_extents.len()];
    if item_extents.len() < 3 {
        return deltas;
    }
    let inner = &item_extents[1..item_extents.len() - 1];
    let total_space = item_extents[item_extents.len() - 1].0 - item_extents[0].1;
    let total_gap = inner.iter().fold(total_space, |gap, &(start, end)| gap - (end - start));
    let per_item_gap = f64::from(total_gap) / (item_extents.len() - 1) as f64;
    let mut target_pos = item_extents[0].1;
    for (i, &(start, end)) in inner.iter().enumerate() {
        let accumulated_gaps = (i + 1) as f64 * per_item_gap;
        deltas[i + 1] = target_pos - start + ki_round(accumulated_gaps);
        target_pos += end - start;
    }
    deltas
}

pub fn get_deltas_for_distribute_by_points(item_positions: &[i32]) -> Vec<i32> {
    let mut deltas = vec![0; item_positions.len()];
    if item_positions.len() < 3 {
        return deltas;
    }
    let start_pos = item_positions[0];
    let total_gaps = item_positions[item_positions.len() - 1] - start_pos;
    let item_gap = f64::from(total_gaps) / (item_positions.len() - 1) as f64;
    for i in 1..item_positions.len() - 1 {
        let target_pos = start_pos + ki_round(i as f64 * item_gap);
        deltas[i] = target_pos - item_positions[i];
    }
    deltas
}
