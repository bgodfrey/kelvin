// Port of KiCad 10.0.8 pcbnew/drc/drc_engine.cpp (InitEngine, loadImplicitRules, loadRules, compileRules, the
// constraint queries and the error limits) and pcbnew/drc/drc_engine.h.

use crate::pcb::board::indices;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::libeval::drc_rule::{
    DrcConstraint, DrcConstraintType, DrcImplicitSource, DrcRule, DrcRuleCondition, MinOptMax, Reporter, Severity,
    ZoneConnection, DRC_DISALLOW_FOOTPRINTS, DRC_DISALLOW_PADS, DRC_DISALLOW_TRACKS, DRC_DISALLOW_VIAS, DRC_DISALLOW_ZONES,
};
use crate::libeval::drc_rule::is_component_class_selector;
use crate::libeval::drc_rules_parser::DrcRulesParser;
use crate::libeval::dsn::DsnParseError;
use crate::kiid::Kiid;
use crate::geom::box2::Box2I;
use crate::libeval::layers::LayerSet;

use crate::pcb::text_cross_refs::convert_cross_references_to_kiids;
use crate::font::strings::{escape_html, expand_text_vars, ExpandFlags};
use super::super::board::Board;
use super::super::design_settings::BoardDesignSettings;
use super::super::text_vars::board_resolve;
use super::super::expr::item::ItemId;
use super::super::expr::sharded::ShardedMap;
use super::super::expr::{ExprBoard, LayerChoices, PcbExpr, PcbExprHost};
use super::super::layer::{Lset, PcbLayerId, B_SILKS, F_SILKS};
use super::super::length_delay::tuning_profiles::ProfileType;
use super::super::netclass::NetClass;
use super::super::units::mm_to_iu;
use super::super::zone::Zone;
use super::code::DrcCode;
use super::item_props::is_keepout_zone;

const RULE_MEMO_LIMIT: usize = 250_000;
const MEMOISED_ANSWERS: usize = 4;
pub const ERROR_LIMIT: i32 = 199;
pub const EXTENDED_ERROR_LIMIT: i32 = 499;

const CONSTRAINT_TYPE_COUNT: usize = DrcConstraintType::HoleAspectRatio as usize + 1;
const DRC_CODE_COUNT: usize = DrcCode::COUNT + 1;

pub type ErrorLimits = [i32; DRC_CODE_COUNT];

pub struct EngineConstraint {
    pub rule: usize,
    pub index: usize,
    pub layer_test: Lset,
    pub implicit_keepout_zone: Option<ItemId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    pub ty: DrcConstraintType,
    pub value: MinOptMax<i32>,
    pub disallow_flags: i32,
    pub zone_connection: ZoneConnection,
    pub implicit_min: bool,
    pub parent_rule: Option<usize>,
    pub name: String,
    pub options: u8,
}

impl Constraint {
    pub fn new(ty: DrcConstraintType) -> Constraint {
        Constraint {
            ty,
            value: MinOptMax::default(),
            disallow_flags: 0,
            zone_connection: ZoneConnection::Inherited,
            implicit_min: false,
            parent_rule: None,
            name: String::new(),
            options: 0,
        }
    }

    pub fn name(&self, engine: &DrcEngine) -> String {
        match self.parent_rule {
            Some(rule) => engine.rules[rule].constraint_name(),
            None => self.name.clone(),
        }
    }

    pub fn severity(&self, engine: &DrcEngine) -> Severity {
        self.parent_rule.map_or(Severity::Undefined, |rule| engine.rules[rule].severity)
    }

    pub fn is_null(&self) -> bool {
        self.ty == DrcConstraintType::Null
    }
}

#[derive(Debug)]
pub enum RulesError {
    Parse(DsnParseError),
    Compile { rule: String, expression: String },
}

impl std::fmt::Display for RulesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RulesError::Parse(error) => write!(f, "{error}"),
            RulesError::Compile { rule, expression } => write!(f, "rule '{rule}': cannot compile '{expression}'"),
        }
    }
}

