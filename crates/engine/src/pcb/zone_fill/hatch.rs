// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp: ZONE_FILLER::buildHatchZoneThermalRings, addHatchFillTypeOnZone and
// refillZoneFromCache.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::PoisonError;

use rayon::prelude::*;

use crate::geom::convert_basic_shapes_to_polygon::transform_ring_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::mmh3_hash::Mmh3Hash;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::{Intersection, ShapeLineChain};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::layer::PcbLayerId;
use super::super::padstack::PadShape;
use super::super::units::{ki_round, mm_to_iu};
use super::super::zone::{Zone, ZoneFillMode};
use super::copper::drop_sub_resolution_outlines;
use super::{FillKey, Filler, Refilled, EXTRA_CLEARANCE};

const SMOOTH_MIN_VAL_MM: f64 = 0.02;
const SMOOTH_SMALL_VAL_MM: f64 = 0.04;

const REFILL_HASH_SEED: u32 = 0xA9917E5D;

const MAX_WRAPPED_HOLES: u64 = 2_000_000;

const REFUSED_ZONE_REASON: &str = "was not filled: its hatch width plus its hatch gap gives a hole grid that does not end.";

fn add_hash(hash: &mut Mmh3Hash, poly: &ShapePolySet) {
    for word in poly.get_hash().value64 {
        hash.add(word as u32 as i32);
        hash.add((word >> 32) as u32 as i32);
    }
}

fn hatch_line_width(zone: &Zone) -> i32 {
    zone.hatch_thickness.max(zone.min_thickness + mm_to_iu(0.001))
}

pub(super) fn may_be_refused(zone: &Zone) -> bool {
    zone.fill_mode == ZoneFillMode::HatchPattern && i64::from(hatch_line_width(zone)) + i64::from(zone.hatch_gap) <= 0
}

pub fn refused_zone_warning(zone: Kiid) -> String {
    format!("Zone {zone} {REFUSED_ZONE_REASON} Its previous fill is kept.")
}

pub fn is_refused_zone_warning(message: &str) -> bool {
    message.contains(REFUSED_ZONE_REASON)
}

// Forced by KiCad 10.0.8: a negative grid pitch ends its int loops only when the counter wraps.
fn wrapped_steps(first: i32, last: i32, pitch: i32) -> u64 {
    if first > last { 0 } else { (i64::from(first) - i64::from(i32::MIN)) as u64 / u64::from(pitch.unsigned_abs()) + 1 }
}

