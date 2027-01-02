// Port of KiCad 10.0.8 pcbnew/generators/pcb_tuning_pattern.cpp (snapToNearestTrack, baselineValid, EditStart,
// pickSegment, getPNSLine, resetToBaseline, Update, EditFinish, removeToBaseline, Remove, recoverBaseline,
// MakeEditPoints, UpdateFromEditPoints, getOutline and GetPNSMode), for a generator whose tuning is not in the time
// domain on a layer whose net class has a delay model, on the router of pcbnew/tools/generator_tool_pns_proxy.cpp.

use std::collections::BTreeSet;

use crate::core::design::RulesText;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::seg::Seg;
use crate::geom::shape::{Shape, ARC_LOW_DEF};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{MinOptMax, MinOptMaxValue};
use crate::pcb::board::Board;
use crate::pcb::generator::{self, Generator, TuningMode, TuningPattern};
use crate::pcb::layer::PcbLayerId;
use crate::pcb::polyline::{LineChain, ShapeArc as FileArc};
use crate::pcb::shape_geom::geom_chain;
use crate::pcb::track::BoardTrack;
use crate::pcb::units::ki_round;
use crate::project::project_file::ProjectFile;

use super::pns_item::{ItemId, ItemRef, NetHandle, ARC_T, SEGMENT_T};
use super::pns_kicad_iface::{net_code, net_handle, KicadIface};
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_meander::{MeanderSettings, MeanderSide, MeanderStyle};
use super::pns_meander_placer_base::TuningStatus;
use super::pns_node::{CollisionSearchOptions, Constraint, ConstraintType, World};
use super::pns_placement_algo::Placer;
use super::pns_router::{Router, RouterIface, RouterMode};
use super::pns_segment::Segment;
use super::pns_solid::Solid;
use super::pns_tool_base::ToolBase;

mod create;

pub use create::defaults_json;

pub use create::{place, PlaceOptions};

#[derive(Clone, Debug, PartialEq)]
pub enum PatternChange {
    Remove(Kiid),
    Add { item: BoardTrack, member: bool },
}

pub struct Regenerated {
    pub generator: Generator,
    pub changes: Vec<PatternChange>,
    pub delay: Option<i64>,
}

struct PcbTuningPattern {
    layer: PcbLayerId,
    origin: V2,
    end: V2,
    settings: MeanderSettings,
    tuning_mode: TuningMode,
    track_width: i32,
    diff_pair_gap: i32,
    base_line: Option<ShapeLineChain>,
    base_line_coupled: Option<ShapeLineChain>,
    assembled_line_width: i32,
    tuning_length: i64,
    tuning_delay: Option<i64>,
    tuning_status: generator::TuningStatus,
    last_net_name: String,
    update_side_from_end: bool,
}

fn router_range<T: MinOptMaxValue>(range: generator::MinOptMax<T>) -> MinOptMax<T> {
    let mut value = MinOptMax::default();
    value.set_min(range.min);
    value.set_opt(range.opt);
    value.set_max(range.max);
    value
}

fn file_range<T: MinOptMaxValue>(range: &MinOptMax<T>) -> generator::MinOptMax<T> {
    generator::MinOptMax { min: range.min(), opt: range.opt(), max: range.max() }
}

fn file_chain(chain: &ShapeLineChain) -> LineChain {
    LineChain {
        points: chain.cpoints().to_vec(),
        shapes: chain.cshapes().clone(),
        arcs: chain.carcs().iter().map(|arc| FileArc::new(arc.p0(), arc.arc_mid(), arc.p1())).collect(),
        closed: chain.is_closed(),
    }
}

fn meander_settings(pattern: &TuningPattern) -> MeanderSettings {
    MeanderSettings {
        min_amplitude: pattern.min_amplitude,
        max_amplitude: pattern.max_amplitude,
        spacing: pattern.spacing,
        target_length: router_range(pattern.target_length),
        target_length_delay: router_range(pattern.target_delay),
        target_skew: router_range(pattern.target_skew),
        target_skew_delay: router_range(pattern.target_skew_delay),
        override_custom_rules: pattern.override_custom_rules,
        corner_style: if pattern.rounded { MeanderStyle::Round } else { MeanderStyle::Chamfer },
        corner_radius_percentage: pattern.corner_radius_percent,
        single_sided: pattern.single_sided,
        initial_side: match pattern.initial_side {
            generator::MeanderSide::Left => MeanderSide::Left,
            generator::MeanderSide::Default => MeanderSide::Default,
            generator::MeanderSide::Right => MeanderSide::Right,
        },
        is_time_domain: pattern.is_time_domain,
        ..MeanderSettings::default()
    }
}

