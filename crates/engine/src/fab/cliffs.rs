use std::collections::BTreeMap;
use std::path::Path;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU};
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::{BoardTrack, ViaType};

use super::advice::vias_inside_pads;
use super::checks::{counted, millimetres, Check, Examined, Level, Rules};
use super::house::{ounces, Copper, House};
use super::house_rules::{actual, rule, without_local_clearances};

const SPACING_RULE: &str = "fab cliff spacing";
const MIL: f64 = 25_400.0;
const JLC_SMALL_HOLE: i32 = 300_000;
const JLC_SMALL_HOLE_WITH_PAD: i32 = 200_000;
const JLC_SMALL_VIA_PAD: i32 = 450_000;
const JLC_TRACE: i32 = 90_000;
const JLC_SPECIAL_SIDE: i32 = 102_000_000;
const JLC_LONG_SIDE: i32 = 600_000_000;
const JLC_LARGE_AREA_MM2: f64 = 65_000.0;
const JLC_HOLES_PER_M2: f64 = 150_000.0;
const PCBWAY_SMALL_HOLE: i32 = 200_000;
const PCBWAY_HEAVY_COPPER: f64 = 4.0;
const LISTED: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Hole,
    Width,
    Spacing,
    BoardSize,
    HoleDensity,
    CopperWeight,
    Hdi,
    ViaInPad,
    ExtendedParts,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Hole => "Price cliff: small holes",
            Kind::Width => "Price cliff: track width",
            Kind::Spacing => "Price cliff: track spacing",
            Kind::BoardSize => "Price cliff: board size",
            Kind::HoleDensity => "Price cliff: hole count",
            Kind::CopperWeight => "Price cliff: copper weight",
            Kind::Hdi => "Price cliff: blind and buried vias",
            Kind::ViaInPad => "Price cliff: vias in pads",
            Kind::ExtendedParts => "Price cliff: extended parts",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cliff {
    pub kind: Kind,
    pub item: String,
    pub ids: Vec<Kiid>,
    pub at: V2,
    pub layer: PcbLayerId,
    pub why: String,
    pub back: String,
}

fn at_text(at: V2) -> String {
    format!("({}, {})", millimetres(at.x), millimetres(at.y))
}

fn mm_text(iu: i32) -> String {
    format!("{} mm", millimetres(iu))
}

fn mil_text(iu: i32) -> String {
    let mils = f64::from(iu) / MIL;
    let text = format!("{mils:.2}");
    format!("{} mil", text.trim_end_matches('0').trim_end_matches('.'))
}

fn cliff(kind: Kind, item: String, ids: Vec<Kiid>, at: V2, why: impl Into<String>, back: impl Into<String>) -> Cliff {
    Cliff { kind, item, ids, at, layer: F_CU, why: why.into(), back: back.into() }
}

fn via_label(board: &Board, via: &crate::pcb::track::Via) -> String {
    let net = board.net_name(via.net);
    let kind = match via.via_type {
        ViaType::Through => "via",
        ViaType::Blind => "blind via",
        ViaType::Buried => "buried via",
        ViaType::Micro => "micro via",
    };
    if net.is_empty() { format!("{kind} at {}", at_text(via.pos)) } else { format!("{kind} at {}, net {net}", at_text(via.pos)) }
}

