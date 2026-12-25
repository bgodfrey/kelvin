// Port of KiCad 10.0.8 pcbnew/router/pns_dp_meander_placer.h and pns_dp_meander_placer.cpp.

use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::pns_algo_base::AlgoCtx;
use super::pns_diff_pair::{CoupledSegments, CoupledSegmentsVec, DiffPair};
use super::pns_item::{ItemId, NetHandle, ARC_T, SEGMENT_T};
use super::pns_itemset::ItemSet;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_meander::{MeanderSettings, MeanderType, MeanderedLine};
use super::pns_meander_placer::{join_shapes, set_time_domain_target};
use super::pns_meander_placer_base::{
    amplitude_step, clearance, get_snapped_start_point, line_delay, line_length, pad_to_die, tune_line_length, FitLines, MeanderFit,
    spacing_step, TuningStatus,
};
use super::pns_node::{NodeId, World};
use super::pns_router::commit_routing;
use super::pns_sizes_settings::SizesSettings;
use super::pns_topology::Topology;

pub struct DpMeanderPlacer {
    world: Option<NodeId>,
    current_width: i32,
    settings: MeanderSettings,
    current_end: V2,
    start_pad_p: Option<ItemId>,
    end_pad_p: Option<ItemId>,
    start_pad_n: Option<ItemId>,
    end_pad_n: Option<ItemId>,
    current_start: V2,
    current_node: Option<NodeId>,
    origin_pair: DiffPair,
    current_trace_p: Line,
    current_trace_n: Line,
    tuned_path_p: ItemSet,
    tuned_path_n: ItemSet,
    final_shape_p: ShapeLineChain,
    final_shape_n: ShapeLineChain,
    result: MeanderedLine,
    initial_segment: Option<ItemId>,
    last_length: i64,
    last_delay: i64,
    pad_to_die_length_p: i32,
    pad_to_die_length_n: i32,
    pad_to_die_delay_p: i64,
    pad_to_die_delay_n: i64,
    last_status: TuningStatus,
    net_class: Option<String>,
    sizes: SizesSettings,
}

impl Default for DpMeanderPlacer {
    fn default() -> DpMeanderPlacer {
        DpMeanderPlacer::new()
    }
}

struct ChainItem {
    arc: Option<ShapeArc>,
    start_pt: V2,
}

fn get_item(chain: &ShapeLineChain, index: i32) -> ChainItem {
    if chain.is_arc_segment(index as usize) {
        let arc = chain.arc(chain.arc_index(index as usize) as usize).clone();
        let start_pt = arc.p0();
        return ChainItem { arc: Some(arc), start_pt };
    }
    let index = if index < 0 { index + chain.segment_count() } else { index };
    ChainItem { arc: None, start_pt: chain.cpoint(index) }
}

fn check_index(ok: &mut bool, cur_index: i32, last_index: i32) -> bool {
    *ok = cur_index <= last_index && cur_index != -1;
    *ok
}

struct CornerWalk<'c> {
    tuned_p: &'c ShapeLineChain,
    tuned_n: &'c ShapeLineChain,
    cur_index_p: i32,
    cur_index_n: i32,
}

