// Port of KiCad 10.0.8 pcbnew/tools/pcb_point_editor.cpp (DIM_ALIGNED_TEXT_UPDATER, ALIGNED_DIMENSION_POINT_EDIT_BEHAVIOR,
// DIM_CENTER_POINT_EDIT_BEHAVIOR, DIM_RADIAL_POINT_EDIT_BEHAVIOR, DIM_LEADER_POINT_EDIT_BEHAVIOR).

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::vector2d::V2L;
use crate::geom::vector_utils::{get_length_ratio_from_start, get_nearest_endpoint, point_is_in_direction, point_projects_onto_segment};

use super::dimension::{Dimension, DimensionKind};
use super::edit_constraints::EditConstraint;
use super::point_editor::{EditPoints, Edited};
use super::text::HAlign;
use super::trigo::{EdaAngle, euclidean_norm, rotate_point};

const DIM_START: usize = 0;
const DIM_END: usize = 1;
const DIM_TEXT: usize = 2;
const DIM_CROSSBARSTART: usize = 3;
const DIM_CROSSBAREND: usize = 4;
const DIM_KNEE: usize = 3;

pub fn make_dimension_points(dimension: &Dimension) -> EditPoints {
    let mut points = EditPoints::default();
    points.add_point(dimension.start);
    points.add_point(dimension.end);
    match dimension.kind {
        DimensionKind::Aligned { .. } | DimensionKind::Orthogonal { .. } => {
            let (crossbar_start, crossbar_end) = dimension.crossbar().expect("an aligned dimension has a crossbar");
            points.add_point(dimension.text.base.pos);
            points.add_point(crossbar_start);
            points.add_point(crossbar_end);
        }
        DimensionKind::Radial { .. } => {
            points.add_point(dimension.text.base.pos);
            points.add_point(dimension.knee().expect("a radial dimension has a knee"));
        }
        DimensionKind::Leader { .. } => points.add_point(dimension.text.base.pos),
        DimensionKind::Center => {}
    }
    points
}

fn constraint_of(dimension: &Dimension, edited: usize) -> Option<EditConstraint> {
    match dimension.kind {
        DimensionKind::Aligned { .. } => {
            let (crossbar_start, crossbar_end) = dimension.crossbar()?;
            match edited {
                DIM_CROSSBARSTART => Some(EditConstraint::line(crossbar_start, dimension.start)),
                DIM_CROSSBAREND => Some(EditConstraint::line(crossbar_end, dimension.end)),
                _ => None,
            }
        }
        DimensionKind::Center => (edited == DIM_END).then_some(EditConstraint::Deg45 { constrainer: dimension.start }),
        DimensionKind::Radial { .. } => match edited {
            DIM_KNEE => Some(EditConstraint::line(dimension.start, dimension.end)),
            DIM_TEXT => Some(EditConstraint::Deg45 { constrainer: dimension.knee()? }),
            _ => None,
        },
        DimensionKind::Leader { .. } => (edited == DIM_TEXT).then_some(EditConstraint::Deg45 { constrainer: dimension.end }),
        DimensionKind::Orthogonal { .. } => None,
    }
}

pub fn dimension_45_degree_constrainer(dimension: &Dimension, points: &EditPoints, edited: usize) -> Option<V2> {
    let at = |index: usize| points.points.get(index).copied();
    match dimension.kind {
        DimensionKind::Aligned { .. } | DimensionKind::Orthogonal { .. } => match edited {
            DIM_START => at(DIM_END),
            DIM_END => at(DIM_START),
            _ => at(edited),
        },
        DimensionKind::Center => (edited == DIM_END).then(|| at(DIM_START)).flatten(),
        DimensionKind::Radial { .. } => (edited == DIM_TEXT).then(|| at(DIM_KNEE)).flatten(),
        DimensionKind::Leader { .. } => None,
    }
}

pub fn constrain_dimension_point(dimension: &Dimension, edited: Edited, to: V2) -> V2 {
    match edited {
        Edited::Point(index) => constraint_of(dimension, index).map_or(to, |constraint| constraint.apply(to, false, &|point| point)),
        Edited::Line(_) => to,
    }
}