pub struct DrcEngine {
    pub rules: Vec<DrcRule<PcbExpr>>,
    constraint_map: Vec<Vec<EngineConstraint>>,
    pub(crate) has_explicit_clearance_rules: bool,
    memoised_types: [Option<Vec<usize>>; 2],
    pub(crate) rule_memo: super::super::expr::sharded::ShardedMap<super::eval::RuleMemoKey, Constraint>,
    rule_memo_size: std::sync::atomic::AtomicUsize,
    pub(crate) has_diff_pair_clearance_overrides: bool,
    pub has_geometry_dependent_rules: bool,
    pub(crate) netclass_clearances: HashMap<String, (i32, Option<usize>)>,
    pub(crate) kicad11: bool,
    pub(crate) own_clearance_cache: ShardedMap<(Kiid, PcbLayerId), i32>,
    error_limits: Mutex<ErrorLimits>,
    unlimited_errors: bool,
    zone_marker_paths_skipped: bool,
    ignored_providers_skipped: bool,
    run_caches: Option<Arc<super::cache::RunCaches>>,
    keepout_zones: HashMap<usize, ItemId>,
    silk_carry: Option<super::silk_clearance::SilkCarry>,
    silk_hits: Option<Mutex<Option<Arc<super::silk_clearance::SilkHits>>>>,
    mask_carry: Option<super::solder_mask::memo::MaskCarry>,
    mask_memo: Option<Mutex<Option<super::solder_mask::memo::MaskMemo>>>,
    board_max_clearances: Option<super::cache::MaxClearances>,
    examined_tracks: Option<Arc<HashSet<Kiid>>>,
    examined_nets: Option<Arc<HashSet<i32>>>,
    examined_items: Option<Arc<HashSet<Kiid>>>,
    examined_near: Option<Arc<Vec<Box2I>>>,
    examined_layers: Option<Lset>,
    examined_zones: Option<Arc<HashSet<Kiid>>>,
    examined_local_items: Option<Arc<HashSet<Kiid>>>,
}