fn file_status(status: TuningStatus) -> generator::TuningStatus {
    match status {
        TuningStatus::TooShort => generator::TuningStatus::TooShort,
        TuningStatus::TooLong => generator::TuningStatus::TooLong,
        TuningStatus::Tuned => generator::TuningStatus::Tuned,
    }
}

fn track_ends(track: &BoardTrack) -> (V2, V2) {
    match track {
        BoardTrack::Track(track) => (track.start, track.end),
        BoardTrack::Via(via) => (via.pos, via.pos),
    }
}

fn track_net(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(track) => track.net,
        BoardTrack::Via(via) => via.net,
    }
}

fn snap_to_nearest_track(p: V2, board: &Board, net: Option<i32>) -> (V2, Option<&BoardTrack>) {
    let mut min_dist_sq = i64::MAX;
    let mut closest_pt = p;
    let mut nearest_track = None;

    for track in &board.tracks {
        if net.is_some_and(|net| track_net(track) != net) {
            continue;
        }

        let nearest = match track {
            BoardTrack::Track(arc) if arc.mid.is_some() => {
                ShapeArc::new(arc.start, arc.mid.expect("an arc has a mid point"), arc.end, arc.width).nearest_point(p)
            }
            _ => {
                let (start, end) = track_ends(track);
                Seg::new(start, end).nearest_point(p)
            }
        };

        let dist_sq = (nearest - p).squared_euclidean_norm();
        if dist_sq < min_dist_sq {
            min_dist_sq = dist_sq;
            closest_pt = nearest;
            nearest_track = Some(track);
        }
    }

    (closest_pt, nearest_track)
}

fn pick_segment(router: &Router<'_>, at: V2, layer: i32, baseline: &ShapeLineChain) -> Option<(ItemId, V2)> {
    let max_slop_radius = router.sizes().clearance + router.sizes().track_width / 2;
    let world = router.get_world();

    let mut prioritized: [Option<ItemId>; 2] = [None; 2];
    let mut dist = [i64::MAX; 2];
    let mut dist_baseline = [i64::MAX; 2];
    let mut point = [V2::ZERO; 2];

    for slop_radius in [0, max_slop_radius] {
        let candidates = router.query_hover_items(at, slop_radius);

        for id in candidates.items.iter().filter_map(|entry| entry.stored()) {
            let item = world.item(id);

            if !item.of_kind(SEGMENT_T | ARC_T) || !item.is_routable() || !item.layers().overlaps_layer(layer) {
                continue;
            }

            let (nearest, target) = match item.as_arc() {
                Some(arc) => (arc.arc.nearest_point(at), arc.arc.arc_mid()),
                None => {
                    let segment = item.as_segment().expect("a segment item is a segment");
                    let centre = item.shape(-1).expect("a segment has a shape").centre();
                    (segment.seg().nearest_point(at), centre)
                }
            };

            let d = (at - nearest).squared_euclidean_norm();
            if d > dist[1] {
                continue;
            }

            if baseline.point_count() > 0 {
                let dc_baseline = if baseline.segment_count() > 0 {
                    baseline.squared_distance(target, false)
                } else {
                    (baseline.cpoint(0) - target).squared_euclidean_norm()
                };

                if dc_baseline > dist_baseline[1] {
                    continue;
                }

                dist_baseline[1] = dc_baseline;
            }

            prioritized[1] = Some(id);
            dist[1] = d;
            point[1] = nearest;
        }
    }

    (0..2).find_map(|i| prioritized[i].filter(|id| layer < 0 || world.item(*id).layers().overlaps_layer(layer)).map(|id| (id, point[i])))
}

fn get_pns_line(router: &Router<'_>, start: V2, end: V2, layer: i32) -> (Option<Line>, V2, V2) {
    let world = router.get_world();
    let no_baseline = ShapeLineChain::new();
    let start_pick = pick_segment(router, start, layer, &no_baseline);
    let end_pick = pick_segment(router, end, layer, &no_baseline);
    let start_out = start_pick.map_or(V2::ZERO, |(_, p)| p);
    let end_out = end_pick.map_or(V2::ZERO, |(_, p)| p);

    for (test_item, _) in [start_pick, end_pick].into_iter().flatten() {
        let line = world.assemble_line(World::ROOT, test_item);

        if line.line.point_on_edge(start_out, 1) && line.line.point_on_edge(end_out, 1) {
            return (Some(line), start_out, end_out);
        }
    }

    (None, start_out, end_out)
}

