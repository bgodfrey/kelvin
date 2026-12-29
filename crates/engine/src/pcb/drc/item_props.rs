// Port of KiCad 10.0.8 pcbnew/pad.cpp, pcbnew/footprint.h, pcbnew/footprint.cpp (BuildNetTieCache,
// MapPadNumbersToNetTieGroups), pcbnew/zone.h, pcbnew/pcb_track.h, pcbnew/pcb_shape.cpp and include/board_item.h:
// the item getters that DRC_ENGINE::EvalRules reads.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::libeval::drc_rule::ZoneConnection;
use crate::properties::ItemRef;

use super::super::board::Board;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::footprint::Footprint;
use super::super::item::Drawing;
use super::super::layer::{PcbLayerId, F_CU};
use super::super::pad::Pad;
use super::super::track::{BoardTrack, ViaType};
use super::super::zone::{TeardropType, Zone, ZoneConnection as ZoneZoneConnection};

pub type NetTieCache = HashMap<ItemId, BTreeSet<i32>>;

pub fn pad_of(board: &Board, item: ItemId) -> Option<(&Footprint, &Pad)> {
    match item {
        ItemId::Pad { footprint, pad } => {
            let fp = board.footprint(footprint);
            Some((fp, &fp.pads[pad as usize]))
        }
        _ => None,
    }
}

pub fn zone_of(board: &Board, item: ItemId) -> Option<&Zone> {
    match item {
        ItemId::Zone(i) => Some(board.zone(i)),
        ItemId::FpZone { footprint, zone } => Some(&board.footprint(footprint).zones[zone as usize]),
        _ => None,
    }
}

pub fn is_connected(board: &Board, item: ItemId) -> bool {
    match item {
        ItemId::Pad { .. } | ItemId::Track(_) => true,
        ItemId::Drawing(i) => matches!(board.drawing(i), Drawing::Shape(shape) if shape.layer.is_copper()),
        ItemId::Zone(i) => !board.zone(i).is_rule_area,
        ItemId::FpZone { footprint, zone } => !board.footprint(footprint).zones[zone as usize].is_rule_area,
        _ => false,
    }
}

pub fn is_on_copper_layer(board: &Board, item: ItemId) -> bool {
    match item {
        ItemId::Pad { footprint, pad } => board.footprint(footprint).pads[pad as usize].is_on_copper_layer(),
        ItemId::Track(_) => true,
        ItemId::Drawing(i) => board.drawing(i).layer().is_copper(),
        ItemId::FpDrawing { footprint, drawing } => board.footprint(footprint).drawings[drawing as usize].layer().is_copper(),
        ItemId::Zone(i) => board.zone(i).is_on_copper_layer(),
        ItemId::FpZone { footprint, zone } => board.footprint(footprint).zones[zone as usize].is_on_copper_layer(),
        ItemId::Group(_) | ItemId::FpGroup { .. } | ItemId::Generator(_) => false,
        _ => item.layer(board).is_copper(),
    }
}

pub fn is_keepout_zone(board: &Board, item: ItemId) -> bool {
    zone_of(board, item).is_some_and(|zone| {
        zone.is_rule_area
            && (zone.do_not_allow_tracks
                || zone.do_not_allow_vias
                || zone.do_not_allow_pads
                || zone.do_not_allow_footprints
                || zone.do_not_allow_zone_fills)
    })
}

pub fn has_drilled_hole(board: &Board, item: ItemId) -> bool {
    match item {
        ItemId::Pad { footprint, pad } => {
            let size = board.footprint(footprint).pads[pad as usize].padstack.drill.size;
            size.x > 0 && size.y > 0 && size.x == size.y
        }
        ItemId::Track(i) => matches!(board.track(i), BoardTrack::Via(via) if via.via_type != ViaType::Micro),
        _ => false,
    }
}

pub fn has_hole(board: &Board, item: ItemId) -> bool {
    match item {
        ItemId::Pad { footprint, pad } => {
            let size = board.footprint(footprint).pads[pad as usize].padstack.drill.size;
            size.x > 0 && size.y > 0
        }
        ItemId::Track(i) => matches!(board.track(i), BoardTrack::Via(_)),
        _ => false,
    }
}

pub fn is_teardrop_area(board: &Board, item: ItemId) -> bool {
    zone_of(board, item).is_some_and(|zone| zone.teardrop_type != TeardropType::None)
}

fn footprint_local_clearance(fp: &Footprint) -> Option<(i32, String)> {
    fp.clearance.map(|clearance| (clearance, format!("footprint {}", fp.reference())))
}

pub fn clearance_overrides(board: &Board, item: ItemId) -> Option<(i32, String)> {
    let (fp, pad) = pad_of(board, item)?;
    match pad.padstack.copper_layer(F_CU).clearance {
        Some(clearance) => Some((clearance, "pad".to_string())),
        None => footprint_local_clearance(fp),
    }
}

pub fn local_clearance(board: &Board, item: ItemId) -> Option<(i32, String)> {
    if let Some((_, pad)) = pad_of(board, item) {
        return pad.padstack.copper_layer(F_CU).clearance.map(|clearance| (clearance, "pad".to_string()));
    }
    match zone_of(board, item) {
        Some(zone) if !zone.is_rule_area => Some((zone.clearance, "zone".to_string())),
        _ => None,
    }
}

