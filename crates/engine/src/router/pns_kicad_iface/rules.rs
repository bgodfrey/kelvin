// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (the board's DRC engine as PNS_PCBNEW_RULE_RESOLVER reads it,
// with m_dummyTracks, m_dummyArcs and m_dummyVias), and of the local dummyTrack, dummyTrackB and dummyVia that
// pcbnew/router/router_tool.cpp passes to the DRC engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use rustc_hash::FxHashMap;

use crate::core::design::RulesText;
use crate::geom::V2;
use crate::libeval::drc_rule::{DrcConstraintType, DrcRuleCondition};
use crate::pcb::board::Board;
use crate::pcb::component_class::{combined_component_classes, ComponentClassSettings};
use crate::pcb::board_connected_item::ItemRef as CnItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::engine::{Constraint, DrcEngine};
use crate::pcb::drc::item_props::{clearance_overrides, local_clearance};
use crate::pcb::expr::item::{all_items, ItemId};
use crate::pcb::expr::{ExprBoard, ExprState};
use crate::pcb::layer::{PcbLayerId, F_CU};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::project::project_file::ProjectFile;
use crate::kiid::Kiid;
use super::places::{NetMarks, Places};
use crate::router::pns_counters::{self, Counter};
use super::BoardChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DummyKind {
    Track,
    Arc,
    Via,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacedVia {
    pub via_type: ViaType,
    pub top: PcbLayerId,
    pub bottom: PcbLayerId,
    pub size: Option<(i32, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DummyUpdate {
    pub kind: DummyKind,
    pub index: usize,
    pub layer: PcbLayerId,
    pub net: i32,
    pub start: V2,
    pub end: Option<V2>,
    pub width: Option<i32>,
    pub via: Option<PlacedVia>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolItem {
    Track { layer: PcbLayerId, net: i32, pos: V2 },
    Via { via_type: ViaType, top: PcbLayerId, bottom: PcbLayerId, net: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleItem {
    Board(ItemId),
    Dummy(DummyUpdate),
}

impl RuleItem {
    fn is_whole(&self) -> bool {
        !matches!(self, RuleItem::Dummy(update) if update.end.is_none() || update.width.is_none())
    }
}

type Question = (DrcConstraintType, Option<RuleItem>, Option<RuleItem>, PcbLayerId);

const MOST_ANSWERS: usize = 1 << 18;

pub struct BoardRules {
    answers: RefCell<FxHashMap<Question, Constraint>>,
    board: RefCell<Board>,
    design: BoardDesignSettings,
    net_settings: NetSettings,
    connectivity: RefCell<ConnectivityData>,
    appended: RefCell<HashMap<Kiid, u32>>,
    state: RefCell<Option<ExprState>>,
    engine: DrcEngine,
    zone_names: Option<HashMap<String, Vec<ItemId>>>,
    pub(in crate::router) class_only_clearances: bool,
    pub(super) places: Option<Places>,
    pub(in crate::router) clearance_ceiling: Option<i32>,
    first_dummy: usize,
    has_connectivity: bool,
}

fn dummy_track() -> Track {
    Track {
        start: V2::default(),
        mid: None,
        end: V2::default(),
        width: 200_000,
        layer: F_CU,
        has_solder_mask: false,
        local_solder_mask_margin: None,
        net: -1,
        locked: false,
        uuid: Kiid::random(),
    }
}

pub(crate) fn needs_connectivity(board: &Board) -> bool {
    let pads = board.footprints.iter().flat_map(|fp| fp.pads.iter()).any(|pad| pad.padstack.remove_unconnected());
    let vias = board.tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.padstack.remove_unconnected()));
    pads || vias
}

const GAP_CONSTRAINTS: [DrcConstraintType; 6] = [
    DrcConstraintType::Clearance,
    DrcConstraintType::HoleClearance,
    DrcConstraintType::HoleToHole,
    DrcConstraintType::EdgeClearance,
    DrcConstraintType::PhysicalClearance,
    DrcConstraintType::PhysicalHoleClearance,
];

fn widest_clearance(board: &Board, design: &BoardDesignSettings, engine: &DrcEngine) -> i32 {
    let ruled = GAP_CONSTRAINTS.into_iter().flat_map(|kind| engine.constraints(kind)).map(|constraint| engine.source_constraint(constraint).value.min());
    let own = all_items(board).into_iter().filter_map(|item| Some(local_clearance(board, item).max(clearance_overrides(board, item))?.0));
    ruled.chain(own).chain([design.min_clearance, design.hole_clearance]).max().unwrap_or(0)
}

impl BoardRules {
    pub fn new(board: &Board, project: Option<&ProjectFile>, rules: Option<&RulesText>) -> BoardRules {
        let _span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsRulesBuild);
        pns_counters::bump(Counter::BoardClones);
        pns_counters::bump(Counter::RulesBuilds);
        let settings_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsRulesSettings);
        let mut board = board.clone();
        let design = BoardDesignSettings::load(project, &board);
        let net_settings = NetSettings::load(project, &board.legacy);
        let has_connectivity = needs_connectivity(&board);
        let connectivity = if has_connectivity { ConnectivityData::build(&mut board) } else { ConnectivityData::default() };
        drop(settings_span);
        let dummies_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsRulesDummies);
        let first_dummy = board.tracks.len();
        for _ in 0..2 {
            board.tracks.push(BoardTrack::Track(dummy_track()));
        }
        for _ in 0..2 {
            board.tracks.push(BoardTrack::Track(Track { mid: Some(V2::default()), ..dummy_track() }));
        }
        for _ in 0..2 {
            board.tracks.push(BoardTrack::Via(Via::new()));
        }
        board.tracks.push(BoardTrack::Track(dummy_track()));
        board.tracks.push(BoardTrack::Track(dummy_track()));
        board.tracks.push(BoardTrack::Via(Via::new()));
        drop(dummies_span);
        let expr_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsRulesExpr);
        let mut expr = ExprBoard::new(&board, &design, &net_settings, &connectivity);
        expr.set_transient_tracks_from(first_dummy);
        let classes_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsRulesClasses);
        let classes = combined_component_classes(&expr, &ComponentClassSettings::load(project));
        drop(classes_span);
        expr.set_component_classes(classes);
        drop(expr_span);
        let engine_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsRulesEngine);
        let (engine, _) = match rules {
            Some(rules) => DrcEngine::with_rules_text(&expr, rules.text.as_deref(), &rules.name),
            None => DrcEngine::with_rules_text(&expr, None, ""),
        };
        let conditions = GAP_CONSTRAINTS.into_iter().flat_map(|kind| engine.constraints(kind)).filter_map(|constraint| engine.condition(constraint));
        let class_only_clearances = conditions.clone().all(DrcRuleCondition::reads_only_item_classes);
        let places = (!class_only_clearances && conditions.clone().all(Places::cover)).then(|| Places::of(&expr, conditions));
        let clearance_ceiling = (!class_only_clearances).then(|| widest_clearance(&board, &design, &engine));
        drop(engine_span);
        let zone_names = engine.has_geometry_dependent_rules.then(|| {
            let mut names = HashMap::<String, Vec<ItemId>>::new();
            for id in expr.zones_named("*") {
                let crate::properties::ItemRef::Zone(zone) = id.view(&board) else { unreachable!() };
                names.entry(zone.name.clone()).or_default().push(id);
            }
            names
        });
        let state = expr.into_state();
        let (connectivity, appended) = (RefCell::new(connectivity), RefCell::default());
        BoardRules { answers: RefCell::default(), board: RefCell::new(board), design, net_settings, connectivity, appended, state: RefCell::new(Some(state)), engine, zone_names, class_only_clearances, places, clearance_ceiling, first_dummy, has_connectivity }
    }

    pub fn from_file(board: &Board, project: Option<&ProjectFile>, rules_path: Option<&Path>) -> BoardRules {
        let rules = rules_path.map(|path| RulesText {
            text: std::fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
            name: path.to_string_lossy().into_owned(),
        });
        BoardRules::new(board, project, rules.as_ref())
    }

    pub fn has_connectivity(&self) -> bool {
        self.has_connectivity
    }

    pub fn has_explicit_rules(&self) -> bool {
        self.engine.rules.iter().any(|rule| !rule.is_implicit())
    }

    pub fn engine(&self) -> &DrcEngine {
        &self.engine
    }

    pub fn design(&self) -> &BoardDesignSettings {
        &self.design
    }

    pub fn net_settings(&self) -> &NetSettings {
        &self.net_settings
    }

    pub fn flash_layer(&self, parent: CnItemRef, layer: PcbLayerId) -> bool {
        self.connectivity.borrow().flash_layer(&self.board.borrow(), parent, layer)
    }

    pub fn appended_track(&self, uuid: Kiid) -> Option<u32> {
        self.appended.borrow().get(&uuid).copied()
    }

    pub fn is_via(&self, index: u32) -> bool {
        matches!(self.board.borrow().tracks.get(index as usize), Some(BoardTrack::Via(_)))
    }

    pub fn follow(&self, changes: &[BoardChange], original: impl Fn(Kiid) -> Option<u32>) {
        self.answers.borrow_mut().clear();
        let mut board = self.board.borrow_mut();
        let mut connectivity = self.connectivity.borrow_mut();
        let mut appended = self.appended.borrow_mut();
        let mut modified = false;
        for change in changes {
            match change {
                BoardChange::Add { item, .. } | BoardChange::Modify(item) => {
                    let group = match change {
                        BoardChange::Add { group, .. } => *group,
                        _ => None,
                    };
                    let uuid = item.uuid();
                    if matches!(change, BoardChange::Modify(_)) {
                        modified = true;
                        self.engine.invalidate_item(uuid);
                    }
                    let index = match appended.get(&uuid).copied().or_else(|| original(uuid)) {
                        Some(index) => {
                            if self.has_connectivity {
                                connectivity.remove(&board, CnItemRef::Track(index));
                            }
                            board.tracks[index as usize] = item.clone();
                            index
                        }
                        None => {
                            let index = board.tracks.len() as u32;
                            board.tracks.push(item.clone());
                            appended.insert(uuid, index);
                            index
                        }
                    };
                    if self.has_connectivity {
                        connectivity.add(&board, CnItemRef::Track(index));
                    }
                    if let Some(group) = group {
                        if let Some(entry) = board.groups.iter_mut().find(|entry| entry.uuid == group) {
                            if !entry.members.contains(&uuid) {
                                entry.members.push(uuid);
                            }
                        }
                    }
                }
                BoardChange::Remove(uuid) => {
                    modified = true;
                    self.engine.invalidate_item(*uuid);
                    if self.has_connectivity {
                        if let Some(index) = appended.get(uuid).copied().or_else(|| original(*uuid)) {
                            connectivity.remove(&board, CnItemRef::Track(index));
                        }
                    }
                }
                BoardChange::MoveFootprint { .. } => {}
            }
        }
        if self.has_connectivity {
            connectivity.algo.search_connections(&mut *board);
        }
        drop(board);
        drop(connectivity);
        drop(appended);
        if let Some(state) = self.state.borrow_mut().as_mut() {
            state.invalidate_track_caches(modified);
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&ExprBoard) -> R) -> R {
        let board = self.board.borrow();
        let state = self.state.borrow_mut().take().expect("rule queries do not nest");
        let connectivity = self.connectivity.borrow();
        let mut expr = ExprBoard::with_state(&board, &self.design, &self.net_settings, &connectivity, state);
        expr.zone_names = self.zone_names.as_ref();
        let result = f(&expr);
        *self.state.borrow_mut() = Some(expr.into_state());
        result
    }

    fn dummy_slot(&self, kind: DummyKind, index: usize) -> usize {
        let offset = match kind {
            DummyKind::Track => 0,
            DummyKind::Arc => 2,
            DummyKind::Via => 4,
        };
        self.first_dummy + offset + index
    }

    fn resolve(&self, item: RuleItem) -> ItemId {
        match item {
            RuleItem::Board(id) => id,
            RuleItem::Dummy(update) => {
                let slot = self.dummy_slot(update.kind, update.index);
                match &mut self.board.borrow_mut().tracks[slot] {
                    BoardTrack::Track(track) => {
                        track.layer = update.layer;
                        track.net = update.net;
                        track.start = update.start;
                        if let Some(end) = update.end {
                            track.end = end;
                        }
                        if let Some(width) = update.width {
                            track.width = width;
                        }
                    }
                    BoardTrack::Via(via) => {
                        via.padstack.drill.start = update.layer;
                        via.net = update.net;
                        via.pos = update.start;
                        if let Some(placed) = update.via {
                            via.via_type = placed.via_type;
                            via.padstack.drill.start = placed.top;
                            via.padstack.drill.end = placed.bottom;
                            if let Some((diameter, drill)) = placed.size {
                                via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
                                via.padstack.drill.size = V2::new(drill, drill);
                            }
                        }
                    }
                }
                ItemId::Track(slot as u32)
            }
        }
    }

    fn set_tool_item(&self, slot: usize, item: ToolItem) -> ItemId {
        let slot = self.first_dummy + 6 + slot;
        let copper_count = self.board.borrow().copper_layer_count;
        self.board.borrow_mut().tracks[slot] = match item {
            ToolItem::Track { layer, net, pos } => BoardTrack::Track(Track { layer, net, start: pos, end: pos, ..dummy_track() }),
            ToolItem::Via { via_type, top, bottom, net } => {
                let mut via = Via { via_type, net, ..Via::new() };
                via.padstack.drill.start = top;
                via.padstack.drill.end = bottom;
                via.sanitize_layers(copper_count);
                BoardTrack::Via(via)
            }
        };
        ItemId::Track(slot as u32)
    }

    pub(super) fn place_of(&self, item: DummyUpdate) -> Vec<u32> {
        let item = self.resolve(RuleItem::Dummy(item));
        self.places.as_ref().map_or_else(Vec::new, |places| self.with(|expr| places.around(expr, item)))
    }

    pub(super) fn plain_item(&self, item: ItemId) -> Option<Vec<u32>> {
        let places = self.places.as_ref()?;
        self.with(|expr| if matches!(item, ItemId::Track(_)) { places.plain_track(expr, item) } else { places.plain_pad(expr, item) })
    }

    pub(super) fn net_marks(&self, net: i32) -> Option<NetMarks> {
        self.places.as_ref().map(|places| self.with(|expr| places.net_marks(expr, net)))
    }

    pub fn eval_tool(&self, ty: DrcConstraintType, a: ToolItem, b: Option<ToolItem>, layer: PcbLayerId) -> Constraint {
        let a = self.set_tool_item(if matches!(a, ToolItem::Via { .. }) { 2 } else { 0 }, a);
        let b = b.map(|b| self.set_tool_item(1, b));
        self.with(|expr| self.engine.eval_rules(expr, ty, Some(a), b, layer))
    }

    pub fn eval_via(&self, ty: DrcConstraintType, via: &Via, layer: PcbLayerId) -> Constraint {
        let slot = self.first_dummy + 8;
        self.board.borrow_mut().tracks[slot] = BoardTrack::Via(via.clone());
        self.with(|expr| self.engine.eval_rules(expr, ty, Some(ItemId::Track(slot as u32)), None, layer))
    }

    pub fn eval(&self, ty: DrcConstraintType, a: Option<RuleItem>, b: Option<RuleItem>, layer: PcbLayerId) -> Constraint {
        let question = (ty, a, b, layer);
        let kept = self.engine.has_geometry_dependent_rules && [a, b].iter().flatten().all(RuleItem::is_whole);
        if let Some(known) = self.answers.borrow().get(&question).filter(|_| kept) {
            return known.clone();
        }
        let a = a.map(|a| self.resolve(a));
        let b = b.map(|b| self.resolve(b));
        if self.engine.has_geometry_dependent_rules {
            pns_counters::bump(Counter::PlaceRuleChecks);
        }
        let answer = self.with(|expr| self.engine.eval_rules(expr, ty, a, b, layer));
        if kept {
            let mut answers = self.answers.borrow_mut();
            if answers.len() == MOST_ANSWERS {
                answers.clear();
            }
            answers.insert(question, answer.clone());
        }
        answer
    }
}