fn remove_to_baseline(iface: &KicadIface<'_>, router: &mut Router<'_>, pns_layer: i32, base_line: &ShapeLineChain) -> bool {
    let (pns_line, start_snap_point, end_snap_point) = get_pns_line(router, base_line.cpoint(0), base_line.clast_point(), pns_layer);
    let Some(mut pns_line) = pns_line else { return false };

    let (pre, _, post) = pns_line.line.split3(start_snap_point, end_snap_point);
    let world = router.get_world_mut();

    for &li in pns_line.links() {
        iface.remove_item(world.item(li));
    }

    world.remove_line(World::ROOT, &mut pns_line);

    let mut straight_chain = ShapeLineChain::new();
    straight_chain.append_chain(&pre);
    straight_chain.append_chain(base_line);
    straight_chain.append_chain(&post);
    straight_chain.simplify(0);

    let mut straight_line = Line::from_base(&pns_line, straight_chain);
    world.add_line(World::ROOT, &mut straight_line, false);

    for &li in straight_line.links() {
        if let Some(parent) = iface.add_item(world.item(li)) {
            world.base_mut(li).set_parent(Some(parent));
        }
    }

    true
}

fn session_changes(iface: &KicadIface<'_>) -> Vec<PatternChange> {
    let session = iface.generator_changes();
    let mut changes = Vec::new();

    for pns_changes in &session.sets {
        changes.extend(pns_changes.removed.iter().map(|uuid| PatternChange::Remove(*uuid)));
        changes.extend(pns_changes.added.iter().map(|uuid| PatternChange::Add { item: session.created[uuid].clone(), member: false }));
    }

    changes
}

impl PcbTuningPattern {
    fn new(generator: &Generator) -> PcbTuningPattern {
        let pattern = &generator.pattern;
        PcbTuningPattern {
            layer: generator.layer,
            origin: pattern.origin,
            end: pattern.end,
            settings: meander_settings(pattern),
            tuning_mode: pattern.tuning_mode,
            track_width: pattern.track_width,
            diff_pair_gap: pattern.diff_pair_gap,
            base_line: pattern.base_line.as_ref().map(geom_chain),
            base_line_coupled: pattern.base_line_coupled.as_ref().map(geom_chain),
            assembled_line_width: 0,
            tuning_length: pattern.tuning_length,
            tuning_delay: None,
            tuning_status: pattern.status,
            last_net_name: pattern.last_net_name.clone(),
            update_side_from_end: false,
        }
    }

    fn store(&self, pattern: &mut TuningPattern) {
        let settings = &self.settings;
        pattern.origin = self.origin;
        pattern.end = self.end;
        pattern.initial_side = match settings.initial_side {
            MeanderSide::Left => generator::MeanderSide::Left,
            MeanderSide::Default => generator::MeanderSide::Default,
            MeanderSide::Right => generator::MeanderSide::Right,
        };
        pattern.status = self.tuning_status;
        pattern.is_time_domain = settings.is_time_domain;
        pattern.corner_radius_percent = settings.corner_radius_percentage;
        pattern.single_sided = settings.single_sided;
        pattern.rounded = settings.corner_style == MeanderStyle::Round;
        pattern.max_amplitude = settings.max_amplitude;
        pattern.min_amplitude = settings.min_amplitude;
        pattern.spacing = settings.spacing;
        pattern.target_length = file_range(&settings.target_length);
        pattern.target_delay = file_range(&settings.target_length_delay);
        pattern.target_skew = file_range(&settings.target_skew);
        pattern.target_skew_delay = file_range(&settings.target_skew_delay);
        pattern.track_width = self.track_width;
        pattern.diff_pair_gap = self.diff_pair_gap;
        pattern.tuning_length = self.tuning_length;
        pattern.last_net_name = self.last_net_name.clone();
        pattern.override_custom_rules = settings.override_custom_rules;
        pattern.base_line = self.base_line.as_ref().map(file_chain);
        pattern.base_line_coupled = self.base_line_coupled.as_ref().map(file_chain);
    }

    fn pns_mode(&self) -> RouterMode {
        match self.tuning_mode {
            TuningMode::Single => RouterMode::TuneSingle,
            TuningMode::DiffPair => RouterMode::TuneDiffPair,
            TuningMode::DiffPairSkew => RouterMode::TuneDiffPairSkew,
        }
    }