pub fn zone_connection_of(value: i32) -> ZoneConnection {
    match value {
        0 => ZoneConnection::None,
        1 => ZoneConnection::Thermal,
        2 => ZoneConnection::Full,
        3 => ZoneConnection::ThtThermal,
        _ => ZoneConnection::Inherited,
    }
}

pub fn zone_pad_connection(zone: &Zone) -> ZoneConnection {
    match zone.pad_connection {
        ZoneZoneConnection::Inherited => ZoneConnection::Inherited,
        ZoneZoneConnection::None => ZoneConnection::None,
        ZoneZoneConnection::Thermal => ZoneConnection::Thermal,
        ZoneZoneConnection::Full => ZoneConnection::Full,
        ZoneZoneConnection::ThtThermal => ZoneConnection::ThtThermal,
    }
}

pub fn pad_local_zone_connection(pad: &Pad) -> ZoneConnection {
    zone_connection_of(pad.padstack.copper_layer(F_CU).zone_connection.unwrap_or(-1))
}

pub fn local_solder_mask_margin(board: &Board, item: ItemId) -> Option<i32> {
    match item.view(board) {
        ItemRef::Pad(pad) => pad.padstack.solder_mask_margin,
        ItemRef::PcbShape(shape) => shape.local_solder_mask_margin,
        ItemRef::Track(track) => track.local_solder_mask_margin,
        _ => None,
    }
}

pub fn map_pad_numbers_to_net_tie_groups(fp: &Footprint) -> BTreeMap<String, i32> {
    let mut map: BTreeMap<String, i32> = fp.pads.iter().map(|pad| (pad.number.clone(), -1)).collect();
    for_each_net_tie_pad(fp, |pad, group| {
        map.insert(pad.to_string(), group);
    });
    map
}

pub fn net_tie_group(fp: &Footprint, pad: &Pad) -> i32 {
    let mut found = -1;
    for_each_net_tie_pad(fp, |number, group| {
        if number == pad.number {
            found = group;
        }
    });
    found
}

fn for_each_net_tie_pad(fp: &Footprint, mut visit: impl FnMut(&str, i32)) {
    let mut process = |pad: &str, group: i32| {
        let pad = pad.trim_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c));
        if !pad.is_empty() {
            visit(pad, group);
        }
    };
    for (index, group) in (0..).zip(fp.net_tie_pad_groups.iter()) {
        let mut escaped = false;
        let mut pad = String::new();
        for ch in group.chars() {
            if escaped {
                escaped = false;
                pad.push(ch);
                continue;
            }
            match ch as u32 & 0xFF {
                0x5C => escaped = true,
                0x2C => {
                    process(&pad, index);
                    pad.clear();
                }
                _ => pad.push(ch),
            }
        }
        process(&pad, index);
    }
}

pub fn build_net_tie_cache(board: &ExprBoard, index: u32) -> NetTieCache {
    let fp = board.board.footprint(index);
    let mut cache = NetTieCache::new();
    let map = map_pad_numbers_to_net_tie_groups(fp);
    let mut layer_shapes: BTreeMap<PcbLayerId, Vec<ItemId>> = BTreeMap::new();
    for (drawing, item) in (0..).zip(fp.drawings.iter()) {
        if !matches!(item, Drawing::Shape(_)) {
            continue;
        }
        let shape = ItemId::FpDrawing { footprint: index, drawing };
        for layer in shape.layer_set(board.board).seq() {
            if layer.is_copper() && board.board.enabled_layers.contains(layer) {
                layer_shapes.entry(layer).or_default().push(shape);
            }
        }
    }
    let group = |pad: &Pad| map.get(&pad.number).copied().filter(|&group| group >= 0);
    for (ii, pad) in fp.pads.iter().enumerate() {
        let Some(pad_group) = group(pad) else { continue };
        let pad_item = ItemId::Pad { footprint: index, pad: ii as u32 };
        let mut has_net_tie = false;
        for (jj, other) in fp.pads.iter().enumerate() {
            if jj == ii || group(other) != Some(pad_group) {
                continue;
            }
            let other_item = ItemId::Pad { footprint: index, pad: jj as u32 };
            cache.entry(pad_item).or_default().extend([pad.net, other.net]);
            cache.entry(other_item).or_default().extend([other.net, pad.net]);
            has_net_tie = true;
        }
        if !has_net_tie {
            continue;
        }
        for (&layer, shapes) in &layer_shapes {
            let pad_shape = board.effective_shape(pad_item, layer);
            for &shape in shapes {
                let other_shape = board.effective_shape(shape, layer);
                if pad_shape.as_ref().collide(&other_shape.as_ref(), 0, None, None) {
                    let nets = cache.get(&pad_item).cloned().unwrap_or_default();
                    cache.entry(shape).or_default().extend(nets);
                }
            }
        }
    }
    cache
}

impl ExprBoard<'_> {
    pub fn net_tie_cache(&self, footprint: usize) -> &NetTieCache {
        self.net_ties[footprint].get_or_init(|| build_net_tie_cache(self, footprint as u32))
    }
}
