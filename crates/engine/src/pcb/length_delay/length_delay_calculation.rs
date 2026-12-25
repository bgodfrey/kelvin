// Port of KiCad 10.0.8 pcbnew/length_delay_calculation/length_delay_calculation.h and length_delay_calculation.cpp.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::circle::Circle;
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board_stackup::layer_distance;
use crate::pcb::layer::{Lset, PcbLayerId, B_CU, F_CU, F_MASK, B_MASK};
use crate::pcb::pad::PadAttrib;
use crate::pcb::setup::{Stackup, StackupItem, StackupItemType};

use super::length_delay_calculation_item::{ItemType, LengthDelayCalculationItem, LengthPad, LengthVia, MergeStatus};
use super::tuning_profile_parameters_user_defined::{TuningProfileGeometryContext, TuningProfileParametersUserDefined};
use super::tuning_profiles::TuningProfile;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LengthDelayStats {
    pub num_pads: i32,
    pub num_vias: i32,
    pub via_length: i32,
    pub track_length: i64,
    pub pad_to_die_length: i32,
    pub layer_lengths: Option<BTreeMap<PcbLayerId, i64>>,
    pub via_delay: i64,
    pub track_delay: i64,
    pub pad_to_die_delay: i64,
    pub layer_delays: Option<BTreeMap<PcbLayerId, i64>>,
}

impl LengthDelayStats {
    pub fn total_length(&self) -> i64 {
        i64::from(self.via_length) + self.track_length + i64::from(self.pad_to_die_length)
    }

