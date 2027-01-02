use std::collections::{BTreeMap, BTreeSet, HashMap};

use rayon::prelude::*;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{ConstraintOption, DrcConstraintType, DrcImplicitSource, Severity};
use crate::pcb::board::Board;
use crate::pcb::component_class::{combined_component_classes, ComponentClassSettings};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::expr::item::ItemId;
use crate::pcb::expr::{ExprBoard, matches_in_order};
use crate::pcb::footprint_bbox::{compute_bounding_box, BoardVisibility};
use crate::pcb::impedance::{track_impedance, NoImpedance, TrackImpedance};
use crate::pcb::layer::{copper_stack, PcbLayerId};
use crate::pcb::track::{BoardTrack, Track};

use super::code::DrcCode;
use super::dp_suffix::match_dp_suffix;
use super::engine::{Constraint, DrcEngine, RulesError};
use super::job::DrcBoard;
use super::matched_length::{connection, length_records, matched_rules};
use crate::pcb::length_delay::length_delay_calculation::LengthDelayCalculation;

pub struct NetRulesInput {
    pub nets: Vec<i32>,
    pub every_net: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub min: Option<i32>,
    pub opt: Option<i32>,
    pub max: Option<i32>,
    pub time: bool,
    pub rule: String,
    pub from: [Option<Origin>; 3],
    pub winner: Origin,
    pub layers: Vec<PcbLayerId>,
    pub assumed_layers: Vec<PcbLayerId>,
    pub items: usize,
    pub item: Option<Kiid>,
    pub with: Vec<i32>,
    pub unchecked: Option<String>,
    pub actual: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    CustomRule { index: usize, name: String },
    NetClass { class: String, field: &'static str },
    TuningProfile { name: String },
    BoardSetup { setting: &'static str },
    Item { text: String },
    Other { text: String },
}

pub struct NetRules {
    pub net: i32,
    pub class: String,
    pub partner: Option<i32>,
    pub routed: bool,
    pub width: Vec<Answer>,
    pub clearance: Vec<Answer>,
    pub gap: Vec<Answer>,
    pub length: Vec<Answer>,
    pub impedance: Option<ImpedanceTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImpedanceTarget {
    pub ohms: f64,
    pub profile: String,
    pub class: String,
    pub pair: bool,
    pub layers: Vec<ProfileLayer>,
    pub estimates: Vec<Estimate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProfileLayer {
    pub layer: PcbLayerId,
    pub width: i32,
    pub gap: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub layer: PcbLayerId,
    pub width: i32,
    pub gap: Option<i32>,
    pub result: Result<TrackImpedance, NoImpedance>,
}

#[derive(Hash, PartialEq, Eq)]
struct Key {
    min: Option<i32>,
    opt: Option<i32>,
    max: Option<i32>,
    time: bool,
    rule: String,
    winner: Origin,
    from: [Option<Origin>; 3],
    unchecked: Option<String>,
}

fn quoted_in(text: &str) -> Option<String> {
    let start = text.find('\'')?;
    let rest = &text[start + 1..];
    let end = rest.rfind('\'')?;
    Some(rest[..end].replace("\\'", "'"))
}

fn first_custom(engine: &DrcEngine) -> usize {
    engine.rules.iter().position(|rule| !rule.is_implicit()).unwrap_or(engine.rules.len())
}

fn board_setup_setting(ty: DrcConstraintType, field: usize) -> Origin {
    let setting = match (ty, field) {
        (DrcConstraintType::TrackWidth, 0) => "min_track_width",
        (DrcConstraintType::DiffPairGap, 0) => "min_clearance",
        (DrcConstraintType::Clearance, 0) => "min_clearance",
        _ => return Origin::Other { text: "Board Setup".to_owned() },
    };
    Origin::BoardSetup { setting }
}

fn origin_of(engine: &DrcEngine, rule: usize, ty: DrcConstraintType, field: usize) -> Origin {
    let source = &engine.rules[rule];
    if !source.is_implicit() {
        return Origin::CustomRule { index: rule - first_custom(engine), name: source.name.clone() };
    }
    match source.implicit_source {
        DrcImplicitSource::NetClass => {
            if field == 0 && matches!(ty, DrcConstraintType::TrackWidth | DrcConstraintType::DiffPairGap) {
                return board_setup_setting(ty, field);
            }
            let condition = source.condition.as_ref().map(|condition| condition.expression()).unwrap_or_default();
            let field_name = match ty {
                DrcConstraintType::TrackWidth if condition.contains("inDiffPair") => "diff_pair_width",
                DrcConstraintType::TrackWidth => "track_width",
                DrcConstraintType::DiffPairGap => "diff_pair_gap",
                DrcConstraintType::Clearance if condition.contains("isCoupledDiffPair") => "diff_pair_gap",
                DrcConstraintType::Clearance => "clearance",
                _ => return Origin::Other { text: source.name.clone() },
            };
            let class = quoted_in(&source.name).unwrap_or_else(|| source.name.clone());
            Origin::NetClass { class, field: field_name }
        }
        DrcImplicitSource::TuningProfile => Origin::TuningProfile { name: quoted_in(&source.name).unwrap_or_else(|| source.name.clone()) },
        DrcImplicitSource::BoardSetupConstraint => board_setup_setting(ty, field),
        DrcImplicitSource::Keepout => Origin::Item { text: source.name.clone() },
        _ => Origin::Other { text: source.name.clone() },
    }
}

fn local_origin(constraint: &Constraint) -> Origin {
    if constraint.name == "board minimum" {
        Origin::BoardSetup { setting: "min_clearance" }
    } else {
        Origin::Item { text: constraint.name.clone() }
    }
}

fn origins(engine: &DrcEngine, constraint: &Constraint, found: [Option<usize>; 3]) -> [Option<Origin>; 3] {
    let value = constraint.value;
    let present = [value.has_min(), value.has_opt(), value.has_max()];
    let mut out = [None, None, None];
    for field in 0..3 {
        out[field] = found[field].map(|rule| origin_of(engine, rule, constraint.ty, field));
        if present[field] && out[field].is_none() && constraint.parent_rule.is_none() && field == 0 {
            out[field] = Some(local_origin(constraint));
        }
    }
    out
}

fn winner(engine: &DrcEngine, constraint: &Constraint, from: &[Option<Origin>; 3]) -> Origin {
    for field in [1, 0, 2] {
        if let Some(origin) = &from[field] {
            return origin.clone();
        }
    }
    constraint.parent_rule.map_or_else(|| local_origin(constraint), |rule| origin_of(engine, rule, constraint.ty, 0))
}

fn time_domain(constraint: &Constraint) -> bool {
    constraint.options >> ConstraintOption::TimeDomain as u8 & 1 == 1
}

fn unchecked(engine: &DrcEngine, design: &BoardDesignSettings, constraint: &Constraint, code: DrcCode, no_limit: bool) -> Option<String> {
    if constraint.severity(engine) == Severity::Ignore {
        Some("The rule's severity is ignore.".to_string())
    } else if design.ignore(code) {
        Some("This test is ignored in Board Setup.".to_string())
    } else if no_limit {
        Some("No limit to check.".to_string())
    } else {
        None
    }
}

fn answer(
    engine: &DrcEngine,
    design: &BoardDesignSettings,
    constraint: &Constraint,
    found: [Option<usize>; 3],
    code: DrcCode,
    layer: PcbLayerId,
    real: bool,
    item: Option<Kiid>,
    items: usize,
    with: Vec<i32>,
    actual: Option<f64>,
) -> Answer {
    let value = constraint.value;
    let no_limit = matches!(constraint.ty, DrcConstraintType::TrackWidth | DrcConstraintType::DiffPairGap)
        && (!value.has_min() || value.min() <= 0)
        && (!value.has_max() || value.max() <= 0);
    let from = origins(engine, constraint, found);
    Answer {
        min: value.has_min().then(|| value.min()),
        opt: value.has_opt().then(|| value.opt()),
        max: value.has_max().then(|| value.max()),
        time: time_domain(constraint),
        rule: constraint.name(engine),
        winner: winner(engine, constraint, &from),
        from,
        layers: real.then_some(layer).into_iter().collect(),
        assumed_layers: (!real).then_some(layer).into_iter().collect(),
        items,
        item,
        with,
        unchecked: unchecked(engine, design, constraint, code, no_limit),
        actual,
    }
}

fn key_of(answer: &Answer) -> Key {
    Key {
        min: answer.min,
        opt: answer.opt,
        max: answer.max,
        time: answer.time,
        rule: answer.rule.clone(),
        winner: answer.winner.clone(),
        from: answer.from.clone(),
        unchecked: answer.unchecked.clone(),
    }
}

fn merge_answer(groups: &mut HashMap<Key, Answer>, mut answer: Answer) {
    let key = key_of(&answer);
    match groups.get_mut(&key) {
        Some(kept) => {
            kept.items += answer.items;
            if kept.item.is_none() {
                kept.item = answer.item;
            }
            for layer in answer.layers.drain(..) {
                if !kept.layers.contains(&layer) {
                    kept.layers.push(layer);
                }
            }
            for layer in answer.assumed_layers.drain(..) {
                if !kept.assumed_layers.contains(&layer) {
                    kept.assumed_layers.push(layer);
                }
            }
            for net in answer.with.drain(..) {
                if !kept.with.contains(&net) {
                    kept.with.push(net);
                }
            }
        }
        None => {
            groups.insert(key, answer);
        }
    }
}

fn ordered(groups: HashMap<Key, Answer>) -> Vec<Answer> {
    let mut answers: Vec<Answer> = groups.into_values().collect();
    for answer in &mut answers {
        answer.layers.sort();
        answer.assumed_layers.sort();
        answer.with.sort_unstable();
    }
    answers.sort_by(|a, b| b.items.cmp(&a.items)
        .then_with(|| b.min.cmp(&a.min))
        .then_with(|| a.rule.cmp(&b.rule))
        .then_with(|| a.layers.cmp(&b.layers))
        .then_with(|| a.assumed_layers.cmp(&b.assumed_layers))
        .then_with(|| a.with.cmp(&b.with)));
    answers
}

#[derive(Default)]
struct Copper {
    items: Vec<ItemId>,
    tracks: BTreeMap<PcbLayerId, Vec<ItemId>>,
}

fn copper_by_net(board: &Board) -> HashMap<i32, Copper> {
    let mut nets = HashMap::<i32, Copper>::new();
    for (footprint, fp) in board.footprints.iter().enumerate() {
        for (pad, data) in fp.pads.iter().enumerate() {
            if data.net > 0 && data.padstack.layer_set.copper_only().any() {
                nets.entry(data.net).or_default().items.push(ItemId::Pad { footprint: footprint as u32, pad: pad as u32 });
            }
        }
    }
    for (index, item) in board.tracks.iter().enumerate() {
        if item.net() <= 0 { continue; }
        let id = ItemId::Track(index as u32);
        let net = nets.entry(item.net()).or_default();
        if let BoardTrack::Track(track) = item {
            if !track.layer.is_copper() { continue; }
            net.tracks.entry(track.layer).or_default().push(id);
        }
        net.items.push(id);
    }
    nets
}

fn partner_by_name(board: &Board, net: i32) -> Option<(i32, i32)> {
    let (polarity, coupled, _) = match_dp_suffix(board.net_name(net));
    if polarity == 0 {
        return None;
    }
    let coupled = board.nets.iter().position(|name| *name == coupled)? as i32;
    Some(if polarity > 0 { (net, coupled) } else { (coupled, net) })
}

fn width_answers(engine: &DrcEngine, expr: &ExprBoard, net: i32, layers: &[PcbLayerId], tracks: &BTreeMap<PcbLayerId, Vec<ItemId>>, probes: &HashMap<(i32, PcbLayerId), ItemId>) -> Vec<Answer> {
    let mut groups = HashMap::new();
    for &layer in layers {
        let real = tracks.get(&layer).map(Vec::as_slice).unwrap_or_default();
        if real.is_empty() {
            let item = probes[&(net, layer)];
            let (constraint, found) = engine.eval_rules_with_origins(expr, DrcConstraintType::TrackWidth, Some(item), None, layer);
            if !constraint.is_null() {
                merge_answer(&mut groups, answer(engine, expr.design, &constraint, found, DrcCode::TrackWidth, layer, false, None, 0, Vec::new(), None));
            }
        } else {
            for &item in real {
                let (constraint, found) = engine.eval_rules_with_origins(expr, DrcConstraintType::TrackWidth, Some(item), None, layer);
                if !constraint.is_null() {
                    let uuid = Some(item.uuid(expr.board));
                    merge_answer(&mut groups, answer(engine, expr.design, &constraint, found, DrcCode::TrackWidth, layer, true, uuid, 1, Vec::new(), None));
                }
            }
        }
    }
    ordered(groups)
}

fn item_dependent(engine: &DrcEngine, kind: DrcConstraintType) -> bool {
    engine.rules.iter().any(|rule| {
        !rule.is_implicit() && rule.find_constraint(kind).is_some() && rule.condition.as_ref().is_some_and(|condition| !condition.reads_only_item_classes())
    })
}

#[derive(Clone, Copy)]
struct Sample {
    item: ItemId,
    net: i32,
    routed: bool,
}

struct LayerSamples {
    layer: PcbLayerId,
    own: HashMap<i32, Vec<Sample>>,
    peers: Vec<Vec<Sample>>,
    zones: Vec<Sample>,
}

fn samples(engine: &DrcEngine, expr: &ExprBoard, layer: PcbLayerId, nets: &HashMap<i32, Copper>, probes: &HashMap<(i32, PcbLayerId), ItemId>, detail: bool) -> LayerSamples {
    let conditions: Vec<_> = engine.rules.iter()
        .filter(|rule| !rule.is_implicit() && rule.find_constraint(DrcConstraintType::Clearance).is_some())
        .filter_map(|rule| rule.condition.as_ref()).collect();
    let zones: Vec<_> = expr.board.zones.iter().enumerate()
        .filter(|(_, zone)| !zone.is_rule_area && zone.net > 0 && zone.layers.contains(layer))
        .map(|(i, zone)| Sample { item: ItemId::Zone(i as u32), net: zone.net, routed: true })
        .collect();
    let pairwise = conditions.iter().any(|condition| condition.ucode().is_none_or(|code| code.resolver().reads_peer_identity()));
    let by_item = conditions.iter().any(|condition| !condition.reads_only_item_classes());
    let mut kinds = BTreeMap::new();
    if !conditions.is_empty() && !pairwise {
        for item in nets.values().filter_map(|n| n.tracks.get(&layer)).flatten().copied()
            .chain(probes.get(&(1, layer)).copied()).chain(zones.iter().map(|z| z.item))
        {
            let drop = matches!(item.view(expr.board), crate::properties::ItemRef::Zone(zone) if zone.teardrop_type != crate::pcb::zone::TeardropType::None);
            kinds.entry((item.kicad_type(expr.board), item.layer(expr.board), drop)).or_insert(item);
        }
    }
    let mut own = HashMap::new();
    let mut peers = BTreeMap::<_, Vec<Sample>>::new();
    let empty = BTreeMap::new();
    for net in 1..expr.board.net_count() as i32 {
        let tracks = nets.get(&net).map(|n| &n.tracks).unwrap_or(&empty);
        let routed = tracks.contains_key(&layer);
        let mut seen = BTreeSet::new();
        let mut outcomes = BTreeSet::new();
        for &item in layer_items(tracks, layer, &probes[&(net, layer)], by_item || !conditions.is_empty()) {
            let ty = if conditions.is_empty() { 0 } else { item.kicad_type(expr.board) };
            if !by_item && !seen.insert(ty) { continue; }
            let mut matches = Vec::new();
            for condition in &conditions {
                for &peer in kinds.values() {
                    matches.push(matches_in_order(condition, expr, item, peer, DrcConstraintType::Clearance as i32, layer));
                }
            }
            if by_item && !pairwise && !outcomes.insert((ty, matches.clone())) { continue; }
            let sample = Sample { item, net, routed };
            own.entry(net).or_insert_with(Vec::new).push(sample);
            let class = expr.effective_net_class(item).shared_name();
            let key = (class, ty, matches, routed, (detail || pairwise).then_some(net), (pairwise && by_item).then_some(item));
            let group = peers.entry(key).or_default();
            if group.len() < 3 { group.push(sample); }
        }
    }
    LayerSamples { layer, own, peers: peers.into_values().collect(), zones }
}

fn layer_items<'a>(tracks: &'a BTreeMap<PcbLayerId, Vec<ItemId>>, layer: PcbLayerId, probe: &'a ItemId, all: bool) -> &'a [ItemId] {
    match tracks.get(&layer) {
        Some(items) if all => items,
        Some(items) if !items.is_empty() => &items[..1],
        _ => std::slice::from_ref(probe),
    }
}

fn gap_answers(engine: &DrcEngine, expr: &ExprBoard, net: i32, pair: Option<(i32, i32)>, layers: &[PcbLayerId], tracks: &BTreeMap<PcbLayerId, Vec<ItemId>>, partner_tracks: &BTreeMap<PcbLayerId, Vec<ItemId>>, probes: &HashMap<(i32, PcbLayerId), ItemId>) -> Vec<Answer> {
    let mut groups = HashMap::new();
    let Some((p, n)) = pair else { return Vec::new() };
    let partner = if p == net { n } else { p };
    let all = item_dependent(engine, DrcConstraintType::DiffPairGap);
    for &layer in layers {
        let real = tracks.contains_key(&layer) && partner_tracks.contains_key(&layer);
        for &own in layer_items(tracks, layer, &probes[&(net, layer)], all) {
            for &other in layer_items(partner_tracks, layer, &probes[&(partner, layer)], all) {
                let (a, b) = if p == net { (own, other) } else { (other, own) };
                let (constraint, found) = engine.eval_rules_with_origins(expr, DrcConstraintType::DiffPairGap, Some(a), Some(b), layer);
                if !constraint.is_null() {
                    merge_answer(&mut groups, answer(engine, expr.design, &constraint, found, DrcCode::DiffPairGapOutOfRange, layer, real, real.then(|| own.uuid(expr.board)), usize::from(real) * 2, Vec::new(), None));
                }
            }
        }
    }
    ordered(groups)
}

fn clearance_answers(engine: &DrcEngine, expr: &ExprBoard, net: i32, partner: Option<i32>, samples: &[LayerSamples], items: &[ItemId]) -> Vec<Answer> {
    let mut groups: HashMap<Key, Answer> = HashMap::new();
    for layer_samples in samples {
        let layer = layer_samples.layer;
        let partners = partner.and_then(|code| layer_samples.own.get(&code)).into_iter().flatten();
        let others = layer_samples.peers.iter().filter_map(|group| group.iter().find(|other| other.net != net && Some(other.net) != partner));
        let zones = layer_samples.zones.iter().filter(|other| other.net != net);
        for other in others.chain(partners).chain(zones) {
            for own in &layer_samples.own[&net] {
                let real = own.routed && other.routed;
                let (constraint, found) = engine.eval_rules_with_origins(expr, DrcConstraintType::Clearance, Some(own.item), Some(other.item), layer);
                if !constraint.is_null() {
                    merge_answer(&mut groups, answer(engine, expr.design, &constraint, found, DrcCode::Clearance, layer, real, real.then(|| own.item.uuid(expr.board)), usize::from(real) * 2, vec![other.net], None));
                }
            }
        }
    }
    let pair_keys: BTreeSet<(String, Option<i32>)> = groups.values().map(|answer| (answer.rule.clone(), answer.min)).collect();
    let mut singles = Vec::new();
    for &item in items {
        let layer = item.layer(expr.board);
        let (constraint, found) = engine.eval_rules_with_origins(expr, DrcConstraintType::Clearance, Some(item), None, layer);
        if constraint.is_null() {
            continue;
        }
        let from = origins(engine, &constraint, found);
        let item_origin = from.iter().flatten().any(|origin| matches!(origin, Origin::Item { .. })) || constraint.parent_rule.is_none() && constraint.name != "board minimum";
        if item_origin || !pair_keys.contains(&(constraint.name(engine), constraint.value.has_min().then(|| constraint.value.min()))) {
            singles.push(answer(engine, expr.design, &constraint, found, DrcCode::Clearance, layer, true, Some(item.uuid(expr.board)), 1, Vec::new(), None));
        }
    }
    for one in singles {
        merge_answer(&mut groups, one);
    }
    ordered(groups)
}

fn length_answers(engine: &DrcEngine, expr: &ExprBoard, calculation: &LengthDelayCalculation, net: i32, probes: &HashMap<(i32, PcbLayerId), ItemId>, layers: &[PcbLayerId], items: &[ItemId]) -> Vec<Answer> {
    let mut groups = HashMap::new();
    if items.is_empty() {
        let layer = layers[0];
        let probe = probes[&(net, layer)];
        let (constraint, found) = engine.eval_rules_with_origins(expr, DrcConstraintType::Length, Some(probe), None, layer);
        if !constraint.is_null() {
            merge_answer(&mut groups, answer(engine, expr.design, &constraint, found, DrcCode::LengthOutOfRange, layer, false, None, 0, Vec::new(), None));
        }
        return ordered(groups);
    }
    let mut by_rule: BTreeMap<usize, Vec<ItemId>> = BTreeMap::new();
    for &item in items {
        for rule in matched_rules(engine, expr, item) {
            by_rule.entry(rule).or_default().push(item);
        }
    }
    let tuning_items = length_records(expr, by_rule.values().flatten());
    for (rule, rule_items) in by_rule {
        let Some(source) = engine.rules[rule].find_constraint(DrcConstraintType::Length) else { continue };
        let constraint = Constraint {
            ty: source.ty,
            value: source.value,
            disallow_flags: source.disallow_flags,
            zone_connection: source.zone_connection,
            implicit_min: source.implicit_min,
            parent_rule: Some(rule),
            name: source.name().to_string(),
            options: source.options(),
        };
        let measured = connection(expr, calculation, &tuning_items, net, rule_items.clone());
        let actual = if time_domain(&constraint) { measured.total_delay } else { measured.total };
        let found = [source.value.has_min().then_some(rule), source.value.has_opt().then_some(rule), source.value.has_max().then_some(rule)];
        let layer = rule_items.first().map(|item| item.layer(expr.board)).unwrap_or(layers[0]);
        let item = rule_items.first().map(|item| item.uuid(expr.board));
        merge_answer(&mut groups, answer(engine, expr.design, &constraint, found, DrcCode::LengthOutOfRange, layer, true, item, rule_items.len(), Vec::new(), Some(actual)));
    }
    ordered(groups)
}

fn impedance(expr: &ExprBoard, net: i32, partner: Option<i32>, tracks: &BTreeMap<PcbLayerId, Vec<ItemId>>, every_net: bool) -> Option<ImpedanceTarget> {
    let class = expr.net_settings.effective_net_class(expr.board.net_name(net));
    if !class.has_tuning_profile() {
        return None;
    }
    let profile = expr.design.tuning_profiles.iter().find(|profile| profile.profile_name == class.tuning_profile && profile.target_impedance > 0.0)?;
    let pair = partner.is_some();
    let gap = pair.then(|| class.diff_pair_gap.get()).filter(|&gap| gap > 0);
    let mut estimates = Vec::new();
    if every_net {
        for (&layer, items) in tracks {
            let real: Vec<&Track> = items
                .iter()
                .filter_map(|item| match item.view(expr.board) {
                    crate::properties::ItemRef::Track(track) => Some(track),
                    _ => None,
                })
                .collect();
            let Some(longest) = real.iter().max_by_key(|track| (track.end - track.start).squared_euclidean_norm()) else { continue };
            let at = V2::new(longest.start.x.midpoint(longest.end.x), longest.start.y.midpoint(longest.end.y));
            estimates.push(Estimate { layer, width: longest.width, gap, result: track_impedance(expr.board, layer, longest.width, gap, at) });
        }
    }
    Some(ImpedanceTarget {
        ohms: profile.target_impedance,
        profile: profile.profile_name.clone(),
        class: class.tuning_profile_parent.clone(),
        pair,
        layers: profile
            .track_propagation_entries
            .iter()
            .map(|entry| ProfileLayer { layer: entry.signal_layer, width: entry.width, gap: entry.diff_pair_gap })
            .collect(),
        estimates,
    })
}

pub fn net_rules(drc: &DrcBoard, rules_text: Option<&str>, rules_file: &str, input: NetRulesInput) -> Result<Vec<NetRules>, RulesError> {
    let source = &drc.board;
    let copper = copper_stack(source.copper_layer_count);
    let partners: HashMap<i32, Option<(i32, i32)>> = input.nets.iter().map(|&net| (net, partner_by_name(source, net))).collect();
    let bbox = compute_bounding_box(source, &BoardVisibility::default(), false, true);
    let x = (i64::from(bbox.right()) + 50_000_000).clamp(i64::from(i32::MIN) + 1_000_000, i64::from(i32::MAX) - 2_000_000) as i32;
    let y = bbox.center().y;
    let first_probe = source.tracks.len();
    let mut probed = source.clone();
    let mut probes = HashMap::new();
    for net in 1..source.net_count() as i32 {
        let class = drc.net_settings.effective_net_class(source.net_name(net));
        let width = class.track_width.get().max(1);
        for &layer in &copper {
            let index = probed.tracks.len() as u32;
            probes.insert((net, layer), ItemId::Track(index));
            probed.tracks.push(BoardTrack::Track(Track {
                start: V2::new(x, y),
                mid: None,
                end: V2::new(x.saturating_add(1_000_000), y),
                width,
                layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net,
                locked: false,
                uuid: Kiid::random(),
            }));
        }
    }
    let mut expr = ExprBoard::new(&probed, &drc.design, &drc.net_settings, &drc.connectivity);
    expr.set_transient_tracks_from(first_probe);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(drc.project.as_ref()));
    expr.set_component_classes(classes);
    let (engine, error) = DrcEngine::with_rules_text(&expr, rules_text, rules_file);
    if let Some(error) = error {
        return Err(error);
    }
    let board = expr.board;
    let nets = copper_by_net(source);
    let empty = Copper::default();
    let has_length = engine.rules.iter().any(|rule| rule.find_constraint(DrcConstraintType::Length).is_some());
    if has_length {
        expr.rebuild_from_to_cache();
    }
    let samples = copper.par_iter().map(|&layer| samples(&engine, &expr, layer, &nets, &probes, input.every_net)).collect::<Vec<_>>();
    let answers: Vec<NetRules> = input
        .nets
        .par_iter()
        .map(|&net| {
            let own = nets.get(&net).unwrap_or(&empty);
            let tracks = &own.tracks;
            let pair = partners[&net];
            let partner = pair.map(|(p, n)| if p == net { n } else { p });
            let partner_tracks = &partner.and_then(|partner| nets.get(&partner)).unwrap_or(&empty).tracks;
            NetRules {
                net,
                class: expr.net_settings.effective_net_class(board.net_name(net)).name(),
                partner,
                routed: tracks.values().any(|items| !items.is_empty()),
                width: width_answers(&engine, &expr, net, &copper, tracks, &probes),
                clearance: clearance_answers(&engine, &expr, net, partner, &samples, &own.items),
                gap: gap_answers(&engine, &expr, net, pair, &copper, tracks, partner_tracks, &probes),
                length: if has_length { length_answers(&engine, &expr, &drc.state.length_calculation, net, &probes, &copper, &own.items) } else { Vec::new() },
                impedance: impedance(&expr, net, partner, tracks, input.every_net),
            }
        })
        .collect();
    Ok(answers)
}