impl CornerWalk<'_> {
    fn add_corners_until_index(&mut self, result: &mut MeanderedLine, last_index_p: i32, last_index_n: i32) {
        loop {
            let mut p_ok = false;
            let mut n_ok = false;
            check_index(&mut p_ok, self.cur_index_p, last_index_p);
            check_index(&mut n_ok, self.cur_index_n, last_index_n);

            if !p_ok && !n_ok {
                break;
            }

            let mut p_item = get_item(self.tuned_p, self.cur_index_p);
            let mut n_item = get_item(self.tuned_n, self.cur_index_n);

            match (&p_item.arc, &n_item.arc) {
                (None, None) => result.add_corner(p_item.start_pt, n_item.start_pt),
                (Some(p_arc), Some(n_arc)) => result.add_arc(p_arc, n_arc),
                (Some(_), None) => {
                    result.add_corner(p_item.start_pt, n_item.start_pt);
                    while check_index(&mut n_ok, self.cur_index_n, last_index_n) {
                        self.cur_index_n = self.tuned_n.next_shape(self.cur_index_n);
                        n_item = get_item(self.tuned_n, self.cur_index_n);
                        if let Some(n_arc) = &n_item.arc {
                            result.add_arc(p_item.arc.as_ref().expect("p item is an arc"), n_arc);
                            break;
                        }
                        result.add_corner(p_item.start_pt, n_item.start_pt);
                    }
                }
                (None, Some(_)) => {
                    result.add_corner(p_item.start_pt, n_item.start_pt);
                    while check_index(&mut p_ok, self.cur_index_p, last_index_p) {
                        self.cur_index_p = self.tuned_p.next_shape(self.cur_index_p);
                        p_item = get_item(self.tuned_p, self.cur_index_p);
                        if let Some(p_arc) = &p_item.arc {
                            result.add_arc(p_arc, n_item.arc.as_ref().expect("n item is an arc"));
                            break;
                        }
                        result.add_corner(p_item.start_pt, n_item.start_pt);
                    }
                }
            }

            if p_ok {
                self.cur_index_p = self.tuned_p.next_shape(self.cur_index_p);
            }
            if n_ok {
                self.cur_index_n = self.tuned_n.next_shape(self.cur_index_n);
            }
        }
    }
}

fn baseline_segment(coupled_segs: &CoupledSegments) -> Seg {
    let a = (coupled_segs.coupled_p.a + coupled_segs.coupled_n.a) / 2.0;
    let b = (coupled_segs.coupled_p.b + coupled_segs.coupled_n.b) / 2.0;
    Seg::new(a, b)
}

struct DelayCtx<'n> {
    width: i32,
    gap: i32,
    layer: i32,
    net_class: Option<&'n str>,
}

fn pair_delay(world: &World<'_>, dc: &DelayCtx<'_>, tuned_p: &ShapeLineChain, tuned_n: &ShapeLineChain) -> i64 {
    let iface = world.iface().expect("dp meander placer needs a router interface");
    let tuned_p_delay = iface.calculate_delay_for_shape_line_chain(tuned_p, dc.width, true, dc.gap, dc.layer, dc.net_class);
    let tuned_n_delay = iface.calculate_delay_for_shape_line_chain(tuned_n, dc.width, true, dc.gap, dc.layer, dc.net_class);
    tuned_p_delay.max(tuned_n_delay)
}

fn pair_orientation(pair: &CoupledSegments) -> bool {
    let midp = (pair.coupled_p.a + pair.coupled_n.a) / 2.0;
    pair.coupled_p.side(midp) > 0
}