    pub fn total_delay(&self) -> i64 {
        self.via_delay + self.track_delay + self.pad_to_die_delay
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathOptimisations {
    pub optimise_vias: bool,
    pub merge_tracks: bool,
    pub optimise_traces_in_pads: bool,
    pub infer_via_in_pad: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthDelayLayerOpt {
    NoLayerDetail,
    WithLayerDetail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthDelayDomainOpt {
    NoDelayDetail,
    WithDelayDetail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MergePoint {
    Start,
    End,
}

#[derive(Clone, Debug)]
pub struct LengthBoard {
    pub use_height_for_length_calcs: bool,
    pub has_stackup: bool,
    pub stackup: Stackup,
    pub enabled_layers: Lset,
    pub copper_layer_count: i32,
    pub board_thickness: i32,
}

pub fn stackup_height(board: &LengthBoard, first_layer: PcbLayerId, second_layer: PcbLayerId) -> i32 {
    if !board.use_height_for_length_calcs {
        return 0;
    }
    if board.has_stackup {
        layer_distance(&board.stackup, first_layer, second_layer)
    } else {
        let stackup = build_default_stackup_list(board);
        layer_distance(&stackup, first_layer, second_layer)
    }
}

fn build_default_stackup_list(board: &LengthBoard) -> Stackup {
    let enabled_layer = board.enabled_layers;
    let active_cu_layer_count = board.copper_layer_count;
    let copper_default_thickness = StackupItem::new(StackupItemType::Copper).sublayers[0].thickness;
    let mask_default_thickness = StackupItem::new(StackupItemType::SolderMask).sublayers[0].thickness;

    let mut diel_thickness = board.board_thickness - copper_default_thickness * active_cu_layer_count;
    let sm_count = enabled_layer.and(Lset::of(&[F_MASK, B_MASK])).count() as i32;
    diel_thickness -= mask_default_thickness * sm_count;
    diel_thickness /= 1.max(active_cu_layer_count - 1);

    let mut stackup = Stackup::default();
    let mut dielectric_idx = 0;

    for layer in enabled_layer.cu_stack() {
        let mut item = StackupItem::new(StackupItemType::Copper);
        item.layer = layer;
        stackup.items.push(item);

        if layer == B_CU {
            break;
        }

        let mut item = StackupItem::new(StackupItemType::Dielectric);
        item.sublayers[0].thickness = diel_thickness;
        item.dielectric_layer_id = dielectric_idx + 1;
        stackup.items.push(item);
        dielectric_idx += 1;
    }
    stackup
}

fn find_arc_pad_intersection(arc: &ShapeArc, pad_shape: &ShapePolySet, inside_point: V2) -> Option<V2> {
    let mut found = None;
    let mut best_dist_sq = i64::MAX;

    for i in 0..pad_shape.outline_count() {
        let outline = pad_shape.coutline(i);
        for j in 0..outline.segment_count() {
            let seg = outline.csegment(j);
            let mut intersections = Vec::new();
            if arc.intersect_line(&seg, &mut intersections) == 0 {
                continue;
            }
            for pt in intersections {
                if !seg.contains(pt) {
                    continue;
                }
                let dist_sq = (pt - inside_point).squared_euclidean_norm();
                if dist_sq < best_dist_sq {
                    best_dist_sq = dist_sq;
                    found = Some(pt);
                }
            }
        }
    }
    found
}

fn replace_clipped_end(line: &mut ShapeLineChain, first_outside: i32, intersection_pt: Option<V2>, centre: V2, forward: bool) {
    let mut new_chain = ShapeLineChain::new();
    if forward {
        new_chain.append(centre, false);
        if let Some(pt) = intersection_pt {
            new_chain.append(pt, false);
        }
        new_chain.append_chain(&line.slice(first_outside, -1));
    } else {
        new_chain.append_chain(&line.slice(0, first_outside));
        if let Some(pt) = intersection_pt {
            new_chain.append(pt, false);
        }
        new_chain.append(centre, false);
    }
    *line = new_chain;
}

fn clip_line_to_pad(line: &mut ShapeLineChain, pad: &LengthPad, layer: PcbLayerId, forward: bool) {
    debug_assert!(line.point_count() >= 2);

    let start = if forward { 0 } else { line.point_count() - 1 };
    let delta = if forward { 1 } else { -1 };

    let Some(shape) = pad.get_effective_polygon(layer) else { return };

    let mut first_outside = -1;
    let mut intersection_pt = None;

    let mut vertex = start + delta;
    while if forward { vertex < line.point_count() } else { vertex >= 0 } {
        if !shape.contains(line.cpoint(vertex), -1, 0, false) {
            first_outside = vertex;
            let prev_vertex = vertex - delta;

            let arc_idx = line.arc_index(prev_vertex as usize);
            if arc_idx >= 0 && line.arc_index(vertex as usize) == arc_idx {
                intersection_pt = find_arc_pad_intersection(line.arc(arc_idx as usize), shape, line.cpoint(prev_vertex));
            }

            if intersection_pt.is_none() {
                let seg = Seg::new(line.cpoint(vertex), line.cpoint(prev_vertex));
                let mut loc = V2::ZERO;
                if shape.collide_seg(&seg, 0, None, Some(&mut loc)) {
                    intersection_pt = Some(loc);
                }
            }
            break;
        }
        vertex += delta;
    }

    if first_outside >= 0 {
        replace_clipped_end(line, first_outside, intersection_pt, pad.get_position(), forward);
    }
}

fn clip_line_to_via(line: &mut ShapeLineChain, via: &LengthVia, layer: PcbLayerId, forward: bool) {
    debug_assert!(line.point_count() >= 2);

    let start = if forward { 0 } else { line.point_count() - 1 };
    let delta = if forward { 1 } else { -1 };

    let Some(via_circle) = via.get_effective_shape(layer) else { return };

    let mut first_outside = -1;
    let mut intersection_pt = None;

    let mut vertex = start + delta;
    while if forward { vertex < line.point_count() } else { vertex >= 0 } {
        if !via_circle.collide_point(line.cpoint(vertex), 0, None, None) {
            first_outside = vertex;
            let prev_vertex = vertex - delta;

            let seg = Seg::new(line.cpoint(vertex), line.cpoint(prev_vertex));
            let circle = Circle::new(via_circle.center(), via_circle.radius());
            let pts = circle.intersect_seg(&seg);

            if !pts.is_empty() {
                let outside = line.cpoint(vertex);
                let mut best = pts[0];
                for pt in &pts[1..] {
                    if (*pt - outside).squared_euclidean_norm() < (best - outside).squared_euclidean_norm() {
                        best = *pt;
                    }
                }
                intersection_pt = Some(best);
            }
            break;
        }
        vertex += delta;
    }

    if first_outside >= 0 {
        replace_clipped_end(line, first_outside, intersection_pt, via.get_position(), forward);
    }
}

pub fn optimise_trace_in_pad(line: &mut ShapeLineChain, pad: &LengthPad, pcb_layer: PcbLayerId) {
    if line.cpoint(0) != pad.get_position() && line.clast_point() != pad.get_position() {
        return;
    }
    if !pad.flash_layer(pcb_layer) {
        return;
    }
    let Some(shape) = pad.get_effective_polygon(pcb_layer) else { return };

    if shape.contains(line.cpoint(0), -1, 0, false) {
        clip_line_to_pad(line, pad, pcb_layer, true);
    } else if shape.contains(line.clast_point(), -1, 0, false) {
        clip_line_to_pad(line, pad, pcb_layer, false);
    }
}

pub fn optimise_trace_in_via(line: &mut ShapeLineChain, via: &LengthVia, layer: PcbLayerId) {
    let Some(via_shape) = via.get_effective_shape(layer) else { return };

    if via_shape.collide_point(line.cpoint(0), 0, None, None) {
        clip_line_to_via(line, via, layer, true);
    } else if via_shape.collide_point(line.clast_point(), 0, None, None) {
        clip_line_to_via(line, via, layer, false);
    }
}

pub fn is_point_inside_via_pad(via: &LengthVia, point: V2, layer: PcbLayerId) -> bool {
    via.get_effective_shape(layer).is_some_and(|shape| shape.collide_point(point, 0, None, None))
}

fn merge_shape_line_chains(primary: &mut ShapeLineChain, secondary: &ShapeLineChain, merge_point: MergePoint) {
    if merge_point == MergePoint::Start {
        let mut merged = if secondary.cpoint(0) == primary.cpoint(0) { secondary.reverse() } else { secondary.clone() };
        debug_assert!(merged.clast_point() == primary.cpoint(0));
        merged.append_chain(primary);
        *primary = merged;
    } else if secondary.cpoint(0) == primary.clast_point() {
        primary.append_chain(secondary);
    } else {
        debug_assert!(secondary.clast_point() == primary.clast_point());
        primary.append_chain(&secondary.reverse());
    }
}

type PositionMap = BTreeMap<(i32, i32), BTreeSet<usize>>;

fn key(p: V2) -> (i32, i32) {
    (p.x, p.y)
}

fn merge_lines(items: &mut [LengthDelayCalculationItem<'_>], lines: &[usize], lines_position_map: &PositionMap) {
    let try_merge = |items: &mut [LengthDelayCalculationItem<'_>], merge_point: MergePoint, merge_pos: V2, primary: usize| -> bool {
        let Some(bucket) = lines_position_map.get(&key(merge_pos)) else {
            return false;
        };
        let mut line_to_merge = None;
        let mut same_layer = 0;
        for &idx in bucket {
            if items[idx].get_start_layer() != items[primary].get_start_layer() {
                continue;
            }
            same_layer += 1;
            if idx != primary && items[idx].get_merge_status() == MergeStatus::Unmerged {
                line_to_merge = Some(idx);
            }
        }
        let Some(other) = line_to_merge else { return false };
        if same_layer != 2 {
            return false;
        }
        items[other].set_merge_status(MergeStatus::MergedRetired);
        let secondary = items[other].line.clone();
        merge_shape_line_chains(&mut items[primary].line, &secondary, merge_point);
        true
    };

    for &primary in lines {
        if items[primary].get_merge_status() != MergeStatus::Unmerged {
            continue;
        }
        items[primary].set_merge_status(MergeStatus::MergedInUse);

        loop {
            let start_pos = items[primary].line.cpoint(0);
            let end_pos = items[primary].line.clast_point();
            let start_merged = try_merge(items, MergePoint::Start, start_pos, primary);
            let end_merged = try_merge(items, MergePoint::End, end_pos, primary);
            if !start_merged && !end_merged {
                break;
            }
        }
    }
}

fn optimise_traces_in_pads(items: &mut [LengthDelayCalculationItem<'_>], pads: &[usize], lines: &[usize]) {
    for &pad_idx in pads {
        let pad = items[pad_idx].get_pad();
        for &line_idx in lines {
            if items[line_idx].get_merge_status() != MergeStatus::MergedInUse {
                continue;
            }
            let pcb_layer = items[line_idx].get_start_layer();
            optimise_trace_in_pad(&mut items[line_idx].line, pad, pcb_layer);
        }
    }
}

fn optimise_vias(items: &mut [LengthDelayCalculationItem<'_>], vias: &[usize], lines_position_map: &PositionMap) {
    for &via_idx in vias {
        let pcb_via = items[via_idx].get_via();
        let mut connected_lines = BTreeSet::new();
        let via_pos = pcb_via.get_position();

        if let Some(exact) = lines_position_map.get(&key(via_pos)) {
            connected_lines.extend(exact.iter().copied());
        }

        let max_radius = pcb_via.unique_layer_widths.iter().map(|w| w / 2).fold(0, i32::max);
        let max_radius_sq = i64::from(max_radius) * i64::from(max_radius);

        for (pos, line_set) in lines_position_map {
            let pos = V2::new(pos.0, pos.1);
            if pos == via_pos {
                continue;
            }
            if (pos - via_pos).squared_euclidean_norm() > max_radius_sq {
                continue;
            }
            for &line_idx in line_set {
                let layer = items[line_idx].get_start_layer();
                if pcb_via.get_effective_shape(layer).is_some_and(|shape| shape.collide_point(pos, 0, None, None)) {
                    connected_lines.insert(line_idx);
                }
            }
        }

        let mut span_layers = Lset::EMPTY;
        for &line_idx in &connected_lines {
            span_layers.set(items[line_idx].get_start_layer());
        }

        if let Some(coincident_pad) = &pcb_via.connected_pad {
            let pad_side_layer = if coincident_pad.attribute == PadAttrib::Smd || coincident_pad.attribute == PadAttrib::Conn {
                coincident_pad.layer_set.cu_stack()[0]
            } else {
                coincident_pad.footprint_layer
            };
            span_layers.set(pad_side_layer);
        }

        let cu_stack = span_layers.cu_stack();
        let via = &mut items[via_idx];
        if cu_stack.is_empty() {
            via.set_layers(pcb_via.layer, pcb_via.layer);
        } else if cu_stack.len() == 1 {
            via.set_layers(cu_stack[0], cu_stack[0]);
        } else {
            via.set_layers(cu_stack[0], cu_stack[cu_stack.len() - 1]);
        }
    }
}

#[derive(Clone, Debug)]
pub struct LengthDelayCalculation {
    pub board: LengthBoard,
    pub tuning_profile_parameters: TuningProfileParametersUserDefined,
}

impl LengthDelayCalculation {
    pub fn new(board: LengthBoard) -> LengthDelayCalculation {
        LengthDelayCalculation { board, tuning_profile_parameters: TuningProfileParametersUserDefined::default() }
    }

    pub fn calculate_length(
        &self,
        items: &mut [LengthDelayCalculationItem<'_>],
        optimisations: PathOptimisations,
        start_pad: Option<&LengthPad>,
        end_pad: Option<&LengthPad>,
    ) -> i64 {
        self.calculate_length_details(
            items,
            optimisations,
            start_pad,
            end_pad,
            LengthDelayLayerOpt::NoLayerDetail,
            LengthDelayDomainOpt::NoDelayDetail,
        )
        .total_length()
    }

    pub fn calculate_delay(
        &self,
        items: &mut [LengthDelayCalculationItem<'_>],
        optimisations: PathOptimisations,
        start_pad: Option<&LengthPad>,
        end_pad: Option<&LengthPad>,
    ) -> i64 {
        self.calculate_length_details(
            items,
            optimisations,
            start_pad,
            end_pad,
            LengthDelayLayerOpt::NoLayerDetail,
            LengthDelayDomainOpt::WithDelayDetail,
        )
        .total_delay()
    }

    pub fn calculate_length_details(
        &self,
        items: &mut [LengthDelayCalculationItem<'_>],
        optimisations: PathOptimisations,
        start_pad: Option<&LengthPad>,
        end_pad: Option<&LengthPad>,
        layer_opt: LengthDelayLayerOpt,
        domain: LengthDelayDomainOpt,
    ) -> LengthDelayStats {
        if optimisations.optimise_vias || optimisations.merge_tracks {
            let mut pads = Vec::new();
            let mut lines = Vec::new();
            let mut vias = Vec::new();
            let mut lines_position_map: PositionMap = BTreeMap::new();

            for (idx, item) in items.iter().enumerate() {
                match item.type_() {
                    ItemType::Pad => pads.push(idx),
                    ItemType::Via => vias.push(idx),
                    ItemType::Line => {
                        lines.push(idx);
                        lines_position_map.entry(key(item.line.cpoint(0))).or_default().insert(idx);
                        lines_position_map.entry(key(item.line.clast_point())).or_default().insert(idx);
                    }
                    ItemType::Unknown => {}
                }
            }

            if optimisations.optimise_vias {
                optimise_vias(items, &vias, &lines_position_map);
            }

            if optimisations.merge_tracks {
                merge_lines(items, &lines, &lines_position_map);
            }

            if optimisations.optimise_vias {
                for &via_idx in &vias {
                    let pcb_via = items[via_idx].get_via();
                    for &line_idx in &lines {
                        if items[line_idx].get_merge_status() != MergeStatus::MergedInUse {
                            continue;
                        }
                        let layer = items[line_idx].get_start_layer();
                        optimise_trace_in_via(&mut items[line_idx].line, pcb_via, layer);
                    }
                }
            }

            if optimisations.optimise_traces_in_pads {
                optimise_traces_in_pads(items, &pads, &lines);
            }
        }

        let mut details = LengthDelayStats::default();

        if layer_opt == LengthDelayLayerOpt::WithLayerDetail {
            details.layer_lengths = Some(BTreeMap::new());
            if domain == LengthDelayDomainOpt::WithDelayDetail {
                details.layer_delays = Some(BTreeMap::new());
            }
        }

        let use_height = self.board.use_height_for_length_calcs;

        if optimisations.infer_via_in_pad && use_height {
            let with_delay_detail = domain == LengthDelayDomainOpt::WithDelayDetail;
            if let (Some(front), Some(back)) = (items.first(), items.last()) {
                self.infer_via_in_pad(start_pad, front, &mut details, with_delay_detail);
                self.infer_via_in_pad(end_pad, back, &mut details, with_delay_detail);
            }
        }

        for item in items.iter() {
            if item.get_merge_status() == MergeStatus::MergedRetired || item.type_() == ItemType::Unknown {
                continue;
            }
            match item.type_() {
                ItemType::Line => {
                    let length = item.line.length();
                    details.track_length += length;
                    if let Some(layer_lengths) = &mut details.layer_lengths {
                        *layer_lengths.entry(item.get_start_layer()).or_insert(0) += length;
                    }
                }
                ItemType::Via if use_height => {
                    let (layer_start, layer_end) = item.get_layers();
                    let via_height = i64::from(self.stackup_height(layer_start, layer_end));
                    details.via_length += via_height as i32;
                    details.num_vias += 1;
                }
                ItemType::Pad => {
                    let pad_to_die = i64::from(item.get_pad().pad_to_die_length);
                    details.pad_to_die_length += pad_to_die as i32;
                    details.num_pads += 1;
                }
                _ => {}
            }
        }

        if domain == LengthDelayDomainOpt::WithDelayDetail && !items.is_empty() {
            let ctx = TuningProfileGeometryContext { net_class: items[0].get_effective_net_class(), ..TuningProfileGeometryContext::default() };
            let item_delays = self.tuning_profile_parameters.get_propagation_delays(&self.board, items, &ctx);

            debug_assert!(item_delays.len() == items.len());

            for (item, delay) in items.iter().zip(&item_delays) {
                if item.get_merge_status() == MergeStatus::MergedRetired || item.type_() == ItemType::Unknown {
                    continue;
                }
                match item.type_() {
                    ItemType::Line => {
                        details.track_delay += delay;
                        if let Some(layer_delays) = &mut details.layer_delays {
                            *layer_delays.entry(item.get_start_layer()).or_insert(0) += delay;
                        }
                    }
                    ItemType::Via if use_height => details.via_delay += delay,
                    ItemType::Pad => details.pad_to_die_delay += delay,
                    _ => {}
                }
            }
        }

        details
    }

    fn infer_via_in_pad(
        &self,
        pad: Option<&LengthPad>,
        item: &LengthDelayCalculationItem<'_>,
        details: &mut LengthDelayStats,
        with_delay_detail: bool,
    ) {
        let Some(pad) = pad else { return };
        if item.type_() != ItemType::Line {
            return;
        }
        let start_bottom_layer = item.get_start_layer();
        let pad_layers = pad.layer_set;

        if !pad_layers.contains(start_bottom_layer) {
            let pad_layer = if pad_layers.contains(F_CU) { F_CU } else { B_CU };

            details.num_vias += 1;
            details.via_length += self.stackup_height(start_bottom_layer, pad_layer);

            if with_delay_detail {
                let ctx = TuningProfileGeometryContext { net_class: item.get_effective_net_class(), ..TuningProfileGeometryContext::default() };
                let delay = self.tuning_profile_parameters.get_via_propagation_delay(
                    &self.board,
                    start_bottom_layer,
                    pad_layer,
                    F_CU,
                    B_CU,
                    &ctx,
                );
                details.via_delay += delay;
            }
        }
    }

    pub fn stackup_height(&self, first_layer: PcbLayerId, second_layer: PcbLayerId) -> i32 {
        stackup_height(&self.board, first_layer, second_layer)
    }

    pub fn synchronize_tuning_profile_properties(&mut self, profiles: &[TuningProfile]) {
        self.tuning_profile_parameters.on_settings_changed(profiles);
    }

    pub fn calculate_length_for_delay(&self, desired_delay: i64, ctx: &TuningProfileGeometryContext<'_>) -> i64 {
        self.tuning_profile_parameters.get_track_length_for_propagation_delay(desired_delay, ctx)
    }

    pub fn can_calculate_length_for_delay(&self, ctx: &TuningProfileGeometryContext<'_>) -> bool {
        self.tuning_profile_parameters.can_calculate_length_for_delay(ctx)
    }

    pub fn calculate_propagation_delay_for_shape_line_chain(&self, shape: &ShapeLineChain, ctx: &TuningProfileGeometryContext<'_>) -> i64 {
        self.tuning_profile_parameters.calculate_propagation_delay_for_shape_line_chain(shape, ctx)
    }
}
