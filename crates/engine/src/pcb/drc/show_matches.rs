// Port of KiCad 10.0.8 pcbnew/drc/drc_engine.cpp (GetItemsMatchingRule, GetItemsMatchingCondition and the show-match domains).

use std::collections::BTreeSet;

use crate::libeval::drc_rule::{DrcConstraintType, DrcRule, DrcRuleCondition};
use crate::properties::ItemRef;

use super::super::expr::item::{all_items, ItemId};
use super::super::expr::{evaluate_for, ExprBoard, PcbExpr};
use super::super::layer::{
    PcbLayerId, B_ADHES, B_CRTYD, B_FAB, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CRTYD, F_FAB, F_MASK, F_PASTE, F_SILKS, MARGIN,
    UNDEFINED_LAYER,
};
use super::super::pad::PadAttrib;
use super::item_props::{has_hole, is_on_copper_layer};

#[derive(Clone, Copy)]
enum Domain {
    AllItems,
    CopperItems,
    EdgeItems,
    Footprints,
    HoleItems,
    MaskExpansionItems,
    MaskItems,
    Pads,
    PadsAndVias,
    PasteItems,
    RoutingItems,
    SilkItems,
    SilkTargetItems,
    TextItems,
    Vias,
}

struct DomainSpec {
    primary: Domain,
    secondary: Option<(Domain, bool)>,
}

fn is_skippable(board: &ExprBoard, item: ItemId) -> bool {
    matches!(item.view(board.board), ItemRef::PcbGroup(_) | ItemRef::TuningPattern(_))
}

fn on_any(board: &ExprBoard, item: ItemId, layers: &[PcbLayerId]) -> bool {
    layers.iter().any(|&layer| item.is_on_layer(board.board, layer))
}

fn matches_domain(board: &ExprBoard, item: ItemId, domain: Domain) -> bool {
    if is_skippable(board, item) {
        return false;
    }
    let pcb = board.board;
    match domain {
        Domain::AllItems => true,
        Domain::CopperItems => is_on_copper_layer(pcb, item),
        Domain::EdgeItems => {
            if on_any(board, item, &[EDGE_CUTS, MARGIN]) {
                return true;
            }
            matches!(item.view(pcb), ItemRef::Pad(pad) if pad.attribute == PadAttrib::Npth && has_hole(pcb, item))
        }
        Domain::Footprints => matches!(item.view(pcb), ItemRef::Footprint(_)),
        Domain::HoleItems => has_hole(pcb, item),
        Domain::MaskExpansionItems => {
            matches!(item.view(pcb), ItemRef::Pad(_) | ItemRef::Track(_) | ItemRef::Via(_) | ItemRef::PcbShape(_) | ItemRef::Zone(_))
        }
        Domain::MaskItems => on_any(board, item, &[F_MASK, B_MASK]),
        Domain::Pads => matches!(item.view(pcb), ItemRef::Pad(_)),
        Domain::PadsAndVias => matches!(item.view(pcb), ItemRef::Pad(_) | ItemRef::Via(_)),
        Domain::PasteItems => on_any(board, item, &[F_PASTE, B_PASTE]),
        Domain::RoutingItems => matches!(item.view(pcb), ItemRef::Track(_) | ItemRef::Via(_) | ItemRef::Pad(_)),
        Domain::SilkItems => on_any(board, item, &[F_SILKS, B_SILKS]),
        Domain::SilkTargetItems => {
            on_any(board, item, &[F_SILKS, B_SILKS, F_MASK, B_MASK, F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_CRTYD, B_CRTYD, F_FAB, B_FAB])
                || is_on_copper_layer(pcb, item)
                || on_any(board, item, &[EDGE_CUTS, MARGIN])
        }
        Domain::TextItems => {
            matches!(item.view(pcb), ItemRef::PcbField(_) | ItemRef::PcbText(_) | ItemRef::PcbTextBox(_) | ItemRef::PcbTableCell(_) | ItemRef::Dimension(_))
        }
        Domain::Vias => matches!(item.view(pcb), ItemRef::Via(_)),
    }
}

fn domain_spec(constraint: DrcConstraintType) -> DomainSpec {
    use DrcConstraintType::*;
    let only = |primary| DomainSpec { primary, secondary: None };
    match constraint {
        Clearance => only(Domain::CopperItems),
        EdgeClearance => DomainSpec { primary: Domain::CopperItems, secondary: Some((Domain::EdgeItems, true)) },
        HoleClearance => DomainSpec { primary: Domain::HoleItems, secondary: Some((Domain::AllItems, false)) },
        HoleToHole => only(Domain::HoleItems),
        CourtyardClearance => only(Domain::Footprints),
        PhysicalClearance | PhysicalHoleClearance | Creepage => only(Domain::AllItems),
        SilkClearance => DomainSpec { primary: Domain::SilkItems, secondary: Some((Domain::SilkTargetItems, false)) },
        SolderMaskSliver => only(Domain::MaskItems),
        TrackWidth | TrackAngle | TrackSegmentLength | ConnectionWidth | DiffPairGap | MaxUncoupled | Length | Skew | ReturnPath | StubLength => {
            only(Domain::RoutingItems)
        }
        ViaDiameter | ViaCount => only(Domain::Vias),
        HoleSize | MicroviaStackDepth | HoleAspectRatio => only(Domain::HoleItems),
        AnnularWidth => only(Domain::PadsAndVias),
        MinResolvedSpokes => only(Domain::Pads),
        TextHeight | TextThickness => only(Domain::TextItems),
        SolderMaskExpansion => only(Domain::MaskExpansionItems),
        SolderPasteAbsMargin | SolderPasteRelMargin => only(Domain::PasteItems),
        _ => only(Domain::AllItems),
    }
}

