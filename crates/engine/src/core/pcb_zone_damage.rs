// Port of KiCad 10.0.8 pcbnew/board_commit.cpp (BOARD_COMMIT::propagateDamage: the zones that a changed item makes stale)
// and of the dirty set of pcbnew/tools/zone_filler_tool.h (ZONE_FILLER_TOOL::DirtyZone, read by ZoneFillDirty).

use std::collections::BTreeSet;

use serde_json::Value;

use super::commit::Picker;
use super::design::{Design, DocId, Held, Slot};
use super::holds_pour;
use super::pcb_item::BoardRef;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::cache::max_clearance_value;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::expr::ExprBoard;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox_with_pads, track_bbox};
use crate::pcb::layer::{B_FAB, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, Lset, MARGIN, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::BoardTrack;
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{CornerSmoothing, Zone};
use crate::project::project_file::ProjectFile;

const EXTRA_CLEARANCE: i32 = 500;
const PREFILTER_REACH_MM: f64 = 100.0;

struct Damage {
    bbox: Box2I,
    layers: Lset,
}

pub(super) const FILL_COMMANDS: &[&str] = &["zone.fill", "zone.fill_selected", "zone.fill_dirty", "zone.unfill", "zone.merge_filled"];

fn copper_reach(layers: Lset) -> Lset {
    if layers.contains(EDGE_CUTS) || layers.contains(MARGIN) { Lset::all_cu() } else { layers.copper_only() }
}

fn damages(design: &Design, board: &Board, item: BoardRef, zones: &mut BTreeSet<Kiid>) -> Vec<Damage> {
    let mut list = Vec::new();
    match item {
        BoardRef::Footprint(footprint) => {
            let pads = design.pad_boxes(footprint, board.design.max_error);
            if copper_reach(Lset::of(&[footprint.layer])).any()
                && let Some(bbox) = footprint_bbox_with_pads(board, footprint, true, &pads)
            {
                list.push(Damage { bbox, layers: Lset::of(&[footprint.layer]) });
            }
            list.extend(footprint.pads.iter().zip(pads.iter()).filter(|(pad, _)| copper_reach(pad.padstack.layer_set).any()).map(|(pad, &bbox)| Damage { bbox, layers: pad.padstack.layer_set }));
            list.extend(
                footprint
                    .drawings
                    .iter()
                    .filter(|drawing| copper_reach(Lset::of(&[drawing.layer()])).any())
                    .filter_map(|drawing| drawing_bbox(board, Some(footprint), drawing).map(|bbox| Damage { bbox, layers: Lset::of(&[drawing.layer()]) })),
            );
            for zone in &footprint.zones {
                zones.insert(zone.uuid);
                list.push(Damage { bbox: zone_bbox(zone), layers: zone.layers });
            }
        }
        BoardRef::Drawing(drawing) => {
            if copper_reach(Lset::of(&[drawing.layer()])).any()
                && let Some(bbox) = drawing_bbox(board, None, drawing)
            {
                list.push(Damage { bbox, layers: Lset::of(&[drawing.layer()]) });
            }
        }
        BoardRef::Track(track) => {
            let layers = match track {
                BoardTrack::Track(track) => Lset::of(&[track.layer]),
                BoardTrack::Via(via) => via.layer_set(board.copper_layer_count, false, false),
            };
            list.push(Damage { bbox: track_bbox(board, track), layers });
        }
        BoardRef::Zone(zone) => {
            zones.insert(zone.uuid);
            list.push(Damage { bbox: zone_bbox(zone), layers: zone.layers });
        }
        BoardRef::Point(_) | BoardRef::Group(_) | BoardRef::Generator(_) => {}
    }
    list
}

fn stale_zones(design: &Design, board: &Board, zones: &[(&Zone, Box2I)], item: BoardRef, dirty: &mut BTreeSet<Kiid>) {
    let found = damages(design, board, item, dirty);
    let near: Vec<&(&Zone, Box2I)> = match found.iter().all(|damage| damage.bbox.is_valid()) {
        true => {
            let span = found.iter().fold(Box2I::default(), |mut span, damage| *span.merge(&damage.bbox));
            zones.iter().filter(|(_, bbox)| bbox.intersects(&span)).collect()
        }
        false => zones.iter().collect(),
    };
    for damage in found {
        let layers = copper_reach(damage.layers);
        if !layers.any() {
            continue;
        }
        for (zone, bbox) in &near {
            if zone.layers.and(layers).any() && bbox.intersects(&damage.bbox) {
                dirty.insert(zone.uuid);
            }
        }
    }
}

fn zone_boxes(board: &Board, reach: impl Fn(&Zone) -> i32) -> Vec<(&Zone, Box2I)> {
    board.zones.iter().map(|zone| &**zone).filter(|zone| !zone.is_rule_area).map(|zone| (zone, zone_bbox(zone).inflated_by(reach(zone)))).collect()
}

const OFF_COPPER: [PcbLayerId; 8] = [F_SILKS, B_SILKS, F_FAB, B_FAB, F_MASK, B_MASK, F_PASTE, B_PASTE];

fn off_copper(layer: PcbLayerId) -> bool {
    OFF_COPPER.contains(&layer)
}

fn only_off_copper_differs(before: &Footprint, now: &Footprint) -> bool {
    let words = |footprint: &Footprint| footprint.fields.iter().map(|field| (field.name.clone(), field.text.base.text.clone())).collect::<Vec<_>>();
    let on_copper = |footprint: &Footprint| {
        let mut rest = footprint.clone();
        rest.fields.retain(|field| !off_copper(field.text.layer));
        rest.drawings.retain(|drawing| !off_copper(drawing.layer()));
        rest.pads.retain(|pad| !matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn) || copper_reach(pad.padstack.layer_set).any());
        for pad in &mut rest.pads {
            let stack = &mut pad.padstack;
            stack.layer_set = stack.layer_set.without(Lset::of(&OFF_COPPER));
            (stack.solder_mask_margin, stack.back_solder_mask_margin) = (None, None);
            (stack.solder_paste_margin, stack.back_solder_paste_margin) = (None, None);
            (stack.solder_paste_margin_ratio, stack.back_solder_paste_margin_ratio) = (None, None);
        }
        (rest.solder_mask_margin, rest.solder_paste_margin, rest.solder_paste_margin_ratio) = (None, None, None);
        rest
    };
    words(before) == words(now) && on_copper(before) == on_copper(now)
}