    fn baseline_valid(&self) -> bool {
        let valid = |line: &Option<ShapeLineChain>| line.as_ref().is_some_and(|line| line.point_count() > 1);
        match self.tuning_mode {
            TuningMode::DiffPair | TuningMode::DiffPairSkew => valid(&self.base_line) && valid(&self.base_line_coupled),
            TuningMode::Single => valid(&self.base_line),
        }
    }

    fn edit_start(&mut self, board: &Board, iface: &KicadIface<'_>, router: &Router<'_>) -> Result<(), String> {
        let layer = iface.get_pns_layer_from_board_layer(self.layer.0);

        if !self.baseline_valid() {
            self.init_base_lines(board, router, layer);
        }

        if self.update_side_from_end {
            self.update_side();
        }

        let (origin, track) = snap_to_nearest_track(self.origin, board, None);
        self.origin = origin;
        let Some(track) = track else { return Ok(()) };

        let net = track_net(track);
        self.settings.net_class = iface.effective_net_class_name(&iface.track_parent(track));

        if self.settings.override_custom_rules {
            return Ok(());
        }

        let resolver = router.get_rule_resolver().expect("the board adapter has a rule resolver");
        let mut pns_item = Segment::new(Seg::new(V2::ZERO, V2::ZERO), net_handle(net));
        pns_item.base.parent = Some(iface.track_parent(track));
        let mut constraint = Constraint::default();

        let found = if self.tuning_mode == TuningMode::Single {
            resolver.query_constraint(ConstraintType::Length, Some((&pns_item).into()), None, layer, &mut constraint)
        } else {
            let coupled_net = resolver.dp_coupled_net(pns_item.base.net);
            let coupled_track =
                (!coupled_net.is_null()).then(|| snap_to_nearest_track(self.origin, board, Some(net_code(coupled_net))).1).flatten();
            let mut pns_coupled_item = Segment::new(Seg::new(V2::ZERO, V2::ZERO), coupled_net);
            pns_coupled_item.base.parent = coupled_track.map(|track| iface.track_parent(track));
            let ty = if self.tuning_mode == TuningMode::DiffPair { ConstraintType::Length } else { ConstraintType::DiffPairSkew };
            resolver.query_constraint(ty, Some((&pns_item).into()), Some((&pns_coupled_item).into()), layer, &mut constraint)
        };

        if !found {
            if self.tuning_mode != TuningMode::DiffPairSkew {
                if let Some(enabled) = iface.tuning_profile_time_domain(net) {
                    self.settings.is_time_domain = enabled;
                }
            }
            return Ok(());
        }

        let none = MinOptMax::default();
        if self.tuning_mode == TuningMode::DiffPairSkew {
            if constraint.is_time_domain {
                self.settings.set_target_skew_delay_constraint(&constraint.value);
                self.settings.set_target_skew_constraint(&none);
            } else {
                self.settings.set_target_skew_delay_constraint(&none);
                self.settings.set_target_skew_constraint(&constraint.value);
            }
        } else if constraint.is_time_domain {
            self.settings.set_target_length_delay_constraint(&constraint.value);
            self.settings.set_target_length_constraint(&none);
        } else {
            self.settings.set_target_length_delay_constraint(&none);
            self.settings.set_target_length_constraint(&constraint.value);
        }
        self.settings.is_time_domain = constraint.is_time_domain;
        Ok(())
    }

