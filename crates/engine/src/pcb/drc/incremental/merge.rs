use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use crate::ax::region::RuleReach;
use crate::geom::box2::Box2I;
use crate::geom::vector2d::{V2, V2L};
use crate::kiid::Kiid;

use super::super::super::board::Board;
use super::super::super::expr::ExprBoard;
use super::super::super::expr::item::{ItemId, all_items};
use super::super::super::component_class::ComponentClassSettings;
use super::super::super::design_settings::BoardDesignSettings;
use super::super::super::layer::{Lset, PcbLayerId};
use super::super::code::DrcCode;
use super::super::diff_pair_coupling::{diff_pair_boxes, pair_reach};
use super::super::eval::is_net_a_diff_pair;
use super::super::engine::{DrcEngine, ERROR_LIMIT, EXTENDED_ERROR_LIMIT};
use super::super::registry::PROVIDERS;
use super::super::solder_mask::memo::{MaskCarry, MaskMemo};
use super::super::report::{MarkerLayer, Violation};
use super::{Changes, Checked, EXACT_REACH, Noted, Renet, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Whole,
    Nets,
    Near,
    Edge,
    Layers,
    Items,
    Pairs,
}

pub(super) fn scope(provider: u8) -> Scope {
    let Some(entry) = PROVIDERS.get(usize::from(provider)) else { return Scope::Whole };
    match entry.name {
        "connection_width" | "zone_connections" => Scope::Nets,
        "copper_clearance" => Scope::Near,
        "edge_clearance" => Scope::Edge,
        "sliver_checker" => Scope::Layers,
        "diff_pair_coupling" => Scope::Pairs,
        "track_width" | "via_diameter" | "hole_size" | "annular_width" | "track_segment_length" | "text_dims" | "text_mirroring" | "line_width" | "microvia_constructability" | "disallow" | "misc" | "courtyard_clearance" => Scope::Items,
        _ => Scope::Whole,
    }
}

fn narrowed(provider: u8) -> bool {
    scope(provider) != Scope::Whole
}

pub(super) fn rules_are_local(source: &Source, board: &Board) -> bool {
    let mut reach = RuleReach::of(source.rules);
    reach.read(&ComponentClassSettings::load(source.project).custom_conditions());
    reach.local && !reach.reads_other_copper(board)
}

pub(super) struct Plan {
    changed: HashSet<Kiid>,
    near: Vec<Box2I>,
    nets: HashSet<i32>,
    layers: Lset,
    zones: HashSet<Kiid>,
    zone_order: HashMap<Kiid, usize>,
    nets_whole: bool,
    duplicated: HashSet<Kiid>,
    footprint_rank: Vec<usize>,
    diff_pair_boxes: OnceLock<HashMap<i32, Box2I>>,
    touched_items: Arc<Vec<Box2I>>,
}

type Order = (u8, u8, i32, usize, usize);

fn layer_of(violation: &Violation) -> Option<i32> {
    match violation.layer {
        MarkerLayer::Board(layer) => Some(layer.0),
        MarkerLayer::DrawingSheet => None,
    }
}

fn touched<'a>(edit: &Changes, renets: impl Iterator<Item = &'a Renet>) -> (HashSet<Kiid>, Vec<Box2I>, HashSet<i32>, Lset) {
    let (mut items, mut boxes, mut nets, mut layers) = (edit.items.clone(), edit.boxes.clone(), edit.nets.clone(), copper_layers(edit));
    for renet in renets {
        items.insert(renet.uuid);
        boxes.push(renet.bbox);
        layers = layers.or(renet.layers);
        nets.insert(renet.was);
        nets.insert(renet.now);
    }
    (items, boxes, nets, layers)
}

fn dirty_region(boxes: &[Box2I]) -> Vec<Box2I> {
    boxes.iter().map(|bbox| bbox.inflated_by(EXACT_REACH)).collect()
}

fn near_region(dirty: &[Box2I], reach: i32) -> Vec<Box2I> {
    dirty.iter().map(|bbox| bbox.inflated_by(reach)).collect()
}