impl DrcEngine {
    pub fn new(board: &ExprBoard, rules_path: Option<&Path>) -> (DrcEngine, Option<RulesError>) {
        let text = rules_path.and_then(|path| std::fs::read(path).ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let source = rules_path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
        DrcEngine::with_rules_text(board, text.as_deref(), &source)
    }

    pub fn with_rules_text(board: &ExprBoard, rules: Option<&str>, source: &str) -> (DrcEngine, Option<RulesError>) {
        let expanded = rules.map(|text| expand_rules_text(board.board, text));
        let expanded = if board.board.kicad11.is_some() { expanded.map(|text| text.replace("(constraint line_width", "(constraint text_thickness")) } else { expanded };
        DrcEngine::with_unexpanded_rules_text(board, expanded.as_deref(), source)
    }

    pub fn with_unexpanded_rules_text(board: &ExprBoard, rules: Option<&str>, source: &str) -> (DrcEngine, Option<RulesError>) {
        let mut engine = DrcEngine {
            rules: Vec::new(),
            constraint_map: (0..CONSTRAINT_TYPE_COUNT).map(|_| Vec::new()).collect(),
            has_explicit_clearance_rules: false,
            memoised_types: [None, None],
            rule_memo: Default::default(),
            rule_memo_size: std::sync::atomic::AtomicUsize::new(0),
            has_diff_pair_clearance_overrides: false,
            has_geometry_dependent_rules: false,
            netclass_clearances: HashMap::new(),
            kicad11: board.board.kicad11.is_some(),
            own_clearance_cache: ShardedMap::default(),
            error_limits: Mutex::new([ERROR_LIMIT; DRC_CODE_COUNT]),
            unlimited_errors: false,
            zone_marker_paths_skipped: false,
            ignored_providers_skipped: false,
            run_caches: None,
            keepout_zones: HashMap::new(),
            silk_carry: None,
            silk_hits: None,
            mask_carry: None,
            mask_memo: None,
            board_max_clearances: None,
            examined_tracks: None,
            examined_nets: None,
            examined_items: None,
            examined_near: None,
            examined_layers: None,
            examined_zones: None,
            examined_local_items: None,
        };
        engine.load_implicit_rules(board);
        let loaded = rules.map_or(Ok(()), |text| engine.load_rules(text, source, &board.layer_choices)).and_then(|()| engine.compile_rules());
        let error = loaded.err();
        if error.is_some() {
            engine.rules.clear();
            engine.keepout_zones.clear();
            engine.constraint_map.iter_mut().for_each(Vec::clear);
            engine.load_implicit_rules(board);
            engine.compile_rules().expect("the implicit rules compile");
        }
        (engine, error)
    }

    fn load_implicit_rules(&mut self, board: &ExprBoard) {
        let bds = board.design;
        let setup = |name: &str, constraints: Vec<DrcConstraint<PcbExpr>>| DrcRule {
            name: name.to_string(),
            implicit_source: DrcImplicitSource::BoardSetupConstraint,
            constraints,
            ..DrcRule::default()
        };
        let silk = LayerSet(Lset::of(&[F_SILKS, B_SILKS]).0);
        let compatible = crate::backplane::compatible();
        use DrcConstraintType::*;
        self.rules.push(setup(
            "board setup constraints",
            vec![
                min(TrackWidth, bds.track_min_width),
                min(ConnectionWidth, bds.min_conn),
                min(HoleSize, bds.min_through_drill),
                min(AnnularWidth, bds.vias_min_annular_width),
                min(ViaDiameter, bds.vias_min_size),
                min(HoleToHole, bds.hole_to_hole_min),
            ],
        ));
        self.rules.push(setup("board setup constraints zone fill strategy", vec![min(MinResolvedSpokes, bds.min_resolved_spokes)]));
        for (name, constraint) in [
            ("board setup constraints silk", min(SilkClearance, bds.silk_clearance)),
            ("board setup constraints silk text height", min(TextHeight, bds.min_silk_text_height)),
            (if self.kicad11 || compatible { "board setup constraints silk line width" } else { "board setup constraints silk text thickness" }, min(TextThickness, bds.min_silk_text_thickness)),
        ] {
            self.rules.push(DrcRule { layer_condition: silk, ..setup(name, vec![constraint]) });
        }
        self.rules.push(setup("board setup constraints hole", vec![min(HoleClearance, bds.hole_clearance)]));
        self.rules.push(setup("board setup constraints edge", vec![min(EdgeClearance, bds.copper_edge_clearance)]));
        self.rules.push(setup("board setup constraints courtyard", vec![DrcConstraint::new(CourtyardClearance)]));
        self.rules.push(DrcRule {
            condition: Some(DrcRuleCondition::new("A.Via_Type == 'Micro'")),
            ..setup(
                "board setup constraints micro-via",
                vec![min(HoleSize, bds.micro_vias_min_drill), min(ViaDiameter, bds.micro_vias_min_size)],
            )
        });
        self.rules.push(DrcRule {
            name: "barcode visual separation default".to_string(),
            implicit_source: DrcImplicitSource::BarcodeDefaults,
            constraints: vec![min(PhysicalClearance, mm_to_iu(1.0))],
            condition: Some(DrcRuleCondition::new("A.Type == 'Barcode'")),
            ..DrcRule::default()
        });

        let mut netclass_rules = NetclassRules { kicad11: self.kicad11, ..NetclassRules::default() };
        netclass_rules.make(&board.net_settings.default_net_class, bds);
        for nc in board.net_settings.net_classes.values() {
            netclass_rules.make(nc, bds);
        }
        for nc in composite_net_classes(board).values() {
            netclass_rules.make(nc, bds);
        }
        netclass_rules.clearance.sort_by_key(|rule| rule.constraints[0].value.min());
        let base = self.rules.len();
        let parents: HashMap<String, usize> = netclass_rules
            .clearance
            .iter()
            .enumerate()
            .filter(|(_, rule)| (self.kicad11 || crate::backplane::compatible()) && rule.constraints[0].ty == DrcConstraintType::Clearance)
            .filter_map(|(at, rule)| Some((rule.condition.as_ref()?.expression().to_string(), base + at)))
            .collect();
        self.rules.append(&mut netclass_rules.clearance);
        self.rules.append(&mut netclass_rules.item_specific);
        let mut tuning_rules = Vec::new();
        for nc in std::iter::once(&board.net_settings.default_net_class).chain(board.net_settings.net_classes.values()) {
            tuning_profile_rules(&mut tuning_rules, nc, bds);
        }
        for nc in composite_net_classes(board).values() {
            tuning_profile_rules(&mut tuning_rules, nc, bds);
        }
        self.rules.append(&mut tuning_rules);
        self.netclass_clearances = netclass_rules
            .clearances
            .into_iter()
            .map(|(name, (clearance, expression))| (name, (clearance, parents.get(&expression).copied())))
            .collect();
        self.has_diff_pair_clearance_overrides = netclass_rules.diff_pair_clearance_overrides;

        let footprint_zones = (0..).zip(board.board.footprints.iter()).flat_map(|(footprint, fp)| {
            (0..fp.zones.len()).map(move |zone| ItemId::FpZone { footprint, zone: zone as u32 })
        });
        for item in indices(&board.board.zones).map(ItemId::Zone).chain(footprint_zones) {
            if is_keepout_zone(board.board, item) {
                let reference = item.parent_footprint().map(|fp| describe_ref(board.board.footprints[fp].reference()));
                let zone = match item.view(board.board) {
                    crate::properties::ItemRef::Zone(zone) => zone,
                    _ => unreachable!("a zone item is a zone"),
                };
                self.keepout_zones.insert(self.rules.len(), item);
                self.rules.push(keepout_rule(zone, reference));
            }
        }
    }

    fn load_rules(&mut self, text: &str, source: &str, layers: &LayerChoices) -> Result<(), RulesError> {
        let mut parser = DrcRulesParser::new(text, source, &PcbExprHost).with_layer_names(layers.names());
        let mut rules = parser.parse(None).map_err(RulesError::Parse)?;
        self.rules.append(&mut rules);
        Ok(())
    }

    fn compile_rules(&mut self) -> Result<(), RulesError> {
        let semaphore = Reporter::default();
        for (index, rule) in self.rules.iter_mut().enumerate() {
            if let Some(condition) = rule.condition.as_mut().filter(|condition| !condition.expression().is_empty()) {
                condition.compile(&PcbExprHost, Some(&semaphore), 0, 0);
            }
            if semaphore.messages().iter().any(|(severity, _)| *severity == Severity::Error) {
                let expression = rule.condition.as_ref().map(|c| c.expression().to_string()).unwrap_or_default();
                return Err(RulesError::Compile { rule: rule.name.clone(), expression });
            }
            for (constraint_index, constraint) in rule.constraints.iter().enumerate() {
                let implicit_keepout_zone = (rule.is_implicit() && constraint.ty == DrcConstraintType::Disallow)
                    .then(|| self.keepout_zones.get(&index).copied())
                    .flatten();
                self.constraint_map[constraint.ty as usize].push(EngineConstraint {
                    rule: index,
                    index: constraint_index,
                    layer_test: Lset(rule.layer_condition.0),
                    implicit_keepout_zone,
                });
            }
        }
        self.rule_memo.clear();
        self.rule_memo_size.store(0, std::sync::atomic::Ordering::Relaxed);
        for (slot, ty) in [DrcConstraintType::Clearance, DrcConstraintType::HoleClearance].into_iter().enumerate() {
            let read_items: Vec<usize> = self.constraint_map[ty as usize].iter().enumerate().filter(|(_, c)| self.condition(c).is_some_and(|condition| !condition.reads_only_item_classes())).map(|(index, _)| index).collect();
            self.memoised_types[slot] = (read_items.len() <= MEMOISED_ANSWERS).then_some(read_items);
        }
        self.has_explicit_clearance_rules = false;
        self.has_geometry_dependent_rules = false;
        for (ty, constraints) in self.constraint_map.iter().enumerate() {
            for c in constraints {
                let rule = &self.rules[c.rule];
                if rule.is_implicit() {
                    continue;
                }
                if ty == DrcConstraintType::Clearance as usize {
                    self.has_explicit_clearance_rules = true;
                }
                if self.condition(c).is_some_and(DrcRuleCondition::has_geometry_dependent_functions) {
                    self.has_geometry_dependent_rules = true;
                }
            }
        }
        Ok(())
    }

    pub fn constraints(&self, ty: DrcConstraintType) -> &[EngineConstraint] {
        &self.constraint_map[ty as usize]
    }

    pub fn condition(&self, c: &EngineConstraint) -> Option<&DrcRuleCondition<PcbExpr>> {
        self.rules[c.rule].condition.as_ref().filter(|condition| !condition.expression().is_empty())
    }

    pub fn source_constraint(&self, c: &EngineConstraint) -> &DrcConstraint<PcbExpr> {
        &self.rules[c.rule].constraints[c.index]
    }

    pub fn constraint_of(&self, c: &EngineConstraint) -> Constraint {
        let source = self.source_constraint(c);
        Constraint {
            ty: source.ty,
            value: source.value,
            disallow_flags: source.disallow_flags,
            zone_connection: source.zone_connection,
            implicit_min: source.implicit_min,
            parent_rule: Some(c.rule),
            name: source.name().to_string(),
            options: source.options(),
        }
    }

    pub fn has_rules_for_constraint_type(&self, ty: DrcConstraintType) -> bool {
        !self.constraints(ty).is_empty()
    }

    pub fn query_worst_constraint(&self, ty: DrcConstraintType, unconditional_only: bool) -> Option<Constraint> {
        let mut worst = 0;
        let mut found = None;
        for c in self.constraints(ty) {
            if unconditional_only && self.condition(c).is_some() {
                continue;
            }
            let current = self.source_constraint(c).value.min();
            if current > worst {
                worst = current;
                found = Some(self.constraint_of(c));
            }
        }
        found
    }

    #[cfg(test)]
    pub(crate) fn without_memo(mut self) -> DrcEngine {
        self.memoised_types = [None, None];
        self
    }

    pub(crate) fn conditions_on_items(&self, ty: DrcConstraintType) -> Option<&[usize]> {
        match ty {
            DrcConstraintType::Clearance => self.memoised_types[0].as_deref(),
            DrcConstraintType::HoleClearance => self.memoised_types[1].as_deref(),
            _ => None,
        }
    }

    pub(crate) fn remember(&self, key: super::eval::RuleMemoKey, constraint: &Constraint) {
        if self.rule_memo_size.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < RULE_MEMO_LIMIT {
            self.rule_memo.insert(key, constraint.clone());
        }
    }

    pub fn worst_clearance_between_items(&self, ty: DrcConstraintType) -> i32 {
        self.constraints(ty)
            .iter()
            .filter(|c| !self.condition(c).is_some_and(|condition| requires_a_zone(condition.expression())))
            .map(|c| self.source_constraint(c).value.min())
            .fold(0, i32::max)
    }

    pub fn has_conditional_constraint(&self, ty: DrcConstraintType) -> bool {
        self.constraints(ty).iter().any(|c| self.condition(c).is_some() && !self.rules[c.rule].is_implicit())
    }

    pub fn has_user_defined_physical_constraint(&self) -> bool {
        self.has_conditional_constraint(DrcConstraintType::PhysicalClearance)
            || self.has_conditional_constraint(DrcConstraintType::PhysicalHoleClearance)
    }

    pub fn query_distinct_constraints(&self, ty: DrcConstraintType) -> std::collections::BTreeSet<i32> {
        self.constraints(ty).iter().map(|c| self.source_constraint(c).value.min()).collect()
    }

    pub fn reset_error_limits(&self, design: &BoardDesignSettings) {
        let mut limits = self.error_limits.lock().expect("the lock is not poisoned");
        limits[0] = ERROR_LIMIT;
        for &code in DrcCode::all() {
            limits[code as usize] = if design.ignore(code) {
                0
            } else if self.unlimited_errors {
                i32::MAX
            } else if matches!(code, DrcCode::Clearance | DrcCode::UnconnectedItems) {
                EXTENDED_ERROR_LIMIT
            } else {
                ERROR_LIMIT
            };
        }
    }

    pub fn report_every_error(&mut self) {
        self.unlimited_errors = true;
    }

    pub fn skip_zone_marker_paths(&mut self) {
        self.zone_marker_paths_skipped = true;
    }

    pub(crate) fn skips_zone_marker_paths(&self) -> bool {
        self.zone_marker_paths_skipped
    }

    pub fn skip_ignored_providers(&mut self) {
        self.ignored_providers_skipped = true;
    }

    pub fn share_run_caches(&mut self, caches: Arc<super::cache::RunCaches>) {
        self.run_caches = Some(caches);
    }

    pub fn run_caches(&self) -> Option<Arc<super::cache::RunCaches>> {
        self.run_caches.clone()
    }

    pub fn use_board_max_clearances(&mut self, value: Option<super::cache::MaxClearances>) {
        self.board_max_clearances = value;
    }

    pub(crate) fn board_max_clearances(&self) -> Option<super::cache::MaxClearances> {
        self.board_max_clearances
    }

    pub fn invalidate_item(&self, uuid: Kiid) {
        self.own_clearance_cache.retain(|(id, _)| *id != uuid);
        self.rule_memo.clear();
        self.rule_memo_size.store(0, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn keep_silk_hits(&mut self, carry: Option<super::silk_clearance::SilkCarry>) {
        self.silk_carry = carry;
        self.silk_hits = Some(Mutex::new(None));
    }

    pub(crate) fn silk_carry(&self) -> Option<&super::silk_clearance::SilkCarry> {
        self.silk_carry.as_ref()
    }

    pub(crate) fn keeps_silk_hits(&self) -> bool {
        self.silk_hits.is_some()
    }

    pub(crate) fn store_silk_hits(&self, hits: Option<Arc<super::silk_clearance::SilkHits>>) {
        if let Some(store) = &self.silk_hits {
            *store.lock().expect("the lock is not poisoned") = hits;
        }
    }

    pub fn take_silk_hits(&self) -> Option<Arc<super::silk_clearance::SilkHits>> {
        self.silk_hits.as_ref().and_then(|store| store.lock().expect("the lock is not poisoned").take())
    }

    pub fn keep_mask_memo(&mut self, carry: Option<super::solder_mask::memo::MaskCarry>) {
        self.mask_carry = carry;
        self.mask_memo = Some(Mutex::new(None));
    }

    pub(crate) fn mask_carry(&self) -> Option<&super::solder_mask::memo::MaskCarry> {
        self.mask_carry.as_ref()
    }

    pub(crate) fn store_mask_memo(&self, memo: super::solder_mask::memo::MaskMemo) {
        if let Some(store) = &self.mask_memo {
            *store.lock().expect("the lock is not poisoned") = Some(memo);
        }
    }

    pub fn take_mask_memo(&self) -> Option<super::solder_mask::memo::MaskMemo> {
        self.mask_memo.as_ref().and_then(|store| store.lock().expect("the lock is not poisoned").take())
    }

    pub fn examine_only(&mut self, tracks: Arc<HashSet<Kiid>>) {
        self.examined_tracks = Some(tracks);
    }

    pub fn examine_only_nets(&mut self, nets: Arc<HashSet<i32>>) {
        self.examined_nets = Some(nets);
    }

    pub fn examine_items(&mut self, items: Arc<HashSet<Kiid>>) {
        self.examined_items = Some(items);
    }

    pub fn examine_near(&mut self, boxes: Arc<Vec<Box2I>>) {
        self.examined_near = Some(boxes);
    }

    pub fn examine_layers(&mut self, layers: Lset) {
        self.examined_layers = Some(layers);
    }

    pub fn examine_local_items(&mut self, items: Arc<HashSet<Kiid>>) {
        self.examined_local_items = Some(items);
    }

    pub(crate) fn examines_local_item(&self, uuid: Kiid) -> bool {
        self.examined_local_items.as_ref().is_none_or(|items| items.contains(&uuid))
    }

    pub fn examine_zones(&mut self, zones: Arc<HashSet<Kiid>>) {
        self.examined_zones = Some(zones);
    }

    pub(crate) fn examined_layers(&self, all: Lset) -> Lset {
        self.examined_layers.map_or(all, |layers| layers.and(all))
    }

    pub(crate) fn examines_zone(&self, uuid: Kiid) -> bool {
        self.examined_zones.as_ref().is_none_or(|zones| zones.contains(&uuid))
    }

    pub(crate) fn examines_all_places(&self) -> bool {
        self.examined_near.is_none()
    }

    pub(crate) fn examines_near(&self, bbox: impl FnOnce() -> Box2I) -> bool {
        self.examined_near.as_ref().is_none_or(|boxes| {
            let bbox = bbox();
            boxes.iter().any(|dirty| dirty.intersects(&bbox))
        })
    }

    pub(crate) fn examines_item(&self, uuid: Kiid) -> bool {
        self.examined_items.as_ref().is_none_or(|items| items.contains(&uuid))
    }

    pub(crate) fn examines_net(&self, net: i32) -> bool {
        self.examined_nets.as_ref().is_none_or(|nets| nets.contains(&net))
    }

    pub(crate) fn examines_track(&self, uuid: Kiid) -> bool {
        self.examined_tracks.as_ref().is_none_or(|tracks| tracks.contains(&uuid))
    }

    pub fn runs(&self, codes: &[DrcCode], design: &BoardDesignSettings) -> bool {
        !self.ignored_providers_skipped || codes.iter().any(|&code| !design.ignore(code))
    }

    pub fn is_error_limit_exceeded(&self, code: DrcCode) -> bool {
        self.error_limits.lock().expect("the lock is not poisoned")[code as usize] <= 0
    }

    pub fn error_limits(&self) -> ErrorLimits {
        *self.error_limits.lock().expect("the lock is not poisoned")
    }

    pub fn set_error_limits(&self, limits: ErrorLimits) {
        *self.error_limits.lock().expect("the lock is not poisoned") = limits;
    }

    pub fn implicit_keepout(&self, rule: usize) -> Option<ItemId> {
        self.keepout_zones.get(&rule).copied()
    }

    pub fn take_error_slot(&self, code: DrcCode) -> bool {
        let mut limits = self.error_limits.lock().expect("the lock is not poisoned");
        if limits[code as usize] <= 0 {
            return false;
        }
        limits[code as usize] -= 1;
        true
    }

}

fn min(ty: DrcConstraintType, value: i32) -> DrcConstraint<PcbExpr> {
    let mut constraint = DrcConstraint::new(ty);
    constraint.value.set_min(value);
    constraint
}

fn min_opt(ty: DrcConstraintType, min_value: i32, opt: i32) -> DrcConstraint<PcbExpr> {
    let mut constraint = min(ty, min_value);
    constraint.value.set_opt(opt);
    constraint
}

pub fn composite_net_classes(board: &ExprBoard) -> BTreeMap<String, Arc<NetClass>> {
    board.net_classes.iter().filter(|nc| nc.constituent_names().len() > 1).map(|nc| (nc.name(), nc.clone())).collect()
}

pub fn describe_ref(reference: &str) -> String {
    if reference.is_empty() { "<i>unannotated footprint </i>".to_string() } else { escape_html(reference) }
}

fn keepout_rule(zone: &Zone, reference: Option<String>) -> DrcRule<PcbExpr> {
    let name = match (zone.name.is_empty(), reference) {
        (true, Some(reference)) => format!("keepout area of {reference}"),
        (true, None) => "keepout area".to_string(),
        (false, Some(reference)) => format!("keepout area '{}' of {reference}", zone.name),
        (false, None) => format!("keepout area '{}'", zone.name),
    };
    let mut flags = 0;
    for (set, flag) in [
        (zone.do_not_allow_tracks, DRC_DISALLOW_TRACKS),
        (zone.do_not_allow_vias, DRC_DISALLOW_VIAS),
        (zone.do_not_allow_pads, DRC_DISALLOW_PADS),
        (zone.do_not_allow_zone_fills, DRC_DISALLOW_ZONES),
        (zone.do_not_allow_footprints, DRC_DISALLOW_FOOTPRINTS),
    ] {
        if set {
            flags |= flag;
        }
    }
    let mut constraint = DrcConstraint::new(DrcConstraintType::Disallow);
    constraint.disallow_flags = flags;
    DrcRule {
        name,
        implicit_source: DrcImplicitSource::Keepout,
        implicit_item_id: zone.uuid,
        condition: Some(DrcRuleCondition::new(&format!("A.intersectsKeepout('{}')", zone.uuid))),
        layer_condition: LayerSet(zone.layers.0),
        constraints: vec![constraint],
        ..DrcRule::default()
    }
}

fn tuning_profile_rules(rules: &mut Vec<DrcRule<PcbExpr>>, nc: &NetClass, bds: &BoardDesignSettings) {
    use DrcConstraintType::*;
    if !nc.has_tuning_profile() {
        return;
    }
    let Some(profile) = bds.tuning_profiles.iter().find(|profile| profile.profile_name == nc.tuning_profile) else { return };
    let rule = |expression: String, constraint: DrcConstraint<PcbExpr>| DrcRule {
        name: format!("tuning profile '{}'", profile.profile_name),
        implicit_source: DrcImplicitSource::TuningProfile,
        severity: bds.severity(DrcCode::TuningProfileImplicitRules),
        condition: Some(DrcRuleCondition::new(&expression)),
        constraints: vec![constraint],
        ..DrcRule::default()
    };
    let fixed = |ty: DrcConstraintType, min_value: i32, value: i32| {
        let mut constraint = min_opt(ty, min_value, value);
        constraint.value.set_max(value);
        constraint
    };
    for entry in profile.track_propagation_entries.iter().filter(|entry| entry.width > 0) {
        let on_layer = format!("A.hasExactNetclass('{}') && A.Layer == '{}'", nc.name(), entry.signal_layer.name());
        match profile.type_ {
            ProfileType::Single => rules.push(rule(on_layer, fixed(TrackWidth, bds.track_min_width.max(entry.width), entry.width))),
            ProfileType::Differential => {
                if entry.diff_pair_gap <= 0 {
                    continue;
                }
                let pair = format!("{on_layer} && A.inDiffPair('*')");
                rules.push(rule(pair.clone(), fixed(TrackWidth, bds.track_min_width.max(entry.width), entry.width)));
                rules.push(rule(pair, fixed(DiffPairGap, bds.min_clearance.max(entry.diff_pair_gap), entry.diff_pair_gap)));
                if nc.clearance.value.is_some_and(|clearance| entry.diff_pair_gap < clearance) {
                    rules.push(rule(format!("{on_layer} && AB.isCoupledDiffPair()"), min(Clearance, entry.diff_pair_gap)));
                }
            }
        }
    }
}

pub(crate) fn expand_rules_text(board: &Board, text: &str) -> String {
    let resolver = |token: &mut String| !is_component_class_selector(token) && board_resolve(board, token, 0);
    let mut expanded = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let converted = convert_cross_references_to_kiids(board, line);
        expanded.push_str(&expand_text_vars(&converted, Some(&resolver), ExpandFlags::default(), 0));
        expanded.push('\n');
    }
    expanded
}

#[derive(Default)]
struct NetclassRules {
    clearance: Vec<DrcRule<PcbExpr>>,
    item_specific: Vec<DrcRule<PcbExpr>>,
    clearances: HashMap<String, (i32, String)>,
    diff_pair_clearance_overrides: bool,
    kicad11: bool,
}

impl NetclassRules {
    fn make(&mut self, nc: &NetClass, bds: &BoardDesignSettings) {
        use DrcConstraintType::*;
        let nc_name = nc.name().replace('\'', "\\'");
        let rule = |name: String, expr: String, constraint: DrcConstraint<PcbExpr>| DrcRule {
            name,
            implicit_source: DrcImplicitSource::NetClass,
            condition: Some(DrcRuleCondition::new(&expr)),
            constraints: vec![constraint],
            ..DrcRule::default()
        };
        let exact = format!("A.hasExactNetclass('{nc_name}')");
        let plain = |parent: &str| format!("netclass '{parent}'");
        let modern = self.kicad11 || crate::backplane::compatible();
        let suffixed = |parent: &str, suffix: &str| if modern { format!("netclass '{parent}' {suffix}") } else { format!("netclass '{parent}' ({suffix})") };
        if let Some(clearance) = nc.clearance.value {
            self.clearance.push(rule(plain(&nc.clearance.parent), exact.clone(), min(Clearance, clearance)));
            self.clearances.insert(nc.name(), (clearance, exact.clone()));
        }
        if let Some(width) = nc.track_width.value {
            self.clearance.push(rule(plain(&nc.track_width.parent), exact.clone(), min_opt(TrackWidth, bds.track_min_width, width)));
        }
        if let Some(width) = nc.diff_pair_width.value {
            self.item_specific.push(rule(
                suffixed(&nc.diff_pair_width.parent, "diff pair"),
                format!("{exact} && A.inDiffPair('*')"),
                min_opt(TrackWidth, bds.track_min_width, width),
            ));
        }
        if let Some(gap) = nc.diff_pair_gap.value {
            let name = suffixed(&nc.diff_pair_gap.parent, "diff pair");
            let gap_name = if modern { plain(&nc.diff_pair_gap.parent) } else { name.clone() };
            self.item_specific.push(rule(gap_name, exact.clone(), min_opt(DiffPairGap, bds.min_clearance, gap)));
            if gap < nc.clearance.value.unwrap_or(-1) {
                self.item_specific.push(rule(name, format!("{exact} && AB.isCoupledDiffPair()"), min(Clearance, gap)));
                self.diff_pair_clearance_overrides = true;
            }
        }
        let not_micro = format!("{exact} && A.Via_Type != 'Micro'");
        let micro = format!("{exact} && A.Via_Type == 'Micro'");
        if let Some(diameter) = nc.via_diameter.value {
            self.item_specific.push(rule(plain(&nc.via_diameter.parent), not_micro.clone(), min_opt(ViaDiameter, bds.vias_min_size, diameter)));
        }
        if let Some(drill) = nc.via_drill.value {
            self.item_specific.push(rule(plain(&nc.via_drill.parent), not_micro, min_opt(HoleSize, bds.min_through_drill, drill)));
        }
        if let Some(diameter) = nc.uvia_diameter.value {
            let constraint = if modern { min_opt(ViaDiameter, bds.micro_vias_min_size, diameter) } else { min(ViaDiameter, diameter) };
            self.item_specific.push(rule(suffixed(&nc.uvia_diameter.parent, "uvia"), micro.clone(), constraint));
        }
        if let Some(drill) = nc.uvia_drill.value {
            self.item_specific.push(rule(
                suffixed(&nc.uvia_drill.parent, "uvia"),
                micro,
                min_opt(HoleSize, bds.micro_vias_min_drill, drill),
            ));
        }
    }
}

fn requires_a_zone(expression: &str) -> bool {
    let compact: String = expression.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let negates = compact.char_indices().any(|(at, c)| c == '!' && !compact[at + 1..].starts_with('='));
    if compact.contains("||") || compact.contains('?') || negates {
        return false;
    }
    top_level_terms(&compact).into_iter().any(|term| {
        let mut term = term;
        while term.starts_with('(') && term.ends_with(')') && wraps_whole(term) {
            term = &term[1..term.len() - 1];
        }
        matches!(term, "a.type=='zone'" | "b.type=='zone'" | "a.type==\"zone\"" | "b.type==\"zone\"")
    })
}

fn top_level_terms(expression: &str) -> Vec<&str> {
    let mut terms = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    let mut chars = expression.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '\'' | '"' => {
                chars.by_ref().find(|&(_, next)| next == c);
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            '&' if depth == 0 && chars.next_if(|&(_, next)| next == '&').is_some() => {
                terms.push(&expression[start..at]);
                start = at + 2;
            }
            _ => {}
        }
    }
    terms.push(&expression[start..]);
    terms
}

fn wraps_whole(term: &str) -> bool {
    let mut depth = 0;
    for (at, c) in term.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && at + 1 != term.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

#[cfg(test)]
mod zone_rule_tests {
    use super::requires_a_zone;

    #[test]
    fn only_a_conjunction_with_a_zone_term_needs_a_zone() {
        assert!(requires_a_zone("(A.NetClass == '*diff*')&&(B.Type == 'Zone')&&(A.Layer == B.Layer)&&(A.NetName != '*USB*')"));
        assert!(requires_a_zone("A.Type == \"Zone\""));
        assert!(requires_a_zone("((b.Type=='zone')) && A.NetName == 'x'"));
        assert!(!requires_a_zone("A.Type == 'Zone' || B.Type == 'Track'"));
        assert!(!requires_a_zone("!(B.Type == 'Zone') && A.NetName == 'x'"));
        assert!(!requires_a_zone("(B.Type == 'Zone') == false"));
        assert!(!requires_a_zone("B.Type != 'Zone'"));
        assert!(!requires_a_zone("B.Type == 'Z*'"));
        assert!(!requires_a_zone("A.NetName == 'x' ? B.Type == 'Zone' : true"));
        assert!(!requires_a_zone(""));
        assert!(!requires_a_zone("(A.NetName != 'p' && B.Type == 'Zone' && A.NetName != 'q') * 0 + 1"));
        assert!(!requires_a_zone("1 - (A.NetName != 'p' && B.Type == 'Zone' && A.NetName != 'q')"));
        assert!(!requires_a_zone("(A.NetName != 'p' && B.Type == 'Zone' && A.NetName != 'q') == 0"));
        assert!(!requires_a_zone("A.NetName == \"&&B.Type=='Zone'&&\""));
        assert!(requires_a_zone("A.NetName == '(' && B.Type == 'Zone'"));
    }
}
