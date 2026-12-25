// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the board fix-ups that run after the streams
// (mounting styles, component copper folded into pads, tuning patterns, footprint stackups).

use std::collections::BTreeSet;

use crate::io_error::IoError;
use crate::geom::box2::Box2I;
use crate::geom::shape::{ErrorLoc, ShapeRef, ARC_HIGH_DEF};
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::seg::Seg;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::footprint_checks::likely_attribute;
use crate::pcb::export::Severity;
use crate::pcb::footprint::{Footprint, StackupMode, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::generator::{Generator, TuningMode, TuningPattern};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::pad_geom::PadEffectiveShape;
use crate::pcb::padstack::{PadShape, PadstackMode, Primitive, ZONE_CONNECTION_FULL};
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::{ANGLE_0, ANGLE_90};
use crate::pcb::units::ki_round;

use super::parser_pcb::pad_mode;
use super::parser_pcb_records::AVia6;
use super::pcb::*;
use super::pcb_board::copper_layer_to_ordinal;
use super::pcb_regions::is_inner_copper_layer;

fn shape_bbox(shape: ShapeRef<'_>) -> Box2I {
    match shape {
        ShapeRef::Compound(compound) => compound.bbox(0),
        ShapeRef::Circle(circle) => circle.bbox(0),
        ShapeRef::Segment(segment) => segment.bbox(0),
        _ => Box2I::default(),
    }
}

fn altium_find_touching_pad(
    board: &Board,
    footprint: usize,
    layer: PcbLayerId,
    netcode: i32,
    shape: ShapeRef<'_>,
    exclude: Option<usize>,
) -> Option<usize> {
    let max_error = board.design.max_error;
    let bbox = shape_bbox(shape);
    for (index, pad) in board.footprints[footprint].pads.iter().enumerate() {
        if Some(index) == exclude || pad.number.is_empty() || pad.net != netcode || !pad.is_on_layer(layer) {
            continue;
        }
        let shapes = pad.build_effective_shapes(max_error);
        if !bbox.intersects(&shapes.bbox) {
            continue;
        }
        let collides = match pad.effective_shape(&shapes, layer, true, board) {
            PadEffectiveShape::Null => shape.collide(&ShapeRef::Null, 0, None, None),
            PadEffectiveShape::Hole(hole) => shape.collide(&ShapeRef::Segment(&hole), 0, None, None),
            PadEffectiveShape::Circle(circle) => shape.collide(&ShapeRef::Circle(&circle), 0, None, None),
            PadEffectiveShape::Layer(effective) => shape.collide(&ShapeRef::Compound(&shapes.layers[&effective]), 0, None, None),
        };
        if collides {
            return Some(index);
        }
    }
    None
}

fn altium_split_padstack_per_layer(pad: &mut Pad, board_copper: Lset) {
    let padstack = &mut pad.padstack;
    if padstack.mode == PadstackMode::Custom {
        return;
    }
    let copper = padstack.layer_set.and(board_copper);
    let props: Vec<_> = copper.seq().map(|layer| (layer, padstack.copper_layer(layer).clone())).collect();
    padstack.mode = PadstackMode::Custom;
    for (layer, layer_props) in props {
        *padstack.copper_layer_mut(layer) = layer_props;
    }
}

pub(super) fn altium_make_pad_layer_custom(pad: &mut Pad, layer: PcbLayerId, max_error: i32) {
    let shape = pad.shape(layer);
    if shape == PadShape::Circle || shape == PadShape::Rectangle {
        let props = &mut pad.padstack.copper_layer_mut(layer).shape;
        props.anchor_shape = shape;
        props.shape = PadShape::Custom;
    } else if shape != PadShape::Custom {
        let mut body = ShapePolySet::new();
        pad.transform_shape_to_polygon(&mut body, layer, 0, max_error, ErrorLoc::Inside, max_error);
        let size = pad.size(layer);
        let min_extent = size.x.min(size.y);
        pad.padstack.copper_layer_mut(layer).shape.anchor_shape = PadShape::Circle;
        pad.padstack.set_size(V2::new(min_extent, min_extent), layer);
        pad.padstack.copper_layer_mut(layer).shape.shape = PadShape::Custom;
        let mut body_prim = Shape::new(ShapeType::Poly);
        body_prim.base.fill = FillType::FilledShape;
        body_prim.base.stroke = Stroke::new(0, LineStyle::Solid);
        body_prim.base.poly = set_poly_shape(body);
        to_pad_frame(&mut body_prim, pad, layer, ARC_HIGH_DEF);
        pad.padstack.copper_layer_mut(layer).custom_shapes.push(Primitive { shape: body_prim, proxy: false });
    }
}

fn to_pad_frame(shape: &mut Shape, pad: &Pad, layer: PcbLayerId, max_error: i32) {
    shape.base.move_by(V2::default() - pad.shape_pos(layer));
    shape.base.rotate(V2::default(), -pad.padstack.orientation, max_error);
}

pub(super) fn altium_set_footprint_stackup(footprint: &mut Footprint, drawn_copper: Lset, min_copper_layers: i32) {
    if !drawn_copper.and(Lset::internal_cu()).any() {
        return;
    }
    let copper_count = min_copper_layers.max(minimal_copper_layer_count(drawn_copper));
    let stackup_copper = Lset::all_cu_mask(copper_count);
    let keep = stackup_copper.or(Lset(!Lset::all_cu().0));
    for zone in &mut footprint.zones {
        if zone.layers.and(Lset::all_cu()).count() > 1 {
            let layers = zone.layers.and(keep);
            if layers.any() && layers != zone.layers {
                zone.fills.clear();
                zone.layer_properties.retain(|layer, _| layers.contains(*layer));
                zone.layers = layers;
            }
        }
    }
    footprint.drawings.retain(|item| !(item.layer().is_copper() && !stackup_copper.contains(item.layer())));
    let user_layers = all_footprint_layers(footprint).and(Lset::user_defined_layers());
    footprint.stackup_mode = StackupMode::CustomLayers;
    footprint.stackup_layers = stackup_copper.or(user_layers);
}

fn minimal_copper_layer_count(layers: Lset) -> i32 {
    let mut copper_count = 2;
    for layer in layers.and(Lset::internal_cu()).seq() {
        copper_count = copper_count.max(copper_layer_to_ordinal(layer) as i32 + 2);
    }
    copper_count + copper_count % 2
}

fn footprint_child_layer_sets(footprint: &Footprint) -> Vec<Lset> {
    let fields = footprint.fields.iter().map(|field| Lset::of(&[field.text.layer]));
    let pads = footprint.pads.iter().map(|pad| pad.padstack.layer_set);
    let zones = footprint.zones.iter().map(|zone| zone.layers);
    let drawings = footprint.drawings.iter().map(|drawing| drawing.layer_set());
    fields.chain(pads).chain(zones).chain(drawings).collect()
}

fn all_footprint_layers(footprint: &Footprint) -> Lset {
    footprint_child_layer_sets(footprint).into_iter().fold(Lset::EMPTY, Lset::or)
}

fn set_amplitudes(pattern: &mut TuningPattern, max: i32, min: i32) {
    pattern.max_amplitude = max.max(0);
    if pattern.max_amplitude < pattern.min_amplitude {
        pattern.min_amplitude = pattern.max_amplitude;
    }
    pattern.min_amplitude = min.max(0);
    if pattern.max_amplitude < pattern.min_amplitude {
        pattern.max_amplitude = pattern.min_amplitude;
    }
}

impl AltiumPcb<'_> {
    pub(super) fn helper_set_footprint_mounting_styles(&mut self) {
        for &index in &self.components {
            let footprint = &mut self.board.footprints[index];
            if footprint.attributes & (FP_SMD | FP_THROUGH_HOLE) != 0 {
                continue;
            }
            footprint.attributes |= likely_attribute(footprint);
        }
    }

    fn via_diameter_on(&self, via: &AVia6, layer: PcbLayerId) -> i32 {
        match via.viamode {
            pad_mode::TOP_MIDDLE_BOTTOM if layer == F_CU => via.diameter_by_layer[ALTIUM_TOP_PADSTACK_IDX],
            pad_mode::TOP_MIDDLE_BOTTOM if layer == B_CU => via.diameter_by_layer[ALTIUM_BOTTOM_PADSTACK_IDX],
            pad_mode::TOP_MIDDLE_BOTTOM => via.diameter_by_layer[ALTIUM_MID1_PADSTACK_IDX],
            pad_mode::FULL_STACK => {
                let idx = self.helper_get_padstack_layer_index(layer);
                if idx < 0 { via.diameter } else { via.diameter_by_layer[idx as usize] }
            }
            _ => via.diameter,
        }
    }

    fn fold(&mut self, pending: usize, pad: usize, board_copper: Lset, extension_pads: &mut BTreeSet<(usize, usize)>) {
        let max_error = self.board.design.max_error;
        let footprint = self.pending_component_copper[pending].footprint;
        let layer = self.pending_component_copper[pending].layer;
        let mut shape = self.pending_component_copper[pending].shape.take().expect("a pending copper item still has its shape");
        if is_inner_copper_layer(layer) {
            let target = &mut self.board.footprints[footprint].pads[pad];
            altium_split_padstack_per_layer(target, board_copper);
            altium_make_pad_layer_custom(target, layer, max_error);
            to_pad_frame(&mut shape, target, layer, max_error);
            target.padstack.copper_layer_mut(layer).custom_shapes.push(Primitive { shape, proxy: false });
            return;
        }
        if extension_pads.contains(&(footprint, pad)) {
            let target = &mut self.board.footprints[footprint].pads[pad];
            to_pad_frame(&mut shape, target, layer, max_error);
            target.padstack.copper_layer_mut(F_CU).custom_shapes.push(Primitive { shape, proxy: false });
            return;
        }
        let mut outline = ShapePolySet::new();
        shape.base.transform_shape_to_polygon(&mut outline, 0, max_error, ErrorLoc::Inside, false);
        let fp = &self.board.footprints[footprint];
        let mut extension = Pad::new(fp.pos, self.copper_layer_count());
        let anchor_pos = outline.coutline(0).cpoint(0);
        extension.set_attribute(PadAttrib::Smd);
        extension.padstack.mode = PadstackMode::Normal;
        extension.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Custom;
        extension.padstack.copper_layer_mut(F_CU).shape.anchor_shape = PadShape::Circle;
        extension.padstack.set_size(V2::new(1, 1), F_CU);
        extension.pos = anchor_pos;
        extension.set_orientation(ANGLE_0);
        extension.padstack.set_thermal_spoke_angle(ANGLE_90, F_CU);
        extension.padstack.layer_set = Lset::of(&[layer]);
        extension.number = fp.pads[pad].number.clone();
        extension.net = fp.pads[pad].net;
        extension.padstack.copper_layer_mut(F_CU).zone_connection = Some(ZONE_CONNECTION_FULL);
        to_pad_frame(&mut shape, &extension, layer, max_error);
        extension.padstack.copper_layer_mut(F_CU).custom_shapes.push(Primitive { shape, proxy: false });
        let pads = &mut self.board.footprints[footprint].pads;
        pads.push(extension);
        extension_pads.insert((footprint, pads.len() - 1));
    }

    pub(super) fn helper_fold_component_copper_into_pads(&mut self) -> Result<(), IoError> {
        let max_error = self.board.design.max_error;
        let board_copper = self.board.enabled_layers.and(Lset::all_cu());
        let mut extension_pads = BTreeSet::new();
        let mut changed = true;
        while changed {
            changed = false;
            for pending in 0..self.pending_component_copper.len() {
                let item = &self.pending_component_copper[pending];
                let Some(shape) = &item.shape else { continue };
                let effective = shape.effective_shape(max_error);
                let touched = altium_find_touching_pad(
                    self.board,
                    item.footprint,
                    item.layer,
                    item.netcode,
                    ShapeRef::Compound(&effective),
                    None,
                );
                if let Some(pad) = touched {
                    self.fold(pending, pad, board_copper, &mut extension_pads);
                    changed = true;
                }
            }
            let mut index = 0;
            while index < self.pending_component_vias.len() {
                let (footprint, via) = self.pending_component_vias[index].clone();
                let netcode = self.get_net_code(via.net)?;
                let mut touched = None;
                for layer in board_copper.seq() {
                    let land = ShapeCircle::new(via.position, (self.via_diameter_on(&via, layer).cast_unsigned() / 2).cast_signed());
                    touched = altium_find_touching_pad(self.board, footprint, layer, netcode, ShapeRef::Circle(&land), None);
                    if touched.is_some() {
                        break;
                    }
                }
                let Some(touched) = touched else {
                    index += 1;
                    continue;
                };
                let via_pad = self.convert_vias6_to_footprint_item(footprint, &via)?;
                let pads = &mut self.board.footprints[footprint].pads;
                pads[via_pad].number = pads[touched].number.clone();
                pads[via_pad].padstack.copper_layer_mut(F_CU).zone_connection = Some(ZONE_CONNECTION_FULL);
                self.pending_component_vias.remove(index);
                changed = true;
            }
            for &footprint in &self.components {
                for pad in 0..self.board.footprints[footprint].pads.len() {
                    let current = &self.board.footprints[footprint].pads[pad];
                    if !current.number.is_empty() || current.net <= 0 {
                        continue;
                    }
                    let netcode = current.net;
                    let shapes = current.build_effective_shapes(max_error);
                    let mut found = None;
                    for layer in current.padstack.layer_set.and(Lset::all_cu()).seq() {
                        let effective = current.effective_shape(&shapes, layer, true, self.board);
                        let shape = match &effective {
                            PadEffectiveShape::Null => ShapeRef::Null,
                            PadEffectiveShape::Hole(hole) => ShapeRef::Segment(hole),
                            PadEffectiveShape::Circle(circle) => ShapeRef::Circle(circle),
                            PadEffectiveShape::Layer(effective) => ShapeRef::Compound(&shapes.layers[effective]),
                        };
                        found = altium_find_touching_pad(self.board, footprint, layer, netcode, shape, Some(pad));
                        if found.is_some() {
                            break;
                        }
                    }
                    if let Some(touched) = found {
                        let pads = &mut self.board.footprints[footprint].pads;
                        pads[pad].number = pads[touched].number.clone();
                        changed = true;
                    }
                }
            }
        }
        for pending in std::mem::take(&mut self.pending_component_copper) {
            if pending.shape.is_some() {
                self.run_copper_fallback(pending.fallback)?;
            }
        }
        for (_, via) in std::mem::take(&mut self.pending_component_vias) {
            self.convert_vias6_to_board_item(&via)?;
        }
        Ok(())
    }

    pub(super) fn helper_create_tuning_patterns(&mut self) {
        let mut created = 0;
        for tuning in &self.tuning_unions {
            let Some(items) = self.union_to_board_items.get(&tuning.unionindex).filter(|items| !items.is_empty()) else {
                continue;
            };
            if tuning.baseline.len() < 2 || (tuning.is_diffpair && tuning.baselinecoupled.len() < 2) {
                continue;
            }
            let tracks: Vec<_> = items
                .iter()
                .map(|&index| match &self.board.tracks[index] {
                    BoardTrack::Track(track) => track,
                    BoardTrack::Via(_) => unreachable!("a smart union holds tracks and arcs"),
                })
                .collect();
            let mode = if tuning.is_diffpair { TuningMode::DiffPair } else { TuningMode::Single };
            let mut base_line = ShapeLineChain::new();
            for point in &tuning.baseline {
                base_line.append(*point, true);
            }
            let mut pattern = TuningPattern { tuning_mode: mode, ..TuningPattern::default() };
            let name = self.union_names.get(&(tuning.unionindex as u32)).filter(|name| !name.is_empty());
            set_amplitudes(&mut pattern, tuning.amplitude, tuning.minamplitude);
            pattern.spacing = tuning.gap;
            pattern.single_sided = tuning.singleside;
            pattern.rounded = tuning.style != 0;
            if tuning.mitterradiusratio > 0.0 {
                pattern.corner_radius_percent = ki_round(tuning.mitterradiusratio * 100.0).clamp(0, 100);
            }
            let net_code = tracks[0].net;
            if tracks.iter().all(|track| track.net == net_code) {
                pattern.last_net_name = self.board.net_name(net_code).to_string();
            } else {
                let origin = base_line.cpoint(0);
                let mut best_dist = i64::MAX;
                for track in &tracks {
                    let dist = Seg::new(track.start, track.end).squared_distance(origin);
                    if dist < best_dist {
                        best_dist = dist;
                        pattern.last_net_name = self.board.net_name(track.net).to_string();
                    }
                }
            }
            pattern.track_width = tracks[0].width;
            pattern.origin = base_line.cpoint(0);
            pattern.end = base_line.clast_point();
            pattern.base_line = Some(file_chain(&base_line));
            if mode == TuningMode::DiffPair {
                let mut coupled = ShapeLineChain::new();
                for point in &tuning.baselinecoupled {
                    coupled.append(*point, true);
                }
                let centre_to_centre = base_line.distance(coupled.cpoint(0), false);
                pattern.diff_pair_gap = (centre_to_centre - pattern.track_width).max(0);
                pattern.base_line_coupled = Some(file_chain(&coupled));
            }
            self.board.generators.push(Generator {
                uuid: Kiid::random(),
                locked: false,
                layer: tracks[0].layer,
                name: name.cloned().unwrap_or_else(|| "Tuning Pattern".to_string()),
                members: tracks.iter().map(|track| track.uuid).collect(),
                update_order: 0,
                pattern,
            });
            created += 1;
        }
        if created > 0 {
            self.report(format!("Imported {created} length-tuning pattern(s)."), Severity::Info);
        }
    }

    pub(super) fn helper_set_footprint_stackups(&mut self) {
        let copper_count = self.board.copper_layer_count;
        for &index in &self.components {
            let footprint = &mut self.board.footprints[index];
            let mut drawn_copper = Lset::EMPTY;
            for layers in footprint_child_layer_sets(footprint) {
                let copper = layers.and(Lset::all_cu());
                if copper.count() == 1 {
                    drawn_copper = drawn_copper.or(copper);
                }
            }
            for pad in &footprint.pads {
                if pad.padstack.mode != PadstackMode::Custom {
                    continue;
                }
                for layer in pad.padstack.layer_set.and(Lset::internal_cu()).seq() {
                    if !pad.padstack.copper_layer(layer).custom_shapes.is_empty() {
                        drawn_copper.set(layer);
                    }
                }
            }
            altium_set_footprint_stackup(footprint, drawn_copper, copper_count);
        }
    }
}
