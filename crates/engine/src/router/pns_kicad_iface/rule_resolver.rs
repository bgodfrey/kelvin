// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (PNS_PCBNEW_RULE_RESOLVER).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rustc_hash::FxHashMap as HashMap;

use crate::backplane::compatible;
use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{ConstraintOption, DrcConstraintType, DrcImplicitSource, Severity};
use crate::pcb::board::Board;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::drc::engine::Constraint as DrcConstraint;
use crate::pcb::drc::eval::is_net_tie_exclusion;
use crate::pcb::drc::item_props::{has_drilled_hole, has_hole, is_keepout_zone, is_on_copper_layer, pad_of, zone_of};
use crate::pcb::expr::item::{all_items, ItemId as BoardId};
use crate::pcb::item::{PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TEXTBOX_T, PCB_ZONE_T};
use crate::pcb::layer::{PcbLayerId, B_CU, EDGE_CUTS, F_CU, MARGIN};
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::ViaType as PcbViaType;
use crate::router::pns_item::{BoardItemRef, ItemId, ItemRef, NetHandle, ARC_T, HOLE_T, LINE_T, SEGMENT_T, VIA_T};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::{Constraint, ConstraintType, RuleResolver};
use crate::router::pns_router::RouterIface;
use crate::router::pns_via::{Via, ViaType};
use crate::settings::layer_ids::PCB_LAYER_ID_COUNT;

use super::commit::board_via_type;
use super::places::NetMarks;
use super::rules::{BoardRules, DummyKind, DummyUpdate, PlacedVia, RuleItem};
use super::{board_layer_from_pns, net_code};

