// Port of KiCad 10.0.8 pcbnew/router/pns_meander_placer.h and pns_meander_placer.cpp.

use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::pns_algo_base::AlgoCtx;
use super::pns_item::{ItemId, NetHandle, ARC_T, SEGMENT_T};
use super::pns_itemset::ItemSet;
use super::pns_line::Line;
use super::pns_meander::{MeanderSettings, MeanderType, MeanderedLine};
use super::pns_meander_placer_base::{
    amplitude_step, clearance, get_snapped_start_point, line_delay, line_length, pad_to_die, tune_line_length, FitLines, MeanderFit,
    spacing_step, TuningStatus,
};
use super::pns_node::{NodeId, World};
use super::pns_router::commit_routing;
use super::pns_sizes_settings::SizesSettings;
use super::pns_topology::Topology;

pub struct MeanderPlacer {
    pub(super) world: Option<NodeId>,
    pub(super) current_width: i32,
    pub(super) settings: MeanderSettings,
    pub(super) current_end: V2,
    pub(super) start_pad_p: Option<ItemId>,
    pub(super) end_pad_p: Option<ItemId>,
    pub(super) start_pad_n: Option<ItemId>,
    pub(super) end_pad_n: Option<ItemId>,
    pub(super) current_start: V2,
    pub(super) current_node: Option<NodeId>,
    pub(super) origin_line: Line,
    pub(super) current_trace: Line,
    pub(super) tuned_path: ItemSet,
    pub(super) final_shape: ShapeLineChain,
    pub(super) result: MeanderedLine,
    pub(super) initial_segment: Option<ItemId>,
    pub(super) pad_to_die_length: i32,
    pub(super) pad_to_die_delay: i64,
    pub(super) net_class: Option<String>,
    pub(super) last_length: i64,
    pub(super) last_delay: i64,
    pub(super) last_status: TuningStatus,
    pub(super) sizes: SizesSettings,
}

impl Default for MeanderPlacer {
    fn default() -> MeanderPlacer {
        MeanderPlacer::new()
    }
}

impl MeanderPlacer {
    pub fn new() -> MeanderPlacer {
        MeanderPlacer {
            world: None,
            current_width: 0,
            settings: MeanderSettings::default(),
            current_end: V2::ZERO,
            start_pad_p: None,
            end_pad_p: None,
            start_pad_n: None,
            end_pad_n: None,
            current_start: V2::ZERO,
            current_node: None,
            origin_line: Line::default(),
            current_trace: Line::default(),
            tuned_path: ItemSet::new(),
            final_shape: ShapeLineChain::new(),
            result: MeanderedLine::default(),
            initial_segment: None,
            pad_to_die_length: 0,
            pad_to_die_delay: 0,
            net_class: None,
            last_length: 0,
            last_delay: 0,
            last_status: TuningStatus::TooShort,
            sizes: SizesSettings::default(),
        }
    }

    pub fn meander_settings(&self) -> &MeanderSettings {
        &self.settings
    }

    pub fn update_settings(&mut self, settings: &MeanderSettings) {
        self.settings = settings.clone();
    }

    pub fn update_sizes(&mut self, sizes: &SizesSettings) {
        self.sizes = sizes.clone();
    }

    pub fn current_node(&self, _loops_removed: bool) -> Option<NodeId> {
        if self.current_node.is_none() {
            return self.world;
        }
        self.current_node
    }

