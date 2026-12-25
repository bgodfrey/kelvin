// Port of KiCad 10.0.8 common/tool/edit_constraints.cpp (EC_VERTICAL, EC_HORIZONTAL, EC_45DEGREE, EC_90DEGREE, EC_LINE, EC_CIRCLE,
// EC_CONVERGING, EC_PERPLINE)
// and pcbnew/tools/pcb_point_editor.cpp (getConstraintDirections): the constraints of a point of the point editor.

use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::geometry_utils::{get_vector_snapped45, get_vector_snapped90};
use crate::geom::seg::Seg;
use crate::geom::trigo::rotate_point;
use crate::geom::vector2d::V2D;
use super::units::ki_round;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditConstraint {
    Vertical { constrainer: V2 },
    Horizontal { constrainer: V2 },
    Deg45 { constrainer: V2 },
    Deg90 { constrainer: V2 },
    Line { constrainer: V2, line: V2 },
    Circle { center: V2, end: V2 },
}

impl EditConstraint {
    pub fn line(constrained: V2, constrainer: V2) -> EditConstraint {
        EditConstraint::Line { constrainer, line: constrained - constrainer }
    }

    pub fn apply(self, handle: V2, snap_to_grid: bool, align_grid: &dyn Fn(V2) -> V2) -> V2 {
        match self {
            EditConstraint::Vertical { constrainer } => {
                let point = if snap_to_grid { align_grid(handle) } else { handle };
                V2::new(constrainer.x, point.y)
            }
            EditConstraint::Horizontal { constrainer } => {
                let point = if snap_to_grid { align_grid(handle) } else { handle };
                V2::new(point.x, constrainer.y)
            }
            EditConstraint::Deg45 { constrainer } => {
                let line_vector = get_vector_snapped45(handle - constrainer, false);
                if snap_to_grid && (line_vector.x == 0 || line_vector.y == 0) {
                    let snap = align_grid(constrainer + line_vector);
                    if line_vector.x == 0 { V2::new(constrainer.x, snap.y) } else { V2::new(snap.x, constrainer.y) }
                } else {
                    constrainer + line_vector
                }
            }
            EditConstraint::Deg90 { constrainer } => {
                let line_vector = get_vector_snapped90(handle - constrainer);
                if snap_to_grid {
                    let snap = align_grid(constrainer + line_vector);
                    if line_vector.x == 0 { V2::new(constrainer.x, snap.y) } else { V2::new(snap.x, constrainer.y) }
                } else {
                    constrainer + line_vector
                }
            }
            EditConstraint::Line { constrainer, line } => {
                let main = Seg::new(constrainer, constrainer + line);
                let mut position = handle;
                if snap_to_grid && (line.x == 0 || line.y == 0) {
                    let snapped = align_grid(position);
                    position = if line.x == 0 { V2::new(position.x, snapped.y) } else { V2::new(snapped.x, position.y) };
                }
                let projection = Seg::new(position, position + line.perpendicular());
                projection.intersect_lines(&main).unwrap_or(position)
            }
            EditConstraint::Circle { center, end } => {
                let center_to_end = end - center;
                let center_to_point = handle - center;
                let radius = center_to_end.euclidean_norm();
                let angle = EdaAngle::from_vector(center_to_point);
                let mut new_line = V2::new(radius, 0);
                rotate_point(&mut new_line, -angle);
                center + new_line
            }
        }
    }