fn holes(house: House, board: &Board) -> Vec<Cliff> {
    let mut found = Vec::new();
    let pad_holes = board.footprints.iter().flat_map(|footprint| footprint.pads.iter().map(move |pad| (footprint, pad))).filter(|(_, pad)| pad.padstack.drill.size.x > 0);
    match house {
        House::Jlcpcb => {
            let why = "JLCPCB quotes via holes under 0.2 mm, and 0.2 to 0.3 mm holes with a pad under 0.45 mm, at its small-via price. Plated holes under 0.3 mm cost more than standard holes";
            let back = "a drill of 0.3 mm or more, or a drill of 0.2 mm or more with a via pad of 0.45 mm or more";
            for item in board.tracks.iter() {
                let BoardTrack::Via(via) = item else { continue };
                let (drill, pad) = (via.drill_value(&board.legacy, board.net_name(via.net)), via.width(F_CU));
                if drill > 0 && drill < JLC_SMALL_HOLE && (drill < JLC_SMALL_HOLE_WITH_PAD || pad < JLC_SMALL_VIA_PAD) {
                    let label = format!("{} with a {} drill and {} pad", via_label(board, via), mm_text(drill), mm_text(pad));
                    found.push(cliff(Kind::Hole, label, vec![via.uuid], via.pos, why, back));
                }
            }
            for (footprint, pad) in pad_holes.filter(|(_, pad)| pad.attribute == PadAttrib::Pth) {
                let drill = pad.padstack.drill.size.x.min(if pad.padstack.drill.size.y > 0 { pad.padstack.drill.size.y } else { i32::MAX });
                if drill < JLC_SMALL_HOLE {
                    let label = format!("{} pad {} with a {} drill", footprint.reference(), pad.number, mm_text(drill));
                    found.push(cliff(Kind::Hole, label, vec![pad.uuid], pad.pos, why, "a plated hole of 0.3 mm or more"));
                }
            }
        }
        House::Pcbway => {
            let why = "PCBWay charges extra for holes under 0.2 mm";
            let back = "a drill of 0.2 mm or more";
            for item in board.tracks.iter() {
                let BoardTrack::Via(via) = item else { continue };
                let drill = via.drill_value(&board.legacy, board.net_name(via.net));
                if drill > 0 && drill < PCBWAY_SMALL_HOLE {
                    let label = format!("{} with a {} drill", via_label(board, via), mm_text(drill));
                    found.push(cliff(Kind::Hole, label, vec![via.uuid], via.pos, why, back));
                }
            }
            for (footprint, pad) in pad_holes {
                let drill = pad.padstack.drill.size.x.min(if pad.padstack.drill.size.y > 0 { pad.padstack.drill.size.y } else { i32::MAX });
                if drill < PCBWAY_SMALL_HOLE {
                    let label = format!("{} pad {} with a {} drill", footprint.reference(), pad.number, mm_text(drill));
                    found.push(cliff(Kind::Hole, label, vec![pad.uuid], pad.pos, why, back));
                }
            }
        }
        House::Oshpark => {}
    }
    found
}

fn pcbway_normal(thickness: i32, inner: bool) -> (i32, i32) {
    let row = match ounces(thickness) {
        weight if weight <= 0.75 => 0,
        weight if weight <= 1.5 => 1,
        weight if weight <= 2.5 => 2,
        _ => 3,
    };
    let (width, space) = if inner { [(4.0, 4.0), (4.0, 5.0), (6.0, 8.0), (8.0, 11.0)][row] } else { [(4.0, 5.0), (5.0, 6.0), (7.0, 8.0), (10.0, 12.0)][row] };
    ((width * MIL).round() as i32, (space * MIL).round() as i32)
}

fn weight_text(thickness: i32) -> String {
    let weight = (ounces(thickness) * 10.0).round() / 10.0;
    format!("{weight} oz")
}

