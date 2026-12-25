// Port of KiCad 10.0.8 common/tool/grid_helper.cpp and include/tool/grid_helper.h, for a helper without a tool manager: the grid, the visible grid, the origin and the grid snapping setting are the manual values of KiCad's helper.

use crate::geom::V2;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::kiid::Kiid;

use super::snap_line_manager::{SnapLineManager, best_grid_point};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridHelperGrids {
    Current,
    Connectable,
    Wires,
    Vias,
    Text,
    Graphics,
}

pub const CORNER: i32 = 1;
pub const OUTLINE: i32 = 2;
pub const SNAPPABLE: i32 = 4;
pub const ORIGIN: i32 = 8;
pub const VERTICAL: i32 = 16;
pub const HORIZONTAL: i32 = 32;
pub const CONSTRUCTED: i32 = 64;
pub const ALL: i32 = CORNER | OUTLINE | SNAPPABLE | ORIGIN | VERTICAL | HORIZONTAL | CONSTRUCTED;

#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    pub pos: V2,
    pub flags: i32,
    pub point_types: i32,
    pub items: Vec<Kiid>,
}

impl Anchor {
    pub fn distance(&self, p: V2) -> f64 {
        V2D::new(f64::from(p.x) - f64::from(self.pos.x), f64::from(p.y) - f64::from(self.pos.y)).euclidean_norm()
    }

}

#[derive(Debug, Clone)]
pub struct GridHelper {
    pub anchors: Vec<Anchor>,
    pub aux_axis: Option<V2>,
    pub mask_types: i32,
    pub enable_snap: bool,
    pub enable_grid: bool,
    pub enable_snap_line: bool,
    pub snap_item: Option<Anchor>,
    pub skip_point: V2,
    pub manual_grid: V2D,
    pub manual_visible_grid: V2D,
    pub manual_origin: V2,
    pub manual_grid_snapping: bool,
    pub snap_line_manager: SnapLineManager,
}

impl Default for GridHelper {
    fn default() -> GridHelper {
        GridHelper {
            anchors: Vec::new(),
            aux_axis: None,
            mask_types: ALL,
            enable_snap: true,
            enable_grid: true,
            enable_snap_line: true,
            snap_item: None,
            skip_point: V2::ZERO,
            manual_grid: V2D::new(1.0, 1.0),
            manual_visible_grid: V2D::new(1.0, 1.0),
            manual_origin: V2::ZERO,
            manual_grid_snapping: true,
            snap_line_manager: SnapLineManager::default(),
        }
    }
}

impl GridHelper {
    pub fn get_grid(&self) -> V2 {
        V2::new(ki_round(self.manual_grid.x), ki_round(self.manual_grid.y))
    }

    pub fn get_origin(&self) -> V2 {
        self.manual_origin
    }

    pub fn get_grid_size(&self, _grid: GridHelperGrids) -> V2D {
        self.manual_grid
    }

    pub fn add_anchor(&mut self, pos: V2, flags: i32, items: Vec<Kiid>, point_types: i32) {
        if flags & self.mask_types == flags {
            self.anchors.push(Anchor { pos, flags, point_types, items });
        }
    }

    pub fn can_use_grid(&self) -> bool {
        self.enable_grid && self.manual_grid_snapping
    }

    pub fn align_grid(&self, point: V2) -> V2 {
        compute_nearest(point, self.get_grid(), self.get_origin())
    }

    pub fn align_grid_with(&self, point: V2, grid: V2D, offset: V2D) -> V2 {
        compute_nearest(point, round_vector(grid), round_vector(offset))
    }

    pub fn align(&self, point: V2) -> V2 {
        self.align_with(point, self.get_grid_size(GridHelperGrids::Current), V2D::from(self.get_origin()))
    }

    pub fn align_with(&self, point: V2, grid: V2D, offset: V2D) -> V2 {
        if !self.can_use_grid() {
            return point;
        }

        let mut nearest = self.align_grid_with(point, grid, offset);

        let Some(axis) = self.aux_axis else { return nearest };

        if (axis.x - point.x).abs() < (nearest.x - point.x).abs() {
            nearest.x = axis.x;
        }

        if (axis.y - point.y).abs() < (nearest.y - point.y).abs() {
            nearest.y = axis.y;
        }

        nearest
    }

