use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::footprint_rotate::rotate_footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, pad_bbox};
use crate::pcb::layer::{B_CRTYD, B_CU, B_FAB, B_SILKS, F_CRTYD, F_CU, F_FAB, F_SILKS, PcbLayerId};
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::BoardTrack;
use crate::pcb::polyline::LineChain;
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::Zone;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::job::Job;
use super::pcb_item::{BoardItem, move_footprint};

mod cost;
mod drawn;
mod fit;
mod model;
mod rules;
mod solve;
#[cfg(test)]
mod solve_tests;
mod span;

use model::{Block, Copper, Edge, Near, Problem, Rect, Solved};
use rules::Rules;

pub(super) const ARRANGE: CommandDef = CommandDef {
    name: "board.arrange",
    effects: &[],
    title: "Arrange footprints",
    description: "Places and turns footprints inside the board outline: connectors at the board edge with their opening outward, bypass capacitors at the supply pin they serve, short connections with few crossings, room between courtyards for tracks and labels. The other footprints, locked ones and keepouts stay as obstacles, and footprints are kept off the tracks of other nets where there is room. The same board gives the same result every time. Route or reroute afterwards: tracks do not follow.",
    args: &[
        ArgDef::new("refs", ArgKind::Texts, "The footprints to place. Omit for those outside the board outline or, when all are inside, for every footprint that is not locked."),
        ArgDef::new("poured", ArgKind::Texts, "Nets that get a copper pour: their connections do not pull footprints together. Nets with a zone count by themselves."),
        ArgDef::new("groups", ArgKind::Texts, "Parts that do one job together, one text for each job with the references separated by commas, such as U2,L1,C4. A capacitor is placed at a chip of its own job first."),
        ArgDef::new("rooms", ArgKind::Texts, "Space to leave free beside a footprint for printed words, as reference:widthxheight in mm, such as J5:3.8x1.2. It lies beside the pins, toward the middle of the board."),
        ArgDef::new("gap", ArgKind::Length, "Room between courtyards that the placement aims for. Omit to choose it from the free area."),
        ArgDef::new("rules", ArgKind::Json, "What the placement has to keep, in mm: {\"areas\":[{\"refs\":[\"U1\",\"L1\"],\"box\":[x1,y1,x2,y2]}],\"together\":[[\"U1\",\"L1\",\"C1\"]],\"nets\":{\"CLK\":3}}. Footprints with an area stay inside it or are reported in no_room, groups stay close to each other, and nets set how much a length counts: 1 is usual, 0 not at all."),
        ArgDef::new("attempt", ArgKind::Integer, "Another number from 0 to 99 starts the search elsewhere and gives another placement, to compare how several of them route. 0 is the placement without it; four numbers in a row share one calculation."),
    ],
    kicad_actions: &[],
    run: arrange,
};

const MARGIN_MM: f64 = 0.5;
const BUSY_PADS: usize = 8;
const ROOM_TO_ROUTE_MM: f64 = 0.5;
const MOST_ATTEMPTS: i64 = 99;
const BULK_FARADS: f64 = 9e-6;
const SMALL_CHIP: usize = 16;

fn mm(value: i32) -> f64 {
    f64::from(value) / 1e6
}

fn rect(bbox: Box2I, origin: V2) -> Rect {
    Rect { x1: mm(bbox.left() - origin.x), y1: mm(bbox.top() - origin.y), x2: mm(bbox.right() - origin.x), y2: mm(bbox.bottom() - origin.y) }
}

fn ring(chain: &LineChain) -> Box2I {
    let mut bbox = Box2I::default();
    bbox.compute(&chain.points);
    bbox
}

fn keeps_parts_out(zone: &Zone) -> bool {
    zone.is_rule_area && (zone.do_not_allow_footprints || zone.do_not_allow_pads || zone.do_not_allow_tracks)
}