fn widths(house: House, board: &Board, copper: Copper) -> Vec<Cliff> {
    let mut found = Vec::new();
    for item in board.tracks.iter() {
        let BoardTrack::Track(track) = item else { continue };
        if !track.layer.is_copper() {
            continue;
        }
        let outer = matches!(track.layer, F_CU | B_CU);
        let (limit, why, back) = match house {
            House::Jlcpcb if copper.layers >= 4 => (
                JLC_TRACE,
                "JLCPCB adds 20 % of the order for 4 to 8 layers, and 30 % for 10 or more, when a track or gap is 3.0 to 3.5 mil".to_string(),
                format!("tracks of {} ({}) or wider", mm_text(JLC_TRACE), mil_text(JLC_TRACE)),
            ),
            House::Pcbway => {
                let thickness = if outer { copper.outer } else { copper.inner };
                let (width, _) = pcbway_normal(thickness, !outer);
                (
                    width,
                    format!("PCBWay lists tracks under {} on {} {} copper as a medium difficulty process", mil_text(width), weight_text(thickness), if outer { "outer" } else { "inner" }),
                    format!("tracks of {} ({}) or wider", mm_text(width), mil_text(width)),
                )
            }
            _ => continue,
        };
        if track.width < limit {
            let label = format!("track on {} from {} to {}, {} wide", track.layer.name(), at_text(track.start), at_text(track.end), mm_text(track.width));
            let mut one = cliff(Kind::Width, label, vec![track.uuid], track.start, why, back);
            one.layer = track.layer;
            found.push(one);
        }
    }
    found
}

pub fn spacing(house: House, path: &Path, board: &Board) -> Vec<Cliff> {
    if house != House::Pcbway {
        return Vec::new();
    }
    let copper = Copper::of(board);
    let outer_space = pcbway_normal(copper.outer, false).1;
    let multi = copper.layers > 2;
    let mut text = "(version 1)\n".to_string();
    text += &rule(&format!("{SPACING_RULE} outer"), multi.then_some("outer"), "clearance", outer_space, None);
    let inner_space = pcbway_normal(copper.inner, true).1;
    if multi {
        text += &rule(&format!("{SPACING_RULE} inner"), Some("inner"), "clearance", inner_space, None);
    }
    let found = Examined::new(path, without_local_clearances(board), None).run(Rules::Text(Some(&text), ""), true);
    found
        .iter()
        .filter(|violation| matches!(violation.code, DrcCode::Clearance) && violation.rule.as_ref().is_some_and(|rule| rule.name.starts_with(SPACING_RULE)))
        .map(|violation| {
            let inner = violation.rule.as_ref().is_some_and(|rule| rule.name.ends_with("inner"));
            let limit = if inner { inner_space } else { outer_space };
            let thickness = if inner { copper.inner } else { copper.outer };
            let label = format!("copper of different nets {} apart at {}", mm_text(actual(violation)), at_text(violation.position));
            cliff(
                Kind::Spacing,
                label,
                violation.items.clone(),
                violation.position,
                format!("PCBWay lists a gap under {} on {} {} copper as a medium difficulty process", mil_text(limit), weight_text(thickness), if inner { "inner" } else { "outer" }),
                format!("a gap of {} ({}) or more", mm_text(limit), mil_text(limit)),
            )
        })
        .collect()
}

fn board_size(house: House, board: &Board) -> Vec<Cliff> {
    if house != House::Jlcpcb {
        return Vec::new();
    }
    let (closed, set) = board_polygon_outlines(board, false);
    if !closed || set.outline_count() == 0 {
        return Vec::new();
    }
    let bounds = set.bbox(0);
    let (width, height) = (bounds.width() as i32, bounds.height() as i32);
    let centre = bounds.centre();
    let size = format!("board outline {} x {} mm", millimetres(width), millimetres(height));
    let mut found = Vec::new();
    if width > JLC_SPECIAL_SIDE || height > JLC_SPECIAL_SIDE {
        found.push(cliff(
            Kind::BoardSize,
            size.clone(),
            Vec::new(),
            centre,
            "JLCPCB charges a single board of 102 x 102 mm or less a special price, and the regular board fee above it",
            "an outline of 102 x 102 mm or less",
        ));
    }
    if width.max(height) >= JLC_LONG_SIDE {
        found.push(cliff(Kind::BoardSize, size.clone(), Vec::new(), centre, "JLCPCB adds a difficulty fee for a board 600 mm or longer", "a longest side under 600 mm"));
    }
    if set.area() / 1e12 > JLC_LARGE_AREA_MM2 {
        found.push(cliff(Kind::BoardSize, size, Vec::new(), centre, "JLCPCB adds a large board fee for each 50 cm2 above 650 cm2", "an area of 650 cm2 or less"));
    }
    found
}