fn same_copper(was: BoardRef, now: BoardRef) -> bool {
    match (was, now) {
        (BoardRef::Footprint(was), BoardRef::Footprint(now)) => was == now,
        (BoardRef::Drawing(was), BoardRef::Drawing(now)) => was == now,
        (BoardRef::Track(was), BoardRef::Track(now)) => was == now,
        (BoardRef::Zone(was), BoardRef::Zone(now)) => was == now,
        _ => false,
    }
}

fn mark<'a>(design: &Design, board: &Board, zones: &[(&Zone, Box2I)], pickers: impl Iterator<Item = &'a Picker>, skip_off_copper: bool, dirty: &mut BTreeSet<Kiid>) {
    let after = |id: Kiid, at: Slot| design.locate_near(DocId::Board, id, at).map(|slot| design.board_ref(slot));
    for picker in pickers {
        if let Picker::Deleted { doc: DocId::Board, item: Held::Footprint(footprint), .. } | Picker::Changed { doc: DocId::Board, item: Held::Footprint(footprint), .. } = picker {
            design.held_pad_boxes(footprint, board.design.max_error);
        }
        match picker {
            Picker::New { doc: DocId::Board, id, slot, .. } => {
                if let Some(item) = after(*id, *slot) {
                    stale_zones(design, board, zones, item, dirty);
                }
            }
            Picker::Deleted { doc: DocId::Board, item, .. } => stale_zones(design, board, zones, item.board_ref().expect("a board picker holds a board item"), dirty),
            Picker::Changed { doc: DocId::Board, item: before, slot } => {
                let was = before.board_ref().expect("a board picker holds a board item");
                let now = after(before.uuid(), *slot);
                if now.is_some_and(|now| same_copper(was, now)) {
                    continue;
                }
                if skip_off_copper && let (BoardRef::Footprint(was), Some(BoardRef::Footprint(now))) = (was, now) && only_off_copper_differs(was, now) {
                    continue;
                }
                stale_zones(design, board, zones, was, dirty);
                if let Some(item) = now {
                    stale_zones(design, board, zones, item, dirty);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn mark_dirty(design: &Design, pickers: &[Picker], dirty: &mut BTreeSet<Kiid>) {
    let Some((_, board)) = &design.board else { return };
    mark(design, board, &zone_boxes(board, |_| 0), pickers.iter(), false, dirty);
}

pub(super) fn mark_drafted(design: &Design, pickers: &[Picker], dirty: &mut BTreeSet<Kiid>) {
    let Some((_, board)) = &design.board else { return };
    mark(design, board, &zone_boxes(board, |_| 0), pickers.iter(), true, dirty);
}

fn own_reach(item: BoardRef) -> i32 {
    let zone_reach = |zone: &Zone| zone.clearance.max(zone.thermal_gap);
    match item {
        BoardRef::Footprint(footprint) => {
            let pads = footprint.pads.iter().map(|pad| {
                let props = pad.padstack.copper_layer(F_CU);
                props.clearance.unwrap_or(0).max(props.thermal_gap.unwrap_or(0))
            });
            pads.chain(footprint.zones.iter().map(zone_reach)).fold(footprint.clearance.unwrap_or(0), i32::max)
        }
        BoardRef::Zone(zone) => zone_reach(zone),
        _ => 0,
    }
}

fn clearance_reach<'a>(design: &Design, board: &Board, project: Option<&ProjectFile>, pickers: impl Iterator<Item = &'a Picker>) -> i32 {
    let settings = BoardDesignSettings::load(project, board);
    let nets = NetSettings::load(project, &board.legacy);
    let connectivity = ConnectivityData::default();
    let expr = ExprBoard::new(board, &settings, &nets, &connectivity);
    let rules = design.rules_source();
    let engine = DrcEngine::with_rules_text(&expr, rules.text, &rules.name).0;
    let held = pickers.filter_map(|picker| match picker {
        Picker::Changed { doc: DocId::Board, item, .. } | Picker::Deleted { doc: DocId::Board, item, .. } => item.board_ref(),
        _ => None,
    });
    let zones = board.zones.iter().map(|zone| BoardRef::Zone(zone));
    let footprints = board.footprints.iter().map(|footprint| BoardRef::Footprint(footprint));
    let thermal = engine.query_worst_constraint(DrcConstraintType::ThermalReliefGap, false).map_or(0, |worst| worst.value.min());
    let widest = zones.chain(footprints).chain(held).map(own_reach).fold(max_clearance_value(&engine, &expr).max(thermal), i32::max);
    widest.saturating_add(settings.max_error + EXTRA_CLEARANCE)
}

pub(super) fn damaged_within_reach<'a>(design: &Design, project: Option<&ProjectFile>, pickers: impl Iterator<Item = &'a Picker> + Clone) -> BTreeSet<Kiid> {
    let mut marked = BTreeSet::new();
    let Some((_, board)) = &design.board else { return marked };
    mark(design, board, &zone_boxes(board, |_| mm_to_iu(PREFILTER_REACH_MM)), pickers.clone(), true, &mut marked);
    if !board.zones.iter().any(|zone| holds_pour(zone) && marked.contains(&zone.uuid)) {
        return BTreeSet::new();
    }
    let reach = clearance_reach(design, board, project, pickers.clone());
    let fillets = BoardDesignSettings::load(project, board).zone_keep_external_fillets;
    let zone_reach = |zone: &Zone| {
        let fillet = if fillets && zone.corner_smoothing != CornerSmoothing::None { zone.corner_radius } else { 0 };
        reach.saturating_add(zone.min_thickness).saturating_add(fillet)
    };
    marked.clear();
    mark(design, board, &zone_boxes(board, zone_reach), pickers, true, &mut marked);
    let mut spreading: Vec<&Zone> = board.zones.iter().map(|zone| &**zone).filter(|zone| holds_pour(zone) && marked.contains(&zone.uuid)).collect();
    while let Some(higher) = spreading.pop() {
        for lower in board.zones.iter().filter(|zone| holds_pour(zone)) {
            if lower.net != higher.net
                && lower.priority <= higher.priority
                && lower.layers.and(higher.layers).copper_only().any()
                && zone_bbox(lower).inflated_by(zone_reach(lower)).intersects(&zone_bbox(higher))
                && marked.insert(lower.uuid)
            {
                spreading.push(lower);
            }
        }
    }
    marked
}

type FillSettings = ([i32; 7], bool, Vec<(Option<String>, i32, Option<i32>)>, Option<Value>);

fn fill_settings(project: Option<&ProjectFile>, board: &Board, names_matter: bool) -> FillSettings {
    let design = BoardDesignSettings::load(project, board);
    let nets = NetSettings::load(project, &board.legacy);
    let poured: BTreeSet<i32> = board.zones.iter().filter(|zone| holds_pour(zone)).map(|zone| zone.net).collect();
    let classes = board.nets.iter().enumerate().map(|(number, net)| {
        let class = nets.effective_net_class(net);
        (names_matter.then(|| class.name()), class.clearance.get(), poured.contains(&(number as i32)).then(|| class.diff_pair_gap.get()))
    });
    (
        [design.min_clearance, design.min_conn, design.track_min_width, design.copper_edge_clearance, design.hole_clearance, design.min_resolved_spokes, design.max_error],
        design.zone_keep_external_fillets,
        classes.collect(),
        project.and_then(|file| file.get("component_class_settings")).cloned(),
    )
}

pub(super) fn settings_damage<'a>(design: &Design, project: Option<&ProjectFile>, pickers: impl Iterator<Item = &'a Picker>) -> BTreeSet<Kiid> {
    let Some((_, board)) = &design.board else { return BTreeSet::new() };
    let (mut project_was, mut rules_were, mut board_was) = (None, None, None);
    for picker in pickers {
        match picker {
            Picker::Project { other } => {
                project_was.get_or_insert(other);
            }
            Picker::DrcRules { other } => {
                rules_were.get_or_insert(other);
            }
            Picker::BoardSettings { other } => {
                board_was.get_or_insert(other);
            }
            _ => {}
        }
    }
    let names_matter = design.rules_source().text.is_some_and(|rules| rules.to_lowercase().contains("netclass"));
    let changed = rules_were.is_some_and(|were| were.as_deref() != design.rules_source().text)
        || board_was.is_some_and(|was| (was.enabled_layers, was.design.max_error, &was.design.zone_layer_properties) != (board.enabled_layers, board.design.max_error, &board.design.zone_layer_properties))
        || project_was.is_some_and(|was| fill_settings(Some(was), board, names_matter) != fill_settings(project, board, names_matter));
    if !changed {
        return BTreeSet::new();
    }
    board.zones.iter().filter(|zone| holds_pour(zone)).map(|zone| zone.uuid).collect()
}

#[cfg(test)]
#[path = "pcb_zone_damage_tests.rs"]
mod tests;
