// Port of KiCad 10.0.8 common/tool/construction_manager.cpp (SNAP_LINE_MANAGER, SNAP_MANAGER::UpdateSnapGuides), without a view handler: the guides are returned, and nothing is notified.

use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;

const GUIDE_LENGTH: i32 = 500_000;
const LONG_RANGE_ESCAPE_DEGREES: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapGuide {
    pub segment: Seg,
    pub line_width: i32,
    pub highlighted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapLineManager {
    snap_line_origin: Option<V2>,
    snap_line_end: Option<V2>,
    directions: Vec<V2>,
    active_direction: Option<usize>,
}

impl Default for SnapLineManager {
    fn default() -> SnapLineManager {
        let mut manager =
            SnapLineManager { snap_line_origin: None, snap_line_end: None, directions: Vec::new(), active_direction: None };
        manager.set_directions(&[V2::new(1, 0), V2::new(0, 1)]);
        manager
    }
}

fn gcd(a: i32, b: i32) -> i32 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a as i32
}

fn normalize_direction(dir: V2) -> V2 {
    if dir.x == 0 && dir.y == 0 {
        return V2::ZERO;
    }

    let (mut dx, mut dy) = (dir.x, dir.y);
    let gcd = gcd(dx, dy);

    if gcd > 0 {
        dx /= gcd;
        dy /= gcd;
    }

    if dx < 0 || (dx == 0 && dy < 0) {
        dx = -dx;
        dy = -dy;
    }

    V2::new(dx, dy)
}

fn find_direction_index(directions: &[V2], delta: V2) -> Option<usize> {
    let normalized = normalize_direction(delta);

    if normalized == V2::ZERO {
        return None;
    }

    directions.iter().position(|direction| *direction == normalized)
}

pub(super) fn best_grid_point(grid_origin: V2D, grid: V2D, projection: V2D, origin: V2D, dir_unit: V2D, cursor: V2D) -> V2D {
    let rel_projection = projection - grid_origin;
    let mut best_grid_score = f64::MAX;
    let mut best_grid_point = projection;

    for dx in -1..=1 {
        for dy in -1..=1 {
            let grid_x = (rel_projection.x / grid.x).round() * grid.x + f64::from(dx) * grid.x;
            let grid_y = (rel_projection.y / grid.y).round() * grid.y + f64::from(dy) * grid.y;
            let grid_pt = V2D::new(grid_x + grid_origin.x, grid_y + grid_origin.y);

            let grid_delta = grid_pt - origin;
            let grid_dist_along = grid_delta.dot(dir_unit);
            let grid_projection = origin + dir_unit * grid_dist_along;
            let grid_perp_dist = (grid_pt - grid_projection).euclidean_norm();
            let dist_from_cursor = (grid_pt - cursor).euclidean_norm();
            let score = grid_perp_dist + dist_from_cursor * 0.1;

            if score < best_grid_score {
                best_grid_score = score;
                best_grid_point = grid_pt;
            }
        }
    }

    best_grid_point
}

impl SnapLineManager {
    pub fn get_snap_line_origin(&self) -> Option<V2> {
        self.snap_line_origin
    }

    pub fn get_snap_line_end(&self) -> Option<V2> {
        self.snap_line_end
    }

    pub fn has_complete_snap_line(&self) -> bool {
        self.snap_line_origin.is_some() && self.snap_line_end.is_some()
    }

    pub fn get_directions(&self) -> &[V2] {
        &self.directions
    }

    pub fn get_active_direction(&self) -> Option<usize> {
        self.active_direction
    }

    pub fn set_directions(&mut self, directions: &[V2]) {
        let mut unique_directions: Vec<V2> = Vec::with_capacity(directions.len());

        for direction in directions {
            let normalized = normalize_direction(*direction);

            if normalized == V2::ZERO {
                continue;
            }

            if !unique_directions.contains(&normalized) {
                unique_directions.push(normalized);
            }
        }

        if unique_directions != self.directions {
            self.directions = unique_directions;
            self.active_direction = None;

            if let (Some(origin), Some(end)) = (self.snap_line_origin, self.snap_line_end) {
                if find_direction_index(&self.directions, end - origin).is_none() {
                    self.snap_line_end = None;
                }
            }

            if self.directions.is_empty() {
                self.clear_snap_line();
            }
        }
    }

    pub fn set_snap_line_origin(&mut self, origin: V2) {
        if self.snap_line_origin == Some(origin) && self.snap_line_end.is_none() {
            return;
        }

        self.snap_line_origin = Some(origin);
        self.snap_line_end = None;
        self.active_direction = None;
    }

