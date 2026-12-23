// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_kicad_iface.cpp (spatialTest, classifySegment and m_tracks of
// PNS_PCBNEW_RULE_RESOLVER), extended to conditions that test the place of both items.

use rustc_hash::FxHashMap;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{DrcConstraintType, DrcRuleCondition};
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::expr::{PcbExpr, PcbExprHost};
use crate::router::pns_item::{ItemId, ItemRef, NetHandle, SEGMENT_T};

pub(super) const CLEARANCE_TYPES: [DrcConstraintType; 6] = [
    DrcConstraintType::Clearance,
    DrcConstraintType::HoleClearance,
    DrcConstraintType::HoleToHole,
    DrcConstraintType::EdgeClearance,
    DrcConstraintType::PhysicalClearance,
    DrcConstraintType::PhysicalHoleClearance,
];
const SPATIAL_FUNCTIONS: [&str; 5] = ["intersectsArea", "intersectsCourtyard", "intersectsFrontCourtyard", "intersectsBackCourtyard", "enclosedByArea"];
const PROBE_BITS: u32 = 12;
const MAX_TESTS: usize = 32;

pub(super) type PlaceTest = DrcRuleCondition<PcbExpr>;

fn spatial_call(text: &str) -> Option<(&str, &str, &str)> {
    let call = text.strip_prefix("A.").or_else(|| text.strip_prefix("B."))?;
    let (name, rest) = call.split_once('(')?;
    let (selector, rest) = rest.strip_prefix('\'')?.split_once('\'')?;
    let rest = rest.strip_prefix(')')?;
    let literal = !matches!(selector, "" | "A" | "B") && !selector.contains('\\');
    (SPATIAL_FUNCTIONS.contains(&name) && literal).then_some((name, selector, rest))
}

fn split_spatial_calls(expression: &str, calls: &mut Vec<String>) -> String {
    let (mut kept, mut rest) = (String::new(), expression);
    let mut quoted = false;
    while let Some(next) = rest.chars().next() {
        let in_word = kept.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
        if let Some((name, selector, after)) = spatial_call(rest).filter(|_| !quoted && !in_word) {
            let call = format!("A.{name}('{selector}')");
            if !calls.contains(&call) {
                calls.push(call);
            }
            kept.push_str("(1 == 1)");
            rest = after;
            continue;
        }
        quoted ^= next == '\'';
        kept.push(next);
        rest = &rest[next.len_utf8()..];
    }
    kept
}

fn compiled(expression: &str) -> Option<PlaceTest> {
    let mut condition = PlaceTest::new(expression);
    condition.compile(&PcbExprHost, None, 0, 0).then_some(condition)
}

pub(super) fn place_tests(engine: &DrcEngine) -> Option<Vec<PlaceTest>> {
    let mut calls = Vec::new();
    for condition in CLEARANCE_TYPES.into_iter().flat_map(|kind| engine.constraints(kind)).filter_map(|c| engine.condition(c)) {
        if !condition.reads_only_item_classes() && !compiled(&split_spatial_calls(condition.expression(), &mut calls))?.reads_no_place() {
            return None;
        }
    }
    (calls.len() <= MAX_TESTS).then(|| calls.iter().map(|call| compiled(call)).collect())?
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Probe {
    pub start: V2,
    pub end: V2,
    pub layer: i32,
    pub width: i32,
}

impl Probe {
    fn slot(&self) -> usize {
        let hash = (self.start.x as u32).wrapping_mul(2_654_435_761).wrapping_add(self.start.y as u32);
        let hash = hash.wrapping_mul(33).wrapping_add(self.end.x as u32).wrapping_mul(33).wrapping_add(self.end.y as u32);
        (hash.wrapping_mul(2_654_435_761) >> (32 - PROBE_BITS)) as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct TrackQuestion {
    pub net: NetHandle,
    pub layer: i32,
    pub width: i32,
    pub places: u32,
    pub free_pad: bool,
    pub first: bool,
    pub epsilon: bool,
    pub other: Option<Kiid>,
    pub other_net: NetHandle,
    pub other_layers: (i32, i32),
    pub other_kind: i32,
    pub other_width: i32,
    pub other_free_pad: bool,
}

#[derive(Default)]
pub(super) struct TrackClearances {
    probes: Vec<Option<(Probe, u32)>>,
    known: FxHashMap<ItemId, FxHashMap<TrackQuestion, i32>>,
}

impl TrackClearances {
    pub fn places(&self, probe: &Probe) -> Option<u32> {
        self.probes.get(probe.slot()).copied().flatten().filter(|(known, _)| known == probe).map(|(_, places)| places)
    }

    pub fn keep_places(&mut self, probe: Probe, places: u32) {
        self.probes.resize(1 << PROBE_BITS, None);
        self.probes[probe.slot()] = Some((probe, places));
    }

    pub fn get(&self, obstacle: ItemId, question: &TrackQuestion) -> Option<i32> {
        self.known.get(&obstacle)?.get(question).copied()
    }

    pub fn keep(&mut self, obstacle: ItemId, question: TrackQuestion, clearance: i32) {
        self.known.entry(obstacle).or_default().insert(question, clearance);
    }

    pub fn forget(&mut self, items: &[ItemId]) {
        for item in items {
            self.known.remove(item);
        }
    }

    pub fn clear(&mut self) {
        self.probes.clear();
        self.known.clear();
    }
}

pub(super) fn head_and_obstacle<'i>(a: ItemRef<'i>, b: ItemRef<'i>) -> Option<(ItemRef<'i>, ItemRef<'i>, ItemId)> {
    let (head, other) = if a.id.is_none() { (a, b) } else { (b, a) };
    let fits = head.id.is_none() && head.board_item().is_none() && head.kind() == SEGMENT_T && head.layers().start() == head.layers().end();
    Some((head, other, other.id.filter(|_| fits)?))
}