    pub fn snap_to_construction_lines(&self, point: V2, nearest_grid: V2, grid: V2D, snap_range: f64) -> Option<V2> {
        let snap_origin = self.snap_line_manager.get_snap_line_origin()?;
        let directions = self.snap_line_manager.get_directions();

        if directions.is_empty() {
            return None;
        }

        let active_direction = self.snap_line_manager.get_active_direction();
        let origin_vec = V2D::from(snap_origin);
        let cursor_vec = V2D::from(point);
        let delta = cursor_vec - origin_vec;

        let mut best_point: Option<V2> = None;
        let mut best_perp = f64::MAX;
        let mut best_distance = f64::MAX;

        for (index, dir) in directions.iter().enumerate() {
            let dir_vector = V2D::from(*dir);
            let dir_length = dir_vector.euclidean_norm();

            if dir_length == 0.0 {
                continue;
            }

            let dir_unit = dir_vector / dir_length;
            let distance_along = delta.dot(dir_unit);
            let projection = origin_vec + dir_unit * distance_along;
            let offset = delta - dir_unit * distance_along;
            let perp_distance = offset.euclidean_norm();

            let mut snap_threshold = snap_range;

            if active_direction == Some(index) {
                snap_threshold *= 1.5;
            }

            if perp_distance > snap_threshold {
                continue;
            }

            let mut candidate = projection;

            if self.can_use_grid() {
                if dir.x == 0 && dir.y != 0 {
                    candidate.x = f64::from(snap_origin.x);
                    candidate.y = f64::from(nearest_grid.y);
                } else if dir.y == 0 && dir.x != 0 {
                    candidate.x = f64::from(nearest_grid.x);
                    candidate.y = f64::from(snap_origin.y);
                } else {
                    candidate = best_grid_point(V2D::from(self.get_origin()), grid, projection, origin_vec, dir_unit, cursor_vec);
                }
            }

            let candidate_int = candidate.round();

            if candidate_int == self.skip_point {
                continue;
            }

            let candidate_distance = V2D::new(f64::from(candidate_int.x - point.x), f64::from(candidate_int.y - point.y)).euclidean_norm();

            if perp_distance < best_perp || ((perp_distance - best_perp).abs() < 1e-9 && candidate_distance < best_distance) {
                best_perp = perp_distance;
                best_distance = candidate_distance;
                best_point = Some(candidate_int);
            }
        }

        best_point
    }
}

fn round_vector(v: V2D) -> V2 {
    V2::new(ki_round(v.x), ki_round(v.y))
}