struct TextUpdater {
    original_text_pos: V2,
    old_crossbar: Seg,
}

impl TextUpdater {
    fn new(dimension: &Dimension) -> TextUpdater {
        let (start, end) = dimension.crossbar().expect("an aligned dimension has a crossbar");
        TextUpdater { original_text_pos: dimension.text.base.pos, old_crossbar: Seg::new(start, end) }
    }

    fn update_text_after_change(&self, dimension: &mut Dimension) {
        let (start, end) = dimension.crossbar().expect("an aligned dimension has a crossbar");
        let new_crossbar = Seg::new(start, end);
        if new_crossbar == self.old_crossbar {
            return;
        }
        let new_text_pos = self.new_text_position(dimension, &new_crossbar);
        dimension.text.base.pos = new_text_pos;
        let old_justify = dimension.text.base.h_align;
        if old_justify == HAlign::Left || old_justify == HAlign::Right {
            let old_project = self.old_crossbar.line_project(self.original_text_pos);
            let new_project = new_crossbar.line_project(new_text_pos);
            let old_offset = old_project - self.old_crossbar.nearest_point(old_project);
            let new_offset = new_project - new_crossbar.nearest_point(new_project);
            let was_left_of = old_offset.x < 0 || (old_offset.x == 0 && old_offset.y > 0);
            let is_left_of = new_offset.x < 0 || (new_offset.x == 0 && new_offset.y > 0);
            if was_left_of != is_left_of {
                dimension.text.base.h_align = if old_justify == HAlign::Left { HAlign::Right } else { HAlign::Left };
            }
        }
        dimension.update();
    }

    fn new_text_position(&self, dimension: &Dimension, new_crossbar: &Seg) -> V2 {
        let old = &self.old_crossbar;
        let old_angle = EdaAngle::from_vector(f64::from((old.b - old.a).x), f64::from((old.b - old.a).y));
        let new_angle = EdaAngle::from_vector(f64::from((new_crossbar.b - new_crossbar.a).x), f64::from((new_crossbar.b - new_crossbar.a).y));
        let rotation = old_angle - new_angle;
        let (crossbar_start, crossbar_end) = dimension.crossbar().expect("an aligned dimension has a crossbar");
        if !point_projects_onto_segment(self.original_text_pos, old) {
            let nearest_end = get_nearest_endpoint(old, self.original_text_pos);
            let offset_from_center = rotate_point(self.original_text_pos - old.center(), rotation);
            let offset_from_end = rotate_point(self.original_text_pos - nearest_end, rotation);
            let start_is_in_offset_direction = point_is_in_direction(crossbar_start, offset_from_center, new_crossbar.center());
            let reference = if start_is_in_offset_direction { crossbar_start } else { crossbar_end };
            return reference + offset_from_end;
        }
        let projected = old.nearest_point(self.original_text_pos);
        let old_ratio = get_length_ratio_from_start(projected, old);
        let normal_to_text = rotate_point(self.original_text_pos - projected, rotation);
        let delta = new_crossbar.b - new_crossbar.a;
        V2::new(
            (f64::from(new_crossbar.a.x) + f64::from(delta.x) * old_ratio + f64::from(normal_to_text.x)) as i32,
            (f64::from(new_crossbar.a.y) + f64::from(delta.y) * old_ratio + f64::from(normal_to_text.y)) as i32,
        )
    }
}

fn update_aligned(dimension: &mut Dimension, edited: usize, to: V2) {
    let updater = TextUpdater::new(dimension);
    match edited {
        DIM_CROSSBARSTART | DIM_CROSSBAREND => {
            let anchor = if edited == DIM_CROSSBARSTART { dimension.start } else { dimension.end };
            let feature = (f64::from(to.x - anchor.x), f64::from(to.y - anchor.y));
            let cross_bar = (f64::from(dimension.end.x - dimension.start.x), f64::from(dimension.end.y - dimension.start.y));
            let norm = euclidean_norm(feature.0, feature.1);
            dimension.set_height(if feature.0 * cross_bar.1 - feature.1 * cross_bar.0 > 0.0 { -norm } else { norm } as i32);
            dimension.update();
        }
        DIM_START => {
            dimension.start = to;
            dimension.update();
        }
        DIM_END => {
            dimension.end = to;
            dimension.update();
        }
        DIM_TEXT => {
            dimension.set_text_position_manual();
            dimension.text.base.pos = to;
            dimension.update();
        }
        _ => {}
    }
    updater.update_text_after_change(dimension);
}