    fn reset_to_baseline(&mut self, router: &mut Router<'_>, pns_layer: i32, primary: bool) {
        let base_line = if primary { &self.base_line } else { &self.base_line_coupled };
        let base_line = base_line.clone().expect("the base line is valid");
        let (pns_line, start_snap_point, end_snap_point) = get_pns_line(router, base_line.cpoint(0), base_line.clast_point(), pns_layer);
        let Some(mut pns_line) = pns_line else { return };

        let world = router.get_world_mut();
        let branch = world.branch(World::ROOT);

        let mut straight_chain = ShapeLineChain::new();
        {
            let (pre, _, post) = pns_line.line.split3(start_snap_point, end_snap_point);
            straight_chain.append_chain(&pre);
            straight_chain.append_chain(&base_line);
            straight_chain.append_chain(&post);
            straight_chain.simplify(0);
        }

        world.remove_line(branch, &mut pns_line);

        let mut new_line_chain = ShapeLineChain::new();
        if primary {
            self.origin = straight_chain.nearest_point(self.origin, true);
            self.end = straight_chain.nearest_point(self.end, true);

            if (self.end - self.origin).euclidean_norm() < 100_000 {
                self.origin = start_snap_point;
                self.end = end_snap_point;
            }

            let (pre, mid, post) = straight_chain.split3(self.origin, self.end);
            new_line_chain.append_chain(&pre);
            new_line_chain.append_chain(&mid);
            new_line_chain.append_chain(&post);
            self.base_line = Some(mid);
        } else {
            let start = straight_chain.nearest_point(self.origin, true);
            let end = straight_chain.nearest_point(self.end, true);

            let (pre, mid, post) = straight_chain.split3(start, end);
            new_line_chain.append_chain(&pre);
            new_line_chain.append_chain(&mid);
            new_line_chain.append_chain(&post);
            self.base_line_coupled = Some(mid);
        }

        let (pre, mid, post) = new_line_chain.split3(self.origin, self.end);
        self.assembled_line_width = pns_line.width();
        let mid_width = if self.track_width > 0 { self.track_width } else { self.assembled_line_width };

        for (part, part_width) in [(pre, self.assembled_line_width), (mid, mid_width), (post, self.assembled_line_width)] {
            if part.segment_count() == 0 {
                continue;
            }

            let mut line = Line::from_base(&pns_line, part);
            if part_width > 0 {
                line.set_width(part_width);
            }
            world.add_line(branch, &mut line, false);
        }

        router.commit_routing_node(branch);
    }

    fn recover_baseline(&self, board: &Board, router: &mut Router<'_>, pns_layer: i32) -> bool {
        let chain = self.get_outline();
        let mut query_item = Solid::default();
        query_item.set_shape(Shape::LineChain(Box::new(chain.clone())));
        query_item.base.set_layer(pns_layer);

        let recover_net = board.nets.iter().position(|name| *name == self.last_net_name).map_or(NetHandle::NULL, |code| net_handle(code as i32));
        let recover_coupled_net = router.get_rule_resolver().expect("the board adapter has a rule resolver").dp_coupled_net(recover_net);

        let mut line_width = 0;
        let mut obstacles = BTreeSet::new();
        let opts = CollisionSearchOptions { use_clearance_epsilon: false, ..CollisionSearchOptions::default() };

        let world = router.get_world_mut();
        let branch = world.branch(World::ROOT);
        world.query_colliding(branch, ItemRef::from(&query_item), &mut obstacles, &opts);

        for obs in &obstacles {
            let Some(id) = obs.item.stored() else { continue };
            let item = world.item(id);

            if !item.of_kind(SEGMENT_T | ARC_T) {
                continue;
            }

            if line_width == 0 || item.width() < line_width {
                line_width = item.width();
            }

            if chain.point_inside(item.anchor(0), 10, false) && chain.point_inside(item.anchor(1), 10, false) {
                world.remove(branch, id);
            }
        }

        if line_width == 0 {
            line_width = 100_000;
        }

        if self.baseline_valid() {
            let mut add_line = |base_line: &Option<ShapeLineChain>, net: NetHandle| {
                let mut recover_line = Line::default();
                recover_line.base.set_layer(pns_layer);
                recover_line.set_width(line_width);
                recover_line.line = base_line.clone().expect("the base line is valid");
                recover_line.base.net = net;
                world.add_line(branch, &mut recover_line, false);
            };

            add_line(&self.base_line, recover_net);

            if matches!(self.tuning_mode, TuningMode::DiffPair | TuningMode::DiffPairSkew) {
                add_line(&self.base_line_coupled, recover_coupled_net);
            }
        }

        router.commit_routing_node(branch);
        true
    }