fn zone_order(board: &Board) -> HashMap<Kiid, usize> {
    let board_zones = board.zones.iter().map(|zone| zone.uuid);
    let footprint_zones = board.footprints.iter().flat_map(|footprint| footprint.zones.iter().map(|zone| zone.uuid));
    board_zones.chain(footprint_zones).enumerate().map(|(rank, uuid)| (uuid, rank)).collect()
}

fn footprint_rank(board: &Board) -> Vec<usize> {
    let mut by_uuid: Vec<usize> = (0..board.footprints.len()).collect();
    by_uuid.sort_by_key(|&index| board.footprints[index].uuid);
    let mut rank = vec![0; by_uuid.len()];
    for (position, index) in by_uuid.into_iter().enumerate() {
        rank[index] = position;
    }
    rank
}

fn nets_near(expr: &ExprBoard, dirty: &[Box2I], reach: i32) -> HashSet<i32> {
    if reach <= 0 {
        return HashSet::new();
    }
    let near: Vec<Box2I> = dirty.iter().map(|bbox| bbox.inflated_by(reach)).collect();
    all_items(expr.board).into_iter().filter_map(|item| item.net(expr.board).filter(|_| near.iter().any(|bbox| bbox.intersects(&expr.bounding_box(item))))).collect()
}

fn item_rank(item: ItemId, pads_first: bool) -> Option<(i32, usize, usize)> {
    let footprint = |footprint: u32, part: usize, index: u32| (3, footprint as usize, part << 32 | index as usize);
    Some(match item {
        ItemId::Track(index) => (if pads_first { 4 } else { 0 }, index as usize, 0),
        ItemId::Drawing(index) => (1, index as usize, 0),
        ItemId::TableCell { table, cell } => (1, table as usize, cell as usize + 1),
        ItemId::Zone(index) => (2, index as usize, 0),
        ItemId::Field { footprint: f, field } => footprint(f, 0, field),
        ItemId::Pad { footprint: f, pad } => footprint(f, 1, pad),
        ItemId::FpDrawing { footprint: f, drawing } => footprint(f, 2, drawing),
        ItemId::FpZone { footprint: f, zone } => footprint(f, 3, zone),
        ItemId::Footprint(f) => footprint(f, 4, 0),
        _ => return None,
    })
}

fn copper_unit(item: ItemId) -> bool {
    matches!(item, ItemId::Track(_) | ItemId::Pad { .. })
}

fn copper_units(base: &Checked, expr: &ExprBoard, zone_order: &HashMap<Kiid, usize>) -> Vec<Box2I> {
    let everywhere = Box2I::new(V2::new(i32::MIN, i32::MIN), V2L::new(1 << 33, 1 << 33));
    let found = base.noted.iter().map(|noted| &noted.violation).filter(|violation| scope(violation.provider) == Scope::Near && !violation.items.iter().all(|uuid| zone_order.contains_key(uuid)));
    let items = found.flat_map(|violation| violation.items.iter());
    items
        .filter_map(|uuid| match base.duplicated.contains(uuid) {
            true => Some(everywhere),
            false => expr.item_by_uuid(uuid).filter(|&item| copper_unit(item)).map(|item| expr.bounding_box(item)),
        })
        .collect()
}

fn primary(violation: &Violation) -> Option<Kiid> {
    match PROVIDERS.get(usize::from(violation.provider))?.name {
        "edge_clearance" => violation.items.last().copied(),
        _ => violation.items.first().copied(),
    }
}

fn misc_phase(violation: &Violation) -> Option<u8> {
    Some(match violation.code {
        DrcCode::InvalidOutline => 0,
        DrcCode::DisabledLayerItem => 1,
        DrcCode::UnresolvedVariable | DrcCode::GenericWarning | DrcCode::GenericError if violation.items.is_empty() => 3,
        DrcCode::UnresolvedVariable | DrcCode::GenericWarning | DrcCode::GenericError => 2,
        DrcCode::AssertionFailure => 4,
        DrcCode::MissingTuningProfile => 5,
        _ => return None,
    })
}