fn candidates(board: &ExprBoard, items: &[ItemId], domain: Domain) -> Vec<ItemId> {
    items.iter().copied().filter(|&item| matches_domain(board, item, domain)).collect()
}

fn match_layers(board: &ExprBoard, item: ItemId) -> Vec<PcbLayerId> {
    let mut layers = match item.view(board.board) {
        ItemRef::Pad(pad) => pad.padstack.unique_layers(),
        ItemRef::Via(via) => via.padstack.unique_layers(),
        _ => item.layer_set(board.board).seq().collect(),
    };
    if layers.is_empty() {
        layers.push(UNDEFINED_LAYER);
    }
    layers
}

fn rule_allows_layer(rule: &DrcRule<PcbExpr>, layer: PcbLayerId) -> bool {
    layer == UNDEFINED_LAYER || rule.layer_condition.contains(layer.0)
}

fn condition_holds(
    condition: Option<&DrcRuleCondition<PcbExpr>>,
    board: &ExprBoard,
    a: ItemId,
    b: Option<ItemId>,
    constraint: DrcConstraintType,
    layer: PcbLayerId,
) -> bool {
    condition.is_none_or(|condition| evaluate_for(condition, board, Some(a), b, constraint as i32, layer, None))
}

fn rule_matches_unary(rule: &DrcRule<PcbExpr>, board: &ExprBoard, item: ItemId, constraint: DrcConstraintType) -> bool {
    let mut tested_layer = false;
    for layer in match_layers(board, item) {
        if !rule_allows_layer(rule, layer) {
            continue;
        }
        tested_layer = true;
        if condition_holds(rule.condition.as_ref(), board, item, None, constraint, layer) {
            return true;
        }
    }
    !tested_layer && !item.layer_set(board.board).any() && condition_holds(rule.condition.as_ref(), board, item, None, constraint, UNDEFINED_LAYER)
}

fn pair_layers(rule: &DrcRule<PcbExpr>, board: &ExprBoard, a: ItemId, b: ItemId, constraint: DrcConstraintType) -> Vec<PcbLayerId> {
    let mut layers = Vec::new();
    let mut add = |layer: PcbLayerId| {
        if rule_allows_layer(rule, layer) && !layers.contains(&layer) {
            layers.push(layer);
        }
    };
    match constraint {
        DrcConstraintType::EdgeClearance => match_layers(board, a).into_iter().for_each(&mut add),
        DrcConstraintType::CourtyardClearance => add(UNDEFINED_LAYER),
        _ => {
            match_layers(board, a).into_iter().for_each(&mut add);
            match_layers(board, b).into_iter().for_each(&mut add);
        }
    }
    if layers.is_empty() {
        layers.push(UNDEFINED_LAYER);
    }
    layers
}

fn rule_matches_pair(rule: &DrcRule<PcbExpr>, board: &ExprBoard, a: ItemId, b: ItemId, constraint: DrcConstraintType) -> bool {
    pair_layers(rule, board, a, b, constraint).into_iter().any(|layer| condition_holds(rule.condition.as_ref(), board, a, Some(b), constraint, layer))
}

pub fn get_items_matching_rule(board: &ExprBoard, rule: &DrcRule<PcbExpr>) -> Vec<ItemId> {
    let requires_pairwise = rule.condition.as_ref().is_some_and(|condition| condition.expression().contains("B."));
    let items = all_items(board.board);
    let mut matched = BTreeSet::new();
    for constraint in rule.constraints.iter().filter(|constraint| constraint.ty != DrcConstraintType::Null) {
        let spec = domain_spec(constraint.ty);
        let primary = candidates(board, &items, spec.primary);
        let secondary = spec.secondary.map(|(domain, unary)| (candidates(board, &items, domain), unary));
        if requires_pairwise {
            match &secondary {
                None => {
                    for (index, &a) in primary.iter().enumerate() {
                        for &b in &primary[index + 1..] {
                            if rule_matches_pair(rule, board, a, b, constraint.ty) {
                                matched.extend([a, b]);
                            }
                        }
                    }
                }
                Some((secondary, _)) => {
                    for &a in &primary {
                        for &b in secondary.iter().filter(|&&b| b != a) {
                            if rule_matches_pair(rule, board, a, b, constraint.ty) {
                                matched.extend([a, b]);
                            }
                        }
                    }
                }
            }
        } else {
            matched.extend(primary.iter().copied().filter(|&item| rule_matches_unary(rule, board, item, constraint.ty)));
            if let Some((secondary, true)) = &secondary {
                matched.extend(secondary.iter().copied().filter(|&item| rule_matches_unary(rule, board, item, constraint.ty)));
            }
        }
    }
    matched.into_iter().collect()
}

