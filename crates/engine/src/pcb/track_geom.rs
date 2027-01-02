// Port of KiCad 10.0.8 pcbnew/pcb_track.cpp (GetEffectiveShape, GetBoundingBox, IsOnLayer, IsTented, HitTest, GetSolderMaskExpansion, GetDrillValue, IsBackdrilledOrPostMachined, GetZoneLayerOverride) and pcbnew/pcb_track.h (ConditionallyFlashed), with LAYER_RANGE::Contains from include/layer_range.h.

use crate::geom::box2::{Box2I, box2i_safe_pos_size};
use crate::geom::eda_angle::{EdaAngle as GeomAngle, ANGLE_0, ANGLE_360};
use crate::geom::shape::Shape as GeomShape;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::trigo::{calc_arc_center, test_segment_hit};
use crate::geom::{V2, V2D, V2L};

use super::board::Board;
use super::layer::*;
use super::pad::ZoneLayerOverride;
use super::post_machining::post_machining_knockout;
use super::track::{Track, Via};

pub fn layer_range_contains(start: PcbLayerId, end: PcbLayerId, test: PcbLayerId) -> bool {
    let z = |l: PcbLayerId| if l == B_CU { i32::MAX } else { l.0 };
    let (mut s, mut e) = (z(start), z(end));
    if s > e {
        std::mem::swap(&mut s, &mut e);
    }
    let t = z(test);
    t >= s && t <= e
}

pub fn is_solder_mask_layer(layer: PcbLayerId) -> bool {
    layer == F_MASK || layer == B_MASK
}

impl Track {
    pub fn is_arc(&self) -> bool {
        self.mid.is_some()
    }

    pub fn is_on_layer(&self, layer: PcbLayerId) -> bool {
        layer == self.layer
            || (self.has_solder_mask && ((layer == F_MASK && self.layer == F_CU) || (layer == B_MASK && self.layer == B_CU)))
    }

    pub fn solder_mask_expansion(&self, board: &Board) -> i32 {
        let mut margin = self.local_solder_mask_margin.unwrap_or(board.design.solder_mask_expansion);
        if margin < 0 {
            margin = margin.max(-self.width / 2);
        }
        margin
    }

    pub fn effective_shape(&self, layer: PcbLayerId, board: &Board) -> GeomShape {
        let margin = if is_solder_mask_layer(layer) { self.solder_mask_expansion(board) } else { 0 };
        self.effective_shape_with_mask_margin(margin, board)
    }

    pub fn clamped_mask_margin(&self, margin: i32) -> i32 {
        if margin < 0 { margin.max(-self.width / 2) } else { margin }
    }

    pub fn effective_shape_with_mask_margin(&self, margin: i32, board: &Board) -> GeomShape {
        let width = self.width + 2 * margin;
        if let Some(mid) = self.mid {
            let arc = ShapeArc::from_points(self.start, mid, self.end, width, board.kicad11.is_some());
            if !arc.is_effective_line() {
                return GeomShape::Arc(Box::new(arc));
            }
        }
        GeomShape::Segment(ShapeSegment::new(self.start, self.end, width))
    }

    pub fn bounding_box(&self, board: &Board) -> Box2I {
        let radius = (self.width + 1) / 2;
        let (mut xmin, mut ymin, mut xmax, mut ymax);
        if self.is_arc() {
            let bbox = self.effective_shape(UNDEFINED_LAYER, board).as_ref().bbox(0);
            (xmin, xmax, ymin, ymax) = (bbox.left(), bbox.right(), bbox.top(), bbox.bottom());
        } else {
            ymax = self.start.y.max(self.end.y);
            xmax = self.start.x.max(self.end.x);
            ymin = self.start.y.min(self.end.y);
            xmin = self.start.x.min(self.end.x);
        }
        ymax = ymax.wrapping_add(radius);
        xmax = xmax.wrapping_add(radius);
        ymin = ymin.wrapping_sub(radius);
        xmin = xmin.wrapping_sub(radius);
        box2i_safe_pos_size(V2::new(xmin, ymin), V2L::new(i64::from(xmax) - i64::from(xmin) + 1, i64::from(ymax) - i64::from(ymin) + 1))
    }

    pub fn hit_test(&self, position: V2, accuracy: i32) -> bool {
        let Some(mid) = self.mid else {
            return test_segment_hit(position, self.start, self.end, accuracy + self.width / 2);
        };
        let max_dist = f64::from(accuracy) + f64::from(self.width) / 2.0;
        if self.start.distance(position) <= max_dist || self.end.distance(position) <= max_dist {
            return true;
        }
        let center = calc_arc_center(self.start, mid, self.end);
        let relpos = V2L::new(i64::from(position.x) - i64::from(center.x), i64::from(position.y) - i64::from(center.y));
        let dist = relpos.euclidean_norm();
        let radius = center.distance(self.start).min(f64::from(i32::MAX) / 2.0);
        if (dist as f64 - radius).abs() > max_dist {
            return false;
        }
        let angle_of = |p: V2| GeomAngle::from_vector_d(V2D::new(f64::from(p.x) - f64::from(center.x), f64::from(p.y) - f64::from(center.y)));
        let arc_angle = (angle_of(mid) - angle_of(self.start)).normalized180() + (angle_of(self.end) - angle_of(mid)).normalized180();
        let arc_angle_start = angle_of(self.start).normalized();
        let hittest = (GeomAngle::from_vector_d(V2D::new(relpos.x as f64, relpos.y as f64)) - arc_angle_start).normalized();
        if arc_angle < ANGLE_0 {
            return hittest >= ANGLE_360 + arc_angle;
        }
        hittest <= arc_angle
    }
}

