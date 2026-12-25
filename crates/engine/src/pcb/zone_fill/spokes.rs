// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp (ZONE_FILLER::buildThermalSpokes) with the boxes it builds the
// spokes on: PAD::GetBoundingBox( aLayer ) and PCB_VIA::GetBoundingBox( aLayer ).

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::{Intersection, ShapeLineChain};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2L;
use crate::geom::V2;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::item_polygons::{geom_angle, pad_effective_polygon};
use super::super::layer::{PcbLayerId, F_CU};
use super::super::pad::Pad;
use super::super::padstack::PadShape;
use super::super::shape::ShapeType;
use super::super::track::Via;
use super::super::trigo::{rotate_point, EdaAngle, ANGLE_0, ANGLE_90};
use super::super::units::ki_round;
use super::super::zone::ZoneFillMode;
use super::Filler;

pub(crate) fn clamp(value: i32, low: i32, high: i32) -> i32 {
    if value < low {
        low
    } else if high < value {
        high
    } else {
        value
    }
}

fn ki_round_v(x: f64, y: f64) -> V2 {
    V2::new(ki_round(x), ki_round(y))
}

fn pad_spokes_box(pad: &Pad, layer: PcbLayerId, max_error: i32) -> Box2I {
    let mut dummy = pad.clone();
    dummy.padstack.orientation = ANGLE_0;
    dummy.pos = V2::default();
    dummy.padstack.copper_layer_mut(layer).shape.offset = V2::default();
    let shapes = dummy.build_effective_shapes(max_error);
    shapes.layers[&dummy.padstack.effective_layer_for(layer)].bbox(0)
}

fn via_spokes_box(via: &Via, layer: PcbLayerId) -> Box2I {
    let radius = (via.width(layer) + 1) / 2;
    Box2I::new(V2::new(-radius, -radius), V2L::new(2 * i64::from(radius) + 1, 2 * i64::from(radius) + 1))
}

fn build_spokes_from_origin(spokes: &mut Vec<ShapeLineChain>, spokes_box: &Box2I, angle: EdaAngle, spoke_half_w: i32) {
    let center = spokes_box.center();
    let half_size = ki_round_v(spokes_box.width() as f64 / 2.0, spokes_box.height() as f64 / 2.0);
    let intersect_bbox = |spoke_angle: EdaAngle| -> (V2, V2) {
        let dx = spoke_angle.cos();
        let dy = spoke_angle.sin();
        if dx == 0.0 {
            return (V2::new(spoke_half_w, 0), ki_round_v(0.0, dy * f64::from(half_size.y)));
        } else if dy == 0.0 {
            return (V2::new(0, spoke_half_w), ki_round_v(dx * f64::from(half_size.x), 0.0));
        }
        let dist_x = f64::from(half_size.x) / dx.abs();
        let dist_y = f64::from(half_size.y) / dy.abs();
        if dist_x < dist_y {
            (ki_round_v(0.0, f64::from(spoke_half_w) / (ANGLE_90 - spoke_angle).sin()), ki_round_v(dx * dist_x, dy * dist_x))
        } else {
            (ki_round_v(f64::from(spoke_half_w) / spoke_angle.sin(), 0.0), ki_round_v(dx * dist_y, dy * dist_y))
        }
    };
    for base in [0.0, 90.0, 180.0, 270.0] {
        let (spoke_side, intersection) = intersect_bbox(EdaAngle(base) + angle);
        let mut spoke = ShapeLineChain::new();
        spoke.append(center + spoke_side, false);
        spoke.append(center - spoke_side, false);
        spoke.append(center + intersection - spoke_side, false);
        spoke.append(center + intersection, false);
        spoke.append(center + intersection + spoke_side, false);
        spoke.set_closed(true);
        spokes.push(spoke);
    }
}

