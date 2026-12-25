// Port of KiCad 10.0.8 pcbnew/router/pns_placement_algo.h.

use crate::geom::V2;

use super::pns_algo_base::AlgoCtx;
use super::pns_diff_pair_placer::DiffPairPlacer;
use super::pns_dp_meander_placer::DpMeanderPlacer;
use super::pns_item::{ItemId, NetHandle};
use super::pns_itemset::ItemSet;
use super::pns_line_placer::LinePlacer;
use super::pns_meander::MeanderSettings;
use super::pns_meander_placer::MeanderPlacer;
use super::pns_meander_placer_base::TuningStatus;
use super::pns_meander_skew_placer::MeanderSkewPlacer;
use super::pns_node::{NodeId, World};
use super::pns_sizes_settings::SizesSettings;
use super::ribbon::RibbonPlacer;

pub enum Placer {
    Line(LinePlacer),
    DiffPair(DiffPairPlacer),
    Meander(MeanderPlacer),
    MeanderSkew(MeanderSkewPlacer),
    DpMeander(DpMeanderPlacer),
    Ribbon(RibbonPlacer),
}

impl Placer {
    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, start_item: Option<ItemId>) -> bool {
        match self {
            Placer::Line(placer) => placer.start(ctx, p, start_item),
            Placer::DiffPair(placer) => placer.start(ctx, p, start_item),
            Placer::Meander(placer) => placer.start(ctx, p, start_item),
            Placer::MeanderSkew(placer) => placer.start(ctx, p, start_item),
            Placer::DpMeander(placer) => placer.start(ctx, p, start_item),
            Placer::Ribbon(placer) => placer.start(ctx),
        }
    }

    pub fn move_to(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, end_item: Option<ItemId>) -> bool {
        match self {
            Placer::Line(placer) => placer.move_to(ctx, p, end_item),
            Placer::DiffPair(placer) => placer.move_to(ctx, p, end_item),
            Placer::Meander(placer) => placer.move_to(ctx, p, end_item),
            Placer::MeanderSkew(placer) => placer.move_to(ctx, p, end_item),
            Placer::DpMeander(placer) => placer.move_to(ctx, p, end_item),
            Placer::Ribbon(placer) => placer.move_to(ctx, p),
        }
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, end_item: Option<ItemId>, force_finish: bool) -> bool {
        match self {
            Placer::Line(placer) => placer.fix_route(ctx, p, end_item, force_finish),
            Placer::DiffPair(placer) => placer.fix_route(ctx, p, end_item, force_finish),
            Placer::Meander(placer) => placer.fix_route(ctx, p, end_item, force_finish),
            Placer::MeanderSkew(placer) => placer.base.fix_route(ctx, p, end_item, force_finish),
            Placer::DpMeander(placer) => placer.fix_route(ctx, p, end_item, force_finish),
            Placer::Ribbon(placer) => placer.fix_route(ctx),
        }
    }

    pub fn unfix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> Option<V2> {
        match self {
            Placer::Line(placer) => placer.unfix_route(ctx),
            Placer::Ribbon(placer) => placer.unfix_route(ctx),
            _ => None,
        }
    }

    pub fn commit_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        match self {
            Placer::Line(placer) => placer.commit_placement(ctx),
            Placer::DiffPair(placer) => placer.commit_placement(ctx),
            Placer::Meander(placer) => placer.commit_placement(ctx),
            Placer::MeanderSkew(placer) => placer.base.commit_placement(ctx),
            Placer::DpMeander(placer) => placer.commit_placement(ctx),
            Placer::Ribbon(placer) => placer.commit_placement(ctx),
        }
    }

    pub fn abort_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        match self {
            Placer::Line(placer) => placer.abort_placement(ctx),
            Placer::DiffPair(placer) => placer.abort_placement(ctx),
            Placer::Meander(placer) => placer.abort_placement(ctx),
            Placer::MeanderSkew(placer) => placer.base.abort_placement(ctx),
            Placer::DpMeander(placer) => placer.abort_placement(ctx),
            Placer::Ribbon(placer) => placer.abort_placement(ctx),
        }
    }

    pub fn has_placed_anything(&self) -> bool {
        match self {
            Placer::Line(placer) => placer.has_placed_anything(),
            Placer::DiffPair(placer) => placer.has_placed_anything(),
            Placer::Meander(placer) => placer.has_placed_anything(),
            Placer::MeanderSkew(placer) => placer.base.has_placed_anything(),
            Placer::DpMeander(placer) => placer.has_placed_anything(),
            Placer::Ribbon(placer) => placer.has_placed_anything(),
        }
    }

    pub fn toggle_via(&mut self, ctx: &mut AlgoCtx<'_, '_>, enabled: bool) -> bool {
        match self {
            Placer::Line(placer) => placer.toggle_via(enabled),
            Placer::DiffPair(placer) => placer.toggle_via(ctx, enabled),
            Placer::Ribbon(placer) => placer.toggle_via(enabled),
            _ => false,
        }
    }

    pub fn is_placing_via(&self) -> bool {
        match self {
            Placer::Line(placer) => placer.is_placing_via(),
            Placer::DiffPair(placer) => placer.is_placing_via(),
            Placer::Ribbon(placer) => placer.is_placing_via(),
            _ => false,
        }
    }

    pub fn set_layer(&mut self, ctx: &mut AlgoCtx<'_, '_>, layer: i32) -> bool {
        match self {
            Placer::Line(placer) => placer.set_layer(ctx, layer),
            Placer::DiffPair(placer) => placer.set_layer(ctx, layer),
            Placer::Ribbon(placer) => placer.set_layer(layer),
            _ => false,
        }
    }

    pub fn traces(&mut self) -> ItemSet {
        match self {
            Placer::Line(placer) => placer.traces(),
            Placer::DiffPair(placer) => placer.traces(),
            Placer::Meander(placer) => placer.traces(),
            Placer::MeanderSkew(placer) => placer.base.traces(),
            Placer::DpMeander(placer) => placer.traces(),
            Placer::Ribbon(placer) => placer.traces(),
        }
    }

    pub fn current_start(&self) -> V2 {
        match self {
            Placer::Line(placer) => placer.current_start(),
            Placer::DiffPair(placer) => placer.current_start(),
            Placer::Meander(placer) => placer.current_start(),
            Placer::MeanderSkew(placer) => placer.base.current_start(),
            Placer::DpMeander(placer) => placer.current_start(),
            Placer::Ribbon(placer) => placer.current_start(),
        }
    }

    pub fn current_end(&self) -> V2 {
        match self {
            Placer::Line(placer) => placer.current_end(),
            Placer::DiffPair(placer) => placer.current_end(),
            Placer::Meander(placer) => placer.current_end(),
            Placer::MeanderSkew(placer) => placer.base.current_end(),
            Placer::DpMeander(placer) => placer.current_end(),
            Placer::Ribbon(placer) => placer.current_end(),
        }
    }

    pub fn current_nets(&self) -> Vec<NetHandle> {
        match self {
            Placer::Line(placer) => placer.current_nets(),
            Placer::DiffPair(placer) => placer.current_nets(),
            Placer::Meander(placer) => placer.current_nets(),
            Placer::MeanderSkew(placer) => placer.base.current_nets(),
            Placer::DpMeander(placer) => placer.current_nets(),
            Placer::Ribbon(placer) => placer.current_nets(),
        }
    }

    pub fn current_layer(&self, world: &World<'_>) -> i32 {
        match self {
            Placer::Line(placer) => placer.current_layer(),
            Placer::DiffPair(placer) => placer.current_layer(),
            Placer::Meander(placer) => placer.current_layer(world),
            Placer::MeanderSkew(placer) => placer.base.current_layer(world),
            Placer::DpMeander(placer) => placer.current_layer(world),
            Placer::Ribbon(placer) => placer.current_layer(),
        }
    }

    pub fn current_node(&self, loops_removed: bool) -> Option<NodeId> {
        match self {
            Placer::Line(placer) => placer.current_node(loops_removed),
            Placer::DiffPair(placer) => placer.current_node(loops_removed),
            Placer::Meander(placer) => placer.current_node(loops_removed),
            Placer::MeanderSkew(placer) => placer.base.current_node(loops_removed),
            Placer::DpMeander(placer) => placer.current_node(loops_removed),
            Placer::Ribbon(placer) => Some(placer.current_node()),
        }
    }

    pub fn flip_posture(&mut self, ctx: &mut AlgoCtx<'_, '_>) {
        match self {
            Placer::Line(placer) => placer.flip_posture(),
            Placer::DiffPair(placer) => placer.flip_posture(ctx),
            Placer::Ribbon(placer) => placer.flip_posture(),
            _ => {}
        }
    }

    pub fn update_sizes(&mut self, world: &World<'_>, sizes: &SizesSettings) {
        match self {
            Placer::Line(placer) => placer.update_sizes(world, sizes),
            Placer::DiffPair(placer) => placer.update_sizes(sizes),
            Placer::Meander(placer) => placer.update_sizes(sizes),
            Placer::MeanderSkew(placer) => placer.base.update_sizes(sizes),
            Placer::DpMeander(placer) => placer.update_sizes(sizes),
            Placer::Ribbon(placer) => placer.update_sizes(sizes),
        }
    }

    pub fn set_ortho_mode(&mut self, ctx: &mut AlgoCtx<'_, '_>, ortho_mode: bool) {
        match self {
            Placer::Line(placer) => placer.set_ortho_mode(ortho_mode),
            Placer::DiffPair(placer) => placer.set_ortho_mode(ctx, ortho_mode),
            _ => {}
        }
    }

    pub fn get_modified_nets(&self, nets: &mut Vec<NetHandle>) {
        match self {
            Placer::Line(placer) => placer.get_modified_nets(nets),
            Placer::DiffPair(placer) => placer.get_modified_nets(nets),
            _ => {}
        }
    }

    pub fn meander_settings(&self) -> Option<&MeanderSettings> {
        match self {
            Placer::Meander(placer) => Some(placer.meander_settings()),
            Placer::MeanderSkew(placer) => Some(placer.base.meander_settings()),
            Placer::DpMeander(placer) => Some(placer.meander_settings()),
            _ => None,
        }
    }

    pub fn spacing_step(&mut self, world: &World<'_>, sign: i32) {
        match self {
            Placer::Meander(placer) => placer.spacing_step(world, sign),
            Placer::MeanderSkew(placer) => placer.base.spacing_step(world, sign),
            Placer::DpMeander(placer) => placer.spacing_step(world, sign),
            _ => {}
        }
    }

    pub fn amplitude_step(&mut self, sign: i32) {
        match self {
            Placer::Meander(placer) => placer.amplitude_step(sign),
            Placer::MeanderSkew(placer) => placer.base.amplitude_step(sign),
            Placer::DpMeander(placer) => placer.amplitude_step(sign),
            _ => {}
        }
    }

    pub fn update_settings(&mut self, settings: &MeanderSettings) {
        match self {
            Placer::Meander(placer) => placer.update_settings(settings),
            Placer::MeanderSkew(placer) => placer.base.update_settings(settings),
            Placer::DpMeander(placer) => placer.update_settings(settings),
            _ => {}
        }
    }

    pub fn tuned_path(&self) -> Option<ItemSet> {
        match self {
            Placer::Meander(placer) => Some(placer.tuned_path().clone()),
            Placer::MeanderSkew(placer) => Some(placer.base.tuned_path().clone()),
            Placer::DpMeander(placer) => Some(placer.tuned_path()),
            _ => None,
        }
    }

    pub fn tuning_length_result(&self, world: &World<'_>) -> Option<i64> {
        match self {
            Placer::Meander(placer) => Some(placer.tuning_length_result(world)),
            Placer::MeanderSkew(placer) => Some(placer.tuning_length_result()),
            Placer::DpMeander(placer) => Some(placer.tuning_length_result(world)),
            _ => None,
        }
    }

    pub fn tuning_delay_result(&self, world: &World<'_>) -> Option<i64> {
        match self {
            Placer::Meander(placer) => Some(placer.tuning_delay_result(world)),
            Placer::MeanderSkew(placer) => Some(placer.tuning_delay_result()),
            Placer::DpMeander(placer) => Some(placer.tuning_delay_result(world)),
            _ => None,
        }
    }

    pub fn tuning_status(&self) -> Option<TuningStatus> {
        match self {
            Placer::Meander(placer) => Some(placer.tuning_status()),
            Placer::MeanderSkew(placer) => Some(placer.base.tuning_status()),
            Placer::DpMeander(placer) => Some(placer.tuning_status()),
            _ => None,
        }
    }
}