    pub fn set_snap_line_end(&mut self, snap_end: Option<V2>) {
        let Some(origin) = self.snap_line_origin else { return };

        if snap_end != self.snap_line_end {
            self.snap_line_end = snap_end;
            self.active_direction = snap_end.and_then(|end| find_direction_index(&self.directions, end - origin));
        }
    }

    pub fn clear_snap_line(&mut self) {
        self.snap_line_origin = None;
        self.snap_line_end = None;
        self.active_direction = None;
    }

    pub fn set_snapped_anchor(&mut self, anchor_pos: V2) {
        match self.snap_line_origin {
            Some(origin) if find_direction_index(&self.directions, anchor_pos - origin).is_some() => {
                self.set_snap_line_end(Some(anchor_pos));
            }
            _ => self.set_snap_line_origin(anchor_pos),
        }
    }

    pub fn snap_guides(&self, show_highlight: bool) -> Vec<SnapGuide> {
        let Some(origin) = self.snap_line_origin else { return Vec::new() };

        self.directions
            .iter()
            .enumerate()
            .filter(|(_, direction)| **direction != V2::ZERO)
            .map(|(index, direction)| {
                let scaled = *direction * GUIDE_LENGTH;
                let highlighted = show_highlight && self.active_direction == Some(index);
                SnapGuide {
                    segment: Seg::new(origin - scaled, origin + scaled),
                    line_width: if highlighted { 5 } else { 1 },
                    highlighted,
                }
            })
            .collect()
    }