    pub(super) fn begin(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, start_item: Option<ItemId>, failure: &str) -> Option<ItemId> {
        let Some(start) = start_item.filter(|id| ctx.world.item(*id).of_kind(SEGMENT_T | ARC_T)) else {
            ctx.set_failure_reason(failure);
            return None;
        };

        self.initial_segment = Some(start);
        self.current_node = None;
        self.current_start = get_snapped_start_point(ctx.world.item(start), p);

        let world = ctx.world.branch(World::ROOT);
        self.world = Some(world);
        self.origin_line = ctx.world.assemble_line(world, start);
        Some(start)
    }

    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, start_item: Option<ItemId>) -> bool {
        let Some(start) = self.begin(ctx, p, start_item, "Please select a track whose length you want to tune.") else {
            return false;
        };
        let world = self.node_world();
        let iface = ctx.world.iface().expect("meander placer needs a router interface");

        let topo = Topology::new(world, Some(iface));
        let mut start_pad = None;
        let mut end_pad = None;
        self.tuned_path =
            topo.assemble_tuning_path(ctx.world, iface, iface.tuning_board_items(), start, Some(&mut start_pad), Some(&mut end_pad));
        self.start_pad_n = start_pad;
        self.end_pad_n = end_pad;

        (self.pad_to_die_length, self.pad_to_die_delay) = pad_to_die(ctx.world, [self.start_pad_n, self.end_pad_n]);

        ctx.world.remove_line(world, &mut self.origin_line);
        self.current_width = self.origin_line.width();
        self.current_end = V2::ZERO;
        self.net_class = self.start_net_class(ctx.world, start);

        self.calculate_time_domain_targets(ctx.world);
        true
    }

    pub(super) fn start_net_class(&self, world: &World<'_>, start: ItemId) -> Option<String> {
        let iface = world.iface().expect("meander placer needs a router interface");
        world.item(start).base().source_item.and_then(|item| iface.get_effective_net_class(&item))
    }

    pub(super) fn node_world(&self) -> NodeId {
        self.world.expect("meander placer has no world")
    }

    pub fn orig_path_length(&self, world: &World<'_>) -> i64 {
        self.pad_to_die_length as i64
            + line_length(world, &self.tuned_path, self.start_pad_n, self.end_pad_n, self.settings.net_class.as_deref())
    }

    pub fn orig_path_delay(&self, world: &World<'_>) -> i64 {
        self.pad_to_die_delay
            + line_delay(world, &self.tuned_path, self.start_pad_n, self.end_pad_n, self.settings.net_class.as_deref())
    }

    fn calculate_time_domain_targets(&mut self, world: &World<'_>) {
        if !self.settings.is_time_domain {
            return;
        }
        let iface = world.iface().expect("meander placer needs a router interface");
        let layer = self.current_layer(world);
        let gap = self.sizes.diff_pair_gap;
        let net_class = self.net_class.as_deref();

        let (length, delay) = (self.orig_path_length(world), self.orig_path_delay(world));
        set_time_domain_target(&mut self.settings, length, delay, |difference| {
            iface.calculate_length_for_delay(difference, self.current_width, false, gap, layer, net_class)
        });
    }

    pub fn move_to(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, end_item: Option<ItemId>) -> bool {
        self.calculate_time_domain_targets(ctx.world);
        let target = self.settings.target_length;
        let orig = (self.orig_path_length(ctx.world), self.orig_path_delay(ctx.world));
        self.do_move(ctx, p, end_item, target.opt(), target.min(), target.max(), orig)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn do_move(
        &mut self,
        ctx: &mut AlgoCtx<'_, '_>,
        p: V2,
        _end_item: Option<ItemId>,
        target_length: i64,
        target_min: i64,
        target_max: i64,
        (line_len, line_delay): (i64, i64),
    ) -> bool {
        if self.current_start == p {
            return false;
        }

        if let Some(node) = self.current_node.take() {
            ctx.world.delete_node(node);
        }
        let current_node = ctx.world.branch(self.node_world());
        self.current_node = Some(current_node);

        let (pre, mut tuned, post) = self.origin_line.line.split3(self.current_start, p);

        let mut result = MeanderedLine::new(false);
        result.set_width(self.origin_line.width());
        result.set_baseline_offset(0);

        let world: &World<'_> = ctx.world;
        let iface = world.iface().expect("meander placer needs a router interface");
        let layer = self.current_layer(world);
        let gap = self.sizes.diff_pair_gap;
        let clearance = clearance(world, (&self.origin_line).into(), layer, self.current_width);

        let mut fit = MeanderFit {
            world,
            node: current_node,
            settings: &mut self.settings,
            clearance,
            lines: FitLines::Single(&self.origin_line),
        };

        let mut i = 0;
        while i < tuned.segment_count() {
            if tuned.is_arc_segment(i as usize) {
                let arc_index = tuned.arc_index(i as usize);
                result.add_arc(tuned.arc(arc_index as usize), &ShapeArc::default());
                i = tuned.next_shape(i);
                if i < 0 {
                    i = tuned.segment_count();
                }
                continue;
            }

            let s = tuned.csegment(i);
            let side = if fit.settings.initial_side as i32 == 0 { s.side(p) < 0 } else { (fit.settings.initial_side as i32) < 0 };

            result.add_corner(s.a, V2::ZERO);
            result.meander_segment(&mut fit, &s, side, 0);
            result.add_corner(s.b, V2::ZERO);
            i += 1;
        }

        self.last_length = line_len;
        self.last_delay = line_delay;
        self.last_status = TuningStatus::Tuned;

        if line_len > fit.settings.target_length.max() {
            self.last_status = TuningStatus::TooLong;
        } else {
            self.last_length = line_len - tuned.length();
            if fit.settings.is_time_domain {
                self.last_delay = line_delay
                    - iface.calculate_delay_for_shape_line_chain(&tuned, self.current_width, false, gap, layer, self.net_class.as_deref());
            }
            tune_line_length(&fit, &mut result, target_length - line_len);
        }

        for entry in &self.tuned_path.items {
            if let Some(l) = entry.get(world).as_line() {
                iface.display_path_line(&l.line, 1);
            }
        }

        if self.last_status != TuningStatus::TooLong {
            tuned.clear();
            for m in &result.meanders {
                if m.type_() != MeanderType::Empty {
                    tuned.append_chain(m.cline(0));
                }
            }

            self.last_length += tuned.length();
            if fit.settings.is_time_domain {
                self.last_delay +=
                    iface.calculate_delay_for_shape_line_chain(&tuned, self.current_width, false, gap, layer, self.net_class.as_deref());
            }

            self.last_status = if self.last_length > target_max {
                TuningStatus::TooLong
            } else if self.last_length < target_min {
                TuningStatus::TooShort
            } else {
                TuningStatus::Tuned
            };
        }

        self.final_shape = join_shapes(pre, tuned, post, fit.settings.keep_endpoints);
        self.result = result;
        true
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>, _p: V2, _end_item: Option<ItemId>, _force_finish: bool) -> bool {
        let Some(node) = self.current_node else { return false };
        self.current_trace = Line::from_base(&self.origin_line, self.final_shape.clone());
        ctx.world.add_line(node, &mut self.current_trace, false);
        self.commit_placement(ctx);
        true
    }

    pub fn abort_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        ctx.world.kill_children(self.node_world());
        true
    }

    pub fn has_placed_anything(&self) -> bool {
        self.current_trace.segment_count() > 0
    }

    pub fn commit_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        if let Some(node) = self.current_node.take() {
            if self.has_placed_anything() {
                commit_routing(ctx.world, node);
            }
        }
        true
    }

    pub fn traces(&mut self) -> ItemSet {
        self.current_trace = Line::from_base(&self.origin_line, self.final_shape.clone());
        let mut set = ItemSet::new();
        set.add_line(&self.current_trace);
        set
    }

    pub fn tuned_path(&self) -> &ItemSet {
        &self.tuned_path
    }

    pub fn current_start(&self) -> V2 {
        self.current_start
    }

    pub fn current_end(&self) -> V2 {
        self.current_end
    }

    pub fn current_nets(&self) -> Vec<NetHandle> {
        vec![self.origin_line.base.net]
    }

    pub fn spacing_step(&mut self, world: &World<'_>, sign: i32) {
        let clearance = clearance(world, (&self.origin_line).into(), self.current_layer(world), self.current_width);
        spacing_step(&mut self.settings, self.current_width, clearance, sign);
    }

    pub fn amplitude_step(&mut self, sign: i32) {
        amplitude_step(&mut self.settings, sign);
    }

    pub fn current_layer(&self, world: &World<'_>) -> i32 {
        world.item(self.initial_segment.expect("meander placer has no initial segment")).layers().start()
    }

    pub fn tuning_length_result(&self, world: &World<'_>) -> i64 {
        if self.last_length != 0 { self.last_length } else { self.orig_path_length(world) }
    }

    pub fn tuning_delay_result(&self, world: &World<'_>) -> i64 {
        if self.last_delay != 0 { self.last_delay } else { self.orig_path_delay(world) }
    }

    pub fn tuning_status(&self) -> TuningStatus {
        self.last_status
    }

}