fn is_ground(name: &str) -> bool {
    let last = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    ["GND", "VSS", "0V", "EARTH"].iter().any(|word| last.contains(word))
}

fn letters(footprint: &Footprint) -> String {
    footprint.reference().chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase()
}

fn edge_of(footprint: &Footprint, body: Rect, pads: Option<Rect>) -> Edge {
    let (library, name) = (footprint.fpid.library.as_str(), footprint.fpid.item.as_str());
    if library == "RF_Module" || library == "RF_Antenna" {
        return Edge::Faces(0);
    }
    let connector = library.starts_with("Connector") || library.starts_with("TerminalBlock") || matches!(letters(footprint).as_str(), "J" | "CN" | "CON" | "USB");
    if !connector || footprint.pads.len() < 2 {
        return Edge::None;
    }
    let Some(pads) = pads else { return Edge::Any };
    if name.contains("Vertical") && !library.starts_with("TerminalBlock") {
        return Edge::Any;
    }
    let past = [pads.y1 - body.y1, pads.x1 - body.x1, body.y2 - pads.y2, body.x2 - pads.x2];
    let most = past.iter().copied().fold(f64::MIN, f64::max);
    if past[2] > most - 1.5 { Edge::Faces(2) } else { Edge::Faces(past.iter().position(|&reach| reach == most).unwrap_or(2) as u8) }
}

fn yard_rects(yard: &ShapePolySet, origin: V2, whole: bool) -> Vec<Rect> {
    let bounds = vec![rect(yard.bbox(0), origin)];
    let points = yard.coutline(0).cpoints();
    let sides = || points.iter().zip(points.iter().cycle().skip(1));
    if whole || !(5..=24).contains(&points.len()) || sides().any(|(a, b)| a.x != b.x && a.y != b.y) {
        return bounds;
    }
    let mut levels: Vec<i32> = points.iter().map(|point| point.y).collect();
    levels.sort_unstable();
    levels.dedup();
    levels
        .windows(2)
        .flat_map(|level| {
            let mut walls: Vec<i32> = sides().filter(|(a, b)| a.y.min(b.y) <= level[0] && a.y.max(b.y) >= level[1]).map(|(a, _)| a.x).collect();
            walls.sort_unstable();
            walls.chunks_exact(2).map(|wall| Rect { x1: mm(wall[0] - origin.x), y1: mm(level[0] - origin.y), x2: mm(wall[1] - origin.x), y2: mm(level[1] - origin.y) }).collect::<Vec<_>>()
        })
        .collect()
}

fn leave_room(block: &mut Block, (wide, tall): (f64, f64), middle: [f64; 2]) {
    let Some(pads) = block.copper.iter().copied().reduce(|a, b| Rect { x1: a.x1.min(b.x1), y1: a.y1.min(b.y1), x2: a.x2.max(b.x2), y2: a.y2.max(b.y2) }) else { return };
    let yard = block.rects.iter().copied().fold(block.body, |a, b| Rect { x1: a.x1.min(b.x1), y1: a.y1.min(b.y1), x2: a.x2.max(b.x2), y2: a.y2.max(b.y2) });
    let toward = |axis: usize, from: f64| block.movable || middle[axis] > block.at[axis] + from;
    let strip = if pads.x2 - pads.x1 >= pads.y2 - pads.y1 {
        if toward(1, (pads.y1 + pads.y2) / 2.0) { Rect { x1: pads.x1, y1: yard.y2, x2: pads.x2, y2: yard.y2 + tall } } else { Rect { x1: pads.x1, y1: yard.y1 - tall, x2: pads.x2, y2: yard.y1 } }
    } else if toward(0, (pads.x1 + pads.x2) / 2.0) {
        Rect { x1: yard.x2, y1: pads.y1, x2: yard.x2 + wide, y2: pads.y2 }
    } else {
        Rect { x1: yard.x1 - wide, y1: pads.y1, x2: yard.x1, y2: pads.y2 }
    };
    block.rects.push(strip);
}

