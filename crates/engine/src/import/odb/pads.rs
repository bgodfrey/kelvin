use std::collections::BTreeMap;

use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::footprint::{Footprint, LibId, FP_BOARD_ONLY, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadstackMode, UnconnectedLayerMode};
use crate::pcb::track::{BoardTrack, Via, ViaType};
use crate::pcb::trigo::EdaAngle;

use super::layers::{Layers, Role, Spot};
use super::records::{DrillUse, Form, Turn};
use super::symbols::{anchor_point, angle_of, placed, turn_point, Outline};

const SAME: i64 = 1_000;
const SAME_KIND: f64 = 0.15;

struct Copper {
    outline: Outline,
    turn: Turn,
    centre: V2,
    extent: Extent,
}

#[derive(Clone, Copy)]
struct Extent {
    bbox: Box2I,
    share: f64,
}

#[derive(Clone, Copy)]
struct Hole {
    at: V2,
    size: V2,
    angle: f64,
    plated: bool,
    first: PcbLayerId,
    last: PcbLayerId,
}

fn extent(set: &ShapePolySet, bbox: Box2I) -> Extent {
    Extent { bbox, share: set.area() / (bbox.width() as f64 * bbox.height() as f64).max(1.0) }
}

fn hole(layers: &Layers, spot: Spot) -> Option<Hole> {
    let Role::Drill { first, last, plated } = layers.rows[spot.0].role else { return None };
    let row = &layers.rows[spot.0];
    let plated = row.features.items[spot.1].drill.map_or(plated, |drill| drill != DrillUse::NonPlated);
    let (at, size, angle) = match *layers.form(spot) {
        Form::Pad { at, symbol, turn } => (at, layers.symbols.outline(&row.features, symbol)?.extent(), angle_of(turn)),
        Form::Line { start, end, symbol } => {
            let width = layers.symbols.width(&row.features, symbol);
            let run = end - start;
            let length = f64::from(run.x).hypot(f64::from(run.y)).round() as i32;
            (layers.centre(spot)?, V2::new(length + width, width), -f64::from(run.y).atan2(f64::from(run.x)).to_degrees())
        }
        _ => return None,
    };
    (size.x > 0 && size.y > 0).then_some(Hole { at, size, angle: angle.rem_euclid(360.0), plated, first, last })
}

fn copper(layers: &Layers, spots: &[Spot], wanted: V2) -> Option<Copper> {
    if let [spot] = *spots
        && let Form::Pad { at, symbol, turn } = *layers.form(spot)
    {
        let outline = layers.symbols.outline(&layers.rows[spot.0].features, symbol)?;
        let extent = extent(&outline.polygon(at, turn), outline.bounds(at, turn));
        return Some(Copper { outline, turn, centre: at, extent });
    }
    let mut set = ShapePolySet::new();
    for &spot in spots {
        if let Some(part) = layers.symbols.area(&layers.rows[spot.0].features, layers.form(spot)) {
            set.boolean_add(&part);
        }
    }
    if set.outline_count() == 0 {
        return None;
    }
    let centre = anchor_point(&set, wanted);
    let extent = extent(&set, set.bbox(0));
    Some(Copper { outline: Outline::Poly(placed(&set, |point| point - centre)), turn: Turn::default(), centre, extent })
}

fn margin(open: Extent, over: Extent) -> Option<i32> {
    let (opening, pad) = (open.bbox, over.bbox);
    let (across, along) = (opening.width() - pad.width(), opening.height() - pad.height());
    let shift = opening.center() - pad.center();
    let centred = i64::from(shift.x).abs() <= SAME && i64::from(shift.y).abs() <= SAME;
    (centred && (across - along).abs() <= SAME && (open.share - over.share).abs() < SAME_KIND).then_some(((across + along) / 4) as i32)
}

