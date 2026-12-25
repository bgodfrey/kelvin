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
