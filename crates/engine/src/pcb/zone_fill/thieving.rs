// Port of KiCad 11.0.0-rc1 pcbnew/zone_filler.cpp (addCopperThievingPattern).

use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_trapezoid_to_polygon};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point;

use super::super::layer::PcbLayerId;
use super::super::zone::ThievingPattern;
use super::Filler;

impl Filler<'_> {
    pub(super) fn add_copper_thieving_pattern(&self, zone: usize, layer: PcbLayerId, fill: &mut ShapePolySet) {
        let z = self.zones[zone].zone;
        let settings = z.thieving;
        let hatch = settings.pattern == ThievingPattern::Hatch;
        if settings.gap <= 0 || (!hatch && settings.element_size <= 0) || (hatch && settings.line_width <= 0) || fill.outline_count() == 0 {
            fill.remove_all_contours();
            return;
        }
        let angle = EdaAngle::degrees(settings.orientation);
        let mut region = fill.clone_drop_triangulation();
        if !angle.is_zero() {
            region.rotate(-angle, V2::default());
        }
        let bbox = region.bbox(0);
        let default_offset = self.board().design.zone_layer_properties.get(&layer).copied().flatten();
        let mut offset = z.layer_properties.get(&layer).copied().flatten().or(default_offset).unwrap_or_default();
        if !angle.is_zero() {
            rotate_point(&mut offset, -angle);
        }
        let dot_stride = settings.element_size + settings.gap;
        let dot_radius = (settings.element_size / 2 - z.min_thickness / 2).max(1);

        if hatch {
            let void_size = settings.gap + z.min_thickness;
            let stride = settings.line_width + settings.gap;
            let mut interior = fill.clone_drop_triangulation();
            interior.deflate(settings.line_width, CornerStrategy::ChamferAllCorners, self.max_error);
            if interior.outline_count() == 0 {
                return;
            }
            let mut x = bbox.x() - bbox.x() % stride + offset.x + stride / 2;
            let mut y = bbox.y() - bbox.y() % stride + offset.y + stride / 2;
            while x - void_size / 2 > bbox.x() {
                x -= stride;
            }
            while y - void_size / 2 > bbox.y() {
                y -= stride;
            }
            let mut voids = ShapePolySet::new();
            let half = void_size / 2;
            for yy in (y..=bbox.bottom() + void_size).step_by(stride as usize) {
                for xx in (x..=bbox.right() + void_size).step_by(stride as usize) {
                    let mut rect = ShapeLineChain::new();
                    for (dx, dy) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
                        rect.append(V2::new(xx + dx, yy + dy), false);
                    }
                    rect.set_closed(true);
                    voids.add_outline(&rect);
                }
            }
            if !angle.is_zero() {
                voids.rotate(angle, V2::default());
            }
            voids.boolean_intersection(&interior);
            fill.boolean_subtract(&voids);
            return;
        }

        let side = (settings.element_size - z.min_thickness).max(1);
        let square = settings.pattern == ThievingPattern::Squares;
        let inset = if square { side / 2 } else { dot_radius } + 1;
        region.deflate(inset, CornerStrategy::ChamferAllCorners, self.max_error);
        if region.outline_count() == 0 {
            fill.remove_all_contours();
            return;
        }
        region.build_bbox_caches();

        let mut x_start = bbox.x() - bbox.x() % dot_stride + offset.x;
        let mut y_start = bbox.y() - bbox.y() % dot_stride + offset.y;
        while x_start > bbox.x() {
            x_start -= dot_stride;
        }
        while y_start > bbox.y() {
            y_start -= dot_stride;
        }
        let mut stamps = ShapePolySet::new();
        for (row, yy) in (y_start..=bbox.bottom() + dot_radius).step_by(dot_stride as usize).enumerate() {
            let row_offset = if settings.stagger && row & 1 == 1 { dot_stride / 2 } else { 0 };
            for xx in (x_start + row_offset..=bbox.right() + dot_radius).step_by(dot_stride as usize) {
                let centre = V2::new(xx, yy);
                if !region.contains(centre, -1, 0, true) {
                    continue;
                }
                if square {
                    transform_trapezoid_to_polygon(&mut stamps, centre, V2::new(side, side), EdaAngle::degrees(0.0), 0, 0, 0, self.max_error, ErrorLoc::Outside);
                } else {
                    transform_circle_to_polygon(&mut stamps, centre, dot_radius, self.max_error, ErrorLoc::Outside);
                }
            }
        }
        if !angle.is_zero() {
            stamps.rotate(angle, V2::default());
        }
        *fill = stamps;
    }
}