const PCBNEW_LAYER_ID_START: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct TempSide {
    board_item: Option<Kiid>,
    net: NetHandle,
    layer_start: i32,
    layer_end: i32,
    kind: i32,
    free_pad: bool,
    micro: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct NetKind {
    kind: u32,
    partner: NetHandle,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct PlacedSide {
    board_item: Option<Kiid>,
    net: u32,
    layer_start: i32,
    layer_end: i32,
    kind: i32,
    free_pad: bool,
    micro: bool,
    place: u32,
}

#[derive(PartialEq, Eq, Hash)]
struct PlacedKey {
    sides: [PlacedSide; 2],
    same_net: bool,
    coupled: bool,
    use_clearance_epsilon: bool,
}

impl TempSide {
    fn of(item: ItemRef<'_>) -> TempSide {
        let layers = item.layers();
        TempSide {
            board_item: item.board_item().map(|p| p.uuid),
            net: item.net(),
            layer_start: layers.start(),
            layer_end: layers.end(),
            kind: item.kind(),
            free_pad: item.is_free_pad(),
            micro: owning_via(item).is_some_and(|via| via.via_type == ViaType::Microvia),
        }
    }
}

#[derive(Default)]
struct PlaceBook {
    known: HashMap<Vec<u32>, u32>,
    last: Option<((i32, V2, Option<V2>, bool, Option<PlacedVia>), u32)>,
    pads: HashMap<Kiid, (Option<Kiid>, u32)>,
    tracks: HashMap<ItemId, Option<u32>>,
    net_kinds: HashMap<NetMarks, u32>,
    nets: HashMap<NetHandle, NetKind>,
}

impl PlaceBook {
    fn number(&mut self, marks: Vec<u32>) -> u32 {
        let next = self.known.len() as u32 + 1;
        *self.known.entry(marks).or_insert(next)
    }
}

type OwnedKey = (ItemId, ItemId, bool);

#[derive(Default)]
struct OwnedClearances {
    values: HashMap<OwnedKey, i32>,
    keys_of: HashMap<ItemId, Vec<OwnedKey>>,
}

impl OwnedClearances {
    fn insert(&mut self, key: OwnedKey, clearance: i32) {
        self.values.insert(key, clearance);
        self.keys_of.entry(key.0).or_default().push(key);
        self.keys_of.entry(key.1).or_default().push(key);
    }

    fn forget(&mut self, item: ItemId) {
        for key in self.keys_of.remove(&item).into_iter().flatten() {
            self.values.remove(&key);
        }
    }

    fn clear(&mut self) {
        self.values.clear();
        self.keys_of.clear();
    }
}

const NO_CLASS: u32 = u32::MAX;

#[derive(Default)]
struct ClassClearances {
    classes: HashMap<TempSide, u32>,
    of_item: Vec<u32>,
    last: Option<(TempSide, u32)>,
    values: HashMap<u64, i32>,
}

impl ClassClearances {
    fn class(&mut self, item: ItemRef<'_>) -> u32 {
        let slot = item.id.map(|id| id.0 as usize);
        if let Some(known) = slot.and_then(|slot| self.of_item.get(slot)).filter(|class| **class != NO_CLASS) {
            return *known;
        }
        let side = TempSide::of(item);
        if let Some((_, class)) = self.last.filter(|(last, _)| slot.is_none() && *last == side) {
            return class;
        }
        let next = self.classes.len() as u32;
        let class = *self.classes.entry(side).or_insert(next);
        match slot {
            None => self.last = Some((side, class)),
            Some(slot) => {
                if self.of_item.len() <= slot {
                    self.of_item.resize(slot + 1, NO_CLASS);
                }
                self.of_item[slot] = class;
            }
        }
        class
    }

    fn key(&mut self, a: ItemRef<'_>, b: ItemRef<'_>, use_clearance_epsilon: bool) -> u64 {
        let (a, b) = (self.class(a), self.class(b));
        u64::from(a.min(b)) << 32 | u64::from(a.max(b)) << 1 | u64::from(use_clearance_epsilon)
    }

    fn forget(&mut self, item: ItemId) {
        if let Some(class) = self.of_item.get_mut(item.0 as usize) {
            *class = NO_CLASS;
        }
    }
}

type HullSizes = (i32, i32, i32);

pub struct PcbnewRuleResolver<'b> {
    rules: &'b BoardRules,
    board: &'b Board,
    items: HashMap<Kiid, BoardId>,
    copper_count: i32,
    clearance_epsilon: i32,
    has_user_physical_constraint: Cell<Option<bool>>,
    clearance_cache: RefCell<OwnedClearances>,
    class_clearances: RefCell<ClassClearances>,
    place_clearances: RefCell<HashMap<PlacedKey, i32>>,
    places: RefCell<PlaceBook>,
    hull_cache: RefCell<HashMap<ItemId, Vec<(HullSizes, Rc<ShapeLineChain>)>>>,
}

fn is_hole(item: Option<ItemRef<'_>>) -> bool {
    item.is_some_and(|i| i.of_kind(HOLE_T))
}

fn owning_via(item: ItemRef<'_>) -> Option<&Via> {
    item.as_via().or_else(|| item.parent_pad_via().and_then(|owner| owner.as_via()))
}

fn host_type(ty: ConstraintType) -> DrcConstraintType {
    match ty {
        ConstraintType::Clearance => DrcConstraintType::Clearance,
        ConstraintType::Width => DrcConstraintType::TrackWidth,
        ConstraintType::DiffPairGap => DrcConstraintType::DiffPairGap,
        ConstraintType::Length => DrcConstraintType::Length,
        ConstraintType::DiffPairSkew => DrcConstraintType::Skew,
        ConstraintType::MaxUncoupled => DrcConstraintType::MaxUncoupled,
        ConstraintType::ViaDiameter => DrcConstraintType::ViaDiameter,
        ConstraintType::ViaHole => DrcConstraintType::HoleSize,
        ConstraintType::HoleClearance => DrcConstraintType::HoleClearance,
        ConstraintType::EdgeClearance => DrcConstraintType::EdgeClearance,
        ConstraintType::HoleToHole => DrcConstraintType::HoleToHole,
        ConstraintType::PhysicalClearance => DrcConstraintType::PhysicalClearance,
        ConstraintType::PhysicalHoleClearance => DrcConstraintType::PhysicalHoleClearance,
    }
}

fn pick_smaller_constraint(best: &mut Option<DrcConstraint>, candidate: DrcConstraint) -> bool {
    if candidate.is_null() {
        return false;
    }
    match best {
        None => *best = Some(candidate),
        Some(current) => {
            if candidate.value.has_min() && current.value.has_min() && candidate.value.min() < current.value.min() {
                *current = candidate;
            }
        }
    }
    best.as_ref().is_some_and(|b| b.value.has_min() && b.value.min() <= 0)
}

fn segment_box(a: V2, b: V2) -> Box2I {
    let mut bbox = Box2I::default();
    bbox.set_origin(a);
    bbox.set_end(b);
    bbox.normalize();
    bbox
}

impl<'b> PcbnewRuleResolver<'b> {
    pub fn new(rules: &'b BoardRules, board: &'b Board) -> PcbnewRuleResolver<'b> {
        let mut items = HashMap::default();
        for item in all_items(board) {
            items.entry(item.uuid(board)).or_insert(item);
        }
        PcbnewRuleResolver {
            rules,
            board,
            items,
            copper_count: board.copper_layer_count,
            clearance_epsilon: rules.with(|expr| expr.drc_epsilon()),
            has_user_physical_constraint: Cell::new(None),
            clearance_cache: RefCell::default(),
            class_clearances: RefCell::default(),
            place_clearances: RefCell::default(),
            places: RefCell::default(),
            hull_cache: RefCell::default(),
        }
    }

    pub fn rules(&self) -> &'b BoardRules {
        self.rules
    }

    fn board_id(&self, parent: Option<BoardItemRef>) -> Option<BoardId> {
        parent.and_then(|p| self.item_of(p.uuid))
    }

    fn rules_id(&self, parent: Option<BoardItemRef>) -> Option<BoardId> {
        parent.and_then(|p| self.item_of(p.uuid).or_else(|| self.rules.appended_track(p.uuid).map(BoardId::Track)))
    }

    pub fn item_of(&self, uuid: Kiid) -> Option<BoardId> {
        self.items.get(&uuid).copied()
    }

    fn board_layer(&self, pns_layer: i32) -> PcbLayerId {
        PcbLayerId(board_layer_from_pns(self.copper_count, pns_layer))
    }

    fn net_name_of(&self, net: NetHandle) -> String {
        let code = net_code(net);
        if net.is_null() || code < 0 {
            return String::new();
        }
        self.board.nets.get(code as usize).cloned().unwrap_or_default()
    }

    fn find_net(&self, name: &str) -> NetHandle {
        self.board.nets.iter().position(|n| n == name).map_or(NetHandle::NULL, |code| super::net_handle(code as i32))
    }

    fn is_copper(&self, item: Option<ItemRef<'_>>) -> bool {
        let Some(item) = item else { return false };
        match item.parent() {
            None => true,
            Some(parent) => match self.board_id(Some(parent)) {
                Some(id) => is_on_copper_layer(self.board, id),
                None => match self.rules.appended_track(parent.uuid) {
                    Some(index) => self.rules.with(|expr| is_on_copper_layer(expr.board, BoardId::Track(index))),
                    None => PcbLayerId(parent.layer).is_copper(),
                },
            },
        }
    }

    fn is_edge(&self, item: Option<ItemRef<'_>>) -> bool {
        let Some(id) = self.board_id(item.and_then(|i| i.board_item())) else { return false };
        matches!(id.kicad_type(self.board), PCB_SHAPE_T | PCB_TEXTBOX_T | PCB_TABLECELL_T)
            && matches!(id.layer(self.board), EDGE_CUTS | MARGIN)
    }

    fn place_of(&self, item: ItemRef<'_>) -> Option<(Option<Kiid>, u32)> {
        self.rules.places.as_ref()?;
        if let Some(parent) = item.board_item() {
            let moves = item.of_kind(SEGMENT_T | ARC_T | VIA_T | LINE_T);
            return if moves { self.place_of_track(item).map(|place| (None, place)) } else { self.place_of_pad(parent.uuid) };
        }
        if !item.of_kind(SEGMENT_T | VIA_T | HOLE_T) {
            return None;
        }
        let Some(RuleItem::Dummy(dummy)) = self.get_board_item(item, self.board_layer(item.layers().start()), 0) else { return None };
        let spot = (item.kind(), dummy.start, dummy.end, item.parent_pad_via().is_some(), dummy.via);
        if let Some((_, place)) = self.places.borrow().last.filter(|(last, _)| *last == spot) {
            return Some((None, place));
        }
        let mut around = self.rules.place_of(dummy);
        around.extend([self.is_drilled_hole(item), self.is_non_plated_slot(item)].map(u32::from));
        let mut book = self.places.borrow_mut();
        let place = book.number(around);
        book.last = Some((spot, place));
        Some((None, place))
    }

    fn place_of_pad(&self, uuid: Kiid) -> Option<(Option<Kiid>, u32)> {
        if let Some(&known) = self.places.borrow().pads.get(&uuid) {
            return Some(known);
        }
        let id = self.item_of(uuid).filter(|id| !matches!(id, BoardId::Track(_)))?;
        let plain = self.rules.plain_item(id);
        let mut book = self.places.borrow_mut();
        let placed = plain.map_or((Some(uuid), 0), |marks| (None, book.number(marks)));
        book.pads.insert(uuid, placed);
        Some(placed)
    }

    fn place_of_track(&self, item: ItemRef<'_>) -> Option<u32> {
        let slot = item.id?;
        if let Some(&known) = self.places.borrow().tracks.get(&slot) {
            return known;
        }
        let marks = self.rules_id(item.board_item()).filter(|id| matches!(id, BoardId::Track(_))).and_then(|id| self.rules.plain_item(id));
        let mut book = self.places.borrow_mut();
        let place = marks.map(|marks| book.number(marks));
        book.tracks.insert(slot, place);
        place
    }

    fn net_kind(&self, net: NetHandle) -> Option<NetKind> {
        if let Some(&known) = self.places.borrow().nets.get(&net) {
            return Some(known);
        }
        let marks = self.rules.net_marks(if net.is_null() { -1 } else { net_code(net) })?;
        let partner = self.dp_coupled_net(net);
        let mut book = self.places.borrow_mut();
        let next = book.net_kinds.len() as u32;
        let kind = NetKind { kind: *book.net_kinds.entry(marks).or_insert(next), partner };
        book.nets.insert(net, kind);
        Some(kind)
    }

    fn placed_key(&self, a: ItemRef<'_>, b: ItemRef<'_>, use_clearance_epsilon: bool) -> Option<PlacedKey> {
        let side = |item: ItemRef<'_>, net: NetKind| {
            let (board_item, place) = self.place_of(item)?;
            let layers = item.layers();
            Some(PlacedSide { board_item, net: net.kind, layer_start: layers.start(), layer_end: layers.end(), kind: item.kind(), free_pad: item.is_free_pad(), micro: owning_via(item).is_some_and(|via| via.via_type == ViaType::Microvia), place })
        };
        let (net_a, net_b) = (self.net_kind(a.net())?, self.net_kind(b.net())?);
        let mut sides = [side(a, net_a)?, side(b, net_b)?];
        sides.sort_unstable();
        let coupled = !b.net().is_null() && net_a.partner == b.net() || !a.net().is_null() && net_b.partner == a.net();
        Some(PlacedKey { sides, same_net: a.net() == b.net(), coupled, use_clearance_epsilon })
    }

    fn hole_parent(&self, item: ItemRef<'_>) -> Option<BoardId> {
        let parent = item.parent().or_else(|| item.parent_pad_via().and_then(|pv| pv.parent()));
        self.board_id(parent)
    }

    fn placed_via(&self, item: ItemRef<'_>) -> PlacedVia {
        match owning_via(item) {
            Some(via) => PlacedVia {
                via_type: board_via_type(via.via_type),
                top: self.board_layer(via.base.layers.start()),
                bottom: self.board_layer(via.base.layers.end()),
                size: Some((via.diameter(via.base.layers.start()), via.drill)),
            },
            None => PlacedVia { via_type: PcbViaType::Through, top: F_CU, bottom: B_CU, size: None },
        }
    }

    fn get_board_item(&self, item: ItemRef<'_>, layer: PcbLayerId, index: usize) -> Option<RuleItem> {
        let kind = match item.kind() {
            ARC_T => DummyKind::Arc,
            VIA_T | HOLE_T => DummyKind::Via,
            SEGMENT_T | LINE_T => DummyKind::Track,
            _ => return None,
        };
        let end = (kind != DummyKind::Via).then(|| item.anchor(1));
        let net = if item.net().is_null() { -1 } else { net_code(item.net()) };
        let via = (kind == DummyKind::Via && compatible()).then(|| self.placed_via(item));
        Some(RuleItem::Dummy(DummyUpdate { kind, index, layer, net, start: item.anchor(0), end, width: None, via }))
    }

    fn evaluate_line_segments(
        &self,
        ty: DrcConstraintType,
        line_item: ItemRef<'_>,
        opposing: Option<RuleItem>,
        line_is_first: bool,
        index: usize,
        layer: PcbLayerId,
    ) -> Option<DrcConstraint> {
        let line = line_item.as_line().expect("a multi-segment item is a line");
        let chain = &line.line;
        let net = if line_item.net().is_null() { -1 } else { net_code(line_item.net()) };
        let mut best = None;
        for i in 0..chain.segment_count() {
            let dummy = RuleItem::Dummy(DummyUpdate {
                kind: DummyKind::Track,
                index,
                layer,
                net,
                start: chain.cpoint(i),
                end: Some(chain.cpoint(i + 1)),
                width: Some(line.width()),
                via: None,
            });
            let constraint = if line_is_first {
                self.rules.eval(ty, Some(dummy), opposing, layer)
            } else {
                self.rules.eval(ty, opposing, Some(dummy), layer)
            };
            if pick_smaller_constraint(&mut best, constraint) {
                break;
            }
        }
        best
    }

    fn evaluate_line_pairs(&self, ty: DrcConstraintType, a: ItemRef<'_>, b: ItemRef<'_>, layer: PcbLayerId) -> Option<DrcConstraint> {
        let line_a = a.as_line().expect("a multi-segment item is a line");
        let line_b = b.as_line().expect("a multi-segment item is a line");
        let (chain_a, chain_b) = (&line_a.line, &line_b.line);
        let proximity = line_a.width().max(line_b.width()) * 2;
        let net = |item: ItemRef<'_>| if item.net().is_null() { -1 } else { net_code(item.net()) };
        let mut best = None;
        for i in 0..chain_a.segment_count() {
            let (a1, a2) = (chain_a.cpoint(i), chain_a.cpoint(i + 1));
            let mut box_a = segment_box(a1, a2);
            box_a.inflate_by(proximity);
            let dummy_a = DummyUpdate { kind: DummyKind::Track, index: 0, layer, net: net(a), start: a1, end: Some(a2), width: Some(line_a.width()), via: None };
            for j in 0..chain_b.segment_count() {
                let (b1, b2) = (chain_b.cpoint(j), chain_b.cpoint(j + 1));
                if !box_a.intersects(&segment_box(b1, b2)) {
                    continue;
                }
                let dummy_b = DummyUpdate { kind: DummyKind::Track, index: 1, layer, net: net(b), start: b1, end: Some(b2), width: Some(line_b.width()), via: None };
                let constraint = self.rules.eval(ty, Some(RuleItem::Dummy(dummy_a)), Some(RuleItem::Dummy(dummy_b)), layer);
                if pick_smaller_constraint(&mut best, constraint) {
                    return best;
                }
            }
        }
        best
    }
}