fn block(board: &Board, footprint: &Footprint, codes: &HashMap<i32, usize>, movable: bool) -> Block {
    let origin = footprint.pos;
    let error = board.design.max_error;
    let whole = footprint_bbox(board, footprint, false).map_or(Rect { x1: -0.5, y1: -0.5, x2: 0.5, y2: 0.5 }, |bbox| rect(bbox, origin));
    let through = footprint.pads.iter().any(|pad| matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth));
    let back = footprint.is_flipped();
    let mut rects: Vec<Rect> = [F_CRTYD, B_CRTYD].into_iter().map(|layer| courtyard(footprint, layer)).filter(|yard| yard.outline_count() > 0).flat_map(|yard| yard_rects(&yard, origin, movable)).collect();
    if rects.is_empty() {
        rects.push(whole);
    }
    rects.extend(footprint.zones.iter().filter(|zone| keeps_parts_out(zone)).flat_map(|zone| &zone.outline).map(|chain| rect(ring(chain), origin)));
    let boxed = |boxes: &mut dyn Iterator<Item = Box2I>| boxes.reduce(|mut all, one| { all.merge(&one); all }).map(|bbox| rect(bbox, origin));
    let drawn = |layer: PcbLayerId| boxed(&mut footprint.drawings.iter().filter(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.layer == layer)).filter_map(|drawing| drawing_bbox(board, Some(footprint), drawing)));
    let fab = drawn(if back { B_FAB } else { F_FAB });
    let pads = boxed(&mut footprint.pads.iter().map(|pad| pad_bbox(pad, error)));
    let body = [fab, pads, drawn(if back { B_SILKS } else { F_SILKS })]
        .into_iter()
        .flatten()
        .reduce(|a, b| Rect { x1: a.x1.min(b.x1), y1: a.y1.min(b.y1), x2: a.x2.max(b.x2), y2: a.y2.max(b.y2) })
        .unwrap_or(whole);
    Block {
        rects,
        body,
        copper: footprint.pads.iter().map(|pad| rect(pad_bbox(pad, error), origin)).collect(),
        printed: false,
        sides: [!back || through, back || through],
        edge: edge_of(footprint, fab.unwrap_or(body), pads),
        pads: footprint.pads.iter().filter_map(|pad| Some((*codes.get(&pad.net)?, [mm(pad.pos.x - origin.x), mm(pad.pos.y - origin.y)]))).collect(),
        busy: footprint.pads.len() >= BUSY_PADS,
        movable,
        at: [mm(origin.x), mm(origin.y)],
        area: None,
    }
}

fn farads(value: &str) -> Option<f64> {
    let text = value.trim();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let scale = match text[end..].trim_start().chars().next()? {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | '\u{b5}' | '\u{3bc}' => 1e-6,
        'm' => 1e-3,
        _ => return None,
    };
    Some(text[..end].parse::<f64>().ok()? * scale)
}

struct Supply {
    pin: (usize, usize),
    source: bool,
    order: (bool, bool, bool),
}

struct Bypass {
    part: usize,
    live: usize,
    pins: Vec<Supply>,
}