fn hole_density(house: House, board: &Board) -> Vec<Cliff> {
    if house != House::Jlcpcb {
        return Vec::new();
    }
    let (closed, set) = board_polygon_outlines(board, false);
    if !closed || set.outline_count() == 0 {
        return Vec::new();
    }
    let drilled = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.padstack.drill.size.x > 0).count()
        + board.tracks.iter().filter(|item| matches!(item, BoardTrack::Via(_))).count();
    let square_metres = set.area() / 1e18;
    if square_metres <= 0.0 || drilled as f64 / square_metres <= JLC_HOLES_PER_M2 {
        return Vec::new();
    }
    let bounds = set.bbox(0);
    let centre = bounds.centre();
    let allowed = (JLC_HOLES_PER_M2 * square_metres).floor() as usize;
    vec![cliff(
        Kind::HoleDensity,
        format!("{} on {} cm2", counted(drilled, "hole"), (square_metres * 1e4 * 10.0).round() / 10.0),
        Vec::new(),
        centre,
        "JLCPCB adds a drilling fee above 150,000 holes per square metre",
        format!("{allowed} holes or fewer on this outline"),
    )]
}

fn copper_weight(house: House, board: &Board, copper: Copper) -> Vec<Cliff> {
    let mut found = Vec::new();
    if !board.design.has_stackup {
        return found;
    }
    let centre = {
        let (closed, set) = board_polygon_outlines(board, false);
        if closed && set.outline_count() > 0 {
            let bounds = set.bbox(0);
            bounds.centre()
        } else {
            V2::default()
        }
    };
    let mut add = |side: &str, thickness: i32, why: String, back: String| found.push(cliff(Kind::CopperWeight, format!("{side} copper {}", weight_text(thickness)), Vec::new(), centre, why, back));
    match house {
        House::Jlcpcb => {
            if ounces(copper.outer) > 1.05 {
                add("outer", copper.outer, "JLCPCB's default outer copper is 1 oz; heavier copper is an order option with its own price".into(), "1 oz outer copper".into());
            }
            if copper.layers > 2 && ounces(copper.inner) > 0.55 {
                add("inner", copper.inner, "JLCPCB's default inner copper is 0.5 oz; heavier copper is an order option with its own price".into(), "0.5 oz inner copper".into());
            }
        }
        House::Pcbway => {
            let why = "PCBWay lists copper above 4 oz as a medium difficulty process".to_string();
            if ounces(copper.outer) > PCBWAY_HEAVY_COPPER + 0.05 {
                add("outer", copper.outer, why.clone(), "4 oz or less".into());
            }
            if copper.layers > 2 && ounces(copper.inner) > PCBWAY_HEAVY_COPPER + 0.05 {
                add("inner", copper.inner, why, "4 oz or less".into());
            }
        }
        House::Oshpark => {}
    }
    found
}

fn hdi(house: House, board: &Board) -> Vec<Cliff> {
    let why = match house {
        House::Jlcpcb => "JLCPCB quotes blind and buried vias as an HDI board with its own price",
        House::Pcbway => "PCBWay lists blind and buried vias as a medium difficulty HDI process",
        House::Oshpark => return Vec::new(),
    };
    board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Via(via) if via.via_type != ViaType::Through => Some(cliff(Kind::Hdi, via_label(board, via), vec![via.uuid], via.pos, why, "through vias only")),
            _ => None,
        })
        .collect()
}

fn via_in_pad(house: House, board: &Board) -> Vec<Cliff> {
    let why = match house {
        House::Jlcpcb => "JLCPCB fills and caps a via in a pad with epoxy, which adds filling and planarising steps to the price",
        House::Pcbway => "PCBWay plugs a via in a pad as a separate process with its own price",
        House::Oshpark => return Vec::new(),
    };
    vias_inside_pads(board)
        .into_iter()
        .map(|hit| cliff(Kind::ViaInPad, format!("via at {} inside {}", at_text(hit.at), hit.label), vec![hit.via, hit.pad], hit.at, why, "move the via beside the pad"))
        .collect()
}