impl RuleResolver for PcbnewRuleResolver<'_> {
    fn clearance(&self, a: ItemRef<'_>, b: Option<ItemRef<'_>>, use_clearance_epsilon: bool) -> i32 {
        let class_only = self.rules.class_only_clearances;
        let class_key = b.filter(|_| class_only).map(|b| self.class_clearances.borrow_mut().key(a, b, use_clearance_epsilon));
        let owned_key = b.filter(|_| !class_only).and_then(|b| Some((a.id?.min(b.id?), a.id?.max(b.id?), use_clearance_epsilon)));
        let place_key = b.filter(|_| !class_only && owned_key.is_none()).and_then(|b| self.placed_key(a, b, use_clearance_epsilon));

        if let Some(key) = class_key {
            if let Some(&rv) = self.class_clearances.borrow().values.get(&key) {
                return rv;
            }
        } else if let Some(key) = owned_key {
            if let Some(&rv) = self.clearance_cache.borrow().values.get(&key) {
                return rv;
            }
        } else if let Some(key) = &place_key {
            if let Some(&rv) = self.place_clearances.borrow().get(key) {
                return rv;
            }
        }

        let mut constraint = Constraint::default();
        let mut rv = 0;

        let layers = match b {
            None => a.layers(),
            Some(b) if self.is_edge(Some(a)) => b.layers(),
            Some(b) if self.is_edge(Some(b)) => a.layers(),
            Some(b) => a.layers().intersection(&b.layers()),
        };
        let layers = layers.intersection(&PnsLayerRange::new(PCBNEW_LAYER_ID_START, PCB_LAYER_ID_COUNT - 1));

        let same_net = b.is_some_and(|b| !a.net().is_null() && a.net() == b.net());
        let free_pad = b.is_some_and(|b| a.is_free_pad() || b.is_free_pad());

        let mut query_max = |ty: ConstraintType, layer: i32, rv: &mut i32| {
            if self.query_constraint(ty, Some(a), b, layer, &mut constraint) && constraint.value.min() > *rv {
                *rv = constraint.value.min();
            }
        };

        for layer in layers.start()..=layers.end() {
            if self.is_drilled_hole(a) && b.is_some_and(|b| self.is_drilled_hole(b)) {
                query_max(ConstraintType::HoleToHole, layer, &mut rv);
            } else if (is_hole(Some(a)) || is_hole(b)) && !same_net {
                query_max(ConstraintType::HoleClearance, layer, &mut rv);
            }

            if self.is_copper(Some(a)) && (b.is_none() || self.is_copper(b)) && !same_net && !free_pad {
                query_max(ConstraintType::Clearance, layer, &mut rv);
            }

            if self.is_edge(Some(a)) || self.is_non_plated_slot(a) || self.is_edge(b) || b.is_some_and(|b| self.is_non_plated_slot(b)) {
                query_max(ConstraintType::EdgeClearance, layer, &mut rv);
            }

            if is_hole(Some(a)) || is_hole(b) {
                query_max(ConstraintType::PhysicalHoleClearance, layer, &mut rv);
            }

            query_max(ConstraintType::PhysicalClearance, layer, &mut rv);
        }

        if (same_net || free_pad) && rv == 0 {
            rv = -1;
        }

        if use_clearance_epsilon && rv > 0 {
            rv = (rv - self.clearance_epsilon).max(0);
        }

        if let Some(key) = class_key {
            self.class_clearances.borrow_mut().values.insert(key, rv);
        } else if let Some(key) = owned_key {
            self.clearance_cache.borrow_mut().insert(key, rv);
        } else if let Some(key) = place_key {
            self.place_clearances.borrow_mut().insert(key, rv);
        }

        rv
    }

    fn has_user_defined_physical_constraint(&self) -> bool {
        if self.has_user_physical_constraint.get().is_none() {
            self.has_user_physical_constraint.set(Some(self.rules.engine().has_user_defined_physical_constraint()));
        }
        self.has_user_physical_constraint.get().unwrap_or(false)
    }

    fn dp_coupled_net(&self, net: NetHandle) -> NetHandle {
        if net.is_null() {
            return NetHandle::NULL;
        }
        let (polarity, coupled, _) = match_dp_suffix(&self.net_name_of(net));
        if polarity != 0 { self.find_net(&coupled) } else { NetHandle::NULL }
    }

    fn dp_net_polarity(&self, net: NetHandle) -> i32 {
        match_dp_suffix(&self.net_name_of(net)).0
    }

    fn dp_net_pair(&self, item: ItemRef<'_>, net_p: &mut NetHandle, net_n: &mut NetHandle) -> bool {
        if item.net().is_null() {
            return false;
        }

        let mut name_p = self.net_name_of(item.net());
        let (r, coupled, _) = match_dp_suffix(&name_p);
        let name_n = match r {
            0 => return false,
            1 => coupled,
            _ => std::mem::replace(&mut name_p, coupled),
        };

        let info_p = self.find_net(&name_p);
        let info_n = self.find_net(&name_n);

        if info_p.is_null() || info_n.is_null() {
            return false;
        }

        *net_p = info_p;
        *net_n = info_n;
        true
    }

    fn net_code(&self, net: NetHandle) -> i32 {
        net_code(net)
    }

    fn net_name(&self, net: NetHandle) -> String {
        self.net_name_of(net)
    }

    fn is_in_net_tie(&self, a: ItemRef<'_>) -> bool {
        self.board_id(a.board_item())
            .and_then(BoardId::parent_footprint)
            .is_some_and(|fp| !self.board.footprints[fp].net_tie_pad_groups.is_empty())
    }

    fn is_net_tie_exclusion(&self, item: ItemRef<'_>, collision_pos: V2, colliding_item: ItemRef<'_>) -> bool {
        let colliding = self.rules_id(colliding_item.board_item()).expect("a colliding net-tie item has a board item");
        let colliding_fp = colliding.parent_footprint();
        let item_fp = self.board_id(item.board_item()).and_then(BoardId::parent_footprint);

        if let (Some(c), Some(i)) = (colliding_fp, item_fp) {
            if c == i && !self.board.footprints[i].net_tie_pad_groups.is_empty() {
                return true;
            }
        }

        let layer = self.board_layer(item.layer());
        self.rules.with(|expr| is_net_tie_exclusion(expr, net_code(item.net()), layer, collision_pos, colliding))
    }

    fn is_drilled_hole(&self, item: ItemRef<'_>) -> bool {
        if !is_hole(Some(item)) {
            return false;
        }
        if let Some(parent) = self.hole_parent(item) {
            let any_hole = compatible() && parent.kicad_type(self.board) == PCB_PAD_T;
            return if any_hole { has_hole(self.board, parent) } else { has_drilled_hole(self.board, parent) };
        }
        let parent = item.parent().or_else(|| item.parent_pad_via().and_then(|pv| pv.parent()));
        if compatible() && parent.is_none() {
            return owning_via(item).is_some_and(|via| matches!(via.via_type, ViaType::Through | ViaType::Blind | ViaType::Buried));
        }
        parent.and_then(|p| self.rules.appended_track(p.uuid)).is_some_and(|index| self.rules.with(|expr| has_drilled_hole(expr.board, BoardId::Track(index))))
    }

    fn is_non_plated_slot(&self, item: ItemRef<'_>) -> bool {
        if !is_hole(Some(item)) {
            return false;
        }
        let Some(parent) = self.hole_parent(item) else { return false };
        if parent.kicad_type(self.board) != PCB_PAD_T {
            return false;
        }
        let Some((_, pad)) = pad_of(self.board, parent) else { return false };
        pad.attribute == PadAttrib::Npth && pad.padstack.drill.size.x != pad.padstack.drill.size.y
    }

    fn is_keepout(&self, obstacle: ItemRef<'_>, item: ItemRef<'_>, enforce: &mut bool) -> bool {
        let Some(zone_id) = self.board_id(obstacle.parent()).filter(|id| id.kicad_type(self.board) == PCB_ZONE_T) else {
            return false;
        };
        if !is_keepout_zone(self.board, zone_id) {
            return false;
        }
        let zone = zone_of(self.board, zone_id).expect("a keepout is a zone");

        let other = self.get_board_item(item, self.board_layer(obstacle.layer()), 0);
        *enforce = match other {
            None => false,
            Some(RuleItem::Dummy(dummy)) => match dummy.kind {
                DummyKind::Track | DummyKind::Arc => zone.do_not_allow_tracks,
                DummyKind::Via => zone.do_not_allow_vias,
            },
            Some(RuleItem::Board(_)) => unreachable!("getBoardItem returns a dummy"),
        };
        true
    }

    fn query_constraint(
        &self,
        ty: ConstraintType,
        item_a: Option<ItemRef<'_>>,
        item_b: Option<ItemRef<'_>>,
        layer: i32,
        constraint: &mut Constraint,
    ) -> bool {
        let host = host_type(ty);
        let mut parent_a = self.rules_id(item_a.and_then(|a| a.board_item())).map(RuleItem::Board);
        let mut parent_b = self.rules_id(item_b.and_then(|b| b.board_item())).map(RuleItem::Board);
        let board_layer = self.board_layer(layer);

        let is_multi_segment_line = |item: Option<ItemRef<'_>>, parent: Option<RuleItem>| {
            item.is_some_and(|i| parent.is_none() && i.kind() == LINE_T && i.as_line().is_some_and(|l| l.line.segment_count() > 1))
        };

        let (mut line_a_segments, mut line_b_segments) = (false, false);
        if self.rules.engine().has_geometry_dependent_rules {
            line_a_segments = is_multi_segment_line(item_a, parent_a);
            line_b_segments = is_multi_segment_line(item_b, parent_b);
        }

        let lines_bbox_overlap = || {
            if !line_a_segments || !line_b_segments {
                return true;
            }
            let (a, b) = (item_a.and_then(|i| i.as_line()).unwrap(), item_b.and_then(|i| i.as_line()).unwrap());
            let proximity = a.width().max(b.width()) * 2;
            let mut bbox_a = a.line.bbox(0);
            bbox_a.inflate_by(proximity);
            bbox_a.intersects(&b.line.bbox(0))
        };

        let host_constraint = if (line_a_segments || line_b_segments) && lines_bbox_overlap() {
            if let Some(a) = item_a.filter(|_| parent_a.is_none() && !line_a_segments) {
                parent_a = self.get_board_item(a, board_layer, 0);
            }
            if let Some(b) = item_b.filter(|_| parent_b.is_none() && !line_b_segments) {
                parent_b = self.get_board_item(b, board_layer, 1);
            }

            if line_a_segments && line_b_segments {
                self.evaluate_line_pairs(host, item_a.unwrap(), item_b.unwrap(), board_layer)
            } else if line_a_segments {
                self.evaluate_line_segments(host, item_a.unwrap(), parent_b, true, 0, board_layer)
            } else {
                self.evaluate_line_segments(host, item_b.unwrap(), parent_a, false, 1, board_layer)
            }
        } else {
            if let Some(a) = item_a.filter(|_| parent_a.is_none()) {
                parent_a = self.get_board_item(a, board_layer, 0);
            }
            if let Some(b) = item_b.filter(|_| parent_b.is_none()) {
                parent_b = self.get_board_item(b, board_layer, 1);
            }
            parent_a.map(|a| self.rules.eval(host, Some(a), parent_b, board_layer))
        };

        let Some(host_constraint) = host_constraint.filter(|c| !c.is_null()) else { return false };
        let engine = self.rules.engine();

        if host_constraint.severity(engine) == Severity::Ignore {
            let rule = &engine.rules[host_constraint.parent_rule.expect("a severity comes from a rule")];
            if !rule.is_implicit() || rule.implicit_source != DrcImplicitSource::TuningProfile {
                constraint.value.set_min(-1);
                constraint.rule_name = host_constraint.name(engine);
                constraint.ty = ty;
                return true;
            }
        }

        constraint.value = host_constraint.value;
        constraint.rule_name = host_constraint.name(engine);
        constraint.ty = ty;
        constraint.is_time_domain = host_constraint.options >> ConstraintOption::TimeDomain as u8 & 1 == 1;
        true
    }

    fn clear_cache_for_items(&self, items: &[ItemId]) {
        let (mut classes, mut clearances, mut hulls) = (self.class_clearances.borrow_mut(), self.clearance_cache.borrow_mut(), self.hull_cache.borrow_mut());
        let mut places = self.places.borrow_mut();
        for item in items {
            places.tracks.remove(item);
            classes.forget(*item);
            clearances.forget(*item);
            hulls.remove(item);
        }
    }

    fn clear_caches(&self) {
        self.clearance_cache.borrow_mut().clear();
        self.places.borrow_mut().tracks.clear();
        *self.class_clearances.borrow_mut() = ClassClearances::default();
        self.hull_cache.borrow_mut().clear();
        self.has_user_physical_constraint.set(None);
    }

    fn clear_temporary_caches(&self) {
        *self.class_clearances.borrow_mut() = ClassClearances::default();
    }

    fn clearance_epsilon(&self) -> i32 {
        self.clearance_epsilon
    }

    fn clearance_ceiling(&self) -> Option<i32> {
        self.rules.clearance_ceiling
    }

    fn hull_cache(
        &self,
        item: ItemRef<'_>,
        clearance: i32,
        walkaround_thickness: i32,
        layer: i32,
        iface: Option<&dyn RouterIface>,
    ) -> Rc<ShapeLineChain> {
        let hull = || Rc::new(item.hull(clearance, walkaround_thickness, layer, iface));
        let Some(id) = item.id else { return hull() };
        let sizes = (clearance, walkaround_thickness, layer);
        let known = self.hull_cache.borrow().get(&id).and_then(|hulls| hulls.iter().find(|(key, _)| *key == sizes).map(|(_, hull)| hull.clone()));
        known.unwrap_or_else(|| {
            let hull = hull();
            self.hull_cache.borrow_mut().entry(id).or_default().push((sizes, hull.clone()));
            hull
        })
    }
}