fn bypasses(board: &Board, chosen: &[bool], codes: &HashMap<i32, usize>, groups: &[Vec<&str>]) -> Vec<Near> {
    let position = |footprint: &Footprint, wanted: usize| footprint.pads[..wanted].iter().filter(|pad| codes.contains_key(&pad.net)).count();
    let group_of = |footprint: &Footprint| groups.iter().position(|group| group.contains(&footprint.reference()));
    let is_chip = |footprint: &Footprint| matches!(letters(footprint).as_str(), "U" | "IC") && footprint.pads.len() > 2;
    let switched = |net: i32| board.footprints.iter().filter(|part| is_chip(part)).any(|part| part.pads.iter().any(|pad| pad.net == net && !pad.pin_type.starts_with("power_in")));
    let mut caps = Vec::new();
    for (part, cap) in board.footprints.iter().enumerate() {
        if !chosen[part] || letters(cap) != "C" || cap.pads.len() != 2 {
            continue;
        }
        let ground = cap.pads.iter().position(|pad| is_ground(board.net_name(pad.net)));
        let Some(live) = ground.map(|ground| 1 - ground).filter(|&live| cap.pads[live].net > 0 && !is_ground(board.net_name(cap.pads[live].net))) else { continue };
        let bulk = farads(cap.value()).is_some_and(|farads| farads >= BULK_FARADS);
        let own = group_of(cap);
        let feeds = |host: &Footprint, pad: usize| match letters(host).as_str() {
            "L" => host.pads.len() == 2 && switched(host.pads[1 - pad].net),
            _ => is_chip(host) && host.pads[pad].pin_type == "power_out",
        };
        let supply = |(at, pad): (usize, usize)| {
            let host = &board.footprints[at];
            let source = bulk && feeds(host, pad);
            let order = (own.is_some() && group_of(host) != own, bulk && !source, !source && !host.pads[pad].pin_type.starts_with("power"));
            (source || is_chip(host)).then_some(Supply { pin: (at, pad), source, order })
        };
        let pins: Vec<Supply> = board
            .footprints
            .iter()
            .enumerate()
            .flat_map(|(at, host)| host.pads.iter().enumerate().filter(|(_, pad)| pad.net == cap.pads[live].net).map(move |(pad, _)| (at, pad)))
            .filter_map(supply)
            .collect();
        if !pins.is_empty() {
            caps.push(Bypass { part, live, pins });
        }
    }
    let given = if crate::backplane::compatible() { by_sheet_and_part(board, caps) } else { pin_by_pin(caps) };
    let mut found = Vec::new();
    let mut returns = Vec::new();
    for (Bypass { part, live, .. }, (host, pad)) in given {
        let (cap, chip) = (&board.footprints[part], &board.footprints[host]);
        found.push(Near { block: part, pad: position(cap, live), host, host_pad: position(chip, pad) });
        let from = chip.pads[pad].pos;
        let back = chip.pads.iter().enumerate().filter(|(_, pin)| pin.net == cap.pads[1 - live].net).min_by_key(|(_, pin)| (pin.pos - from).squared_euclidean_norm());
        if let Some((back, _)) = back.filter(|_| chip.pads.len() <= SMALL_CHIP && codes.contains_key(&cap.pads[1 - live].net)) {
            returns.push(Near { block: part, pad: position(cap, 1 - live), host, host_pad: position(chip, back) });
        }
    }
    found.append(&mut returns);
    found
}

fn pin_by_pin(caps: Vec<Bypass>) -> Vec<(Bypass, (usize, usize))> {
    let mut served: HashMap<(usize, usize), usize> = HashMap::new();
    caps.into_iter().filter_map(|cap| {
        let count = |supply: &Supply| if supply.source { 0 } else { served.get(&supply.pin).copied().unwrap_or(0) };
        let pin = cap.pins.iter().min_by_key(|supply| (supply.order, count(supply)))?.pin;
        *served.entry(pin).or_insert(0) += 1;
        Some((cap, pin))
    }).collect()
}