    pub fn directions(self) -> Vec<V2> {
        let mut directions = Vec::new();
        let mut push = |direction: V2| {
            if direction.x != 0 || direction.y != 0 {
                directions.push(direction);
            }
        };
        match self {
            EditConstraint::Deg90 { .. } => {
                push(V2::new(1, 0));
                push(V2::new(0, 1));
            }
            EditConstraint::Deg45 { .. } => {
                push(V2::new(1, 0));
                push(V2::new(0, 1));
                push(V2::new(1, 1));
                push(V2::new(1, -1));
            }
            EditConstraint::Vertical { .. } => push(V2::new(0, 1)),
            EditConstraint::Horizontal { .. } => push(V2::new(1, 0)),
            EditConstraint::Line { line, .. } => push(line),
            EditConstraint::Circle { .. } => {}
        }
        directions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(at: V2) -> V2 {
        V2::new((f64::from(at.x) / 100.0).round() as i32 * 100, (f64::from(at.y) / 100.0).round() as i32 * 100)
    }

    #[test]
    fn edit_constraint_apply_cases() {
        let cases: [(&str, fn()); 3] = [
            ("vertical_and_horizontal_keep_one_coordinate_of_the_constrainer_and_grid_the_other", || {
                let origin = V2::new(1000, 2000);
                assert_eq!(EditConstraint::Vertical { constrainer: origin }.apply(V2::new(1234, 2149), true, &grid), V2::new(1000, 2100));
                assert_eq!(EditConstraint::Horizontal { constrainer: origin }.apply(V2::new(1234, 2149), false, &grid), V2::new(1234, 2000));
            }),
            ("the_45_and_90_degree_constraints_snap_the_vector_from_the_constrainer", || {
                let origin = V2::new(0, 0);
                assert_eq!(EditConstraint::Deg45 { constrainer: origin }.apply(V2::new(1000, 900), false, &grid), V2::new(1000, 1000), "near the diagonal");
                assert_eq!(EditConstraint::Deg45 { constrainer: origin }.apply(V2::new(1049, 120), true, &grid), V2::new(1000, 0), "near the axis the grid aligns the free coordinate");
                assert_eq!(EditConstraint::Deg90 { constrainer: origin }.apply(V2::new(1049, 600), false, &grid), V2::new(1049, 0));
                assert_eq!(EditConstraint::Deg90 { constrainer: origin }.apply(V2::new(300, 1049), true, &grid), V2::new(0, 1000));
            }),
            ("the_line_constraint_projects_the_handle_on_the_line_and_the_circle_keeps_the_radius", || {
                let line = EditConstraint::line(V2::new(1000, 1000), V2::new(0, 0));
                assert_eq!(line.apply(V2::new(2000, 1000), false, &grid), V2::new(1500, 1500));
                assert_eq!(line.directions(), vec![V2::new(1000, 1000)]);
                let circle = EditConstraint::Circle { center: V2::new(0, 0), end: V2::new(1000, 0) };
                assert_eq!(circle.apply(V2::new(0, 3000), false, &grid), V2::new(0, 1000));
                assert!(circle.directions().is_empty());
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolygonLineMode {
    Converging,
    FixedLength,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Converging {
    pub mode: PolygonLineMode,
    prev_origin: V2,
    next_end: V2,
    origin_direction: V2,
    end_direction: V2,
    dragged_vector: V2,
    original_center: V2,
    perp_vector: V2,
    half_length: f64,
    contour_is_triangle: bool,
    origin_collinear: bool,
    end_collinear: bool,
    convergence_point: V2,
}

impl Converging {
    pub fn new(origin: V2, end: V2, prev_origin: V2, next_end: V2, center: V2, contour_is_triangle: bool, mode: PolygonLineMode) -> Converging {
        let dragged_vector = end - origin;
        let origin_side = Seg::new(origin, prev_origin);
        let end_side = Seg::new(end, next_end);
        let dragged = Seg::new(origin, end);
        const ALIGN_ANGLE: f64 = 10.0;
        Converging {
            mode,
            prev_origin,
            next_end,
            origin_direction: origin - prev_origin,
            end_direction: end - next_end,
            dragged_vector,
            original_center: center,
            perp_vector: dragged_vector.perpendicular(),
            half_length: f64::from(dragged_vector.euclidean_norm()) / 2.0,
            contour_is_triangle,
            origin_collinear: dragged.angle(&origin_side).as_degrees() < ALIGN_ANGLE,
            end_collinear: dragged.angle(&end_side).as_degrees() < ALIGN_ANGLE,
            convergence_point: origin_side.intersect_lines(&end_side).unwrap_or(center),
        }
    }

    pub fn original_center(&self) -> V2 {
        self.original_center
    }

    pub fn perp_vector(&self) -> V2 {
        self.perp_vector
    }

    pub fn snap_along_perpendicular(&self, position: V2, grid: V2D) -> Option<V2> {
        let perp = V2D::new(f64::from(self.perp_vector.x), f64::from(self.perp_vector.y));
        let length = perp.euclidean_norm();
        if length <= 0.0 {
            return None;
        }
        let unit = V2D::new(perp.x / length, perp.y / length);
        let step = (grid.x * unit.x).hypot(grid.y * unit.y);
        if step <= 0.0 {
            return None;
        }
        let offset = f64::from(position.x - self.original_center.x) * unit.x + f64::from(position.y - self.original_center.y) * unit.y;
        let snapped = (offset / step).round() * step;
        Some(V2::new(ki_round(f64::from(self.original_center.x) + unit.x * snapped), ki_round(f64::from(self.original_center.y) + unit.y * snapped)))
    }

    pub fn apply(&self, handle: V2, current_origin: V2, current_end: V2) -> (V2, V2) {
        let perp_line = Seg::new(self.original_center, self.original_center + self.perp_vector);
        let to_handle = Seg::new(handle, handle + self.dragged_vector);
        let mut new_center = perp_line.intersect_lines(&to_handle).unwrap_or(handle);
        if self.mode == PolygonLineMode::Converging && !self.contour_is_triangle {
            let to_convergence = (self.convergence_point - self.original_center).to_v2l();
            let to_new = (new_center - self.original_center).to_v2l();
            let perp = self.perp_vector.to_v2l();
            if to_convergence.dot(perp) != 0 {
                let t = to_new.dot(perp) as f64 / to_convergence.dot(perp) as f64;
                if t > 1.0 {
                    new_center = self.convergence_point;
                }
            }
        }
        match self.mode {
            PolygonLineMode::FixedLength => self.fixed_length(new_center),
            PolygonLineMode::Converging => self.converging(new_center, current_origin, current_end),
        }
    }

    fn converging(&self, new_center: V2, current_origin: V2, current_end: V2) -> (V2, V2) {
        let moved = new_center - (current_origin / 2.0 + current_end / 2.0);
        let (mut origin, mut end) = (current_origin + moved, current_end + moved);
        if self.origin_collinear && self.end_collinear {
            let constraint = EditConstraint::Line { constrainer: self.prev_origin, line: self.origin_direction };
            return (constraint.apply(origin, false, &|p| p), constraint.apply(end, false, &|p| p));
        }
        let half = V2::new(self.dragged_vector.x / 2, self.dragged_vector.y / 2);
        let dragged = Seg::new(new_center - half, new_center + half);
        let origin_side = Seg::new(self.prev_origin, self.prev_origin + self.origin_direction);
        let end_side = Seg::new(self.next_end, self.next_end + self.end_direction);
        if let Some(point) = dragged.intersect_lines(&origin_side) {
            origin = point;
        }
        if let Some(point) = dragged.intersect_lines(&end_side) {
            end = point;
        }
        if self.contour_is_triangle {
            return (origin, end);
        }
        let origin_side = Seg::new(origin, self.prev_origin);
        let end_side = Seg::new(end, self.next_end);
        if let Some(point) = end_side.intersect(&origin_side, false, false) {
            return (point, point);
        }
        (origin, end)
    }

    fn fixed_length(&self, new_center: V2) -> (V2, V2) {
        let length = f64::from(self.dragged_vector.euclidean_norm());
        let (ux, uy) = if length > 0.0 { (f64::from(self.dragged_vector.x) / length, f64::from(self.dragged_vector.y) / length) } else { (f64::from(self.dragged_vector.x), f64::from(self.dragged_vector.y)) };
        let offset = V2::new(ki_round(ux * self.half_length), ki_round(uy * self.half_length));
        (new_center - offset, new_center + offset)
    }
}

#[cfg(test)]
mod converging_tests {
    use super::*;

    const D: V2 = V2::new(2, 10);
    const C: V2 = V2::new(8, 10);
    const A: V2 = V2::new(0, 0);
    const B: V2 = V2::new(10, 0);

    fn top(mode: PolygonLineMode) -> Converging {
        Converging::new(C, D, B, A, V2::new(5, 10), false, mode)
    }

    #[test]
    fn trapezoid_side_apply_cases() {
        let cases: [(&str, fn()); 3] = [
            ("a_side_of_a_trapezoid_slides_along_its_neighbours_and_stops_where_they_meet", || {
                let constraint = top(PolygonLineMode::Converging);
                assert_eq!(constraint.apply(V2::new(5, 20), C, D), (V2::new(6, 20), V2::new(4, 20)));
                assert_eq!(constraint.apply(V2::new(5, 60), C, D), (V2::new(5, 25), V2::new(5, 25)), "past the meeting point the side folds to it");
                assert_eq!(constraint.apply(V2::new(99, 20), C, D), (V2::new(6, 20), V2::new(4, 20)), "the side moves only perpendicular to itself");
            }),
            ("with_the_fixed_length_mode_the_side_keeps_its_length_and_the_perpendicular_move", || {
                let constraint = top(PolygonLineMode::FixedLength);
                assert_eq!(constraint.apply(V2::new(5, 20), C, D), (V2::new(8, 20), V2::new(2, 20)));
            }),
            ("a_triangle_has_no_corner_to_fold_away_so_its_side_may_pass_the_meeting_point", || {
                let apex = V2::new(5, 20);
                let constraint = Converging::new(B, A, apex, apex, V2::new(5, 0), true, PolygonLineMode::Converging);
                let (origin, end) = constraint.apply(V2::new(5, 40), B, A);
                assert_ne!((origin, end), (apex, apex));
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn the_grid_snap_along_the_perpendicular_quantizes_the_offset_of_the_side() {
        let constraint = top(PolygonLineMode::Converging);
        assert_eq!(constraint.snap_along_perpendicular(V2::new(5, 17), V2D::new(5.0, 5.0)), Some(V2::new(5, 15)));
        assert_eq!(constraint.snap_along_perpendicular(V2::new(5, 18), V2D::new(5.0, 5.0)), Some(V2::new(5, 20)));
    }

}