fn squared_norm(v: V2) -> i64 {
    i64::from(v.x) * i64::from(v.x) + i64::from(v.y) * i64::from(v.y)
}

fn update_orthogonal(dimension: &mut Dimension, edited: usize, to: V2) {
    let updater = TextUpdater::new(dimension);
    match edited {
        DIM_CROSSBARSTART | DIM_CROSSBAREND => {
            let delta = dimension.end - dimension.start;
            let bounds = Box2I::new(dimension.start, V2L::new(i64::from(delta.x), i64::from(delta.y)));
            let direction_a = to - dimension.start;
            let direction_b = to - dimension.end;
            let direction = if squared_norm(direction_a) < squared_norm(direction_b) { direction_a } else { direction_b };
            let feature = (f64::from(to.x - dimension.start.x), f64::from(to.y - dimension.start.y));
            let vertical = if !bounds.contains(to) {
                let vertical = if bounds.width() == 0 {
                    true
                } else if bounds.height() == 0 {
                    false
                } else if to.x > bounds.left() && to.x < bounds.right() {
                    false
                } else if to.y > bounds.top() && to.y < bounds.bottom() {
                    true
                } else {
                    direction.y.abs() < direction.x.abs()
                };
                dimension.set_vertical(vertical);
                vertical
            } else {
                matches!(dimension.kind, DimensionKind::Orthogonal { vertical: true, .. })
            };
            dimension.set_height(if vertical { feature.0 } else { feature.1 } as i32);
        }
        DIM_START => dimension.start = to,
        DIM_END => dimension.end = to,
        DIM_TEXT => {
            dimension.set_text_position_manual();
            dimension.text.base.pos = to;
        }
        _ => {}
    }
    dimension.update();
    updater.update_text_after_change(dimension);
}

fn update_radial(dimension: &mut Dimension, edited: usize, to: V2) {
    match edited {
        DIM_START => {
            dimension.start = to;
            dimension.update();
        }
        DIM_END => {
            let old_knee = dimension.knee().expect("a radial dimension has a knee");
            dimension.end = to;
            dimension.update();
            let knee_delta = dimension.knee().expect("a radial dimension has a knee") - old_knee;
            dimension.text.base.pos = dimension.text.base.pos + knee_delta;
            dimension.update();
        }
        DIM_KNEE => {
            let old_knee = dimension.knee().expect("a radial dimension has a knee");
            let arrow = to - dimension.end;
            dimension.set_leader_length(arrow.euclidean_norm());
            dimension.update();
            let knee_delta = dimension.knee().expect("a radial dimension has a knee") - old_knee;
            dimension.text.base.pos = dimension.text.base.pos + knee_delta;
            dimension.update();
        }
        DIM_TEXT => {
            dimension.text.base.pos = to;
            dimension.update();
        }
        _ => {}
    }
}

fn update_leader(dimension: &mut Dimension, edited: usize, to: V2) {
    match edited {
        DIM_START => dimension.start = to,
        DIM_END => {
            let delta = to - dimension.end;
            dimension.end = to;
            dimension.text.base.pos = dimension.text.base.pos + delta;
        }
        DIM_TEXT => dimension.text.base.pos = to,
        _ => {}
    }
    dimension.update();
}

pub fn update_dimension(dimension: &mut Dimension, edited: Edited, to: V2) {
    let Edited::Point(index) = edited else { return };
    match dimension.kind {
        DimensionKind::Aligned { .. } => update_aligned(dimension, index, to),
        DimensionKind::Orthogonal { .. } => update_orthogonal(dimension, index, to),
        DimensionKind::Center => {
            match index {
                DIM_START => dimension.start = to,
                DIM_END => dimension.end = to,
                _ => {}
            }
            dimension.update();
        }
        DimensionKind::Radial { .. } => update_radial(dimension, index, to),
        DimensionKind::Leader { .. } => update_leader(dimension, index, to),
    }
}