fn by_sheet_and_part(board: &Board, caps: Vec<Bypass>) -> Vec<(Bypass, (usize, usize))> {
    let sheet = |part: usize| board.footprints[part].path.rsplit_once('/').map_or("", |(sheet, _)| sheet);
    let mut nets: BTreeMap<i32, Vec<Bypass>> = BTreeMap::new();
    for cap in caps {
        nets.entry(board.footprints[cap.part].pads[cap.live].net).or_default().push(cap);
    }
    let mut given = Vec::new();
    for mut left in nets.into_values() {
        let mut served: HashMap<(usize, usize), usize> = HashMap::new();
        let mut hosts: HashSet<usize> = HashSet::new();
        let rank = |cap: &Bypass, supply: &Supply, served: &HashMap<(usize, usize), usize>, hosts: &HashSet<usize>| {
            let (pin, (other_group, _, unpowered)) = (supply.pin, supply.order);
            let away = board.footprints[pin.0].pads[pin.1].pos - board.footprints[cap.part].pads[cap.live].pos;
            (other_group, sheet(cap.part) != sheet(pin.0), hosts.contains(&pin.0), served.get(&pin).copied().unwrap_or(0), unpowered, away.squared_euclidean_norm())
        };
        while let Some((at, pin)) = left.iter().enumerate().flat_map(|(at, cap)| cap.pins.iter().map(move |supply| (at, supply))).min_by_key(|&(at, supply)| rank(&left[at], supply, &served, &hosts)).map(|(at, supply)| (at, supply.pin)) {
            *served.entry(pin).or_insert(0) += 1;
            hosts.insert(pin.0);
            given.push((left.remove(at), pin));
        }
    }
    given
}

fn inductors(board: &Board, chosen: &[bool], codes: &HashMap<i32, usize>) -> Vec<Near> {
    let position = |footprint: &Footprint, wanted: usize| footprint.pads[..wanted].iter().filter(|pad| codes.contains_key(&pad.net)).count();
    let seat = |block: usize, coil: &Footprint| {
        coil.pads.iter().enumerate().find_map(|(pad, end)| {
            let mut hosts = board.footprints.iter().enumerate().filter(|(_, host)| matches!(letters(host).as_str(), "U" | "IC")).flat_map(|(at, host)| host.pads.iter().enumerate().filter(|(_, pin)| pin.net == end.net).map(move |(pin, _)| (at, pin)));
            let (host, host_pad) = hosts.next()?;
            if hosts.any(|(at, _)| at != host) || !["output", "power_out", "passive"].contains(&board.footprints[host].pads[host_pad].pin_type.as_str()) {
                return None;
            }
            Some(Near { block, pad: position(coil, pad), host, host_pad: position(&board.footprints[host], host_pad) })
        })
    };
    board.footprints.iter().enumerate().filter(|(at, coil)| chosen[*at] && letters(coil) == "L" && coil.pads.len() == 2).filter_map(|(block, coil)| seat(block, coil)).collect()
}

fn series_parts(board: &Board, chosen: &[bool], codes: &HashMap<i32, usize>, pads: &HashMap<i32, usize>) -> Vec<Near> {
    let position = |footprint: &Footprint, wanted: usize| footprint.pads[..wanted].iter().filter(|pad| codes.contains_key(&pad.net)).count();
    let hosts = |net: i32| board.footprints.iter().enumerate().filter(|(at, _)| !chosen[*at]).flat_map(move |(at, host)| host.pads.iter().enumerate().filter(move |(_, pad)| pad.net == net).map(move |(pad, _)| (at, pad)));
    board.footprints.iter().enumerate().filter(|(at, part)| chosen[*at] && part.pads.len() == 2).filter_map(|(block, part)| {
        let ends: Vec<_> = part.pads.iter().enumerate().filter(|(_, pad)| pads.get(&pad.net) == Some(&2)).filter_map(|(pad, end)| hosts(end.net).next().map(|host| (pad, host))).collect();
        let [(pad, (host, host_pad))] = ends[..] else { return None };
        Some(Near { block, pad: position(part, pad), host, host_pad: position(&board.footprints[host], host_pad) })
    }).collect()
}

struct Wishes<'a> {
    poured: &'a [String],
    groups: &'a [Vec<&'a str>],
    rooms: &'a HashMap<&'a str, (f64, f64)>,
    gap: Option<i32>,
    rules: Option<&'a Value>,
}