impl Filler<'_> {
    pub(super) fn build_thermal_spokes(&self, zone: usize, layer: PcbLayerId, spoked: &[ItemId]) -> Vec<ShapeLineChain> {
        let board = self.board();
        let info = &self.zones[zone];
        let z = info.zone;
        let mut zone_bb = info.bbox;
        let hatch = z.fill_mode == ZoneFillMode::HatchPattern;
        let zone_half_width = if hatch { z.hatch_thickness / 2 } else { z.min_thickness / 2 };
        zone_bb.inflate_by(self.state.biggest_clearance.max(z.clearance));
        let epsilon = self.max_error;
        let mut spokes = Vec::new();
        for &item in spoked {
            if !item.is_on_layer(board, layer) {
                continue;
            }
            let eval = |ty| self.engine.eval_rules(self.expr, ty, Some(item), Some(info.item), layer);
            let (pad, via, circular) = match item.view(board) {
                ItemRef::Pad(pad) => {
                    let shape = &pad.padstack.copper_layer(layer).shape;
                    let circular = shape.shape == PadShape::Circle || (shape.shape == PadShape::Oval && shape.size.x == shape.size.y);
                    (Some(pad), None, circular)
                }
                ItemRef::Via(via) => (None, Some(via), true),
                _ => (None, None, false),
            };
            let thermal_relief_gap;
            let spoke_w;
            if let Some(pad) = pad {
                thermal_relief_gap = eval(DrcConstraintType::ThermalReliefGap).value.min();
                let constraint = eval(DrcConstraintType::ThermalSpokeWidth);
                let size = pad.padstack.copper_layer(layer).shape.size;
                let spoke_max_allowed_w = size.x.min(size.y);
                spoke_w = clamp(constraint.value.opt(), constraint.value.min(), constraint.value.max()).min(spoke_max_allowed_w);
            } else if let (Some(via), true) = (via, hatch) {
                thermal_relief_gap = eval(DrcConstraintType::ThermalReliefGap).value.min();
                spoke_w = eval(DrcConstraintType::ThermalSpokeWidth).value.opt().min(via.width(layer));
            } else {
                continue;
            }
            if spoke_w < z.min_thickness {
                continue;
            }
            let spoke_half_w = spoke_w / 2;
            let item_bb = match (pad, via) {
                (Some(_), _) => self.expr.bounding_box(item),
                (_, Some(via)) => via.bounding_box(),
                _ => unreachable!(),
            };
            if !item_bb.inflated_by(thermal_relief_gap + epsilon).intersects(&zone_bb) {
                continue;
            }
            if let Some(pad) = pad.filter(|pad| has_custom_spokes(pad, layer)) {
                self.build_custom_spokes(&mut spokes, pad, layer, thermal_relief_gap + epsilon, spoke_half_w, z.min_thickness);
                continue;
            }
            let thermal_spoke_angle = pad.map_or(ANGLE_0, |pad| pad.padstack.thermal_spoke_angle(F_CU));
            let (mut spokes_box, position, orientation) = match (pad, via) {
                (Some(pad), _) => (pad_spokes_box(pad, layer, self.max_error), pad.shape_pos(layer), pad.padstack.orientation),
                (_, Some(via)) => (via_spokes_box(via, layer), via.pos, ANGLE_0),
                _ => unreachable!(),
            };
            spokes_box.inflate_by(thermal_relief_gap + epsilon + zone_half_width);
            let first = spokes.len();
            if circular {
                build_spokes_from_origin(&mut spokes, &spokes_box, ANGLE_0, spoke_half_w);
                if thermal_spoke_angle != ANGLE_0 {
                    for spoke in &mut spokes[first..] {
                        spoke.rotate(geom_angle(thermal_spoke_angle), V2::default());
                    }
                }
            } else {
                build_spokes_from_origin(&mut spokes, &spokes_box, thermal_spoke_angle, spoke_half_w);
            }
            for spoke in &mut spokes[first..] {
                spoke.rotate(geom_angle(orientation), V2::default());
                spoke.move_by(position);
            }
        }
        for spoke in &mut spokes {
            spoke.generate_bbox_cache();
        }
        spokes
    }

    fn build_custom_spokes(&self, spokes: &mut Vec<ShapeLineChain>, pad: &Pad, layer: PcbLayerId, gap: i32, spoke_half_w: i32, min_thickness: i32) {
        let mut thermal_poly = ShapePolySet::new();
        pad.transform_shape_to_polygon(&mut thermal_poly, layer, gap, self.max_error, ErrorLoc::Outside, self.max_error);
        let thermal_outline = if thermal_poly.outline_count() > 0 { thermal_poly.coutline(0).clone() } else { ShapeLineChain::new() };
        let effective = pad_effective_polygon(pad, layer, self.max_error, ErrorLoc::Outside);
        let pad_outline = effective.coutline(0).clone();
        let trim_to_outline = |segment: &mut Seg| -> bool {
            let mut intersections: Vec<Intersection> = Vec::new();
            if pad_outline.intersect_seg(segment, &mut intersections) > 0 {
                intersections.clear();
                if thermal_outline.intersect_seg(segment, &mut intersections) > 0 {
                    segment.b = intersections[0].p;
                    return true;
                }
            }
            false
        };
        let shape_pos = pad.shape_pos(layer);
        for primitive in &pad.padstack.copper_layer(layer).custom_shapes {
            if !primitive.proxy || primitive.shape.base.shape != ShapeType::Segment {
                continue;
            }
            let mut seg = Seg::new(
                rotate_point(primitive.shape.base.start, pad.padstack.orientation) + shape_pos,
                rotate_point(primitive.shape.base.end, pad.padstack.orientation) + shape_pos,
            );
            if !effective.contains(seg.a, -1, 0, false) {
                if !effective.contains(seg.b, -1, 0, false) {
                    continue;
                }
                seg.reverse();
            }
            if !trim_to_outline(&mut seg) {
                continue;
            }
            let mut direction = (seg.b - seg.a).resize(spoke_half_w);
            let offset = V2::new(-direction.y, direction.x).resize(spoke_half_w);
            let mut seg_l = Seg::new(seg.a - direction - offset, seg.b + direction - offset);
            let mut seg_r = Seg::new(seg.a - direction + offset, seg.b + direction + offset);
            if trim_to_outline(&mut seg_l) && trim_to_outline(&mut seg_r) {
                direction = direction.resize(min_thickness);
                let mut spoke = ShapeLineChain::new();
                spoke.append(seg.a + offset, false);
                spoke.append(seg.a - offset, false);
                spoke.append(seg_l.b + direction, false);
                spoke.append(seg.b + direction, false);
                spoke.append(seg_r.b + direction, false);
                spoke.set_closed(true);
                spokes.push(spoke);
            }
        }
    }
}

fn has_custom_spokes(pad: &Pad, layer: PcbLayerId) -> bool {
    let props = pad.padstack.copper_layer(layer);
    props.shape.shape == PadShape::Custom && props.custom_shapes.iter().any(|p| p.proxy && p.shape.base.shape == ShapeType::Segment)
}