fn board_wide(violation: &Violation) -> bool {
    violation.code == DrcCode::InvalidOutline
}

fn copper_layers(edit: &Changes) -> Lset {
    edit.copper.iter().fold(Lset::default(), |layers, (_, more)| layers.or(*more))
}

impl Plan {
    pub(super) fn of(edit: &Changes, base: &Checked, renetted: &[Renet], (reach, net_reach): (i32, i32), expr: &ExprBoard) -> Plan {
        let reach = reach.max(base.reach);
        let (changed, boxes, mut nets, layers) = touched(edit, base.renetted.iter().chain(renetted));
        let dirty = dirty_region(&boxes);
        let solid: Vec<Box2I> = edit.solid_boxes.iter().copied().chain(base.renetted.iter().chain(renetted).map(|renet| renet.bbox)).collect();
        let solid = dirty_region(&solid);
        nets.extend(nets_near(expr, &dirty, net_reach));
        let zone_order = zone_order(expr.board);
        let mut near = near_region(&dirty, reach);
        near.extend(copper_units(base, expr, &zone_order));
        let footprint_rank = footprint_rank(expr.board);
        let mut plan = Plan { changed, near, nets, layers, zones: edit.zones.clone(), zone_order, nets_whole: false, duplicated: base.duplicated.clone(), footprint_rank, diff_pair_boxes: OnceLock::new(), touched_items: Arc::new(solid) };
        loop {
            let more: HashSet<i32> = base.noted.iter().filter(|noted| scope(noted.violation.provider) == Scope::Nets && plan.replaces(noted, expr)).flat_map(|noted| noted.nets.iter().copied()).filter(|net| !plan.nets.contains(net)).collect();
            if more.is_empty() {
                break;
            }
            plan.nets.extend(more);
        }
        plan.nets_whole = base.noted.iter().any(|noted| scope(noted.violation.provider) == Scope::Nets && !plan.replaces(noted, expr));
        assert!(base.renetted.iter().chain(renetted).all(|renet| renet.layers.and(plan.layers) == renet.layers), "an update examines every copper layer of an item whose net changed");
        plan
    }

    fn zone_pair(&self, violation: &Violation) -> Option<(usize, usize)> {
        match violation.items[..] {
            [a, b] => Some((*self.zone_order.get(&a)?, *self.zone_order.get(&b)?)),
            _ => None,
        }
    }

    fn order(&self, violation: &Violation, expr: &ExprBoard) -> Option<Order> {
        match scope(violation.provider) {
            Scope::Layers => Some((violation.provider, 0, layer_of(violation)?, 0, 0)),
            Scope::Near => self.zone_pair(violation).and_then(|(a, b)| Some((violation.provider, 1, layer_of(violation)?, a, b))),
            Scope::Pairs => {
                let uuid = violation.items.first().filter(|&uuid| !self.duplicated.contains(uuid))?;
                let (net_p, net_n) = is_net_a_diff_pair(expr, expr.item_by_uuid(uuid)?.net(expr.board)?)?;
                Some((violation.provider, 0, net_p, net_n as usize, 0))
            }
            Scope::Items | Scope::Edge => {
                let name = PROVIDERS[usize::from(violation.provider)].name;
                let phase = if name == "misc" { misc_phase(violation)? } else { u8::from(violation.code == DrcCode::CopperOutsideBoard) };
                if name == "misc" && (violation.items.is_empty() || board_wide(violation)) {
                    return Some((violation.provider, phase, 0, 0, 0));
                }
                if name == "courtyard_clearance" {
                    return self.courtyard_order(violation, expr).map(|(phase, a, b)| (violation.provider, phase, 0, a, b));
                }
                let uuid = primary(violation)?;
                if self.duplicated.contains(&uuid) {
                    return None;
                }
                item_rank(expr.item_by_uuid(&uuid)?, name == "hole_size").map(|(class, a, b)| (violation.provider, phase, class, a, b))
            }
            _ => None,
        }
    }