fn open_side(layers: &mut Layers, pad: &mut Pad, opening: PcbLayerId, over: Extent) {
    let found = layers.near(over.bbox.center()).into_iter().chain(layers.near(pad.pos)).find_map(|spot| {
        if layers.rows[spot.0].role != Role::Graphic(opening) {
            return None;
        }
        Some((spot, margin(copper(layers, &[spot], over.bbox.center())?.extent, over)?))
    });
    let Some((spot, margin)) = found else { return };
    let mask = opening == F_MASK || opening == B_MASK;
    let other = match opening {
        F_MASK => B_MASK,
        B_MASK => F_MASK,
        F_PASTE => B_PASTE,
        _ => F_PASTE,
    };
    let stack = &mut pad.padstack;
    let kept = if mask { stack.solder_mask_margin } else { stack.solder_paste_margin }.unwrap_or(0);
    if stack.layer_set.contains(other) && (kept - margin).abs() > 1 {
        return;
    }
    if margin != 0 && !stack.layer_set.contains(other) {
        if mask {
            stack.solder_mask_margin = Some(margin);
        } else {
            stack.solder_paste_margin = Some(margin);
        }
    }
    stack.layer_set.set(opening);
    layers.take(&[spot]);
}

pub fn build_pad(layers: &mut Layers, spots: &[Spot], wanted: V2, number: &str, net: i32, copper_count: i32) -> Option<Pad> {
    let drilled = spots.iter().find_map(|&spot| hole(layers, spot));
    let wanted = drilled.map_or(wanted, |hole| hole.at);
    let mut on_layer: BTreeMap<PcbLayerId, Vec<Spot>> = BTreeMap::new();
    for &spot in spots {
        if let Role::Copper(layer) = layers.rows[spot.0].role {
            on_layer.entry(layer).or_default().push(spot);
        }
    }
    let shapes: BTreeMap<PcbLayerId, Copper> = on_layer.into_iter().filter_map(|(layer, spots)| Some((layer, copper(layers, &spots, wanted)?))).collect();
    let first = shapes.values().find(|copper| !matches!(copper.outline, Outline::Round(_) | Outline::Poly(_))).or_else(|| shapes.values().next());
    let mut orientation = first.map_or_else(|| drilled.map_or(0.0, |hole| hole.angle), |copper| angle_of(copper.turn));
    let at = drilled.map(|hole| hole.at).or_else(|| first.map(|copper| copper.centre))?;
    let mut pad = Pad::new(at, copper_count);
    pad.number = number.to_owned();
    pad.net = net;
    pad.padstack.layer_set = Lset::EMPTY;
    pad.padstack.drill.size = V2::ZERO;
    if let Some(hole) = drilled {
        let apart = (hole.angle - orientation).rem_euclid(90.0);
        let round = (hole.size.x - hole.size.y).abs() <= 1;
        if !round && apart.min(90.0 - apart) > 0.01 {
            orientation = hole.angle;
        }
        let across = ((hole.angle - orientation) / 90.0).round() as i32 % 2 != 0;
        pad.padstack.drill.size = if across { V2::new(hole.size.y, hole.size.x) } else { hole.size };
        pad.padstack.drill.shape = if round { DrillShape::Circle } else { DrillShape::Oblong };
        pad.attribute = if hole.plated { PadAttrib::Pth } else { PadAttrib::Npth };
        pad.padstack.layer_set = Lset::all_cu();
    } else {
        pad.attribute = PadAttrib::Smd;
        for &layer in shapes.keys() {
            pad.padstack.layer_set.set(layer);
        }
    }
    pad.set_orientation(EdaAngle(orientation));
    let bare = drilled.map(|hole| {
        let outline = if (hole.size.x - hole.size.y).abs() <= 1 { Outline::Round(hole.size.x) } else { Outline::Oval(hole.size) };
        let turn = Turn { clockwise: -hole.angle, mirrored: false };
        let extent = extent(&outline.polygon(hole.at, turn), outline.bounds(hole.at, turn));
        Copper { outline, turn, centre: hole.at, extent }
    });
    let props = |copper: &Copper| copper.outline.props(copper.turn, orientation, copper.centre - at);
    let mut built = shapes.iter().map(|(&layer, copper)| (layer, props(copper))).collect::<Vec<_>>();
    if built.is_empty() {
        built.push((F_CU, props(bare.as_ref()?)));
    }
    if built.iter().all(|(_, props)| *props == built[0].1 || same_polygon(&built[0].1, props)) {
        *pad.padstack.copper_layer_mut(F_CU) = built.swap_remove(0).1;
    } else {
        pad.padstack.mode = PadstackMode::Custom;
        let fallback = built[0].1.clone();
        for layer in copper_stack(copper_count) {
            let props = built.iter().find(|(at, _)| *at == layer).map_or_else(|| fallback.clone(), |(_, props)| props.clone());
            *pad.padstack.copper_layer_mut(layer) = props;
        }
    }
    if drilled.is_some_and(|hole| hole.plated) && !shapes.is_empty() {
        pad.padstack.unconnected_layer_mode = unconnected(&copper_stack(copper_count), |layer| shapes.contains_key(&layer));
    }
    layers.take(spots);
    for (side, openings) in [(F_CU, [F_MASK, F_PASTE]), (B_CU, [B_MASK, B_PASTE])] {
        let Some(over) = shapes.get(&side).or(if drilled.is_some() { shapes.values().next().or(bare.as_ref()) } else { None }).map(|copper| copper.extent) else { continue };
        for opening in openings {
            open_side(layers, &mut pad, opening, over);
        }
    }
    Some(pad)
}