impl DpMeanderPlacer {
    pub fn new() -> DpMeanderPlacer {
        DpMeanderPlacer {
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
            origin_pair: DiffPair::default(),
            current_trace_p: Line::default(),
            current_trace_n: Line::default(),
            tuned_path_p: ItemSet::new(),
            tuned_path_n: ItemSet::new(),
            final_shape_p: ShapeLineChain::new(),
            final_shape_n: ShapeLineChain::new(),
            result: MeanderedLine::default(),
            initial_segment: None,
            last_length: 0,
            last_delay: 0,
            pad_to_die_length_p: 0,
            pad_to_die_length_n: 0,
            pad_to_die_delay_p: 0,
            pad_to_die_delay_n: 0,
            last_status: TuningStatus::TooShort,
            net_class: None,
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

    pub fn trace(&self) -> &Line {
        &self.current_trace_p
    }

    pub fn get_origin_pair(&self) -> &DiffPair {
        &self.origin_pair
    }

    pub fn current_node(&self, _loops_removed: bool) -> Option<NodeId> {
        if self.current_node.is_none() {
            return self.world;
        }
        self.current_node
    }

    fn node_world(&self) -> NodeId {
        self.world.expect("dp meander placer has no world")
    }

    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, start_item: Option<ItemId>) -> bool {
        let Some(start) = start_item.filter(|id| ctx.world.item(*id).of_kind(SEGMENT_T | ARC_T))
        else {
            ctx.set_failure_reason("Please select a track whose length you want to tune.");
            return false;
        };

        self.initial_segment = Some(start);
        self.current_node = None;
        self.current_start = get_snapped_start_point(ctx.world.item(start), p);

        let world = ctx.world.branch(World::ROOT);
        self.world = Some(world);
        let iface = ctx.world.iface().expect("dp meander placer needs a router interface");
        let topo = Topology::new(world, Some(iface));

        if !topo.assemble_diff_pair(ctx.world, start, &mut self.origin_pair) {
            ctx.set_failure_reason(
                "Unable to find complementary differential pair net for length tuning. Make sure the names of the nets \
                 belonging to a differential pair end with either _N/_P or +/-.",
            );
            return false;
        }

        if self.origin_pair.gap() < 0 {
            self.origin_pair.set_gap(self.sizes.diff_pair_gap);
        }

        if self.origin_pair.pline().segment_count() == 0 || self.origin_pair.nline().segment_count() == 0 {
            return false;
        }

        let items = iface.tuning_board_items();
        let first_p = self.origin_pair.pline().get_link(0);
        let (mut start_pad, mut end_pad) = (None, None);
        self.tuned_path_p = topo.assemble_tuning_path(ctx.world, iface, items, first_p, Some(&mut start_pad), Some(&mut end_pad));
        (self.start_pad_p, self.end_pad_p) = (start_pad, end_pad);
        (self.pad_to_die_length_p, self.pad_to_die_delay_p) = pad_to_die(ctx.world, [start_pad, end_pad]);

        let first_n = self.origin_pair.nline().get_link(0);
        let (mut start_pad, mut end_pad) = (None, None);
        self.tuned_path_n = topo.assemble_tuning_path(ctx.world, iface, items, first_n, Some(&mut start_pad), Some(&mut end_pad));
        (self.start_pad_n, self.end_pad_n) = (start_pad, end_pad);
        (self.pad_to_die_length_n, self.pad_to_die_delay_n) = pad_to_die(ctx.world, [start_pad, end_pad]);

        ctx.world.remove_line(world, self.origin_pair.pline());
        ctx.world.remove_line(world, self.origin_pair.nline());

        self.current_width = self.origin_pair.width();

        self.net_class =
            ctx.world.item(start).base().source_item.and_then(|item| iface.get_effective_net_class(&item));

        self.calculate_time_domain_targets(ctx.world);
        true
    }

    pub fn orig_path_length(&self, world: &World<'_>) -> i64 {
        let net_class = self.settings.net_class.as_deref();
        let total_p =
            self.pad_to_die_length_p as i64 + line_length(world, &self.tuned_path_p, self.start_pad_p, self.end_pad_p, net_class);
        let total_n =
            self.pad_to_die_length_n as i64 + line_length(world, &self.tuned_path_n, self.start_pad_n, self.end_pad_n, net_class);
        total_p.max(total_n)
    }

    pub fn orig_path_delay(&self, world: &World<'_>) -> i64 {
        let net_class = self.settings.net_class.as_deref();
        let total_p = self.pad_to_die_delay_p + line_delay(world, &self.tuned_path_p, self.start_pad_p, self.end_pad_p, net_class);
        let total_n = self.pad_to_die_delay_p + line_delay(world, &self.tuned_path_n, self.start_pad_n, self.end_pad_n, net_class);
        total_p.max(total_n)
    }

    fn update_status(&mut self) {
        self.last_status = if self.last_length > self.settings.target_length.max() {
            TuningStatus::TooLong
        } else if self.last_length < self.settings.target_length.min() {
            TuningStatus::TooShort
        } else {
            TuningStatus::Tuned
        };
    }

    pub fn move_to(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, _end_item: Option<ItemId>) -> bool {
        self.calculate_time_domain_targets(ctx.world);

        if self.current_start == p {
            return false;
        }

        let mut coupled_segments = CoupledSegmentsVec::new();

        if let Some(node) = self.current_node.take() {
            ctx.world.delete_node(node);
        }
        let current_node = ctx.world.branch(self.node_world());
        self.current_node = Some(current_node);

        let (pre_p, mut tuned_p, post_p) = self.origin_pair.cp().split3(self.current_start, p);
        let (pre_n, mut tuned_n, post_n) = self.origin_pair.cn().split3(self.current_start, p);

        tuned_p.simplify(0);
        tuned_n.simplify(0);

        if tuned_p.point_count() == 0 || tuned_n.point_count() == 0 {
            self.final_shape_p = self.origin_pair.cp().clone();
            self.final_shape_n = self.origin_pair.cn().clone();
            self.last_length = self.orig_path_length(ctx.world);
            self.last_status = TuningStatus::TooShort;
            return false;
        }

        let mut tuned = DiffPair::default();
        tuned.assign(&self.origin_pair);
        tuned.set_shape(tuned_p.clone(), tuned_n.clone(), false);
        tuned.coupled_segment_pairs(&mut coupled_segments);

        if coupled_segments.is_empty() {
            self.final_shape_p = self.origin_pair.cp().clone();
            self.final_shape_n = self.origin_pair.cn().clone();
            self.last_length = self.orig_path_length(ctx.world);
            self.update_status();
            return false;
        }

        let mut result = MeanderedLine::new(true);
        result.set_width(tuned.width());

        let mut offset = (tuned.gap() + tuned.width()) / 2;
        if pair_orientation(&coupled_segments[0]) {
            offset *= -1;
        }
        result.set_baseline_offset(offset);

        let world: &World<'_> = ctx.world;
        let iface = world.iface().expect("dp meander placer needs a router interface");
        for path in [&self.tuned_path_p, &self.tuned_path_n] {
            for entry in &path.items {
                if let Some(l) = entry.get(world).as_line() {
                    iface.display_path_line(&l.line, 1);
                }
            }
        }

        let dp_len = self.orig_path_length(world);
        let dp_delay = self.orig_path_delay(world);
        let layer = self.current_layer(world);
        let origin_p = self.origin_pair.pline().clone();
        let origin_n = self.origin_pair.nline().clone();
        let clearance = clearance(world, (&origin_p).into(), layer, self.current_width);
        let net_class = self.net_class.clone();
        let dc = DelayCtx { width: self.origin_pair.width(), gap: self.origin_pair.gap(), layer, net_class: net_class.as_deref() };

        let mut fit = MeanderFit {
            world,
            node: current_node,
            settings: &mut self.settings,
            clearance,
            lines: FitLines::Pair(&origin_p, &origin_n),
        };

        let mut walk = CornerWalk { tuned_p: &tuned_p, tuned_n: &tuned_n, cur_index_p: 0, cur_index_n: 0 };

        for sp in &coupled_segments {
            let base = baseline_segment(sp);
            let side =
                if fit.settings.initial_side as i32 == 0 { base.side(p) < 0 } else { (fit.settings.initial_side as i32) < 0 };

            walk.add_corners_until_index(&mut result, sp.index_p, sp.index_n);
            result.meander_segment(&mut fit, &base, side, 0);
        }

        walk.add_corners_until_index(&mut result, tuned_p.point_count() - 1, tuned_n.point_count() - 1);
        result.add_corner(tuned_p.clast_point(), tuned_n.clast_point());

        let (last_status, last_length, last_delay) = if dp_len > fit.settings.target_length.max() {
            (TuningStatus::TooLong, dp_len, dp_delay)
        } else {
            let last_length = dp_len - tuned_p.length().max(tuned_n.length());
            let mut last_delay = self.last_delay;
            if fit.settings.is_time_domain {
                last_delay = dp_delay - pair_delay(world, &dc, &tuned_p, &tuned_n);
            }
            let target_opt = fit.settings.target_length.opt();
            tune_line_length(&fit, &mut result, target_opt - dp_len);
            (TuningStatus::Tuned, last_length, last_delay)
        };

        self.last_status = last_status;
        self.last_length = last_length;
        self.last_delay = last_delay;

        if self.last_status != TuningStatus::TooLong {
            tuned_p.clear();
            tuned_n.clear();

            for m in &result.meanders {
                if m.type_() != MeanderType::Empty {
                    tuned_p.append_chain(m.cline(0));
                    tuned_n.append_chain(m.cline(1));
                }
            }

            self.last_length += tuned_p.length().max(tuned_n.length());

            if self.settings.is_time_domain {
                self.last_delay += pair_delay(world, &dc, &tuned_p, &tuned_n);
            }

            self.update_status();
        }

        let keep_endpoints = self.settings.keep_endpoints;
        self.final_shape_p = join_shapes(pre_p, tuned_p, post_p, keep_endpoints);
        self.final_shape_n = join_shapes(pre_n, tuned_n, post_n, keep_endpoints);
        self.result = result;
        true
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>, _p: V2, _end_item: Option<ItemId>, _force_finish: bool) -> bool {
        let mut l_p = Line::from_base(self.origin_pair.pline(), self.final_shape_p.clone());
        let mut l_n = Line::from_base(self.origin_pair.nline(), self.final_shape_n.clone());
        let Some(node) = self.current_node else { return false };
        ctx.world.add_line(node, &mut l_p, false);
        ctx.world.add_line(node, &mut l_n, false);
        self.commit_placement(ctx);
        true
    }

    pub fn abort_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        ctx.world.kill_children(self.node_world());
        true
    }