    fn courtyard_order(&self, violation: &Violation, expr: &ExprBoard) -> Option<(u8, usize, usize)> {
        let footprint_of = |uuid: &Kiid| match expr.item_by_uuid(uuid).filter(|_| !self.duplicated.contains(uuid))? {
            ItemId::Footprint(footprint) | ItemId::Pad { footprint, .. } => Some(footprint as usize),
            _ => None,
        };
        let footprints: Vec<usize> = violation.items.iter().map(footprint_of).collect::<Option<_>>()?;
        match violation.code {
            DrcCode::MalformedCourtyard | DrcCode::MissingCourtyard => Some((0, *footprints.first()?, 0)),
            _ => {
                let ranks = footprints.iter().map(|&footprint| self.footprint_rank[footprint]);
                Some((1, ranks.clone().min()?, ranks.max()?))
            }
        }
    }

    fn diff_pair_examined(&self, noted: &Noted, expr: &ExprBoard) -> bool {
        let Some(pair) = noted.nets.iter().find_map(|&net| is_net_a_diff_pair(expr, net)) else { return true };
        let near = |reach: Box2I| self.near.iter().any(|bbox| bbox.intersects(&reach));
        self.nets_whole || self.nets.contains(&pair.0) || self.nets.contains(&pair.1) || pair_reach(self.diff_pair_boxes.get_or_init(|| diff_pair_boxes(expr)), pair).is_some_and(near)
    }

    fn pair_examined(&self, violation: &Violation) -> bool {
        violation.items.iter().any(|uuid| self.zones.contains(uuid))
    }

    pub(super) fn examined(&self) -> usize {
        self.changed.len()
    }

    pub(super) fn apply(&self, checker: &mut DrcEngine, memo: Option<Arc<MaskMemo>>) {
        if !self.nets_whole {
            checker.examine_only_nets(Arc::new(self.nets.clone()));
        }
        checker.examine_near(Arc::new(self.near.clone()));
        checker.examine_layers(self.layers);
        checker.examine_zones(Arc::new(self.zones.clone()));
        let changed = Arc::new(self.changed.clone());
        checker.keep_mask_memo(memo.map(|memo| MaskCarry { memo, changed: changed.clone(), dirty: self.touched_items.clone() }));
        checker.examine_items(changed.clone());
        checker.examine_local_items(changed);
    }

    fn unit_of_finding_examined(&self, violation: &Violation, expr: &ExprBoard) -> bool {
        violation.items.iter().filter_map(|uuid| expr.item_by_uuid(uuid)).filter(|&item| copper_unit(item)).all(|item| self.near.iter().any(|bbox| bbox.intersects(&expr.bounding_box(item))))
    }

    fn unit_examined(&self, violation: &Violation, expr: &ExprBoard) -> bool {
        primary(violation).is_none_or(|uuid| self.changed.contains(&uuid) || expr.item_by_uuid(&uuid).is_none_or(|item| self.near.iter().any(|bbox| bbox.intersects(&expr.bounding_box(item)))))
    }

    fn replaces(&self, noted: &Noted, expr: &ExprBoard) -> bool {
        let violation = &noted.violation;
        match scope(violation.provider) {
            Scope::Pairs => self.diff_pair_examined(noted, expr),
            Scope::Items if board_wide(violation) => true,
            Scope::Whole => true,
            Scope::Nets => self.nets_whole || noted.nets.iter().any(|net| self.nets.contains(net)) || violation.items.iter().any(|uuid| self.changed.contains(uuid)),
            Scope::Near if self.zone_pair(violation).is_some() => self.pair_examined(violation),
            Scope::Near => true,
            Scope::Layers => layer_of(violation).is_none_or(|layer| self.layers.contains(PcbLayerId(layer))),
            Scope::Items => violation.items.iter().any(|uuid| self.changed.contains(uuid)),
            Scope::Edge => self.unit_examined(violation, expr),
        }
    }

