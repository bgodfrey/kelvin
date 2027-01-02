use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::ax::review::{interface_of, limit_of};
use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::libeval::drc_rule::{ConstraintOption, DrcConstraintType, DrcRuleCondition, Severity};
use crate::pcb::board::Board;
use crate::pcb::component_class::{combined_component_classes, ComponentClassSettings};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::engine::{Constraint, DrcEngine};
use crate::pcb::drc::eval::is_net_a_diff_pair;
use crate::pcb::expr::item::ItemId;
use crate::pcb::expr::{ExprBoard, ExprState};
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU, UNDEFINED_LAYER};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::NetClass;
use crate::pcb::text_vars;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::project::project_file::ProjectFile;

use super::design::RulesText;
use super::job::{Job, Phase};
use super::pcb_route_auto::Connection;

const DUMMY_WIDTH: i32 = 200_000;
const AREA_SLACK: i32 = 20_000;
const TRACK_A: usize = 0;
const TRACK_B: usize = 1;
const VIA: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) min: Option<i64>,
    pub(super) max: Option<i64>,
    pub(super) rule: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Skew {
    pub(super) window: Window,
    pub(super) within_pair: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NetSpec {
    pub(super) net: i32,
    pub(super) class: String,
    pub(super) partner: Option<i32>,
    pub(super) length: Vec<Window>,
    pub(super) skew: Option<Skew>,
    pub(super) uncoupled_max: Option<i64>,
    pub(super) via_count_max: Option<u32>,
    pub(super) counted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Sizes {
    pub(super) explicit_width: bool,
    pub(super) single: bool,
    pub(super) width: i32,
    pub(super) clearance: i32,
    pub(super) via_diameter: i32,
    pub(super) via_drill: i32,
    pub(super) pair_gap: Option<i32>,
    pub(super) pair_gap_min: i32,
}

pub(super) const NOWHERE: V2 = V2 { x: i32::MIN / 2, y: i32::MIN / 2 };

#[derive(Clone, Copy)]
pub(super) struct Reference {
    width: i32,
    plain: Sizes,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    net: i32,
    layer: i32,
    reach: i32,
    inside: Vec<u32>,
    exactly_at: Option<(i32, i32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Beside {
    Track,
    Via,
    Pad { footprint: u32, pad: u32 },
}

struct Area {
    bbox: Box2I,
    bans: bool,
    outline: Arc<ShapePolySet>,
}

struct Rules {
    board: Board,
    design: BoardDesignSettings,
    net_settings: NetSettings,
    connectivity: ConnectivityData,
    state: Option<ExprState>,
    engine: DrcEngine,
    first_dummy: usize,
}

impl Rules {
    fn with<R>(&mut self, read: impl FnOnce(&DrcEngine, &ExprBoard) -> R) -> R {
        let state = self.state.take().expect("rule queries do not nest");
        let expr = ExprBoard::with_state(&self.board, &self.design, &self.net_settings, &self.connectivity, state);
        let found = read(&self.engine, &expr);
        self.state = Some(expr.into_state());
        found
    }

    fn dummy(&self, slot: usize) -> ItemId {
        ItemId::Track((self.first_dummy + slot) as u32)
    }

    fn set_track(&mut self, slot: usize, net: i32, layer: PcbLayerId, at: V2, width: i32) {
        self.board.tracks[self.first_dummy + slot] = BoardTrack::Track(dummy_track(net, layer, at, width));
    }

    fn set_via(&mut self, net: i32, at: V2, size: Option<(i32, i32)>) {
        let mut via = Via { net, pos: at, ..Via::new() };
        via.padstack.drill.start = F_CU;
        via.padstack.drill.end = B_CU;
        if let Some((diameter, drill)) = size {
            via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
            via.padstack.drill.size = V2::new(drill, drill);
        }
        self.board.tracks[self.first_dummy + VIA] = BoardTrack::Via(via);
    }
}

fn dummy_track(net: i32, layer: PcbLayerId, at: V2, width: i32) -> Track {
    Track { start: at, mid: None, end: at, width, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: crate::kiid::Kiid::random() }
}

struct Fallback {
    width: i32,
    via_diameter: i32,
    via_drill: i32,
    pair_gap: i32,
}

pub(super) struct Spec {
    rules: Rules,
    names: Vec<String>,
    nets: BTreeMap<i32, NetSpec>,
    ways: Vec<(i32, i64)>,
    areas: Vec<Area>,
    anti_track: Vec<(ItemId, Area)>,
    exact_positions: bool,
    classes: Vec<NetClass>,
    fallbacks: BTreeMap<i32, Fallback>,
    sizes: BTreeMap<Key, Sizes>,
    tracks: BTreeMap<Key, bool>,
    vias: BTreeMap<Key, bool>,
    between: BTreeMap<(Key, i32, Option<(u32, Option<i32>)>, bool), i32>,
    evaluations: u64,
}

fn pads_of(board: &Board, net: i32) -> impl Iterator<Item = (ItemId, V2)> + '_ {
    board.footprints.iter().enumerate().flat_map(move |(footprint, fp)| {
        fp.pads
            .iter()
            .enumerate()
            .filter(move |(_, pad)| pad.net == net)
            .map(move |(pad, data)| (ItemId::Pad { footprint: footprint as u32, pad: pad as u32 }, data.pos))
    })
}

fn expression_board<'a>(board: &'a Board, design: &'a BoardDesignSettings, net_settings: &'a NetSettings, connectivity: &'a ConnectivityData, project: Option<&ProjectFile>, first_dummy: usize) -> ExprBoard<'a> {
    let mut expr = ExprBoard::new(board, design, net_settings, connectivity);
    expr.set_transient_tracks_from(first_dummy);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(project));
    expr.set_component_classes(classes);
    expr
}

fn windows<'a>(engine: &'a DrcEngine, rules: &'a BTreeSet<usize>, ty: DrcConstraintType, paired: bool) -> impl Iterator<Item = (Window, bool)> + 'a {
    rules.iter().filter_map(move |&index| {
        let rule = &engine.rules[index];
        let constraint = rule.find_constraint(ty)?;
        let set = |option: ConstraintOption| constraint.options() >> option as u8 & 1 == 1;
        let within_pair = ty == DrcConstraintType::Skew && set(ConstraintOption::SkewWithinDiffPairs);
        if rule.severity == Severity::Ignore || set(ConstraintOption::TimeDomain) || (within_pair && !paired) {
            return None;
        }
        let value = constraint.value;
        let window = Window { min: value.has_min().then(|| i64::from(value.min())), max: value.has_max().then(|| i64::from(value.max())), rule: rule.name.clone() };
        Some((window, within_pair))
    })
}

fn net_spec(engine: &DrcEngine, expr: &ExprBoard, net: i32, pads: &[ItemId], tracks: &[ItemId], dummies: &[ItemId]) -> NetSpec {
    use DrcConstraintType::{Length, MaxUncoupled, Skew as SkewConstraint, ViaCount};
    let pcb = expr.board;
    let mut matched = BTreeSet::new();
    let mut counted = false;
    for &item in pads.iter().chain(tracks).chain(dummies) {
        for ty in [Length, SkewConstraint, ViaCount] {
            let constraint = engine.eval_rules(expr, ty, Some(item), None, item.layer(pcb));
            if !constraint.is_null() {
                matched.extend(constraint.parent_rule);
                counted |= ty != Length && constraint.severity(engine) != Severity::Ignore;
            }
        }
    }
    let partner = is_net_a_diff_pair(expr, net).map(|(p, n)| if p == net { n } else { p });
    let uncoupled_max = partner.and_then(|_| {
        dummies
            .iter()
            .filter_map(|&item| {
                let constraint = engine.eval_rules(expr, MaxUncoupled, Some(item), None, item.layer(pcb));
                let applies = !constraint.is_null() && constraint.severity(engine) != Severity::Ignore;
                (applies && constraint.value.has_max() && constraint.value.max() >= 0).then(|| i64::from(constraint.value.max()))
            })
            .min()
    });
    let class = dummies.first().map_or_else(String::new, |&item| expr.effective_net_class(item).name());
    let paired = partner.is_some();
    let via_count_max = windows(engine, &matched, ViaCount, paired).filter_map(|(window, _)| u32::try_from(window.max?).ok()).min();
    let length = windows(engine, &matched, Length, paired).map(|(window, _)| window).collect();
    let skew = windows(engine, &matched, SkewConstraint, paired).next().map(|(window, within_pair)| Skew { window, within_pair });
    NetSpec { net, class, partner, length, skew, uncoupled_max, via_count_max, counted }
}

fn read_nets(planned: &Board, design: &BoardDesignSettings, net_settings: &NetSettings, project: Option<&ProjectFile>, engine: &DrcEngine, nets: &BTreeSet<i32>, first_dummy: usize, job: Option<&Job>) -> BTreeMap<i32, NetSpec> {
    let (connectivity, _) = ConnectivityData::build_before_ratsnest(&mut planned.clone());
    let expr = expression_board(planned, design, net_settings, &connectivity, project, first_dummy);
    expr.plan_from_to_paths();
    let mut tracks: BTreeMap<i32, (Vec<ItemId>, Vec<ItemId>)> = BTreeMap::new();
    for (index, track) in planned.tracks.iter().enumerate() {
        if nets.contains(&track.net()) {
            let (existing, dummies) = tracks.entry(track.net()).or_default();
            let side = if index < first_dummy { existing } else { dummies };
            side.push(ItemId::Track(index as u32));
        }
    }
    let mut specs: BTreeMap<i32, NetSpec> = BTreeMap::new();
    for &net in nets {
        if job.is_some_and(|job| job.cancelled()) {
            break;
        }
        let pads: Vec<ItemId> = pads_of(planned, net).map(|(item, _)| item).collect();
        let (existing, dummies) = tracks.get(&net).map_or((&[][..], &[][..]), |(existing, dummies)| (existing.as_slice(), dummies.as_slice()));
        specs.insert(net, net_spec(engine, &expr, net, &pads, existing, dummies));
        if let Some(job) = job.filter(|job| job.phase() == Phase::Reading) {
            job.step();
        }
    }
    specs
}

fn reads_coordinates(expression: &str) -> bool {
    let mut quoted = None;
    let bare: String = expression
        .chars()
        .filter(|&c| match quoted {
            Some(open) => {
                if c == open {
                    quoted = None;
                }
                false
            }
            None if c == '\'' || c == '"' => {
                quoted = Some(c);
                false
            }
            None => true,
        })
        .collect::<String>()
        .to_lowercase();
    bare.contains("_x") || bare.contains("_y")
}

fn area_of(outline: Arc<ShapePolySet>) -> Area {
    Area { bbox: outline.bbox(0), bans: true, outline }
}

type Areas = (Vec<Area>, Vec<(ItemId, Area)>, bool);

fn read_areas(engine: &DrcEngine, expr: &ExprBoard) -> Areas {
    let pcb = expr.board;
    let expressions: Vec<&str> = engine.rules.iter().filter(|rule| !rule.is_implicit()).filter_map(|rule| rule.condition.as_ref().map(|condition| condition.expression())).collect();
    let exact = expressions.iter().any(|expression| reads_coordinates(expression));
    let courtyards = expressions.iter().any(|expression| expression.to_lowercase().contains("courtyard"));
    let footprint_zones = pcb.footprints.iter().enumerate().flat_map(|(footprint, fp)| (0..fp.zones.len() as u32).map(move |zone| ItemId::FpZone { footprint: footprint as u32, zone }));
    let banned_by_place = engine.rules.iter().any(|rule| !rule.is_implicit() && rule.find_constraint(DrcConstraintType::Disallow).is_some() && rule.condition.as_ref().is_some_and(DrcRuleCondition::has_geometry_dependent_functions));
    let mut areas = Vec::new();
    let mut anti_track = Vec::new();
    for item in (0..pcb.zones.len() as u32).map(ItemId::Zone).chain(footprint_zones) {
        let zone = match item {
            ItemId::Zone(index) => &pcb.zones[index as usize],
            ItemId::FpZone { footprint, zone } => &pcb.footprints[footprint as usize].zones[zone as usize],
            _ => continue,
        };
        let uuid = zone.uuid.to_string();
        let can_be_named = !zone.name.is_empty() || expressions.iter().any(|expression| expression.contains(&uuid));
        if zone.is_rule_area || (engine.has_geometry_dependent_rules && can_be_named) {
            areas.push(Area { bans: zone.is_rule_area || banned_by_place, ..area_of(expr.zone_outline(item)) });
        }
        if zone.is_rule_area && zone.do_not_allow_tracks {
            anti_track.push((item, area_of(expr.zone_outline(item))));
        }
    }
    if courtyards {
        for footprint in 0..pcb.footprints.len() {
            for side in [F_CU, B_CU] {
                let outline = expr.courtyard(footprint, side);
                if outline.outline_count() > 0 {
                    areas.push(Area { bans: banned_by_place, ..area_of(Arc::new(outline.clone())) });
                }
            }
        }
    }
    (areas, anti_track, exact)
}

fn found(engine: &DrcEngine, constraint: &Constraint) -> bool {
    !constraint.is_null() && constraint.severity(engine) != Severity::Ignore
}

fn area_minimum(engine: &DrcEngine, constraint: &Constraint) -> Option<i32> {
    let rule = &engine.rules[constraint.parent_rule?];
    let condition = rule.condition.as_ref().filter(|_| !rule.is_implicit())?;
    let own = rule.find_constraint(constraint.ty)?;
    (condition.has_geometry_dependent_functions() && own.value.has_min() && !own.value.has_opt()).then(|| own.value.min())
}

fn size(engine: &DrcEngine, constraint: &Constraint, fallback: i32, floor: i32) -> i32 {
    if !found(engine, constraint) {
        return fallback.max(floor);
    }
    let value = constraint.value;
    let mut size = if value.has_opt() && value.opt() > 0 { value.opt() } else { fallback }.max(floor);
    if value.has_min() {
        size = size.max(value.min());
    }
    if value.has_max() && value.max() > 0 {
        size = size.min(value.max());
    }
    area_minimum(engine, constraint).map_or(size, |low| size.min(low))
}

fn span(board: &Board, net: i32) -> i64 {
    let mut ends: Option<(V2, V2)> = None;
    for (_, at) in pads_of(board, net) {
        let (low, high) = ends.get_or_insert((at, at));
        *low = V2::new(low.x.min(at.x), low.y.min(at.y));
        *high = V2::new(high.x.max(at.x), high.y.max(at.y));
    }
    ends.map_or(0, |(low, high)| i64::from(high.x) - i64::from(low.x) + i64::from(high.y) - i64::from(low.y))
}

fn rank(nets: &BTreeMap<i32, NetSpec>, ways: &[(i32, i64)]) -> Vec<usize> {
    let pair_of = |net: i32| nets.get(&net).and_then(|spec| spec.partner).map(|partner| net.min(partner));
    let group_of = |net: i32| nets.get(&net).and_then(|spec| spec.length.first().or(spec.skew.as_ref().map(|skew| &skew.window))).map(|window| window.rule.as_str());
    let timed: BTreeSet<i32> = nets.values().filter(|spec| !spec.length.is_empty()).filter_map(|spec| pair_of(spec.net)).collect();
    let mut pair_way: BTreeMap<i32, i64> = BTreeMap::new();
    let mut group_way: BTreeMap<&str, i64> = BTreeMap::new();
    for &(net, way) in ways {
        let longest = match (pair_of(net), group_of(net)) {
            (Some(pair), _) => pair_way.entry(pair).or_insert(way),
            (None, Some(group)) => group_way.entry(group).or_insert(way),
            (None, None) => continue,
        };
        *longest = (*longest).max(way);
    }
    let key = |&index: &usize| -> (u8, i64, &str, i32, Reverse<i64>) {
        let (net, way) = ways[index];
        match (pair_of(net), group_of(net)) {
            (Some(pair), _) if timed.contains(&pair) => (0, -pair_way[&pair], "", pair, Reverse(0)),
            (Some(pair), _) => (1, pair_way[&pair], "", pair, Reverse(0)),
            (None, Some(group)) => (2, -group_way[group], group, 0, Reverse(way)),
            (None, None) => (3, way, "", 0, Reverse(0)),
        }
    };
    let mut order: Vec<usize> = (0..ways.len()).collect();
    order.sort_by_key(key);
    order
}

fn window_json(window: &Window) -> Value {
    let mut entry = Map::new();
    if let Some(min) = window.min {
        entry.insert("min".into(), json!(min));
    }
    if let Some(max) = window.max {
        entry.insert("max".into(), json!(max));
    }
    entry.insert("rule".into(), json!(window.rule));
    Value::Object(entry)
}

impl Spec {
    pub(super) fn read(board: &Board, file: &Path, project: Option<&ProjectFile>, rules: Option<&RulesText>, nets: &BTreeSet<i32>, job: Option<&Job>) -> Spec {
        let mut board = board.clone();
        text_vars::set_project_from(&mut board, file, project);
        board.synchronize_properties();
        let design = BoardDesignSettings::load(project, &board);
        let net_settings = NetSettings::load(project, &board.legacy);
        let (connectivity, _) = ConnectivityData::build_before_ratsnest(&mut board);

        let first_dummy = board.tracks.len();
        let copper = board.enabled_layers.cu_stack();
        let mut planned = board.clone();
        for &net in nets {
            let at = pads_of(&board, net).next().map_or_else(V2::default, |(_, at)| at);
            planned.tracks.extend(copper.iter().map(|&layer| BoardTrack::Track(dummy_track(net, layer, at, DUMMY_WIDTH))));
        }
        for _ in 0..2 {
            board.tracks.push(BoardTrack::Track(dummy_track(0, F_CU, V2::default(), DUMMY_WIDTH)));
        }
        board.tracks.push(BoardTrack::Via(Via::new()));

        let expr = expression_board(&board, &design, &net_settings, &connectivity, project, first_dummy);
        let (engine, _) = match rules {
            Some(rules) => DrcEngine::with_rules_text(&expr, rules.text.as_deref(), &rules.name),
            None => DrcEngine::with_rules_text(&expr, None, ""),
        };
        let specs = read_nets(&planned, &design, &net_settings, project, &engine, nets, first_dummy, job);
        let (areas, anti_track, exact_positions) = if job.is_some_and(|job| job.cancelled()) { (Vec::new(), Vec::new(), false) } else { read_areas(&engine, &expr) };
        let state = expr.into_state();

        let spans: Vec<(i32, i64)> = nets.iter().map(|&net| (net, span(&board, net))).collect();
        let ways = rank(&specs, &spans).into_iter().map(|index| spans[index]).collect();
        let names = board.nets.clone();
        let classes = net_settings.synchronize(&names);
        let rules = Rules { board, design, net_settings, connectivity, state: Some(state), engine, first_dummy };
        Spec { rules, names, nets: specs, ways, areas, anti_track, exact_positions, classes, fallbacks: BTreeMap::new(), sizes: BTreeMap::new(), tracks: BTreeMap::new(), vias: BTreeMap::new(), between: BTreeMap::new(), evaluations: 0 }
    }

    pub(super) fn net(&self, net: i32) -> Option<&NetSpec> {
        self.nets.get(&net)
    }

    fn partner_of(&mut self, net: i32) -> Option<i32> {
        match self.nets.get(&net) {
            Some(spec) => spec.partner,
            None => self.rules.with(|_, expr| is_net_a_diff_pair(expr, net)).map(|(p, n)| if p == net { n } else { p }),
        }
    }

    fn key(&self, net: i32, layer: PcbLayerId, at: V2, reach: i32, matters: impl Fn(&Area) -> bool) -> Key {
        let margin = reach.saturating_add(AREA_SLACK);
        let mut inside = Vec::new();
        let mut on_an_edge = self.exact_positions;
        for (index, area) in self.areas.iter().enumerate().filter(|(_, area)| matters(area)) {
            let mut bbox = area.bbox;
            bbox.inflate_by(margin);
            if !bbox.contains(at) {
                continue;
            }
            if area.outline.collide_edge(at, None, margin) {
                on_an_edge = true;
                break;
            }
            if area.outline.contains(at, -1, 1, false) {
                inside.push(index as u32);
            }
        }
        if on_an_edge {
            inside.clear();
        }
        Key { net, layer: layer.0, reach, inside, exactly_at: on_an_edge.then_some((at.x, at.y)) }
    }

    pub(super) fn limits_pair_delay(&mut self, net: i32, layer: PcbLayerId, at: V2) -> bool {
        self.rules.set_track(TRACK_A, net, layer, at, DUMMY_WIDTH);
        let item = self.rules.dummy(TRACK_A);
        self.rules.with(|engine, expr| {
            let limit = engine.eval_rules(expr, DrcConstraintType::Skew, Some(item), None, layer);
            let set = |option: ConstraintOption| limit.options >> option as u8 & 1 == 1;
            set(ConstraintOption::TimeDomain)
                && set(ConstraintOption::SkewWithinDiffPairs)
                && limit.severity(engine) != Severity::Ignore
                && limit.value.has_max()
                && limit.value.max() >= 0
        })
    }

    pub(super) fn pair_dimensions(&self, net: i32) -> bool {
        self.net(net).is_some_and(|n| n.partner.is_some())
            && self.classes.get(net as usize).is_some_and(|class| class.sets_pair_sizes(&self.rules.net_settings.default_net_class))
    }

    pub(super) fn class_name(&self, net: i32) -> String {
        self.classes.get(net as usize).unwrap_or(&self.rules.net_settings.default_net_class).name()
    }

    fn evaluate_sizes(&mut self, net: i32, layer: PcbLayerId, at: V2) -> Sizes {
        use DrcConstraintType::*;
        self.evaluations += 1;
        let partner = self.partner_of(net);
        let default = &self.rules.net_settings.default_net_class;
        let single = usize::try_from(net).ok().filter(|&net| net < self.classes.len()).is_some_and(|net| self.classes[net].sets_track_width_only(default) && limit_of(interface_of(&self.names[net])).is_none());
        if !self.fallbacks.contains_key(&net) {
            let class = usize::try_from(net).ok().and_then(|net| self.classes.get(net)).unwrap_or(default);
            let pick = |value: Option<i32>, otherwise: Option<i32>| value.or(otherwise).unwrap_or(0);
            let width = pick(class.track_width.value, default.track_width.value);
            let fallback = Fallback {
                width: if partner.is_some() && !single { pick(class.diff_pair_width.value.filter(|&width| width > 0), Some(width)) } else { width },
                via_diameter: pick(class.via_diameter.value, default.via_diameter.value),
                via_drill: pick(class.via_drill.value, default.via_drill.value),
                pair_gap: pick(class.diff_pair_gap.value, class.clearance.value),
            };
            self.fallbacks.insert(net, fallback);
        }
        self.rules.set_track(TRACK_A, net, layer, at, DUMMY_WIDTH);
        self.rules.set_track(TRACK_B, partner.unwrap_or(0), layer, at, DUMMY_WIDTH);
        self.rules.set_via(net, at, None);
        let (a, via) = (self.rules.dummy(TRACK_A), self.rules.dummy(VIA));
        let b = partner.map(|_| self.rules.dummy(TRACK_B));
        let (min_clearance, min_width, min_via, min_drill) = {
            let design = &self.rules.design;
            (design.min_clearance, design.track_min_width, design.vias_min_size, design.min_through_drill)
        };
        let fallback = &self.fallbacks[&net];
        self.rules.with(|engine, expr| {
            let eval = |ty, item, other| engine.eval_rules(expr, ty, Some(item), other, layer);
            let clearance = eval(Clearance, a, None);
            let width = eval(TrackWidth, a, b);
            let gap = b.map(|b| eval(DiffPairGap, a, Some(b)));
            let explicit_width = found(engine, &width) && width.parent_rule.is_some_and(|key| !engine.rules[key].is_implicit());
            let single = single && !explicit_width;
            Sizes {
                explicit_width,
                single,
                width: if single { fallback.width.max(min_width) } else { size(engine, &width, fallback.width, min_width) },
                clearance: if found(engine, &clearance) && clearance.value.has_min() { clearance.value.min() } else { min_clearance },
                via_diameter: size(engine, &eval(ViaDiameter, via, None), fallback.via_diameter, min_via),
                via_drill: size(engine, &eval(HoleSize, via, None), fallback.via_drill, min_drill),
                pair_gap_min: gap.as_ref().filter(|rule| found(engine, rule) && rule.value.has_min()).map_or(min_clearance, |rule| rule.value.min().max(min_clearance)),
                pair_gap: gap.map(|rule| size(engine, &rule, fallback.pair_gap, min_clearance)),
            }
        })
    }

    pub(super) fn sizes(&mut self, net: i32, layer: PcbLayerId, at: V2) -> Sizes {
        let key = self.key(net, layer, at, DUMMY_WIDTH / 2, |_| true);
        if let Some(&sizes) = self.sizes.get(&key) {
            return sizes;
        }
        let sizes = self.evaluate_sizes(net, layer, at);
        self.sizes.insert(key, sizes);
        sizes
    }

    pub(super) fn clearance_to(&mut self, net: i32, layer: PcbLayerId, at: V2, (other, beside): (i32, Beside)) -> i32 {
        let owner = match beside {
            Beside::Pad { footprint, pad } => Some((footprint, self.rules.board.footprints[footprint as usize].pads[pad as usize].padstack.copper_layer(layer).clearance)),
            _ => None,
        };
        let key = (self.key(net, layer, at, DUMMY_WIDTH / 2, |_| true), other, owner, beside == Beside::Via);
        if let Some(&clearance) = self.between.get(&key) {
            return clearance;
        }
        self.rules.set_track(TRACK_A, net, layer, at, DUMMY_WIDTH);
        self.rules.set_track(TRACK_B, other, layer, at, DUMMY_WIDTH);
        self.rules.set_via(other, at, None);
        let a = self.rules.dummy(TRACK_A);
        let b = match beside {
            Beside::Track => self.rules.dummy(TRACK_B),
            Beside::Via => self.rules.dummy(VIA),
            Beside::Pad { footprint, pad } => ItemId::Pad { footprint, pad },
        };
        let least = self.rules.design.min_clearance;
        let clearance = self.rules.with(|engine, expr| {
            let clearance = engine.eval_rules(expr, DrcConstraintType::Clearance, Some(a), Some(b), layer);
            if found(engine, &clearance) && clearance.value.has_min() { clearance.value.min() } else { least }
        });
        self.between.insert(key, clearance);
        clearance
    }

    pub(super) fn ordinary_pair(&mut self, net: i32, layer: PcbLayerId, at: V2) -> Option<(i32, i32)> {
        let partner = self.partner_of(net)?;
        let width = self.classes.get(net as usize)?.track_width.value.filter(|&width| width > 0)?.max(self.rules.design.track_min_width);
        let sizes = self.sizes(net, layer, at);
        if sizes.explicit_width {
            return None;
        }
        self.rules.set_track(TRACK_A, net, layer, at, width);
        self.rules.set_track(TRACK_B, partner, layer, at, width);
        let (a, b) = (self.rules.dummy(TRACK_A), self.rules.dummy(TRACK_B));
        let clearance = self.rules.design.min_clearance.max(sizes.clearance);
        self.rules.with(|engine, expr| {
            let gap = engine.eval_rules(expr, DrcConstraintType::DiffPairGap, Some(a), Some(b), layer);
            if found(engine, &gap) && gap.parent_rule.is_some_and(|key| !engine.rules[key].is_implicit()) {
                return None;
            }
            Some((width, if gap.value.has_min() { gap.value.min().max(clearance) } else { clearance }))
        })
    }

    pub(super) fn least_width(&mut self, net: i32, layer: PcbLayerId, at: V2) -> Option<i32> {
        let partner = self.partner_of(net);
        self.rules.set_track(TRACK_A, net, layer, at, DUMMY_WIDTH);
        self.rules.set_track(TRACK_B, partner.unwrap_or(0), layer, at, DUMMY_WIDTH);
        let (a, b) = (self.rules.dummy(TRACK_A), partner.map(|_| self.rules.dummy(TRACK_B)));
        self.rules.with(|engine, expr| {
            let width = engine.eval_rules(expr, DrcConstraintType::TrackWidth, Some(a), b, layer);
            let written = found(engine, &width) && width.parent_rule.is_some_and(|key| !engine.rules[key].is_implicit());
            (written && width.value.has_min()).then(|| width.value.min())
        })
    }

    pub(super) fn sizes_vary(&self) -> bool {
        use DrcConstraintType::*;
        self.has_rule(&[TrackWidth, ViaDiameter, HoleSize, DiffPairGap])
    }

    pub(super) fn via_rule_sites(&self) -> Vec<V2> {
        use DrcConstraintType::{HoleSize, ViaDiameter};
        let local = self.rules.engine.rules.iter().any(|rule| {
            !rule.is_implicit() && rule.condition.as_ref().is_some_and(DrcRuleCondition::has_geometry_dependent_functions)
                && [ViaDiameter, HoleSize].iter().any(|&kind| rule.find_constraint(kind).is_some())
        });
        if !local || self.exact_positions || self.areas.is_empty() {
            return Vec::new();
        }
        let pads = self.rules.board.footprints.iter().flat_map(|fp| fp.pads.iter().map(|pad| pad.pos));
        let mut sites = BTreeMap::new();
        for at in self.areas.iter().map(|area| area.bbox.centre()).chain(pads) {
            let key = self.key(0, F_CU, at, DUMMY_WIDTH / 2, |_| true);
            if !key.inside.is_empty() {
                sites.entry(key.inside).or_insert(at);
            }
        }
        sites.into_values().collect()
    }

    pub(super) fn uniform_sizes(&self, centre: V2, radius: i32) -> bool {
        self.key(0, F_CU, centre, radius + DUMMY_WIDTH / 2, |_| true).exactly_at.is_none()
    }

    pub(super) fn has_disallows(&self) -> bool {
        use crate::libeval::drc_rule::{DRC_DISALLOW_TRACKS, DRC_DISALLOW_VIAS};
        !self.anti_track.is_empty() || self.rules.engine.rules.iter().any(|rule| {
            rule.find_constraint(DrcConstraintType::Disallow).is_some_and(|constraint| {
                !rule.is_implicit() || constraint.disallow_flags & (DRC_DISALLOW_TRACKS | DRC_DISALLOW_VIAS) != 0
            })
        })
    }

    fn has_rule(&self, kinds: &[DrcConstraintType]) -> bool {
        let engine = &self.rules.engine;
        engine.rules.iter().filter(|rule| !rule.is_implicit()).any(|rule| kinds.iter().any(|&kind| rule.find_constraint(kind).is_some()))
    }

    pub(super) fn reference(&mut self, net: i32, layer: PcbLayerId, from: V2) -> Reference {
        Reference { width: self.sizes(net, layer, from).width, plain: self.sizes(net, layer, NOWHERE) }
    }

    pub(super) fn fit(&mut self, net: i32, layer: PcbLayerId, at: V2, reference: Reference, own: (i32, i32, i32)) -> (i32, i32, i32) {
        let here = self.sizes(net, layer, at);
        let pick = |here: i32, reference: i32, own: i32| if here == reference { own } else { here };
        (pick(here.width, reference.width, own.0), pick(here.via_diameter, reference.plain.via_diameter, own.1), pick(here.via_drill, reference.plain.via_drill, own.2))
    }

    pub(super) fn pair_gap(&mut self, net: i32, layer: PcbLayerId, at: V2, reference: Reference, own: i32) -> i32 {
        self.sizes(net, layer, at).pair_gap.filter(|&here| Some(here) != reference.plain.pair_gap).unwrap_or(own)
    }

    pub(super) fn forbidden_by(&mut self, net: i32, layer: PcbLayerId, at: V2, via: bool) -> Option<String> {
        if !self.has_disallows() {
            return None;
        }
        let sizes = self.sizes(net, layer, at);
        let item = if via {
            self.rules.set_via(net, at, Some((sizes.via_diameter, sizes.via_drill)));
            self.rules.dummy(VIA)
        } else {
            self.rules.set_track(TRACK_A, net, layer, at, sizes.width);
            self.rules.dummy(TRACK_A)
        };
        self.rules.with(|engine, expr| {
            let direct = engine.eval_rules(expr, DrcConstraintType::Disallow, Some(item), None, UNDEFINED_LAYER);
            let hole = via.then(|| engine.eval_hole_proxy_rules(expr, DrcConstraintType::Disallow, item, UNDEFINED_LAYER));
            std::iter::once(direct).chain(hole).find_map(|constraint| {
                let rule = &engine.rules[constraint.parent_rule?];
                (constraint.disallow_flags != 0 && found(engine, &constraint) && !rule.is_implicit()).then(|| rule.name.clone())
            })
        })
    }

    fn evaluate_track(&mut self, net: i32, layer: PcbLayerId, at: V2, width: i32) -> bool {
        self.evaluations += 1;
        self.rules.set_track(TRACK_A, net, layer, at, width);
        let a = self.rules.dummy(TRACK_A);
        let keepouts: Vec<ItemId> = self.anti_track.iter().filter(|(_, area)| {
            let mut bbox = area.bbox;
            bbox.inflate_by(width);
            bbox.contains(at)
        }).map(|&(item, _)| item).collect();
        self.rules.with(|engine, expr| {
            let kept_out = keepouts.iter().any(|&keepout| {
                keepout.layer_set(expr.board).contains(layer) && expr.zone_outline(keepout).collide_shape(expr.effective_shape(a, UNDEFINED_LAYER).as_ref(), 0, None, None)
            });
            let constraint = engine.eval_rules(expr, DrcConstraintType::Disallow, Some(a), None, UNDEFINED_LAYER);
            let by_a_rule = constraint.disallow_flags != 0 && found(engine, &constraint) && constraint.parent_rule.is_some_and(|rule| !engine.rules[rule].is_implicit());
            !kept_out && !by_a_rule
        })
    }

    pub(super) fn allows_track(&mut self, net: i32, layer: PcbLayerId, at: V2) -> bool {
        let width = self.sizes(net, layer, at).width;
        self.permits_track(net, layer, at, width)
    }

    pub(super) fn permits_track(&mut self, net: i32, layer: PcbLayerId, at: V2, width: i32) -> bool {
        let key = self.key(net, layer, at, width / 2, |area| area.bans);
        if let Some(&allowed) = self.tracks.get(&key) {
            return allowed;
        }
        let allowed = self.evaluate_track(net, layer, at, width);
        self.tracks.insert(key, allowed);
        allowed
    }

    fn evaluate_via(&mut self, net: i32, at: V2, diameter: i32, drill: i32) -> bool {
        self.evaluations += 1;
        self.rules.set_via(net, at, Some((diameter, drill)));
        let via = self.rules.dummy(VIA);
        self.rules.with(|engine, expr| {
            let direct = engine.eval_rules(expr, DrcConstraintType::Disallow, Some(via), None, UNDEFINED_LAYER);
            let hole = engine.eval_hole_proxy_rules(expr, DrcConstraintType::Disallow, via, UNDEFINED_LAYER);
            [direct, hole].iter().all(|constraint| constraint.disallow_flags == 0 || !found(engine, constraint))
        })
    }

    pub(super) fn fits_via(&mut self, net: i32, at: V2, diameter: i32, drill: i32) -> bool {
        self.rules.set_via(net, at, Some((diameter, drill)));
        let via = self.rules.dummy(VIA);
        self.rules.with(|engine, expr| {
            [(DrcConstraintType::HoleSize, drill), (DrcConstraintType::ViaDiameter, diameter)].into_iter().all(|(kind, size)| {
                let limit = engine.eval_rules(expr, kind, Some(via), None, UNDEFINED_LAYER);
                !found(engine, &limit)
                    || (!limit.value.has_min() || size >= limit.value.min()) && (!limit.value.has_max() || size <= limit.value.max())
            })
        })
    }

    pub(super) fn allows_via(&mut self, net: i32, at: V2) -> bool {
        let sizes = self.sizes(net, F_CU, at);
        self.permits_via(net, at, sizes.via_diameter, sizes.via_drill)
    }

    pub(super) fn permits_via(&mut self, net: i32, at: V2, diameter: i32, drill: i32) -> bool {
        let key = self.key(net, UNDEFINED_LAYER, at, diameter / 2, |area| area.bans);
        if let Some(&allowed) = self.vias.get(&key) {
            return allowed;
        }
        let allowed = self.evaluate_via(net, at, diameter, drill);
        self.vias.insert(key, allowed);
        allowed
    }

    pub(super) fn order(&self, connections: &[Connection], intent: Option<&super::pcb_route_intent::DesignIntent>) -> Vec<usize> {
        let ways: Vec<(i32, i64)> = connections.iter().map(|connection| (connection.net, connection.length)).collect();
        let mut order = rank(&self.nets, &ways);
        if let Some(intent) = intent {
            order.sort_by_key(|&index| intent.tier(&connections[index]));
        }
        order
    }

    pub(super) fn json(&self) -> Value {
        let name = |net: i32| usize::try_from(net).ok().and_then(|net| self.names.get(net)).map_or("", String::as_str);
        let nets: Vec<Value> = self
            .nets
            .values()
            .map(|spec| {
                let mut entry = Map::new();
                entry.insert("net".into(), json!(name(spec.net)));
                entry.insert("class".into(), json!(spec.class));
                if let Some(partner) = spec.partner {
                    entry.insert("partner".into(), json!(name(partner)));
                }
                if !spec.length.is_empty() {
                    entry.insert("length".into(), spec.length.iter().map(window_json).collect());
                }
                if let Some(skew) = &spec.skew {
                    let mut window = window_json(&skew.window);
                    window["within_pair"] = json!(skew.within_pair);
                    entry.insert("skew".into(), window);
                }
                if let Some(max) = spec.via_count_max {
                    entry.insert("via_count_max".into(), json!(max));
                }
                Value::Object(entry)
            })
            .collect();
        json!({ "order": self.ways.iter().map(|&(net, _)| name(net)).collect::<Vec<_>>(), "nets": nets })
    }
}

#[cfg(test)]
mod tests;