impl Filler<'_> {
    pub(super) fn build_hatch_zone_thermal_rings(
        &self,
        zone: usize,
        layer: PcbLayerId,
        smoothed_outline: &ShapePolySet,
        thermal_pads: &[ItemId],
        fill: &mut ShapePolySet,
        thermal_rings: &mut ShapePolySet,
    ) {
        let board = self.board();
        let info = &self.zones[zone];
        for &item in thermal_pads {
            if !item.is_on_layer(board, layer) {
                continue;
            }
            let eval = |ty| self.engine.eval_rules(self.expr, ty, Some(item), Some(info.item), layer);
            let thermal_gap = eval(DrcConstraintType::ThermalReliefGap).value.min();
            let mut spoke_width = eval(DrcConstraintType::ThermalSpokeWidth).value.opt();
            let mut pad_radius = 0;
            let (pad, position, circular) = match item.view(board) {
                ItemRef::Pad(pad) => {
                    let shape = &pad.padstack.copper_layer(layer).shape;
                    let size = shape.size;
                    let circular = shape.shape == PadShape::Circle || (shape.shape == PadShape::Oval && size.x == size.y);
                    if circular {
                        pad_radius = size.x.max(size.y) / 2;
                    }
                    spoke_width = spoke_width.min(size.x.min(size.y));
                    (Some(pad), pad.shape_pos(layer), circular)
                }
                ItemRef::Via(via) => {
                    pad_radius = via.width(layer) / 2;
                    spoke_width = spoke_width.min(pad_radius * 2);
                    (None, via.pos, true)
                }
                _ => continue,
            };
            if spoke_width < info.zone.min_thickness {
                continue;
            }
            let mut thermal_ring = ShapePolySet::new();
            if circular {
                let ring_inner_radius = pad_radius + thermal_gap;
                transform_ring_to_polygon(&mut thermal_ring, position, ring_inner_radius + spoke_width / 2, spoke_width, self.max_error, ErrorLoc::Outside);
            } else {
                let pad = pad.expect("a non-circular thermal item is a pad");
                let mut outer = ShapePolySet::new();
                let mut inner = ShapePolySet::new();
                pad.transform_shape_to_polygon(&mut outer, layer, thermal_gap + spoke_width, self.max_error, ErrorLoc::Outside, self.max_error);
                pad.transform_shape_to_polygon(&mut inner, layer, thermal_gap, self.max_error, ErrorLoc::Outside, self.max_error);
                thermal_ring = outer;
                thermal_ring.boolean_subtract(&inner);
            }
            thermal_ring.boolean_intersection(smoothed_outline);
            fill.boolean_add(&thermal_ring);
            thermal_rings.boolean_add(&thermal_ring);
        }
    }

    pub(super) fn add_hatch_fill_type_on_zone(&self, zone: usize, layer: PcbLayerId, fill: &mut ShapePolySet, thermal_rings: &ShapePolySet) {
        let z = self.zones[zone].zone;
        let thickness = hatch_line_width(z);
        let gridsize = thickness + z.hatch_gap;
        let mut max_error = self.max_error;
        let orientation = EdaAngle::degrees(z.hatch_orientation);
        let mut filled_polys = fill.clone_drop_triangulation();
        if !orientation.is_zero() {
            filled_polys.rotate(-orientation, V2::default());
        }
        let bbox = filled_polys.bbox(0);

        let mut hole_base = ShapeLineChain::new();
        let hole_size = z.hatch_gap + z.min_thickness;
        let mut corner = V2::new(0, 0);
        hole_base.append(corner, false);
        corner.x += hole_size;
        hole_base.append(corner, false);
        corner.y += hole_size;
        hole_base.append(corner, false);
        corner.x = 0;
        hole_base.append(corner, false);
        hole_base.set_closed(true);
        let minimal_hole_area = hole_base.area(true) * z.hatch_hole_min_area;

        if z.hatch_smoothing_level > 0 {
            let mut smooth_value = ki_round(f64::from(z.hatch_gap) * z.hatch_smoothing_value / 2.0);
            if smooth_value > mm_to_iu(SMOOTH_MIN_VAL_MM) {
                let mut smooth_hole = ShapePolySet::new();
                smooth_hole.add_outline(&hole_base);
                let mut smooth_level = z.hatch_smoothing_level;
                if smooth_value < mm_to_iu(SMOOTH_SMALL_VAL_MM) && smooth_level > 1 {
                    smooth_level = 1;
                }
                smooth_value += z.min_thickness / 2;
                smooth_value = smooth_value.min(z.hatch_gap / 2);
                max_error = (max_error * 2).max(smooth_value / 20);
                match smooth_level {
                    0 => {}
                    1 => hole_base = smooth_hole.chamfer(smooth_value).coutline(0).clone(),
                    _ => {
                        if z.hatch_smoothing_level > 2 {
                            max_error /= 2;
                        }
                        hole_base = smooth_hole.fillet(smooth_value, max_error).coutline(0).clone();
                    }
                }
            }
        }

        let mut holes = ShapePolySet::new();
        let default_offset = self.board().design.zone_layer_properties.get(&layer).copied().flatten();
        let offset = z.layer_properties.get(&layer).copied().flatten().or(default_offset).unwrap_or_default();
        if gridsize == 0 {
            return self.refuse(zone);
        }
        let x_offset = (bbox.x() - bbox.x() % gridsize).wrapping_sub(gridsize);
        let y_offset = (bbox.y() - bbox.y() % gridsize).wrapping_sub(gridsize);
        if gridsize < 0 && wrapped_steps(x_offset, bbox.right(), gridsize).saturating_mul(wrapped_steps(y_offset, bbox.bottom(), gridsize)) > MAX_WRAPPED_HOLES {
            return self.refuse(zone);
        }
        let mut xx = x_offset;
        while xx <= bbox.right() && y_offset <= bbox.bottom() {
            let mut yy = y_offset;
            while yy <= bbox.bottom() {
                let mut hole = hole_base.clone();
                hole.move_by(V2::new(xx, yy));
                if !orientation.is_zero() {
                    hole.rotate(orientation, V2::default());
                }
                hole.move_by(V2::new(offset.x % gridsize, offset.y % gridsize));
                holes.add_outline(&hole);
                yy = yy.wrapping_add(gridsize);
            }
            xx = xx.wrapping_add(gridsize);
        }
        holes.clear_arcs();

        let deflated_thickness = (z.hatch_thickness - z.min_thickness).max(max_error * 2);
        let mut deflated_filled_polys = fill.clone_drop_triangulation();
        deflated_filled_polys.clear_arcs();
        deflated_filled_polys.deflate(deflated_thickness, CornerStrategy::ChamferAllCorners, max_error);
        holes.boolean_intersection(&deflated_filled_polys);

        let mut deflated_outline = self.zones[zone].outline().clone_drop_triangulation();
        deflated_outline.clear_arcs();
        deflated_outline.deflate(z.min_thickness, CornerStrategy::ChamferAllCorners, max_error);
        holes.boolean_intersection(&deflated_outline);

        let mut ii = 0;
        while ii < holes.outline_count() {
            if holes.coutline(ii).area(true) < minimal_hole_area {
                holes.delete_polygon(ii);
            } else {
                ii += 1;
            }
        }

        if thermal_rings.outline_count() > 0 {
            let thermal_bbox = thermal_rings.bbox(0);
            for hole_idx in (0..holes.outline_count()).rev() {
                let hole = holes.coutline(hole_idx);
                let hole_bbox = hole.bbox(0);
                if !hole_bbox.intersects(&thermal_bbox) {
                    continue;
                }
                let mut drop = false;
                for ring_idx in 0..thermal_rings.outline_count() {
                    let ring = thermal_rings.coutline(ring_idx);
                    let ring_bbox = ring.bbox(0);
                    if !hole_bbox.contains_box(&ring_bbox) || !hole.point_inside(ring_bbox.centre(), 0, false) {
                        continue;
                    }
                    if ring.point_count() == 0 || !hole.point_inside(ring.cpoint(0), 0, false) {
                        continue;
                    }
                    let mut intersections: Vec<Intersection> = Vec::new();
                    ring.intersect_chain(hole, &mut intersections, false, None);
                    if intersections.is_empty() {
                        drop = true;
                        break;
                    }
                }
                if drop {
                    holes.delete_polygon(hole_idx);
                }
            }
        }

        fill.boolean_subtract(&holes);
    }

    fn refuse(&self, zone: usize) {
        self.state.refused.lock().unwrap_or_else(PoisonError::into_inner).insert(zone);
    }

    pub(super) fn refill_zone_from_cache(&self, zone: usize, layer: PcbLayerId, snapshot: &HashMap<FillKey, Cow<'_, ShapePolySet>>) -> Option<Refilled> {
        let key = (zone, layer);
        let pre_knockout = self.state.pre_knockout_fill.get(&key)?;
        let this = &self.zones[zone];
        let mut zone_bbox = this.bbox;
        zone_bbox.inflate_by(self.state.worst_clearance + EXTRA_CLEARANCE);

        let mut diff_net_sources: Vec<(&ShapePolySet, i32)> = Vec::new();
        let mut diff_net_knockouts = ShapePolySet::new();
        let mut same_net_knockouts = ShapePolySet::new();
        for other in 0..self.zones.len() {
            let other_info = &self.zones[other];
            let o = other_info.zone;
            if other == zone || !o.layers.contains(layer) {
                continue;
            }
            let same_net = o.net == this.zone.net;
            if (o.is_teardrop_area() && same_net) || !super::higher_priority(o, this.zone) {
                continue;
            }
            if same_net {
                if !other_info.bbox.intersects(&zone_bbox) {
                    continue;
                }
            } else if !self.zone_knockout_may_interact(zone, other) {
                continue;
            }
            let Some(other_fill) = snapshot.get(&(other, layer)) else { continue };
            if other_fill.outline_count() == 0 {
                continue;
            }
            if same_net {
                let owns_outline = o.fill_mode == ZoneFillMode::HatchPattern && o.priority > this.zone.priority;
                if owns_outline {
                    same_net_knockouts.append_set(&super::copper::outline_without_arcs(other_info.outline()));
                } else {
                    same_net_knockouts.append_set(other_fill.as_ref());
                }
            } else {
                let mut gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, this.item, other_info.item, layer).max(0);
                gap = gap.max(self.eval_rules_for_items(DrcConstraintType::Clearance, this.item, other_info.item, layer));
                diff_net_sources.push((other_fill.as_ref(), gap + EXTRA_CLEARANCE + self.max_error));
            }
        }
        let max_error = self.max_error;
        let inflated: Vec<ShapePolySet> = diff_net_sources
            .par_iter()
            .map(|&(other_fill, amount)| {
                super::memo::inflate_round(self.memo, other_fill, amount, max_error)
            })
            .collect();
        for poly in &inflated {
            diff_net_knockouts.append_set(poly);
        }
        let knockouts_applied = !inflated.is_empty();

        let mut hash = Mmh3Hash::new(REFILL_HASH_SEED);
        add_hash(&mut hash, &diff_net_knockouts);
        add_hash(&mut hash, &same_net_knockouts);
        let digest = hash.digest();
        let knockout_hash = u128::from(digest.value64[0]) | (u128::from(digest.value64[1]) << 64);
        if let Some((cached_hash, cached)) = self.state.refill_results.get(&key) {
            if *cached_hash == knockout_hash {
                return Some(Refilled { fill: cached.clone(), cache: None });
            }
        }

        let empty = ShapePolySet::new();
        let apron_cache = self.state.same_net_apron.get(&key).unwrap_or(&empty);
        let memo_key = (self.zones[zone].zone.fill_mode != ZoneFillMode::HatchPattern)
            .then(|| self.memo.and_then(|memo| memo.poly_key(5, &[pre_knockout, apron_cache, &diff_net_knockouts, &same_net_knockouts], &[i64::from(self.zones[zone].zone.min_thickness), i64::from(self.max_error), i64::from(knockouts_applied)])))
            .flatten();
        let started = std::time::Instant::now();
        if let Some(done) = memo_key.and_then(|key| super::memo::get_refill(self.memo, key)) {
            let cached = done.fill.clone_drop_triangulation();
            let fill = done.fill.clone_drop_triangulation();
            return Some(Refilled { cache: Some((knockout_hash, cached)), fill });
        }
        let mut fill = pre_knockout.clone();
        if diff_net_knockouts.outline_count() > 0 {
            fill.boolean_subtract(&diff_net_knockouts);
        }
        if knockouts_applied {
            let mut apron = self.state.same_net_apron.get(&key).cloned().unwrap_or_default();
            if apron.outline_count() > 0 && diff_net_knockouts.outline_count() > 0 {
                apron.boolean_subtract(&diff_net_knockouts);
            }
            self.post_knockout_min_width_prune(zone, &mut fill, &apron);
        }
        if same_net_knockouts.outline_count() > 0 {
            fill.boolean_subtract(&same_net_knockouts);
        }
        if self.zones[zone].zone.fill_mode == ZoneFillMode::HatchPattern {
            let solid_extent = self.state.pre_hatch_solid_fill.get(&key).cloned().unwrap_or_default();
            let mut knockouts = diff_net_knockouts.clone();
            knockouts.append_set(&same_net_knockouts);
            if solid_extent.outline_count() > 0 && knockouts.outline_count() > 0 {
                let mut border = knockouts.clone();
                border.inflate(self.zones[zone].zone.min_thickness, CornerStrategy::RoundAllCorners, self.max_error, false);
                border.boolean_subtract(&knockouts);
                border.boolean_intersection(&solid_extent);
                fill.boolean_add(&border);
            }
        }
        drop_sub_resolution_outlines(&mut fill, self.max_error);
        fill.fracture(true);
        if let Some(key) = memo_key {
            super::memo::put_refill(self.memo, key, &fill, started.elapsed());
        }
        Some(Refilled { cache: Some((knockout_hash, fill.clone())), fill })
    }
}