    pub fn get_nearest_snap_line_point(
        &self,
        cursor: V2,
        nearest_grid: V2,
        dist_to_nearest: Option<i32>,
        snap_range: i32,
        grid_size: V2D,
        grid_origin: V2,
    ) -> Option<V2> {
        let snap_line_origin = self.snap_line_origin?;

        if self.directions.is_empty() {
            return None;
        }

        let grid_better_than_nearest = dist_to_nearest.is_none_or(|dist| dist > snap_range);
        let grid_active = grid_size.x > 0.0 && grid_size.y > 0.0;

        if !grid_better_than_nearest {
            return None;
        }

        let escape_range = 2 * snap_range;
        let origin = V2D::from(snap_line_origin);
        let cursor_d = V2D::from(cursor);
        let delta = cursor_d - origin;

        let mut best_perp_distance = f64::MAX;
        let mut best_snap_point: Option<V2> = None;

        for direction in &self.directions {
            let dir_vector = V2D::from(*direction);
            let dir_length = dir_vector.euclidean_norm();

            if dir_length == 0.0 {
                continue;
            }

            let dir_unit = dir_vector / dir_length;
            let distance_along = delta.dot(dir_unit);
            let projection = origin + dir_unit * distance_along;
            let offset = delta - dir_unit * distance_along;
            let perp_distance = offset.euclidean_norm();

            if perp_distance > f64::from(snap_range) {
                continue;
            }

            if perp_distance >= f64::from(escape_range) {
                let delta_angle = EdaAngle::from_vector_d(delta);
                let direction_angle = EdaAngle::from_vector_d(dir_vector);
                let angle_diff = (delta_angle - direction_angle).normalized180().as_degrees();

                if angle_diff.abs() > LONG_RANGE_ESCAPE_DEGREES {
                    continue;
                }
            }

            let mut snap_point = projection;

            if grid_active {
                if direction.x == 0 && direction.y != 0 {
                    snap_point.x = origin.x;
                    snap_point.y = f64::from(nearest_grid.y);
                } else if direction.y == 0 && direction.x != 0 {
                    snap_point.x = f64::from(nearest_grid.x);
                    snap_point.y = origin.y;
                } else {
                    snap_point = best_grid_point(V2D::from(grid_origin), grid_size, projection, origin, dir_unit, cursor_d);
                }
            }

            if perp_distance < best_perp_distance {
                best_perp_distance = perp_distance;
                best_snap_point = Some(V2::new(ki_round(snap_point.x), ki_round(snap_point.y)));
            }
        }

        best_snap_point
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_GRID: V2D = V2D::new(0.0, 0.0);

    #[test]
    fn snapline_directions_cases() {
        let cases: [(&str, fn()); 3] = [("directions_are_reduced_made_positive_and_unique", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_directions(&[V2::new(-2, -2), V2::new(1, 1), V2::new(0, -5), V2::new(0, 0), V2::new(4, -2)]);
                    assert_eq!(manager.get_directions(), [V2::new(1, 1), V2::new(0, 1), V2::new(2, -1)]);
                                        }),
            ("no_directions_clear_the_snap_line", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snap_line_origin(V2::new(10, 10));
                    manager.set_directions(&[V2::ZERO]);
                    assert_eq!(manager.get_snap_line_origin(), None);
                    assert!(manager.get_directions().is_empty());
                                        }),
            ("changing_the_directions_drops_an_end_that_no_direction_reaches", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snapped_anchor(V2::ZERO);
                    manager.set_snapped_anchor(V2::new(0, 40));
                    assert_eq!(manager.get_active_direction(), Some(1));
                    manager.set_directions(&[V2::new(1, 0), V2::new(1, 1)]);
                    assert_eq!(manager.get_snap_line_end(), None);
                    assert_eq!(manager.get_active_direction(), None);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn a_snapped_anchor_on_a_direction_ends_the_line_and_a_snapped_anchor_off_it_starts_a_new_one() {
        let mut manager = SnapLineManager::default();
        manager.set_snapped_anchor(V2::new(0, 0));
        assert_eq!(manager.get_snap_line_origin(), Some(V2::ZERO));
        manager.set_snapped_anchor(V2::new(500, 0));
        assert!(manager.has_complete_snap_line());
        assert_eq!(manager.get_active_direction(), Some(0));
        manager.set_snapped_anchor(V2::new(500, 300));
        assert_eq!(manager.get_snap_line_origin(), Some(V2::new(500, 300)));
        assert_eq!(manager.get_snap_line_end(), None);
        assert_eq!(manager.get_active_direction(), None);
    }

    #[test]
    fn the_guides_run_both_ways_from_the_origin_and_the_active_one_is_thick() {
        let mut manager = SnapLineManager::default();
        assert!(manager.snap_guides(true).is_empty());
        manager.set_snapped_anchor(V2::new(1000, 2000));
        manager.set_snapped_anchor(V2::new(1000, 5000));
        let guides = manager.snap_guides(true);
        assert_eq!(guides.len(), 2);
        assert_eq!(guides[0].segment, Seg::new(V2::new(1000 - 500_000, 2000), V2::new(1000 + 500_000, 2000)));
        assert_eq!((guides[0].line_width, guides[0].highlighted), (1, false));
        assert_eq!((guides[1].line_width, guides[1].highlighted), (5, true));
    }

    #[test]
    fn snapline_nearest_cases() {
        let cases: [(&str, fn()); 5] = [("the_nearest_point_on_a_line_without_a_grid_is_the_projection", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snap_line_origin(V2::new(0, 0));
                    let point = manager.get_nearest_snap_line_point(V2::new(1000, 30), V2::new(1000, 0), None, 100, NO_GRID, V2::ZERO);
                    assert_eq!(point, Some(V2::new(1000, 0)));
                                        }),
            ("the_nearest_point_on_a_horizontal_line_takes_the_x_of_the_grid", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snap_line_origin(V2::new(7, 40));
                    let grid = V2D::new(100.0, 100.0);
                    let point = manager.get_nearest_snap_line_point(V2::new(960, 60), V2::new(1000, 100), None, 100, grid, V2::ZERO);
                    assert_eq!(point, Some(V2::new(1000, 40)));
                                        }),
            ("a_near_anchor_wins_over_the_snap_line", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snap_line_origin(V2::ZERO);
                    let point = manager.get_nearest_snap_line_point(V2::new(1000, 30), V2::new(1000, 0), Some(50), 100, NO_GRID, V2::ZERO);
                    assert_eq!(point, None);
                                        }),
            ("a_cursor_far_from_every_line_snaps_nothing", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snap_line_origin(V2::ZERO);
                    let point = manager.get_nearest_snap_line_point(V2::new(1000, 500), V2::new(1000, 500), None, 100, NO_GRID, V2::ZERO);
                    assert_eq!(point, None);
                                        }),
            ("a_cursor_exactly_at_the_snap_range_is_caught_and_one_unit_further_is_not", || {
                    let mut manager = SnapLineManager::default();
                    manager.set_snap_line_origin(V2::ZERO);
                    let caught = manager.get_nearest_snap_line_point(V2::new(10_000, 100), V2::ZERO, None, 100, NO_GRID, V2::ZERO);
                    assert_eq!(caught, Some(V2::new(10_000, 0)));
                    let missed = manager.get_nearest_snap_line_point(V2::new(10_000, 101), V2::ZERO, None, 100, NO_GRID, V2::ZERO);
                    assert_eq!(missed, None);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