fn problem(board: &Board, chosen: &[bool], wishes: &Wishes) -> Result<Problem, CommandError> {
    let &Wishes { poured, groups, rooms, gap, rules } = wishes;
    let (closed, shape) = board_polygon_outlines(board, false);
    if !closed || shape.outline_count() == 0 {
        return Err(CommandError::Refused("The board outline on Edge.Cuts is not closed.".into()));
    }
    let outline: Vec<Vec<[f64; 2]>> = shape.cpolygons().iter().flatten().map(|chain| chain.cpoints().iter().map(|point| [mm(point.x), mm(point.y)]).collect()).collect();
    let mut pads: HashMap<i32, usize> = HashMap::new();
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net > 0) {
        *pads.entry(pad.net).or_insert(0) += 1;
    }
    let mut nets: Vec<i32> = pads.iter().filter(|(_, count)| **count > 1).map(|(net, _)| *net).collect();
    nets.sort_unstable();
    let codes: HashMap<i32, usize> = nets.iter().enumerate().map(|(at, net)| (*net, at)).collect();
    let zoned: HashSet<i32> = board.zones.iter().filter(|zone| !zone.is_rule_area).map(|zone| zone.net).collect();
    let bare = |name: &str| name.trim_start_matches('/').to_ascii_uppercase();
    let poured: HashSet<String> = poured.iter().map(|name| bare(name)).collect();
    let crystals: HashSet<i32> = board.footprints.iter().filter(|footprint| matches!(letters(footprint).as_str(), "Y" | "X")).flat_map(|footprint| footprint.pads.iter().map(|pad| pad.net)).collect();
    let mut weights: Vec<f64> = nets.iter().map(|net| match board.net_name(*net) {
        name if zoned.contains(net) || poured.contains(&bare(name)) => 0.1,
        name if crystals.contains(net) && !is_ground(name) => 3.0,
        _ => 1.0,
    }).collect();
    let mut blocks: Vec<Block> = board.footprints.iter().zip(chosen).map(|(footprint, movable)| block(board, footprint, &codes, *movable)).collect();
    let ends = |axis: usize| outline.iter().flatten().map(|point| point[axis]).fold((f64::MAX, f64::MIN), |(least, most), at| (least.min(at), most.max(at)));
    let middle = [0, 1].map(|axis| (ends(axis).0 + ends(axis).1) / 2.0);
    for (footprint, block) in board.footprints.iter().zip(&mut blocks) {
        if let Some(room) = rooms.get(footprint.reference()) {
            leave_room(block, *room, middle);
        }
    }
    let mut near = bypasses(board, chosen, &codes, groups);
    near.extend(inductors(board, chosen, &codes));
    near.extend(series_parts(board, chosen, &codes, &pads));
    for zone in board.zones.iter().filter(|zone| keeps_parts_out(zone)) {
        blocks.extend(zone.outline.iter().map(|chain| {
            let area = rect(ring(chain), V2::ZERO);
            Block { rects: vec![area], body: area, copper: Vec::new(), printed: false, sides: [zone.layers.contains(F_CU), zone.layers.contains(B_CU)], edge: Edge::None, pads: Vec::new(), busy: false, movable: false, at: [0.0; 2], area: None }
        }));
    }
    let thorough = crate::backplane::compatible();
    let gap = gap.map(mm).unwrap_or_else(|| {
        let ring = |points: &Vec<[f64; 2]>| points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>().abs() / 2.0;
        let area: f64 = outline.iter().map(ring).sum();
        let padded = |gap: f64| blocks.iter().map(|block| block.rects.iter().map(|one| (one.x2 - one.x1 + gap) * (one.y2 - one.y1 + gap)).sum::<f64>()).sum::<f64>();
        let chosen = [1.5, 1.0, 0.5, 0.25].into_iter().find(|&gap| padded(gap) < 0.6 * area).unwrap_or(0.1);
        if thorough { chosen.max(ROOM_TO_ROUTE_MM) } else { chosen }
    });
    let drawings = drawn::drawn(board, chosen, &blocks);
    blocks.extend(drawings);
    let copper = laid_copper(board, chosen, &outline);
    let connections = weights.len();
    Rules::read(board, &codes, rules)?.apply(&codes, &mut blocks, &mut weights);
    Ok(Problem { blocks, weights, connections, near, outline, margin: MARGIN_MM, gap, copper, thorough, batch: 0 })
}