    fn update(&mut self, board: &Board, iface: &KicadIface<'_>, router: &mut Router<'_>) -> bool {
        iface.set_start_layer_from_pcbnew(self.layer);

        if router.routing_in_progress() {
            router.stop_routing();
        }

        let pns_layer = iface.get_pns_layer_from_board_layer(self.layer.0);

        if !self.baseline_valid() {
            self.init_base_lines(board, router, pns_layer);
        } else {
            self.reset_to_baseline(router, pns_layer, true);
            let base_line = self.base_line.as_ref().expect("the base line is valid");
            self.origin = base_line.cpoint(0);
            self.end = base_line.clast_point();

            if self.tuning_mode == TuningMode::DiffPair {
                self.reset_to_baseline(router, pns_layer, false);
            }
        }

        let Some(base_line) = self.base_line.clone() else { return false };
        let start = pick_segment(router, self.origin, pns_layer, &base_line);
        let end = pick_segment(router, self.end, pns_layer, &base_line);
        let (Some((start_item, start_snap_point)), Some(_)) = (start, end) else { return false };

        router.set_mode(self.pns_mode());

        if !router.start_routing(start_snap_point, Some(start_item), pns_layer) {
            return false;
        }

        self.settings.keep_endpoints = true;
        router.placer_mut().expect("a started router has a placer").update_settings(&self.settings);
        router.move_to(self.end, None);

        let placer = router.placer().expect("a started router has a placer");
        let world = router.get_world();

        if self.track_width == 0 {
            if let Placer::DpMeander(dp_placer) = placer {
                self.track_width = dp_placer.get_origin_pair().width();
                self.diff_pair_gap = dp_placer.get_origin_pair().gap();
            } else {
                self.track_width = world.item(start_item).width();
                self.diff_pair_gap = router.sizes().diff_pair_gap;
            }
        }

        self.settings = placer.meander_settings().expect("a tuning placer has meander settings").clone();
        self.last_net_name = iface.get_net_name(world.item(start_item).net());
        self.tuning_status = file_status(placer.tuning_status().expect("a tuning placer has a status"));
        self.tuning_length = placer.tuning_length_result(world).expect("a tuning placer has a length");
        self.tuning_delay = if self.settings.is_time_domain { placer.tuning_delay_result(world) } else { None };
        true
    }

    fn edit_finish(&mut self, iface: &KicadIface<'_>, router: &mut Router<'_>) -> Vec<PatternChange> {
        let bounds = self.get_outline();
        let epsilon = iface.rules().with(|expr| expr.drc_epsilon());

        if router.routing_in_progress() {
            router.fix_route(self.end, None, true, false);
            router.stop_routing();
        }

        let world = router.get_world();
        let within_bounds = |track: &BoardTrack| {
            let (start, end) = track_ends(track);
            bounds.point_inside(start, epsilon, false) && bounds.point_inside(end, epsilon, false)
        };

        let session = iface.generator_changes();
        let mut changes = Vec::new();

        for pns_commit in &session.sets {
            for uuid in &pns_commit.removed {
                if !session.created.contains_key(uuid) {
                    changes.push(PatternChange::Remove(*uuid));
                }
            }

            for uuid in &pns_commit.added {
                let mut item = session.created[uuid].clone();

                if world.find_item_by_parent(World::ROOT, &iface.track_parent(&item)).is_none() {
                    continue;
                }

                let member = within_bounds(&item);
                if let (false, BoardTrack::Track(new_track), true) = (member, &mut item, self.assembled_line_width > 0) {
                    new_track.width = self.assembled_line_width;
                }

                changes.push(PatternChange::Add { item, member });
            }
        }

        changes
    }

    fn centerline_offsets(&self) -> (V2, V2) {
        match &self.base_line_coupled {
            Some(coupled) if self.tuning_mode == TuningMode::DiffPair && coupled.segment_count() > 0 => {
                ((coupled.cpoint(0) - self.origin) / 2.0, (coupled.clast_point() - self.end) / 2.0)
            }
            _ => (V2::ZERO, V2::ZERO),
        }
    }

    fn edit_base(&self, centerline_offset: V2) -> Seg {
        let base = match &self.base_line {
            Some(base_line) if base_line.segment_count() > 0 => base_line.csegment(0),
            _ => Seg::new(self.origin, self.end),
        };
        Seg::new(base.a + centerline_offset, base.b + centerline_offset)
    }

    fn make_edit_points(&self) -> [V2; 4] {
        let (centerline_offset, centerline_offset_end) = self.centerline_offsets();
        let base = self.edit_base(centerline_offset);

        let mut amplitude = self.settings.max_amplitude + ki_round(self.track_width as f64 / 2.0);
        if self.tuning_mode == TuningMode::DiffPair {
            amplitude += self.track_width + self.diff_pair_gap;
        }
        if self.settings.initial_side == MeanderSide::Left {
            amplitude *= -1;
        }

        let width_handle_offset = (base.b - base.a).perpendicular().resize(amplitude);
        let spacing_handle_offset = width_handle_offset + (base.b - base.a).resize(ki_round(self.settings.spacing as f64 * 1.5));

        [self.origin + centerline_offset, self.end + centerline_offset_end, base.a + width_handle_offset, base.a + spacing_handle_offset]
    }