fn normal(name: &str) -> String {
    name.chars().filter(|letter| letter.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

const CLASS_KEYS: &[&str] = &["jlcpcbclass", "jlcclass", "lcscclass", "jlcpcbparttype", "jlcparttype", "parttype", "librarytype"];
const NUMBER_KEYS: &[&str] = &["lcscpart", "lcscpartnumber", "lcscpn", "lcscpartno", "jlcpcbpart", "jlcpcbpartnumber", "jlcpcbpn", "jlcpcbpartno", "lcsc", "jlc", "jlcpcb", "jlcpn"];

fn user_field(footprint: &Footprint, keys: &[&str]) -> Option<String> {
    footprint
        .fields
        .iter()
        .filter(|field| field.id == crate::pcb::text::FieldId::User)
        .find(|field| keys.contains(&normal(&field.name).as_str()) && !field.text.base.text.trim().is_empty())
        .map(|field| field.text.base.text.trim().to_string())
}

fn extended_parts(house: House, board: &Board) -> Vec<Cliff> {
    if house != House::Jlcpcb {
        return Vec::new();
    }
    let mut groups: BTreeMap<String, Vec<&Footprint>> = BTreeMap::new();
    for footprint in &board.footprints {
        if footprint.pads.is_empty() || footprint.excluded_from_bom_for_variant(&board.current_variant) || footprint.dnp_for_variant(&board.current_variant) {
            continue;
        }
        let Some(class) = user_field(footprint, CLASS_KEYS).map(|class| class.to_ascii_lowercase()) else { continue };
        if !class.contains("extended") || class.contains("basic") {
            continue;
        }
        let number = user_field(footprint, NUMBER_KEYS).unwrap_or_else(|| footprint.value().to_string());
        groups.entry(number).or_default().push(footprint);
    }
    let total = groups.len();
    groups
        .into_iter()
        .map(|(number, parts)| {
            let refs: Vec<&str> = parts.iter().map(|part| part.reference()).collect();
            cliff(
                Kind::ExtendedParts,
                format!("{number} on {}", refs.join(", ")),
                parts.iter().map(|part| part.uuid).collect(),
                parts[0].pos,
                format!("JLCPCB charges $3 for each extended part, and this board has {} of them", counted(total, "extended part")),
                "the same function from a basic part of JLCPCB's parts library",
            )
        })
        .collect()
}

pub fn price_cliffs(house: House, board: &Board) -> Vec<Cliff> {
    let copper = Copper::of(board);
    let mut found = holes(house, board);
    found.extend(widths(house, board, copper));
    found.extend(board_size(house, board));
    found.extend(hole_density(house, board));
    found.extend(copper_weight(house, board, copper));
    found.extend(hdi(house, board));
    found.extend(via_in_pad(house, board));
    found.extend(extended_parts(house, board));
    found
}

pub fn cliff_checks(cliffs: &[Cliff]) -> Vec<Check> {
    let mut kinds: Vec<Kind> = cliffs.iter().map(|cliff| cliff.kind).collect();
    kinds.sort();
    kinds.dedup();
    if kinds.is_empty() {
        return vec![Check::new(Level::Pass, "Price cliffs", "no hole, track, board or part is past a standard price tier")];
    }
    kinds
        .into_iter()
        .map(|kind| {
            let of: Vec<&Cliff> = cliffs.iter().filter(|cliff| cliff.kind == kind).collect();
            let mut shown: Vec<&str> = of.iter().take(LISTED).map(|cliff| cliff.item.as_str()).collect();
            shown.dedup();
            let more = if of.len() > LISTED { format!(" and {} more", of.len() - LISTED) } else { String::new() };
            let detail = format!("{}: {}{more}. {}. To drop back to the standard price use {}", counted(of.len(), "item"), shown.join("; "), of[0].why, of[0].back);
            Check::new(Level::Warn, kind.title(), detail)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::house_rules::tests::board;
    use super::*;
    use crate::pcb::item::Drawing;
    use crate::pcb::setup::StackupItemType;

    fn id(n: u32) -> String {
        format!("eeeeeeee-0000-4000-8000-{n:012}")
    }

    fn uuid(n: u32) -> Kiid {
        Kiid::parse(&id(n)).unwrap()
    }

    fn via(n: u32, at: (f64, f64), size: f64, drill: f64) -> String {
        format!("(via (at {} {}) (size {size}) (drill {drill}) (layers \"F.Cu\" \"B.Cu\") (net \"A\") (uuid \"{}\"))", at.0, at.1, id(n))
    }

    fn track(n: u32, y: f64, width: f64, layer: &str) -> String {
        format!("(segment (start 5 {y}) (end 15 {y}) (width {width}) (layer \"{layer}\") (net \"A\") (uuid \"{}\"))", id(n))
    }

    fn fixture(name: &str, preset: &str, items: &[String]) -> (std::path::PathBuf, Board) {
        let items: Vec<&str> = items.iter().map(String::as_str).collect();
        board(name, Some(preset), &items)
    }

    fn of(house: House, kind: Kind, board: &Board) -> Vec<Cliff> {
        price_cliffs(house, board).into_iter().filter(|cliff| cliff.kind == kind).collect()
    }

    #[test]
    fn a_small_via_hole_is_named_for_jlcpcb_and_gone_once_the_drill_or_the_pad_grows() {
        let items = [via(1, (5.0, 5.0), 0.6, 0.15), via(2, (8.0, 5.0), 0.4, 0.25), via(3, (11.0, 5.0), 0.45, 0.25), via(4, (14.0, 5.0), 0.6, 0.3), via(5, (17.0, 5.0), 0.35, 0.2)];
        let (_, board) = fixture("cliff-hole", "jlcpcb-2", &items);
        let found = of(House::Jlcpcb, Kind::Hole, &board);
        let named: Vec<Vec<Kiid>> = found.iter().map(|cliff| cliff.ids.clone()).collect();
        assert_eq!(named, vec![vec![uuid(1)], vec![uuid(2)], vec![uuid(5)]], "{found:#?}");
        assert!(found[0].item.contains("(5, 5)") && found[0].item.contains("0.15 mm drill"), "{}", found[0].item);
        let (_, grown) = fixture("cliff-hole-grown", "jlcpcb-2", &[via(1, (5.0, 5.0), 0.6, 0.3), via(2, (8.0, 5.0), 0.45, 0.25), via(5, (17.0, 5.0), 0.45, 0.2)]);
        assert!(of(House::Jlcpcb, Kind::Hole, &grown).is_empty());
    }

    #[test]
    fn a_via_that_takes_its_drill_from_the_net_class_is_not_a_zero_drill_hole() {
        let bare = format!("(via (at 5 5) (size 0.6) (layers \"F.Cu\" \"B.Cu\") (net \"A\") (uuid \"{}\"))", id(1));
        let (_, board) = fixture("cliff-drill-class", "jlcpcb-2", &[bare]);
        for house in [House::Jlcpcb, House::Pcbway] {
            assert!(of(house, Kind::Hole, &board).is_empty(), "{house:?}");
        }
    }

    fn pad_part() -> String {
        "(footprint \"Pad\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-000000000001\") (at 10 10) (attr smd) \
         (property \"Reference\" \"U1\" (at 0 -1 0) (layer \"F.SilkS\") (uuid \"bbbbbbbb-0000-4000-8000-000000000002\")) \
         (property \"Value\" \"x\" (at 0 1 0) (layer \"F.Fab\") (uuid \"bbbbbbbb-0000-4000-8000-000000000003\")) \
         (pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") (uuid \"bbbbbbbb-0000-4000-8000-000000000004\")))"
            .to_string()
    }

    #[test]
    fn each_price_limit_of_the_fab_houses_counts_what_is_past_it_and_nothing_at_it() {
        let gap = |y: f64| vec![track(1, 5.0, 0.2, "F.Cu"), track(2, y, 0.2, "F.Cu").replace("(net \"A\")", "(net \"B\")")];
        let holes = |count: u32| (0..count).map(|n| via(n + 1, (2.0 + f64::from(n % 20) * 1.8, 2.0 + f64::from(n / 20) * 2.5), 0.6, 0.3)).collect::<Vec<_>>();
        let widths = vec![track(1, 5.0, 0.0889, "F.Cu"), track(2, 8.0, 0.09, "F.Cu"), track(3, 11.0, 0.0889, "In1.Cu")];
        let rows: [(&str, &str, House, Kind, Vec<String>, usize); 11] = [
            ("pcbway-hole", "pcbway-4", House::Pcbway, Kind::Hole, vec![via(1, (5.0, 5.0), 0.4, 0.15), via(2, (8.0, 5.0), 0.4, 0.2)], 1),
            ("jlcpcb-width-4", "jlcpcb-4-7628", House::Jlcpcb, Kind::Width, widths.clone(), 2),
            ("jlcpcb-width-2", "jlcpcb-2", House::Jlcpcb, Kind::Width, widths, 0),
            ("pcbway-width", "pcbway-4", House::Pcbway, Kind::Width, vec![track(1, 5.0, 0.12, "F.Cu"), track(2, 8.0, 0.13, "F.Cu"), track(3, 11.0, 0.11, "In1.Cu")], 1),
            ("pcbway-gap-tight", "pcbway-4", House::Pcbway, Kind::Spacing, gap(5.35), 1),
            ("pcbway-gap-roomy", "pcbway-4", House::Pcbway, Kind::Spacing, gap(5.4), 0),
            ("jlcpcb-holes", "jlcpcb-2", House::Jlcpcb, Kind::HoleDensity, holes(181), 1),
            ("jlcpcb-holes-fewer", "jlcpcb-2", House::Jlcpcb, Kind::HoleDensity, holes(180), 0),
            ("jlcpcb-via-in-pad", "jlcpcb-4-7628", House::Jlcpcb, Kind::ViaInPad, vec![pad_part(), via(5, (10.0, 10.0), 0.45, 0.2), via(6, (12.0, 10.0), 0.45, 0.2)], 1),
            ("oshpark-hole", "oshpark-4", House::Oshpark, Kind::Hole, vec![via(1, (5.0, 5.0), 0.4, 0.15)], 0),
            ("jlcpcb-gap", "pcbway-4", House::Jlcpcb, Kind::Spacing, gap(5.4), 0),
        ];
        for (name, preset, house, kind, items, count) in rows {
            let (path, board) = fixture(&format!("cliff-{name}"), preset, &items);
            let found = if kind == Kind::Spacing { spacing(house, &path, &board) } else { of(house, kind, &board) };
            assert_eq!(found.len(), count, "{name}: {found:#?}");
        }
        let (_, mut board) = fixture("cliff-size", "jlcpcb-2", &[]);
        for (width, height, count) in [(102.0, 102.0, 0), (102.5, 80.0, 1)] {
            for drawing in board.drawings.iter_mut() {
                if let Drawing::Shape(shape) = drawing
                    && shape.layer.name() == "Edge.Cuts"
                {
                    shape.base.end = V2::new((width * 1e6) as i32, (height * 1e6) as i32);
                }
            }
            assert_eq!(of(House::Jlcpcb, Kind::BoardSize, &board).len(), count, "{width} x {height}");
        }
        let (_, mut board) = fixture("cliff-copper", "jlcpcb-4-7628", &[]);
        assert!(of(House::Jlcpcb, Kind::CopperWeight, &board).is_empty());
        for item in board.design.stackup.items.iter_mut().filter(|item| item.item_type == StackupItemType::Copper) {
            item.sublayers[0].thickness = 70_000;
        }
        assert_eq!(of(House::Jlcpcb, Kind::CopperWeight, &board).len(), 2);
    }

    #[test]
    fn a_blind_via_is_named_for_the_two_houses_that_quote_hdi() {
        let blind = format!("(via blind (at 5 5) (size 0.4) (drill 0.2) (layers \"F.Cu\" \"In1.Cu\") (net \"A\") (uuid \"{}\"))", id(1));
        let (_, board) = fixture("cliff-hdi", "jlcpcb-4-7628", &[blind, via(2, (9.0, 5.0), 0.6, 0.3)]);
        for house in [House::Jlcpcb, House::Pcbway] {
            let found = of(house, Kind::Hdi, &board);
            assert_eq!(found.iter().map(|cliff| cliff.ids.clone()).collect::<Vec<_>>(), vec![vec![uuid(1)]], "{house:?}");
        }
        assert!(of(House::Oshpark, Kind::Hdi, &board).is_empty());
    }

    fn part(n: u32, reference: &str, class: &str, number: &str, extra: &str) -> String {
        format!(
            "(footprint \"R_0402\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-{n:012}\") (at {} 5) (attr smd{extra}) \
             (property \"Reference\" \"{reference}\" (at 0 -1 0) (layer \"F.SilkS\") (uuid \"aaaaaaaa-0000-4000-8000-{r:012}\")) \
             (property \"Value\" \"10k\" (at 0 1 0) (layer \"F.Fab\") (uuid \"aaaaaaaa-0000-4000-8000-{v:012}\")) \
             (property \"LCSC\" \"{number}\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"aaaaaaaa-0000-4000-8000-{l:012}\")) \
             (property \"JLCPCB Class\" \"{class}\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"aaaaaaaa-0000-4000-8000-{c:012}\")) \
             (pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\")))",
            n * 3,
            r = n * 100 + 1,
            v = n * 100 + 2,
            l = n * 100 + 3,
            c = n * 100 + 4
        )
    }

    #[test]
    fn each_extended_part_number_is_one_cliff_that_lists_every_reference_using_it() {
        let items = [
            part(1, "R1", "Extended", "C100", ""),
            part(2, "R2", "Extended", "C100", ""),
            part(3, "C1", "Basic", "C200", ""),
            part(4, "U1", "Extended", "C300", ""),
            part(5, "U2", "Extended", "C400", " dnp"),
        ];
        let (_, board) = fixture("cliff-extended", "jlcpcb-2", &items);
        let found = of(House::Jlcpcb, Kind::ExtendedParts, &board);
        let items: Vec<&str> = found.iter().map(|cliff| cliff.item.as_str()).collect();
        assert_eq!(items, vec!["C100 on R1, R2", "C300 on U1"]);
        assert!(found[0].why.contains("2 extended parts"), "{}", found[0].why);
        assert!(of(House::Pcbway, Kind::ExtendedParts, &board).is_empty());
    }

    #[test]
    fn a_plain_board_inside_every_standard_tier_has_no_cliff_for_any_house() {
        let items = [track(1, 5.0, 0.25, "F.Cu"), via(2, (20.0, 15.0), 0.6, 0.3)];
        for (preset, house) in [("jlcpcb-2", House::Jlcpcb), ("jlcpcb-4-7628", House::Jlcpcb), ("pcbway-4", House::Pcbway), ("oshpark-4", House::Oshpark)] {
            let (path, board) = fixture(&format!("cliff-clean-{preset}"), preset, &items);
            let mut found = price_cliffs(house, &board);
            found.extend(spacing(house, &path, &board));
            assert!(found.is_empty(), "{preset}: {found:#?}");
            assert_eq!(cliff_checks(&found).iter().map(|check| check.level).collect::<Vec<_>>(), vec![Level::Pass]);
        }
    }

}