fn laid_copper(board: &Board, chosen: &[bool], outline: &[Vec<[f64; 2]>]) -> Option<Copper> {
    if chosen.iter().all(|moves| *moves) || board.tracks.is_empty() {
        return None;
    }
    let error = board.design.max_error;
    let own: Vec<(i32, Box2I)> = board.footprints.iter().zip(chosen).filter(|(_, moves)| **moves).flat_map(|(footprint, _)| footprint.pads.iter().map(|pad| (pad.net, pad_bbox(pad, error)))).collect();
    let leaves = |track: &BoardTrack| {
        let ends = match track {
            BoardTrack::Track(track) => [track.start, track.end],
            BoardTrack::Via(via) => [via.pos; 2],
        };
        own.iter().any(|(net, pad)| *net == track.net() && ends.iter().any(|end| pad.contains(*end)))
    };
    let point = |at: V2| [mm(at.x), mm(at.y)];
    let levels = |layer: PcbLayerId| [layer == F_CU, layer == B_CU, layer != F_CU && layer != B_CU];
    let strips: Vec<_> = board
        .tracks
        .iter()
        .filter(|track| !leaves(track))
        .flat_map(|track| match track {
            BoardTrack::Track(track) => {
                let middle = track.mid.unwrap_or(track.end);
                vec![(levels(track.layer), [point(track.start), point(middle)], mm(track.width)), (levels(track.layer), [point(middle), point(track.end)], mm(track.width))]
            }
            BoardTrack::Via(via) => vec![([true; 3], [point(via.pos); 2], mm(via.padstack.copper_layer(F_CU).shape.size.x))],
        })
        .collect();
    Some(Copper::new(outline, &strips))
}

type Tried = Option<(Problem, HashMap<u64, Vec<Solved>>)>;
static TRIED: Mutex<Tried> = Mutex::new(None);

fn tried(problem: &Problem, attempt: u64, stop: &(dyn Fn() -> bool + Sync)) -> Option<Solved> {
    let (batch, rank) = (attempt / solve::STARTS, (attempt % solve::STARTS) as usize);
    let mut known = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    if known.as_ref().is_none_or(|(same, _)| same != problem) {
        *known = Some((problem.clone(), HashMap::new()));
    }
    let (_, batches) = known.as_mut()?;
    if !batches.contains_key(&batch) {
        batches.insert(batch, solve::solve(&Problem { batch, ..problem.clone() }, solve::STARTS as usize, stop)?);
    }
    let found = &batches[&batch];
    found.get(rank).or(found.last()).cloned()
}