    fn set_max_amplitude(&mut self, value: i32) {
        self.settings.max_amplitude = value.max(0);
        if self.settings.max_amplitude < self.settings.min_amplitude {
            self.settings.min_amplitude = self.settings.max_amplitude;
        }
    }

    fn update_from_edit_points(&mut self, points: &[V2; 4], active: usize) {
        let (centerline_offset, centerline_offset_end) = self.centerline_offsets();
        let base = self.edit_base(centerline_offset);
        let step = 10_000;

        self.origin = points[0] - centerline_offset;
        self.end = points[1] - centerline_offset_end;

        if active == 2 {
            let w_handle = points[2];
            let mut value = base.line_distance(w_handle, false);
            value -= ki_round(self.track_width as f64 / 2.0);
            if self.tuning_mode == TuningMode::DiffPair {
                value -= self.track_width + self.diff_pair_gap;
            }
            self.set_max_amplitude(value / step * step);
            self.settings.initial_side = if base.side(w_handle) < 0 { MeanderSide::Left } else { MeanderSide::Right };
        }

        if active == 3 {
            let value = ki_round(Seg::new(base.a, points[2]).line_distance(points[3], false) as f64 / 1.5);
            self.settings.spacing = value / step * step;
        }
    }

    fn get_outline(&self) -> ShapeLineChain {
        let Some(base_line) = &self.base_line else { return ShapeLineChain::new() };
        let diff_pair = self.tuning_mode == TuningMode::DiffPair;
        let track_width = self.track_width;
        let baseline_offset = if diff_pair { (self.diff_pair_gap + track_width) / 2 } else { 0 };

        let min_allowed_amplitude = if self.settings.corner_style == MeanderStyle::Round {
            baseline_offset + track_width
        } else {
            let correction = (track_width as f64 * (1.0 - 22.5_f64.to_radians().tan()).tan()) as i32;
            baseline_offset + correction
        };

        let clamped_max_amplitude = self.settings.max_amplitude.max(min_allowed_amplitude);
        let right_side = self.settings.initial_side as i32 >= 0;
        let round = CornerStrategy::RoundAllCorners;
        let half_width = ki_round(track_width as f64 / 2.0);

        if self.settings.single_sided {
            let mut left = ShapeLineChain::new();
            let mut right = ShapeLineChain::new();

            if !diff_pair {
                let amplitude = clamped_max_amplitude + half_width;

                if base_line.offset_line(amplitude, round, ARC_LOW_DEF, &mut left, &mut right, true) {
                    let mut chain = ShapeLineChain::new();
                    chain.append_chain(if right_side { &right } else { &left });
                    chain.append_chain(&base_line.reverse());
                    chain.set_closed(true);
                    return chain;
                }
            } else if let Some(coupled) = &self.base_line_coupled {
                let amplitude = clamped_max_amplitude + track_width + ki_round(self.diff_pair_gap as f64 / 2.0);

                let mut one_side = |line: &ShapeLineChain| {
                    let mut chain = ShapeLineChain::new();
                    if line.offset_line(amplitude, round, ARC_LOW_DEF, &mut left, &mut right, true) {
                        chain.append_chain(if right_side { &right } else { &left });

                        if line.offset_line(half_width, round, ARC_LOW_DEF, &mut left, &mut right, true) {
                            chain.append_chain(&if right_side { left.reverse() } else { right.reverse() });
                        }

                        chain.set_closed(true);
                    }
                    chain
                };
                let chain1 = one_side(base_line);
                let chain2 = one_side(coupled);

                let mut merged = ShapePolySet::new();
                merged.boolean_add_from(&ShapePolySet::from_outline(&chain1), &ShapePolySet::from_outline(&chain2));

                if merged.outline_count() > 0 {
                    return merged.coutline(0).clone();
                }
            }
        }

        let amplitude = if diff_pair {
            clamped_max_amplitude + self.diff_pair_gap / 2 + track_width
        } else {
            clamped_max_amplitude + half_width
        };

        let mut poly = ShapePolySet::new();
        poly.offset_line_chain(base_line, amplitude, round, ARC_LOW_DEF, false);

        if let (true, Some(coupled)) = (diff_pair, &self.base_line_coupled) {
            let mut poly_coupled = ShapePolySet::new();
            poly_coupled.offset_line_chain(coupled, amplitude, round, ARC_LOW_DEF, false);

            poly.clear_arcs();
            poly_coupled.clear_arcs();

            let mut merged = ShapePolySet::new();
            merged.boolean_add_from(&poly, &poly_coupled);

            if merged.outline_count() > 0 {
                return merged.coutline(0).clone();
            }
        }

        if poly.outline_count() > 0 {
            return poly.coutline(0).clone();
        }

        ShapeLineChain::new()
    }
}