pub fn build_opening(layers: &mut Layers, spots: &[Spot], wanted: V2, copper_count: i32) -> Option<Pad> {
    let openings = |spot: &Spot| if let Role::Graphic(layer @ (F_MASK | B_MASK | F_PASTE | B_PASTE)) = layers.rows[spot.0].role { Some((layer, *spot)) } else { None };
    let found: Vec<(PcbLayerId, Spot)> = spots.iter().filter_map(openings).collect();
    let spots: Vec<Spot> = found.iter().map(|&(_, spot)| spot).collect();
    let shapes: Vec<Copper> = spots.iter().filter_map(|&spot| copper(layers, &[spot], wanted)).collect();
    let shape = shapes.first()?;
    if shapes.len() != found.len() || shapes.iter().any(|other| margin(other.extent, shape.extent) != Some(0)) {
        return None;
    }
    let turn = angle_of(shape.turn);
    let mut pad = Pad::new(shape.centre, copper_count);
    pad.attribute = PadAttrib::Smd;
    pad.padstack.drill.size = V2::ZERO;
    pad.padstack.layer_set = Lset::of(&found.iter().map(|&(layer, _)| layer).collect::<Vec<_>>());
    pad.set_orientation(EdaAngle(turn));
    *pad.padstack.copper_layer_mut(F_CU) = shape.outline.props(shape.turn, turn, V2::ZERO);
    layers.take(&spots);
    Some(pad)
}

fn same_polygon(a: &crate::pcb::padstack::CopperLayerProps, b: &crate::pcb::padstack::CopperLayerProps) -> bool {
    let polygons = |props: &crate::pcb::padstack::CopperLayerProps| props.custom_shapes.iter().map(|shape| shape.shape.base.poly.clone()).collect::<Vec<_>>();
    a.shape == b.shape && polygons(a) == polygons(b)
}

fn unconnected(stack: &[PcbLayerId], has: impl Fn(PcbLayerId) -> bool) -> UnconnectedLayerMode {
    if stack.iter().all(|&layer| has(layer)) {
        UnconnectedLayerMode::KeepAll
    } else if stack.first().is_some_and(|&layer| has(layer)) && stack.last().is_some_and(|&layer| has(layer)) {
        UnconnectedLayerMode::RemoveExceptStartAndEnd
    } else {
        UnconnectedLayerMode::RemoveAll
    }
}

pub enum Bored {
    Via(BoardTrack),
    Footprint(Footprint),
}