pub(super) fn set_time_domain_target(settings: &mut MeanderSettings, cur_length: i64, cur_delay: i64, length_for: impl Fn(i64) -> i64) {
    let desired_delay = settings.target_length_delay;
    let delay_difference_opt = desired_delay.opt() - cur_delay;
    let length_diff_min = length_for(desired_delay.opt() - desired_delay.min());
    let length_diff_opt = length_for(delay_difference_opt.abs());
    let length_diff_max = length_for(desired_delay.max() - desired_delay.opt());
    let length_diff_opt = if delay_difference_opt > 0 { length_diff_opt } else { -length_diff_opt };
    settings.target_length.set_min(cur_length + length_diff_opt - length_diff_min);
    settings.target_length.set_opt(cur_length + length_diff_opt);
    settings.target_length.set_max(cur_length + length_diff_opt + length_diff_max);
}

pub(super) fn join_shapes(mut pre: ShapeLineChain, mut tuned: ShapeLineChain, mut post: ShapeLineChain, keep_endpoints: bool) -> ShapeLineChain {
    let mut shape = ShapeLineChain::new();
    if keep_endpoints {
        pre.simplify(0);
        tuned.simplify(0);
        post.simplify(0);
        shape.append_chain(&pre);
        shape.append_chain(&tuned);
        shape.append_chain(&post);
    } else {
        shape.append_chain(&pre);
        shape.append_chain(&tuned);
        shape.append_chain(&post);
        shape.simplify(0);
    }
    shape
}