pub fn compute_nearest(point: V2, grid: V2, offset: V2) -> V2 {
    let nearest = |p: i32, g: i32, o: i32| ki_round(f64::from(p.wrapping_sub(o)) / f64::from(g)).wrapping_mul(g).wrapping_add(o);
    V2::new(nearest(point.x, grid.x, offset.x), nearest(point.y, grid.y, offset.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper(grid: f64, origin: V2) -> GridHelper {
        GridHelper {
            manual_grid: V2D::new(grid, grid),
            manual_origin: origin,
            manual_grid_snapping: true,
            ..GridHelper::default()
        }
    }

    #[test]
    fn grid_helper_align_cases() {
        let cases: [(&str, fn()); 9] = [("align_basic", || {
                    let helper = helper(100.0, V2::ZERO);
                    assert_eq!(helper.align(V2::new(149, 251)), V2::new(100, 300));
                    assert_eq!(helper.align(V2::new(200, 300)), V2::new(200, 300));
                    assert_eq!(helper.align(V2::new(-149, -251)), V2::new(-100, -300));
                                        }),
            ("align_grid_with_custom_grid", || {
                    let helper = helper(50.0, V2::ZERO);
                    assert_eq!(helper.align_grid(V2::new(26, 74)), V2::new(50, 50));
                    assert_eq!(helper.align_grid_with(V2::new(26, 74), V2D::new(25.0, 25.0), V2D::new(0.0, 0.0)), V2::new(25, 75));
                                        }),
            ("align_with_origin_offset", || {
                    let helper = helper(100.0, V2::new(25, 25));
                    assert_eq!(helper.align_grid(V2::new(149, 251)), V2::new(125, 225));
                                        }),
            ("align_with_auxiliary_axes", || {
                    let mut helper = helper(100.0, V2::ZERO);
                    helper.aux_axis = Some(V2::new(75, 75));
                    assert_eq!(helper.align(V2::new(80, 80)), V2::new(75, 75));
                    assert_eq!(helper.align(V2::new(95, 95)), V2::new(100, 100));
                    helper.aux_axis = None;
                    assert_eq!(helper.align(V2::new(80, 80)), V2::new(100, 100));
                                        }),
            ("grid_snapping_disabled", || {
                    let mut helper = helper(100.0, V2::ZERO);
                    helper.manual_grid_snapping = false;
                    let original = V2::new(149, 251);
                    assert_eq!(helper.align(original), original);
                    assert_eq!(helper.align_grid(original), V2::new(100, 300));
                                        }),
            ("use_grid_disabled", || {
                    let mut helper = helper(100.0, V2::ZERO);
                    helper.enable_grid = false;
                    let original = V2::new(149, 251);
                    assert_eq!(helper.align(original), original);
                                        }),
            ("asymmetric_grid", || {
                    let mut helper = helper(25.0, V2::ZERO);
                    helper.manual_grid = V2D::new(25.0, 75.0);
                    assert_eq!(helper.align(V2::new(30, 100)), V2::new(25, 75));
                    assert_eq!(helper.align(V2::new(40, 120)), V2::new(50, 150));
                                        }),
            ("edge_cases", || {
                    let mut helper = helper(1.0, V2::ZERO);
                    assert_eq!(helper.align(V2::new(5, 5)), V2::new(5, 5));
                    assert_eq!(helper.align(V2::ZERO), V2::ZERO);
                    helper.manual_grid = V2D::new(10000.0, 10000.0);
                    assert_eq!(helper.align(V2::new(3000, 7000)), V2::new(0, 10000));
                                        }),
            ("align_grid_with_non_page_origin", || {
                    let cases = [
                        GridCase { grid_mm: 1.0, origin: V2::new(47_300_000, 25_300_000), point: V2::new(127_400_000, 95_400_000) },
                        GridCase { grid_mm: 0.5, origin: V2::new(47_300_000, 25_300_000), point: V2::new(127_400_000, 95_400_000) },
                        GridCase { grid_mm: 0.1, origin: V2::new(47_300_000, 25_300_000), point: V2::new(127_340_000, 95_340_000) },
                        GridCase { grid_mm: 0.635, origin: V2::new(47_625_000, 25_400_000), point: V2::new(127_960_000, 95_250_000) },
                        GridCase { grid_mm: 0.254, origin: V2::new(47_752_000, 25_400_000), point: V2::new(127_960_000, 95_250_000) },
                        GridCase { grid_mm: 1.27, origin: V2::new(47_625_000, 25_400_000), point: V2::new(127_960_000, 95_250_000) },
                    ];

                    for case in cases {
                        let size = rounded_grid(case.grid_mm);
                        let expected = |p: i32, o: i32| ki_round(f64::from(p - o) / f64::from(size)) * size + o;
                        let expected = V2::new(expected(case.point.x, case.origin.x), expected(case.point.y, case.origin.y));

                        let grid_d = V2D::new(case.grid_mm * IU_PER_MM, case.grid_mm * IU_PER_MM);
                        let helper = helper(case.grid_mm * IU_PER_MM, case.origin);

                        let result_d = helper.align_grid_with(case.point, grid_d, V2D::from(case.origin));
                        let result_i = helper.align_grid(case.point);

                        assert_eq!(result_d, expected, "{} mm grid", case.grid_mm);
                        assert_eq!(result_i, expected, "{} mm grid", case.grid_mm);
                        assert_eq!((result_d.x - case.origin.x) % size, 0);
                        assert_eq!((result_d.y - case.origin.y) % size, 0);
                    }
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn only_the_anchors_that_fit_the_mask_are_kept() {
        let mut helper = GridHelper::default();
        helper.mask_types = OUTLINE | SNAPPABLE;
        helper.add_anchor(V2::ZERO, OUTLINE, Vec::new(), 0);
        helper.add_anchor(V2::ZERO, CORNER, Vec::new(), 0);
        helper.add_anchor(V2::ZERO, OUTLINE | CORNER, Vec::new(), 0);
        assert_eq!(helper.anchors.len(), 1);
    }

    const IU_PER_MM: f64 = 1_000_000.0;

    struct GridCase {
        grid_mm: f64,
        origin: V2,
        point: V2,
    }

    fn rounded_grid(grid_mm: f64) -> i32 {
        ki_round(grid_mm * IU_PER_MM)
    }

    #[test]
    fn movement_from_an_off_grid_anchor_ends_on_the_grid() {
        let cases = [
            (0.1, V2::new(50_000, 50_000), V2::new(300_000, 300_000)),
            (0.254, V2::new(127_000, 127_000), V2::new(762_000, 508_000)),
            (0.635, V2::new(317_500, 317_500), V2::new(1_905_000, 1_270_000)),
        ];

        for (grid_mm, anchor, mouse_target) in cases {
            let size = rounded_grid(grid_mm);
            let helper = GridHelper::default();
            let grid_d = V2D::new(grid_mm * IU_PER_MM, grid_mm * IU_PER_MM);
            let snapped_target = helper.align_grid_with(mouse_target, grid_d, V2D::new(0.0, 0.0));
            let movement = snapped_target - anchor;
            let final_pos = anchor + movement;

            assert_eq!(final_pos.x % size, 0, "{grid_mm} mm grid");
            assert_eq!(final_pos.y % size, 0, "{grid_mm} mm grid");
            assert_eq!(final_pos, snapped_target);
        }
    }
}