    pub fn has_placed_anything(&self) -> bool {
        self.origin_pair.cp().segment_count() > 0 || self.origin_pair.cn().segment_count() > 0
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
        self.current_trace_p = Line::from_base(self.origin_pair.pline(), self.final_shape_p.clone());
        self.current_trace_n = Line::from_base(self.origin_pair.nline(), self.final_shape_n.clone());
        let mut traces = ItemSet::new();
        traces.add_line(&self.current_trace_p);
        traces.add_line(&self.current_trace_n);
        traces
    }

    pub fn tuned_path(&self) -> ItemSet {
        let mut lines = ItemSet::new();
        lines.items.extend(self.tuned_path_n.items.iter().cloned());
        lines.items.extend(self.tuned_path_p.items.iter().cloned());
        lines
    }

    pub fn current_start(&self) -> V2 {
        self.current_start
    }

    pub fn current_end(&self) -> V2 {
        self.current_end
    }

    pub fn spacing_step(&mut self, world: &World<'_>, sign: i32) {
        let origin_p = self.origin_pair.pline().clone();
        let clearance = clearance(world, (&origin_p).into(), self.current_layer(world), self.current_width);
        spacing_step(&mut self.settings, self.current_width, clearance, sign);
    }

    pub fn amplitude_step(&mut self, sign: i32) {
        amplitude_step(&mut self.settings, sign);
    }

    pub fn current_layer(&self, world: &World<'_>) -> i32 {
        world.item(self.initial_segment.expect("dp meander placer has no initial segment")).layers().start()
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

    pub fn current_nets(&self) -> Vec<NetHandle> {
        vec![self.origin_pair.net_p(), self.origin_pair.net_n()]
    }

    fn calculate_time_domain_targets(&mut self, world: &World<'_>) {
        if !self.settings.is_time_domain {
            return;
        }
        let iface = world.iface().expect("dp meander placer needs a router interface");
        let layer = self.current_layer(world);
        let width = self.origin_pair.width();
        let gap = self.origin_pair.gap();
        let net_class = self.net_class.as_deref();

        let (length, delay) = (self.orig_path_length(world), self.orig_path_delay(world));
        set_time_domain_target(&mut self.settings, length, delay, |difference| {
            iface.calculate_length_for_delay(difference, width, true, gap, layer, net_class)
        });
    }
}