fn arrange(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (_, shared) = commit.design().board.as_ref().ok_or_else(|| CommandError::Refused("No board is open.".into()))?;
    let shared = shared.clone();
    let board = &*shared;
    let chosen: Vec<bool> = match args.opt_texts("refs") {
        Some(refs) => {
            if let Some(unknown) = refs.iter().find(|name| !board.footprints.iter().any(|footprint| footprint.reference() == name.as_str())) {
                return Err(CommandError::argument("refs", format!("the board has no footprint {unknown}")));
            }
            board.footprints.iter().map(|footprint| refs.iter().any(|name| name == footprint.reference())).collect()
        }
        None => {
            let free: Vec<bool> = board.footprints.iter().map(|footprint| !footprint.locked && footprint.pads.iter().any(|pad| pad.net > 0)).collect();
            let (_, shape) = board_polygon_outlines(board, false);
            let off: Vec<bool> = board.footprints.iter().zip(&free).map(|(footprint, free)| *free && !shape.contains(footprint.pos, -1, 0, false)).collect();
            if off.contains(&true) { off } else { free }
        }
    };
    let locked: Vec<&str> = board.footprints.iter().zip(&chosen).filter(|(footprint, chosen)| **chosen && footprint.locked).map(|(footprint, _)| footprint.reference()).collect();
    if !locked.is_empty() {
        return Err(CommandError::argument("refs", format!("{} is locked; unlock it with board_item.lock, or leave it out", locked.join(", "))));
    }
    let poured = args.opt_texts("poured").unwrap_or_default().to_vec();
    let attempt = args.opt_int("attempt");
    if let Some(attempt) = attempt.filter(|attempt| !(0..=MOST_ATTEMPTS).contains(attempt)) {
        return Err(CommandError::argument("attempt", format!("{attempt} is outside 0 to {MOST_ATTEMPTS}")));
    }
    let groups: Vec<Vec<&str>> = args.opt_texts("groups").unwrap_or_default().iter().map(|group| group.split(',').map(str::trim).collect()).collect();
    let mut rooms: HashMap<&str, (f64, f64)> = HashMap::new();
    for text in args.opt_texts("rooms").unwrap_or_default() {
        let size = text.rsplit_once(':').and_then(|(name, size)| size.split_once('x').and_then(|(wide, tall)| Some((name, (wide.parse().ok()?, tall.parse().ok()?)))));
        let (name, size) = size.ok_or_else(|| CommandError::argument("rooms", format!("{text} is not reference:widthxheight, such as J5:3.8x1.2")))?;
        rooms.insert(name, size);
    }
    let wishes = Wishes { poured: &poured, groups: &groups, rooms: &rooms, gap: args.opt_length("gap"), rules: args.opt_json("rules") };
    let problem = problem(board, &chosen, &wishes)?;
    let (job, interrupt) = (commit.run_job_arc(), commit.interrupt());
    let ended_route = |job: &Job| job.stopped_because() == Some("time_limit") && job.time_left().is_none_or(|left| !left.is_zero());
    let stop = move || job.cancelled() && !ended_route(&job) || interrupt.as_ref().is_some_and(|reporter| reporter.is_cancelled());
    let solved = attempt.map_or_else(|| solve::solve(&problem, 1, &stop)?.pop(), |attempt| tried(&problem, attempt.unsigned_abs(), &stop)).ok_or_else(|| CommandError::Refused("The placement was stopped; nothing moved.".into()))?;
    let seats: Vec<(Kiid, V2, u8)> = board.footprints.iter().enumerate().filter(|(index, _)| chosen[*index] && !solved.left.contains(index)).map(|(index, footprint)| {
        let seat = solved.seats[index];
        (footprint.uuid, V2::new(mm_to_iu(seat.at[0]), mm_to_iu(seat.at[1])), seat.turns)
    }).collect();
    let max_error = board.design.max_error;
    for (id, at, turns) in &seats {
        commit.modify(DocId::Board, *id, |item| {
            if let Item::Board(BoardItem::Footprint(footprint)) = item {
                let delta = *at - footprint.pos;
                move_footprint(footprint, delta);
                rotate_footprint(footprint, EdaAngle(90.0 * f64::from(*turns)), max_error);
            }
        })?;
    }
    let tenth = |value: f64| (value * 10.0).round() / 10.0;
    let mut output = json!({ "placed": seats.len(), "wire_mm": solved.wire.map(tenth), "crossings": solved.crossings });
    if !solved.left.is_empty() {
        output["no_room"] = json!(solved.left.iter().map(|index| board.footprints[*index].reference()).collect::<Vec<_>>());
    }
    commit.output(output);
    Ok(())
}