    fn examines(&self, noted: &Noted, expr: &ExprBoard) -> bool {
        let violation = &noted.violation;
        match scope(violation.provider) {
            Scope::Pairs => self.diff_pair_examined(noted, expr),
            Scope::Items if board_wide(violation) => true,
            Scope::Whole => true,
            Scope::Nets => self.nets_whole || noted.nets.iter().all(|net| self.nets.contains(net)),
            Scope::Near if self.zone_pair(violation).is_some() => self.pair_examined(violation),
            Scope::Near => self.unit_of_finding_examined(violation, expr),
            Scope::Layers => layer_of(violation).is_none_or(|layer| self.layers.contains(PcbLayerId(layer))),
            Scope::Items => violation.items.iter().any(|uuid| self.changed.contains(uuid)),
            Scope::Edge => self.unit_examined(violation, expr),
        }
    }

    fn takes(&self, noted: &Noted, expr: &ExprBoard) -> bool {
        let violation = &noted.violation;
        match scope(violation.provider) {
            Scope::Pairs => self.diff_pair_examined(noted, expr),
            Scope::Items if board_wide(violation) => true,
            Scope::Items => violation.items.iter().any(|uuid| self.changed.contains(uuid)),
            Scope::Edge => self.unit_examined(violation, expr),
            Scope::Near if self.zone_pair(violation).is_some() => self.pair_examined(violation),
            _ => true,
        }
    }

    pub(super) fn merge(&self, old: &[Noted], fresh: Vec<Noted>, expr: &ExprBoard) -> Option<Vec<Noted>> {
        assert!(old.iter().filter(|noted| self.replaces(noted, expr)).all(|noted| self.examines(noted, expr)), "an update replaces only findings that its narrowed run examines again");
        let mut merged: Vec<Noted> = old.iter().filter(|noted| !self.replaces(noted, expr)).map(Noted::clone).collect();
        let taken: Vec<Noted> = fresh.into_iter().filter(|noted| self.takes(noted, expr)).collect();
        let unordered = |found: &[Noted]| found.iter().filter(|noted| self.order(&noted.violation, expr).is_none()).map(|noted| noted.violation.provider).collect::<HashSet<u8>>();
        if !unordered(&merged).is_disjoint(&unordered(&taken)) {
            return None;
        }
        merged.extend(taken);
        let ordered: HashSet<u8> = merged.iter().filter(|noted| self.order(&noted.violation, expr).is_some()).map(|noted| noted.violation.provider).collect();
        if merged.iter().any(|noted| ordered.contains(&noted.violation.provider) && self.order(&noted.violation, expr).is_none()) {
            return None;
        }
        merged.sort_by_key(|noted| self.order(&noted.violation, expr).unwrap_or((noted.violation.provider, 0, i32::MIN, 0, 0)));
        Some(merged)
    }
}

fn limit(code: DrcCode) -> usize {
    if matches!(code, DrcCode::Clearance | DrcCode::UnconnectedItems) { EXTENDED_ERROR_LIMIT as usize } else { ERROR_LIMIT as usize }
}

fn narrowed_codes<'a>(found: impl Iterator<Item = &'a Noted>) -> HashSet<DrcCode> {
    let declared = PROVIDERS.iter().enumerate().flat_map(|(index, entry)| entry.codes.iter().map(move |&code| (index as u8, code)));
    let seen = found.map(|noted| (noted.violation.provider, noted.violation.code));
    declared.chain(seen).filter(|&(provider, _)| narrowed(provider)).map(|(_, code)| code).collect()
}

pub(super) fn capped_narrowed(base: &Checked) -> bool {
    let codes = narrowed_codes(base.noted.iter());
    base.capped.iter().any(|code| codes.contains(code))
}

pub(super) fn within_limits(merged: &[Noted], fresh_capped: &[DrcCode], design: &BoardDesignSettings, base: &Checked) -> bool {
    narrowed_codes(merged.iter().chain(&base.noted)).into_iter().filter(|&code| !design.ignore(code)).all(|code| {
        let count = merged.iter().filter(|noted| noted.violation.code == code).count();
        count < limit(code) && !fresh_capped.contains(&code)
    })
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
