use std::collections::HashSet;

use crate::core::pcb_item::{BoardRef, ids};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::libeval::compiler::Compiler;
use crate::libeval::drc_rules_parser::condition_texts;
use crate::libeval::units::wild_compare_string;
use crate::pcb::expr::PcbExpr;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::drc::item_props::clearance_overrides;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, pad_bbox, text_bbox};
use crate::pcb::layer::{EDGE_CUTS, MARGIN, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::shared::Shared;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;

use super::geometry::{drawing_meets, track_box_distance};
use super::names::Names;

pub const EXACT_REACH: i32 = 1_000_000;

const LOCAL_FUNCTIONS: [&str; 17] = [
    "existsonlayer",
    "isplated",
    "ismicrovia",
    "isblindvia",
    "isburiedvia",
    "isblindburiedvia",
    "memberof",
    "memberofgroup",
    "memberoffootprint",
    "memberofsheet",
    "memberofsheetorchildren",
    "iscoupleddiffpair",
    "indiffpair",
    "getfield",
    "hasnetclass",
    "hasexactnetclass",
    "hascomponentclass",
];
const AREA_FUNCTIONS: [&str; 4] = ["insidearea", "intersectsarea", "intersectskeepout", "enclosedbyarea"];
const COURTYARD_FUNCTIONS: [&str; 6] =
    ["insidecourtyard", "insidefrontcourtyard", "insidebackcourtyard", "intersectscourtyard", "intersectsfrontcourtyard", "intersectsbackcourtyard"];

#[derive(Debug, Clone)]
pub struct Region {
    pub area: Option<Box2I>,
    pub seeds: HashSet<Kiid>,
    reach: Vec<Box2I>,
}

#[derive(Debug, Default)]
pub struct RuleReach {
    pub local: bool,
    areas: bool,
    courtyards: bool,
    literals: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Named {
    footprints: Vec<bool>,
}

fn outline_layer(layer: PcbLayerId) -> bool {
    layer == EDGE_CUTS || layer == MARGIN
}

fn slot(pad: &Pad) -> bool {
    let drill = pad.padstack.drill.size;
    pad.attribute == PadAttrib::Npth && drill.x != 0 && drill.y != 0 && drill.x != drill.y
}

impl RuleReach {
    pub fn of(rules: Option<&str>) -> RuleReach {
        let mut reach = RuleReach { local: true, ..RuleReach::default() };
        let Some(rules) = rules else { return reach };
        reach.read(&condition_texts(rules));
        if rules.contains("solder_mask_expansion") {
            reach.local = false;
        }
        reach
    }

    pub fn read(&mut self, conditions: &[String]) {
        for name in conditions.iter().flat_map(|condition| Compiler::<PcbExpr>::without_units().called_functions(condition)) {
            let name = name.to_ascii_lowercase();
            if AREA_FUNCTIONS.contains(&name.as_str()) {
                self.areas = true;
            } else if COURTYARD_FUNCTIONS.contains(&name.as_str()) {
                self.courtyards = true;
            } else if !LOCAL_FUNCTIONS.contains(&name.as_str()) {
                self.local = false;
            }
        }
        self.literals.extend(conditions.iter().flat_map(|condition| condition.split('\'').skip(1).step_by(2).map(str::to_owned)));
    }

    pub fn reads_places(&self) -> bool {
        self.areas || self.courtyards
    }

    pub fn reads_other_copper(&self, board: &Board) -> bool {
        let named = |zone: &Zone| !zone.is_rule_area && self.names_zone(zone);
        self.courtyards || board.zones.iter().any(|zone| named(zone)) || board.footprints.iter().any(|footprint| footprint.zones.iter().any(named))
    }

    fn names_zone(&self, zone: &Zone) -> bool {
        let uuid = zone.uuid.to_string();
        self.areas && self.literals.iter().any(|literal| wild_compare_string(literal, &zone.name, true) || literal.eq_ignore_ascii_case(&uuid))
    }

    fn names_footprint(&self, footprint: &Footprint) -> bool {
        let selected = |literal: &String| {
            literal.to_ascii_uppercase().starts_with("${CLASS:")
                || wild_compare_string(literal, footprint.reference(), true)
                || (literal.contains(':') && wild_compare_string(literal, &footprint.fpid.format(), true))
        };
        (self.courtyards && self.literals.iter().any(selected)) || footprint.zones.iter().any(|zone| self.names_zone(zone))
    }

    pub fn named(&self, board: &Board) -> Named {
        Named {
            footprints: board.footprints.iter().map(|footprint| self.names_footprint(footprint)).collect(),
        }
    }
}

impl Region {
    pub fn around(board: &Board, names: &Names, area: Box2I) -> Region {
        let mut seeds = HashSet::new();
        let max_error = board.design.max_error;
        let (bodies, wholes) = (names.part_boxes(board), names.whole_boxes(board));
        for (index, footprint) in board.footprints.iter().enumerate() {
            if !wholes[index].intersects(&area) {
                continue;
            }
            if bodies[index].intersects(&area) {
                seeds.insert(footprint.uuid);
            }
            seeds.extend(footprint.pads.iter().filter(|pad| pad_bbox(pad, max_error).intersects(&area)).map(|pad| pad.uuid));
            for field in footprint.fields.iter().filter(|field| field.text.base.visible) {
                if text_bbox(board, Some(footprint), &field.text).intersects(&area) {
                    seeds.insert(field.text.uuid);
                }
            }
            seeds.extend(footprint.drawings.iter().filter(|drawing| drawing_meets(board, Some(footprint), drawing, &area).is_some()).map(Drawing::uuid));
            seeds.extend(footprint.zones.iter().filter(|zone| outline_meets(zone, &area)).map(|zone| zone.uuid));
        }
        for (track, bbox) in board.tracks.iter().zip(names.track_boxes(board)) {
            let meets = bbox.intersects(&area)
                && match track {
                    BoardTrack::Track(segment) => track_box_distance(segment, &area) == 0,
                    BoardTrack::Via(_) => true,
                };
            if meets {
                seeds.insert(track.uuid());
            }
        }
        seeds.extend(board.drawings.iter().filter(|drawing| drawing_meets(board, None, drawing, &area).is_some()).map(Drawing::uuid));
        seeds.extend(board.zones.iter().filter(|zone| outline_meets(zone, &area)).map(|zone| zone.uuid));
        Region { area: Some(area), seeds, reach: vec![area] }
    }

    pub fn of_boxes(reach: Vec<Box2I>) -> Region {
        Region { area: None, seeds: HashSet::new(), reach }
    }

    pub fn of_items(board: &Board, names: &Names, items: &[ItemId]) -> Region {
        let mut region = Region { area: None, seeds: HashSet::new(), reach: Vec::new() };
        for &item in items {
            match item {
                ItemId::Footprint(index) => {
                    region.seeds.extend(ids(BoardRef::Footprint(&board.footprints[index as usize])));
                    region.reach.push(names.whole_boxes(board)[index as usize]);
                }
                ItemId::Zone(index) => {
                    region.seeds.insert(item.uuid(board));
                    region.reach.push(zone_bbox(&board.zones[index as usize]));
                }
                ItemId::Drawing(index) => {
                    region.seeds.insert(item.uuid(board));
                    region.reach.extend(drawing_bbox(board, None, &board.drawings[index as usize]));
                }
                other => {
                    region.seeds.insert(other.uuid(board));
                    region.reach.extend(names.item_box(board, other));
                }
            }
        }
        region
    }

    pub fn keeps(&self, position: V2, items: &[Kiid]) -> bool {
        let seeded = items.iter().any(|uuid| self.seeds.contains(uuid));
        match self.area {
            Some(area) => area.contains(position) || (seeded && area.inflated_by(EXACT_REACH).contains(position)),
            None => seeded,
        }
    }

    pub fn members(&self, board: &Board, named: &Named, names: &Names, margin: i32) -> Members {
        let max_error = board.design.max_error;
        let mut reach: Vec<Box2I> = self.reach.iter().map(|bbox| bbox.inflated_by(margin)).collect();
        let wholes = names.whole_boxes(board);
        let track_boxes = names.track_boxes(board);
        let meets = |reach: &[Box2I], bbox: &Box2I| reach.iter().any(|rect| rect.intersects(bbox));
        let kept = |reach: &[Box2I], index: usize| {
            let footprint = &board.footprints[index];
            named.footprints[index]
                || meets(reach, &wholes[index])
                || reach.iter().any(|rect| rect.contains(footprint.pos))
                || footprint.drawings.iter().any(|drawing| outline_layer(drawing.layer()))
                || footprint.pads.iter().any(slot)
                || footprint.zones.iter().any(|zone| zone.is_rule_area)
        };
        let mut cut = Vec::new();
        let mut cuts = |bbox: Box2I| {
            if meets(&reach, &bbox) && !reach.iter().any(|rect| rect.contains_box(&bbox)) {
                cut.push(bbox.inflated_by(margin.max(max_error)));
            }
        };
        for (index, footprint) in board.footprints.iter().enumerate() {
            if meets(&reach, &wholes[index]) {
                footprint.pads.iter().for_each(|pad| cuts(pad_bbox(pad, max_error)));
            }
        }
        for (track, bbox) in board.tracks.iter().zip(track_boxes) {
            if matches!(track, BoardTrack::Via(_)) {
                cuts(*bbox);
            }
        }
        reach.append(&mut cut);
        Members {
            footprints: (0..board.footprints.len()).filter(|&index| kept(&reach, index)).collect(),
            tracks: board.tracks.iter().zip(track_boxes).enumerate().filter(|(_, (_, bbox))| meets(&reach, bbox)).map(|(index, _)| index).collect(),
            drawings: board.drawings.iter().enumerate().filter(|(_, drawing)| outline_layer(drawing.layer()) || drawing_bbox(board, None, drawing).is_some_and(|bbox| meets(&reach, &bbox))).map(|(index, _)| index).collect(),
            hidden: board.zones.iter().map(|zone| !zone.is_rule_area && !meets(&reach, &zone_bbox(zone))).collect(),
        }
    }

    #[cfg(test)]
    pub fn sub_board(&self, board: &Board, frame: &Board, named: &Named, names: &Names, margin: i32) -> (Board, Vec<bool>) {
        let members = self.members(board, named, names, margin);
        (self.build(board, frame, &members), members.hidden)
    }

    pub fn build(&self, board: &Board, frame: &Board, members: &Members) -> Board {
        let mut sub = frame.clone();
        sub.footprints = members.footprints.iter().map(|&index| board.footprints[index].clone()).collect();
        sub.tracks = Shared::new(members.tracks.iter().map(|&index| board.tracks[index].clone()).collect());
        sub.drawings = Shared::new(members.drawings.iter().map(|&index| board.drawings[index].clone()).collect());
        sub.zones = board.zones.clone();
        sub.zone_triangulations = board.zone_triangulations.clone();
        sub
    }
}

pub struct Members {
    pub footprints: Vec<usize>,
    pub tracks: Vec<usize>,
    pub drawings: Vec<usize>,
    pub hidden: Vec<bool>,
}

impl Members {
    pub fn keep(&mut self, item: ItemId) {
        let (indexes, index) = match item {
            ItemId::Track(index) => (&mut self.tracks, index as usize),
            ItemId::Drawing(index) | ItemId::TableCell { table: index, .. } => (&mut self.drawings, index as usize),
            ItemId::Footprint(index) => (&mut self.footprints, index as usize),
            ItemId::Zone(index) => return self.hidden[index as usize] = false,
            _ => match item.parent_footprint() {
                Some(footprint) => (&mut self.footprints, footprint),
                None => return,
            },
        };
        if let Err(at) = indexes.binary_search(&index) {
            indexes.insert(at, index);
        }
    }
}

pub fn frame(board: &Board) -> Board {
    let mut frame = board.clone();
    frame.footprints = Vec::new();
    frame.tracks = Shared::new(Vec::new());
    frame.drawings = Shared::new(Vec::new());
    frame.zones = Vec::new();
    frame.markers.clear();
    frame.zone_triangulations = Default::default();
    frame
}

pub fn board_reach(board: &Board) -> i32 {
    let zone_clearance = |zone: &Zone| if zone.is_rule_area { 0 } else { zone.clearance };
    let design = &board.design;
    let mut worst = 0;
    let mut mask = design.solder_mask_expansion;
    for zone in board.zones.iter() {
        worst = worst.max(zone_clearance(zone));
    }
    for track in board.tracks.iter() {
        if let BoardTrack::Track(segment) = track {
            mask = mask.max(segment.local_solder_mask_margin.unwrap_or(0));
        }
    }
    for drawing in board.drawings.iter() {
        if let Drawing::Shape(shape) = drawing {
            mask = mask.max(shape.local_solder_mask_margin.unwrap_or(0));
        }
    }
    for (f, footprint) in board.footprints.iter().enumerate() {
        mask = mask.max(footprint.solder_mask_margin.unwrap_or(0));
        for (pad, item) in footprint.pads.iter().zip(0..) {
            if let Some((value, _)) = clearance_overrides(board, ItemId::Pad { footprint: f as u32, pad: item }) {
                worst = worst.max(value);
            }
            mask = mask.max(pad.padstack.solder_mask_margin.unwrap_or(0)).max(pad.padstack.back_solder_mask_margin.unwrap_or(0));
        }
        for zone in &footprint.zones {
            worst = worst.max(zone_clearance(zone));
        }
        for drawing in &footprint.drawings {
            if let Drawing::Shape(shape) = drawing {
                mask = mask.max(shape.local_solder_mask_margin.unwrap_or(0));
            }
        }
    }
    worst.max(design.solder_mask_min_width.saturating_add(mask.max(0).saturating_mul(2)))
}

fn outline_meets(zone: &Zone, area: &Box2I) -> bool {
    if !zone_bbox(zone).intersects(area) {
        return false;
    }
    let centre = area.centre();
    let mut crossings = 0;
    for chain in &zone.outline {
        let points = &chain.points;
        for (index, &a) in points.iter().enumerate() {
            let b = points[(index + 1) % points.len()];
            if area.contains(a) || area.intersects_segment(a, b) {
                return true;
            }
            if (a.y > centre.y) != (b.y > centre.y) {
                let x = f64::from(a.x) + (f64::from(centre.y) - f64::from(a.y)) * f64::from(b.x - a.x) / f64::from(b.y - a.y);
                if f64::from(centre.x) < x {
                    crossings += 1;
                }
            }
        }
    }
    crossings % 2 == 1
}