impl Via {
    pub fn top_layer(&self) -> PcbLayerId {
        self.padstack.drill.start
    }

    pub fn bottom_layer(&self) -> PcbLayerId {
        self.padstack.drill.end
    }

    pub fn width(&self, layer: PcbLayerId) -> i32 {
        self.padstack.copper_layer(layer).shape.size.x
    }

    pub fn is_tented(&self, layer: PcbLayerId, board: &Board) -> bool {
        if super::padstack::is_front_layer(layer) {
            self.padstack.front_mask.unwrap_or(board.design.tent_vias_front)
        } else {
            self.padstack.back_mask.unwrap_or(board.design.tent_vias_back)
        }
    }

    pub fn is_on_layer(&self, layer: PcbLayerId, board: &Board) -> bool {
        let drill = &self.padstack.drill;
        if layer.is_copper() && layer_range_contains(drill.start, drill.end, layer) {
            return true;
        }
        if layer == F_MASK {
            return drill.start == F_CU && !self.is_tented(F_MASK, board);
        }
        if layer == B_MASK {
            return drill.end == B_CU && !self.is_tented(B_MASK, board);
        }
        false
    }

    pub fn board_layer_set(&self, board: &Board) -> Lset {
        self.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back)
    }

    pub fn conditionally_flashed(&self, layer: PcbLayerId) -> bool {
        self.padstack.conditionally_flashed(layer)
    }

    pub fn zone_layer_override(&self, layer: PcbLayerId) -> ZoneLayerOverride {
        self.zone_layer_overrides.get(layer).unwrap_or(ZoneLayerOverride::None)
    }

    pub fn is_backdrilled_or_post_machined(&self, layer: PcbLayerId, board: &Board) -> bool {
        if !layer.is_copper() {
            return false;
        }
        [&self.padstack.secondary_drill, &self.padstack.tertiary_drill].iter().any(|d| {
            d.size.x > 0 && d.start != UNDEFINED_LAYER && d.end != UNDEFINED_LAYER && layer_range_contains(d.start, d.end, layer)
        }) || post_machining_knockout(board, &self.padstack, layer) > 0
    }

    pub fn effective_shape(&self, layer: PcbLayerId, flash: bool, board: &Board) -> ShapeCircle {
        let drill_value = self.drill_value(&board.legacy, board.net_name(self.net));
        if layer != UNDEFINED_LAYER && self.is_backdrilled_or_post_machined(layer, board) {
            let ps = &self.padstack;
            let mut hole_size = 0;
            if ps.front_post_machining.mode.is_some() {
                hole_size = hole_size.max(ps.front_post_machining.size);
            }
            if ps.back_post_machining.mode.is_some() {
                hole_size = hole_size.max(ps.back_post_machining.size);
            }
            if ps.secondary_drill.start != UNDEFINED_LAYER && ps.secondary_drill.end != UNDEFINED_LAYER {
                hole_size = hole_size.max(ps.secondary_drill.size.x);
            }
            let radius = if hole_size > 0 { hole_size / 2 } else { drill_value / 2 };
            return ShapeCircle::new(self.pos, radius);
        }
        if !flash {
            return ShapeCircle::new(self.pos, drill_value / 2);
        }
        let width = if layer == UNDEFINED_LAYER {
            self.padstack.unique_layers().into_iter().map(|l| self.width(l)).max().unwrap_or(0) / 2
        } else {
            self.width(self.padstack.effective_layer_for(layer)) / 2
        };
        ShapeCircle::new(self.pos, width)
    }

    pub fn bounding_box(&self) -> Box2I {
        let widest = self.padstack.unique_layers().into_iter().map(|l| self.width(l)).fold(0, i32::max);
        let radius = (widest + 1) / 2;
        let (xmin, ymin) = (self.pos.x.wrapping_sub(radius), self.pos.y.wrapping_sub(radius));
        let (xmax, ymax) = (self.pos.x.wrapping_add(radius), self.pos.y.wrapping_add(radius));
        box2i_safe_pos_size(V2::new(xmin, ymin), V2L::new(i64::from(xmax) - i64::from(xmin) + 1, i64::from(ymax) - i64::from(ymin) + 1))
    }

    pub fn hit_test(&self, position: V2, accuracy: i32) -> bool {
        self.padstack.unique_layers().into_iter().any(|l| {
            let max_dist = f64::from(accuracy + self.width(l) / 2);
            let dx = f64::from(position.x) - f64::from(self.pos.x);
            let dy = f64::from(position.y) - f64::from(self.pos.y);
            dx * dx + dy * dy <= max_dist * max_dist
        })
    }
}