pub fn build_hole(layers: &mut Layers, spot: Spot, copper_count: i32) -> Option<Bored> {
    let hole = hole(layers, spot)?;
    let stack: Vec<PcbLayerId> = copper_stack(copper_count).into_iter().skip_while(|&layer| layer != hole.first && layer != hole.last).collect();
    let end = stack.iter().rposition(|&layer| layer == hole.first || layer == hole.last)?;
    let stack = &stack[..=end];
    let mut spots: Vec<Spot> = Vec::new();
    for found in layers.near(hole.at) {
        if let Role::Copper(layer) = layers.rows[found.0].role
            && stack.contains(&layer)
            && matches!(layers.form(found), Form::Pad { .. })
            && !spots.iter().any(|(row, _)| *row == found.0)
        {
            spots.push(found);
        }
    }
    let net = spots.iter().chain([&spot]).map(|&(row, item)| layers.rows[row].nets[item]).find(|&net| net != 0).unwrap_or(0);
    let widths: Vec<(PcbLayerId, i32)> = spots
        .iter()
        .filter_map(|&found| match (copper(layers, &[found], hole.at)?.outline, layers.rows[found.0].role) {
            (Outline::Round(width), Role::Copper(layer)) => Some((layer, width)),
            _ => None,
        })
        .collect();
    let round = hole.size.x == hole.size.y && widths.len() == spots.len() && !widths.is_empty();
    if !(hole.plated && round && widths.iter().all(|&(_, width)| width > hole.size.x)) {
        spots.push(spot);
        let mut pad = build_pad(layers, &spots, hole.at, "", net, copper_count)?;
        if !hole.plated {
            pad.net = 0;
        }
        let mut footprint = Footprint::new();
        footprint.set_position(hole.at);
        footprint.fpid = LibId { library: String::new(), item: if hole.plated { "Pad" } else { "MountingHole" }.to_owned() };
        footprint.attributes = FP_BOARD_ONLY | FP_EXCLUDE_FROM_BOM | FP_EXCLUDE_FROM_POS_FILES;
        footprint.fields.iter_mut().for_each(|field| field.text.base.visible = false);
        footprint.pads.push(pad);
        return Some(Bored::Footprint(footprint));
    }
    let mut via = Via::new();
    via.pos = hole.at;
    via.net = net;
    let widest = widths.iter().map(|&(_, width)| width).max().unwrap_or(0);
    if widths.iter().any(|&(_, width)| width != widest) {
        via.padstack.mode = PadstackMode::Custom;
        for layer in copper_stack(copper_count) {
            let width = widths.iter().find(|(at, _)| *at == layer).map_or(widest, |&(_, width)| width);
            via.padstack.set_size(V2::new(width, width), layer);
        }
    } else {
        via.padstack.set_size(V2::new(widest, widest), F_CU);
    }
    via.padstack.drill.size = hole.size;
    let (first, last) = (stack[0], stack[end]);
    via.via_type = match (first == F_CU, last == B_CU) {
        (true, true) => ViaType::Through,
        (false, false) => ViaType::Buried,
        _ => ViaType::Blind,
    };
    via.padstack.drill.start = first;
    via.padstack.drill.end = last;
    via.padstack.unconnected_layer_mode = unconnected(stack, |layer| widths.iter().any(|(at, _)| *at == layer));
    via.sanitize_layers(copper_count);
    layers.take(&spots);
    layers.take(&[spot]);
    for (side, mask) in [(F_CU, F_MASK), (B_CU, B_MASK)] {
        let Some(&(_, width)) = widths.iter().find(|(layer, _)| *layer == side) else { continue };
        let opened = layers.near(hole.at).into_iter().find(|&found| {
            let row = &layers.rows[found.0];
            let same = |symbol| matches!(layers.symbols.outline(&row.features, symbol), Some(Outline::Round(opening)) if i64::from((opening - width).abs()) <= SAME);
            row.role == Role::Graphic(mask) && matches!(*layers.form(found), Form::Pad { symbol, .. } if same(symbol))
        });
        if let Some(found) = opened {
            layers.take(&[found]);
            *(if side == F_CU { &mut via.padstack.front_mask } else { &mut via.padstack.back_mask }) = Some(false);
        }
    }
    Some(Bored::Via(BoardTrack::Via(via)))
}

pub fn package_turns(clockwise: f64, mirrored: bool) -> [Turn; 4] {
    let turn = |clockwise: f64, mirrored| Turn { clockwise, mirrored };
    if mirrored {
        [turn(clockwise, true), turn(-clockwise, true), turn(clockwise, false), turn(-clockwise, false)]
    } else {
        [turn(clockwise, false), turn(-clockwise, false), turn(clockwise, true), turn(-clockwise, true)]
    }
}

pub fn misfit(turn: Turn, pins: &[(V2, V2)]) -> f64 {
    pins.iter().map(|&(pin, on_board)| turn_point(pin, turn) - on_board).map(|apart| f64::from(apart.x).hypot(f64::from(apart.y))).sum()
}