#[derive(Clone, Debug)]
pub enum PatternEdit {
    Rebuild,
    Edit(Box<PlaceOptions>),
    Move(V2),
    MovePoint { index: usize, to: V2 },
}

pub fn outline_hit_test(generator: &Generator, position: V2, accuracy: i32) -> bool {
    PcbTuningPattern::new(generator).get_outline().collide_point(position, accuracy, None, None)
}

pub fn edit_points(generator: &Generator) -> [V2; 4] {
    PcbTuningPattern::new(generator).make_edit_points()
}

pub fn regenerate(
    board: &Board,
    project: Option<&ProjectFile>,
    rules: Option<&RulesText>,
    use_connected_track_width: bool,
    generator: &Generator,
    edit: PatternEdit,
) -> Result<Regenerated, String> {
    let mut pattern = PcbTuningPattern::new(generator);
    let mut points = pattern.make_edit_points();

    let mut tool = ToolBase::new(board, project, rules, |board, rules| {
        Ok(KicadIface::new(board, rules, project, use_connected_track_width)?.into_generator(generator.uuid))
    })
    .map_err(|e| e.to_string())?;

    let changes = tool.with(|iface, router| -> Result<Vec<PatternChange>, String> {
        iface.clear_generator_changes();
        if let PatternEdit::Edit(options) = &edit {
            create::apply_options(&mut pattern.settings, options);
        }
        pattern.edit_start(board, iface, router)?;
        if pattern.settings.is_time_domain {
            let pns_layer = iface.get_pns_layer_from_board_layer(pattern.layer.0);
            let coupled = pattern.tuning_mode != TuningMode::Single;
            let net_class = pattern.settings.net_class.as_deref();
            if !iface.can_calculate_length_for_delay(pattern.track_width, coupled, pattern.diff_pair_gap, pns_layer, net_class) {
                let layer = board.layer_name(pattern.layer);
                let class = net_class.unwrap_or("Default");
                return Err(format!("The net class {class} has no delay model for {layer}. Give the net class a tuning profile with a delay for that layer."));
            }
        }
        match edit {
            PatternEdit::Rebuild | PatternEdit::Edit(_) => {}
            PatternEdit::Move(movement) => {
                pattern.origin += movement;
                pattern.end += movement;
            }
            PatternEdit::MovePoint { index, to } => {
                points[index] = to;
                pattern.update_from_edit_points(&points, index);
            }
        }
        pattern.update(board, iface, router);
        Ok(pattern.edit_finish(iface, router))
    })?;

    let mut regenerated = generator.clone();
    pattern.store(&mut regenerated.pattern);
    Ok(Regenerated { generator: regenerated, changes, delay: pattern.tuning_delay })
}

pub fn remove(
    board: &Board,
    project: Option<&ProjectFile>,
    rules: Option<&RulesText>,
    use_connected_track_width: bool,
    generator: &Generator,
) -> Result<Vec<PatternChange>, String> {
    let pattern = PcbTuningPattern::new(generator);

    let mut tool = ToolBase::new(board, project, rules, |board, rules| {
        Ok(KicadIface::new(board, rules, project, use_connected_track_width)?.into_generator(generator.uuid))
    })
    .map_err(|e| e.to_string())?;

    Ok(tool.with(|iface, router| {
        iface.clear_generator_changes();
        let pns_layer = iface.get_pns_layer_from_board_layer(pattern.layer.0);

        if pattern.baseline_valid() {
            let base_line = pattern.base_line.as_ref().expect("the base line is valid");
            let mut success = remove_to_baseline(iface, router, pns_layer, base_line);

            if pattern.tuning_mode == TuningMode::DiffPair {
                let coupled = pattern.base_line_coupled.as_ref().expect("the coupled base line is valid");
                success &= remove_to_baseline(iface, router, pns_layer, coupled);
            }

            if !success {
                pattern.recover_baseline(board, router, pns_layer);
            }
        }

        session_changes(iface)
    }))
}

#[cfg(test)]
mod tests;
