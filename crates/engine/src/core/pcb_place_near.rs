use crate::pcb::board::indices;
use std::collections::HashMap;

use serde_json::Value;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::component_class::{ComponentClassSettings, combined_component_classes};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::geometry::Courtyard;
use crate::pcb::drc::interactive_courtyard_clearance::worst_courtyard_clearance;
use crate::pcb::drc::item_props::has_hole;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::{ItemId, each_item};
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::layer::{B_CRTYD, B_CU, B_SILKS, F_CRTYD, F_CU, F_SILKS, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::project::Project;

use super::CommandError;
use super::args::Anchor;
use super::design::Design;
use super::pcb_route_pair::{anchor_point, named_footprint};

pub(super) mod converge;
pub(super) mod layout;
#[cfg(test)]
mod layout_tests;

const GRID: i32 = 250_000;
const REACH_STEPS: i32 = 120;
const SILK_DETOUR: i64 = 4_000_000;

pub(super) struct Target {
    pub(super) name: String,
    at: V2,
    footprint: Option<Kiid>,
    net: i32,
}

pub(super) struct Spot {
    pub(super) cost: i64,
    pub(super) by: V2,
    pub(super) edge_checked: bool,
    pub(super) ideal: V2,
    pub(super) silk: bool,
    pub(super) blockers: Vec<String>,
}

impl Target {
    fn part<'a>(&self, board: &'a Board) -> Option<&'a Footprint> {
        self.footprint.and_then(|id| board.footprints.iter().find(|footprint| footprint.uuid == id)).map(|footprint| &**footprint)
    }

    pub(super) fn on_back(&self, board: &Board) -> bool {
        self.part(board).is_some_and(|footprint| footprint.is_flipped())
    }

    fn wires(&self, board: &Board, footprint: &Footprint) -> Vec<(V2, Vec<V2>)> {
        let Some(part) = self.part(board) else { return Vec::new() };
        footprint
            .pads
            .iter()
            .filter(|pad| pad.net != 0)
            .filter_map(|pad| {
                let ends: Vec<V2> = if pad.net == self.net { vec![self.at] } else { part.pads.iter().filter(|end| end.net == pad.net).map(|end| end.pos).collect() };
                (!ends.is_empty()).then(|| (pad.pos - footprint.pos, ends))
            })
            .collect()
    }

    pub(super) fn faces(&self, footprint: &Footprint, by: V2) -> bool {
        let reach = |own: bool| footprint.pads.iter().filter(|pad| (pad.net == self.net) == own).map(|pad| (pad.pos + by - self.at).squared_euclidean_norm()).min();
        self.net == 0 || reach(true).zip(reach(false)).is_none_or(|(own, other)| own <= other)
    }

    pub(super) fn turns(&self, board: &Board, nets: &[i32]) -> bool {
        let Some(part) = self.part(board) else { return false };
        if self.net != 0 && nets.contains(&self.net) && nets.iter().any(|&net| net != self.net) {
            return true;
        }
        let mut shared: Vec<i32> = nets.iter().copied().filter(|&net| net != 0 && part.pads.iter().any(|pad| pad.net == net)).collect();
        shared.sort_unstable();
        shared.dedup();
        shared.len() > 1
    }
}

fn wrong(cause: impl Into<String>) -> CommandError {
    CommandError::argument("near", cause.into())
}

fn nanometres(value: &Value) -> Result<i32, CommandError> {
    let refused = |cause: &str| wrong(format!("{value} is not a coordinate: {cause}"));
    let numbers = "numbers are whole nanometres, and a number this small looks like millimetres; write 50 mm as \"50mm\" or 50000000";
    match value {
        Value::Number(number) => {
            let Some(nm) = number.as_i64() else { return Err(refused(numbers)) };
            if (1..1000).contains(&i128::from(nm).abs()) {
                return Err(refused(numbers));
            }
            i32::try_from(nm).map_err(|_| refused("the number is outside the board coordinate range in nanometres"))
        }
        Value::String(text) => crate::ax::nm_of(text)
            .and_then(|nm| i32::try_from(nm).ok())
            .ok_or_else(|| refused("write a length with units such as \"50mm\", or whole nanometres")),
        _ => Err(refused("write [x, y] in nanometres, with units such as \"50mm\", a pad such as \"U7.3\", or a part such as \"U7\"")),
    }
}

pub(super) fn target(board: &Board, value: &Value) -> Result<Target, CommandError> {
    if let Some([x, y]) = value.as_array().map(Vec::as_slice) {
        let at = V2::new(nanometres(x)?, nanometres(y)?);
        return Ok(Target { name: value.to_string(), at, footprint: None, net: 0 });
    }
    let Some(text) = value.as_str() else {
        return Err(wrong(format!("expected a pad such as \"U7.3\", a part such as \"U7\", or [x, y] in nanometres or with units such as \"50mm\", found {value}")));
    };
    if let Ok(footprint) = named_footprint(board, "near", text) {
        let center = footprint_bbox(board, footprint, false).map_or(footprint.pos, |bbox| bbox.center());
        return Ok(Target { name: text.to_string(), at: center, footprint: Some(footprint.uuid), net: 0 });
    }
    let Some((symbol, pin)) = text.rsplit_once([':', '.']) else {
        return Err(wrong(format!("the board has no footprint {text}")));
    };
    let anchor = Anchor::Pin { symbol: symbol.to_string(), pin: pin.to_string() };
    let at = anchor_point(board, "near", &anchor)?;
    let footprint = named_footprint(board, "near", symbol)?;
    let net = footprint.pads.iter().find(|pad| pad.number == pin).map_or(0, |pad| pad.net);
    Ok(Target { name: text.to_string(), at, footprint: Some(footprint.uuid), net })
}

pub(super) fn point_target(at: V2) -> Target {
    Target { name: format!("[{}, {}]", at.x, at.y), at, footprint: None, net: 0 }
}

struct Area {
    poly: ShapePolySet,
    bbox: Box2I,
}

impl Area {
    fn of(poly: ShapePolySet) -> Option<Area> {
        (poly.outline_count() > 0).then(|| Area { bbox: poly.bbox(0), poly })
    }

    fn rect(bbox: Box2I) -> Option<Area> {
        let mut poly = ShapePolySet::new();
        poly.new_outline();
        for (x, y) in [(bbox.left(), bbox.top()), (bbox.right(), bbox.top()), (bbox.right(), bbox.bottom()), (bbox.left(), bbox.bottom())] {
            poly.append(V2::new(x, y), -1, -1);
        }
        Area::of(poly)
    }

    fn moved(&self, by: V2) -> ShapePolySet {
        let mut poly = self.poly.clone();
        poly.move_by(by);
        poly
    }
}

fn shifted(bbox: Box2I, by: V2) -> Box2I {
    let mut bbox = bbox;
    bbox.move_by(by);
    bbox
}

fn near_enough(a: Box2I, b: Box2I, clearance: i32) -> bool {
    a.inflated_by(clearance).intersects(&b)
}

fn sides(board: &Board, expr: &ExprBoard, index: usize) -> [Option<Area>; 2] {
    let footprint = &board.footprints[index];
    let mut found = [F_CRTYD, B_CRTYD].map(|layer| Area::of(expr.courtyard(index, layer).clone()));
    if found.iter().all(Option::is_none) {
        found[usize::from(footprint.is_flipped())] = footprint_bbox(board, footprint, false).and_then(Area::rect);
    }
    found
}

struct Hole {
    shape: ShapeSegment,
    bbox: Box2I,
}

fn hole(expr: &ExprBoard, item: ItemId) -> Option<Hole> {
    if !has_hole(expr.board, item) {
        return None;
    }
    let shape = expr.effective_hole_shape(item)?;
    let bbox = Box2I::by_corners(shape.get_seg().a, shape.get_seg().b).inflated_by(shape.width() / 2);
    Some(Hole { shape, bbox })
}

struct Mine {
    item: ItemId,
    layer: PcbLayerId,
    net: i32,
    area: Area,
}

struct Copper {
    item: ItemId,
    layer: PcbLayerId,
    net: i32,
    bbox: Box2I,
}

struct Obstacles {
    courtyards: Vec<[Option<Area>; 2]>,
    holes: Vec<(usize, Hole)>,
    copper: Vec<Copper>,
    edges: Vec<(ShapeSegment, Box2I)>,
    keepouts: Vec<(bool, bool, [bool; 2], Area)>,
}

fn net_of(board: &Board, item: ItemId) -> i32 {
    match item {
        ItemId::Track(index) => board.track(index).net(),
        ItemId::Pad { footprint, pad } => board.pad(footprint, pad).net,
        _ => 0,
    }
}

fn obstacles(expr: &ExprBoard, mine: usize, reach: Box2I, outline: &ShapePolySet) -> Obstacles {
    let board = expr.board;
    let layers = board.enabled_layers.cu_stack();
    let mut found = Obstacles { courtyards: Vec::new(), holes: Vec::new(), copper: Vec::new(), edges: Vec::new(), keepouts: Vec::new() };
    for index in 0..board.footprints.len() {
        found.courtyards.push(if index == mine { [None, None] } else { sides(board, expr, index) });
    }
    each_item(board, &mut |item| {
        if item.parent_footprint() == Some(mine) || matches!(item, ItemId::Zone(_) | ItemId::FpZone { .. } | ItemId::Footprint(_) | ItemId::Group(_) | ItemId::FpGroup { .. } | ItemId::Generator(_) | ItemId::Point(_) | ItemId::FpPoint { .. }) {
            return;
        }
        let bbox = expr.bounding_box(item);
        if !bbox.intersects(&reach) {
            return;
        }
        if let (ItemId::Pad { footprint, .. }, Some(hole)) = (item, hole(expr, item)) {
            found.holes.push((footprint as usize, hole));
        }
        let set = item.layer_set(board);
        let net = net_of(board, item);
        found.copper.extend(layers.iter().filter(|&&layer| set.contains(layer)).map(|&layer| Copper { item, layer, net, bbox }));
    });
    for polygon in outline.cpolygons() {
        for chain in polygon {
            for index in 0..chain.segment_count() {
                let seg: Seg = chain.csegment(index);
                let bbox = Box2I::by_corners(seg.a, seg.b);
                if bbox.intersects(&reach) {
                    found.edges.push((ShapeSegment::new(seg.a, seg.b, 0), bbox));
                }
            }
        }
    }
    for (index, zone) in (0..).zip(board.zones.iter()) {
        if zone.is_rule_area && (zone.do_not_allow_footprints || zone.do_not_allow_pads) {
            let on = [zone.layers.contains(F_CU), zone.layers.contains(B_CU)];
            if let Some(area) = Area::of((*expr.zone_outline(ItemId::Zone(index))).clone()) {
                found.keepouts.push((zone.do_not_allow_footprints, zone.do_not_allow_pads, on, area));
            }
        }
    }
    found
}

struct Search<'a> {
    expr: ExprBoard<'a>,
    drc: DrcEngine,
    mine: usize,
    courtyards: [Option<Area>; 2],
    pads: Vec<Mine>,
    holes: Vec<Hole>,
    extent: Box2I,
    silk: Vec<Box2I>,
    courtyard_clearance: i32,
    edge_clearance: i32,
    closed: bool,
    outline: ShapePolySet,
    clearances: HashMap<(ItemId, ItemId, PcbLayerId), i32>,
}

impl Search<'_> {
    fn clearance(&mut self, mine: ItemId, other: ItemId, layer: PcbLayerId) -> i32 {
        let Search { expr, drc, clearances, .. } = self;
        *clearances.entry((mine, other, layer)).or_insert_with(|| {
            let constraint = drc.eval_rules(expr, DrcConstraintType::Clearance, Some(mine), Some(other), layer);
            if constraint.value.has_min() { constraint.value.min().max(0) } else { 0 }
        })
    }

    fn silk_clear(&self, found: &Obstacles, side: PcbLayerId, by: V2) -> bool {
        let pads = || found.copper.iter().filter(|copper| copper.layer == side && matches!(copper.item, ItemId::Pad { .. }));
        self.silk.iter().all(|&silk| pads().all(|pad| !shifted(silk, by).intersects(&pad.bbox)))
    }

    fn fits(&mut self, found: &Obstacles, by: V2) -> bool {
        let extent = shifted(self.extent, by);
        if self.closed {
            if !self.outline.contains(extent.center(), -1, 0, false) {
                return false;
            }
            for (edge, bbox) in &found.edges {
                if !near_enough(extent, *bbox, self.edge_clearance) {
                    continue;
                }
                let courtyard_cut = self.courtyards.iter().flatten().any(|area| area.moved(by).collide_shape(ShapeRef::Segment(edge), 0, None, None));
                let copper_close = self.pads.iter().any(|pad| near_enough(shifted(pad.area.bbox, by), *bbox, self.edge_clearance) && pad.area.moved(by).collide_shape(ShapeRef::Segment(edge), self.edge_clearance, None, None));
                if courtyard_cut || copper_close {
                    return false;
                }
            }
        }
        for (index, other) in found.courtyards.iter().enumerate() {
            if index == self.mine {
                continue;
            }
            for (mine, theirs) in self.courtyards.iter().zip(other) {
                if let (Some(mine), Some(theirs)) = (mine, theirs)
                    && near_enough(shifted(mine.bbox, by), theirs.bbox, self.courtyard_clearance)
                    && mine.moved(by).collide_shape(ShapeRef::PolySet(&theirs.poly), self.courtyard_clearance, None, None)
                {
                    return false;
                }
            }
            for hole in &self.holes {
                let bbox = shifted(hole.bbox, by);
                let moved = ShapeSegment::new(hole.shape.get_seg().a + by, hole.shape.get_seg().b + by, hole.shape.width());
                if other.iter().flatten().any(|area| area.bbox.intersects(&bbox) && area.poly.collide_shape(ShapeRef::Segment(&moved), 0, None, None)) {
                    return false;
                }
            }
        }
        for (_, hole) in &found.holes {
            if self.courtyards.iter().flatten().any(|area| shifted(area.bbox, by).intersects(&hole.bbox) && area.moved(by).collide_shape(ShapeRef::Segment(&hole.shape), 0, None, None)) {
                return false;
            }
        }
        for (no_footprints, no_pads, on, area) in &found.keepouts {
            let footprint_inside = *no_footprints && self.courtyards.iter().zip(on).any(|(mine, &on)| on && mine.as_ref().is_some_and(|mine| shifted(mine.bbox, by).intersects(&area.bbox) && mine.moved(by).collide_shape(ShapeRef::PolySet(&area.poly), 0, None, None)));
            let pad_inside = *no_pads && self.pads.iter().any(|pad| on[usize::from(pad.layer == B_CU)] && shifted(pad.area.bbox, by).intersects(&area.bbox) && pad.area.moved(by).collide_shape(ShapeRef::PolySet(&area.poly), 0, None, None));
            if footprint_inside || pad_inside {
                return false;
            }
        }
        let worst = self.drc.query_worst_constraint(DrcConstraintType::Clearance, false).map_or(0, |worst| worst.value.min().max(0));
        for index in 0..self.pads.len() {
            let (item, layer, net, bbox) = (self.pads[index].item, self.pads[index].layer, self.pads[index].net, shifted(self.pads[index].area.bbox, by));
            let mut moved = None;
            for copper in &found.copper {
                if copper.layer != layer || (net != 0 && copper.net == net) || !near_enough(bbox, copper.bbox, worst) {
                    continue;
                }
                let clearance = self.clearance(item, copper.item, layer);
                if !near_enough(bbox, copper.bbox, clearance) {
                    continue;
                }
                let mine = moved.get_or_insert_with(|| self.pads[index].area.moved(by));
                let theirs = self.expr.effective_shape(copper.item, layer);
                if mine.collide_shape(theirs.as_ref(), clearance, None, None) {
                    return false;
                }
            }
        }
        true
    }
}

fn own_geometry(expr: &ExprBoard, index: usize) -> (Vec<Mine>, Vec<Hole>) {
    let board = expr.board;
    let footprint: &Footprint = &board.footprints[index];
    let layers = board.enabled_layers.cu_stack();
    let (mut pads, mut holes) = (Vec::new(), Vec::new());
    for (number, pad) in (0..).zip(footprint.pads.iter()) {
        let item = ItemId::Pad { footprint: index as u32, pad: number };
        holes.extend(hole(expr, item));
        for &layer in layers.iter().filter(|&&layer| pad.padstack.layer_set.contains(layer)) {
            if let Some(area) = Area::of(pad_effective_polygon(pad, layer, board.design.max_error, ErrorLoc::Outside)) {
                pads.push(Mine { item, layer, net: pad.net, area });
            }
        }
    }
    (pads, holes)
}

pub(super) fn spot(design: &Design, project: Option<&Project>, id: Kiid, target: &Target) -> Result<Spot, CommandError> {
    let board = design.pcb();
    let file = project.map(|project| &project.file);
    let mine = board.footprints.iter().position(|footprint| footprint.uuid == id).ok_or_else(|| wrong("the new footprint is not on the board"))?;
    let settings = BoardDesignSettings::load(file, board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let connectivity = ConnectivityData::default();
    let courtyards = board.footprints.iter().map(|footprint| std::sync::Arc::new(Courtyard::build(footprint, settings.max_error))).collect();
    let mut expr = ExprBoard::with_courtyards(board, &settings, &net_settings, &connectivity, courtyards);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(file));
    expr.set_component_classes(classes);
    let rules = design.rules_source();
    let (drc, _) = DrcEngine::with_rules_text(&expr, rules.text, &rules.name);

    let footprint = &board.footprints[mine];
    let own = sides(board, &expr, mine);
    let (pads, holes) = own_geometry(&expr, mine);
    let mut extent: Option<Box2I> = None;
    for bbox in own.iter().flatten().map(|area| area.bbox).chain(pads.iter().map(|pad| pad.area.bbox)) {
        match &mut extent {
            Some(extent) => {
                extent.merge(&bbox);
            }
            None => extent = Some(bbox),
        }
    }
    let extent = extent.ok_or_else(|| wrong("the footprint has no courtyard, pad or outline to place by; give `at`"))?;
    let mut wires = target.wires(board, footprint);
    if wires.is_empty() {
        wires.push((extent.center() - footprint.pos, vec![target.at]));
    }
    let ideal = target.at - wires.iter().find(|(_, ends)| ends.as_slice() == [target.at]).unwrap_or(&wires[0]).0;
    let origin = board.design.grid_origin;
    let snap = |value: i32, origin: i32| origin + ((f64::from(value - origin) / f64::from(GRID)).round() as i32) * GRID;
    let start = V2::new(snap(ideal.x, origin.x), snap(ideal.y, origin.y));

    let radius = REACH_STEPS * GRID;
    let span = extent.width().max(extent.height()) as i32;
    let reach = Box2I::by_corners(target.at, target.at).inflated_by(radius + span * 2);
    let (closed, outline) = board_polygon_outlines(board, false);
    let found = obstacles(&expr, mine, reach, &outline);
    let courtyard_clearance = worst_courtyard_clearance(&drc).max(0);
    let (silk_layer, side) = if footprint.is_flipped() { (B_SILKS, B_CU) } else { (F_SILKS, F_CU) };
    let texts = footprint.fields.iter().enumerate().filter(|(_, field)| field.text.base.visible && field.text.layer == silk_layer);
    let silk = texts
        .map(|(field, _)| ItemId::Field { footprint: mine as u32, field: field as u32 })
        .chain(indices(&footprint.drawings).map(|drawing| ItemId::FpDrawing { footprint: mine as u32, drawing }).filter(|item| item.layer(board) == silk_layer))
        .map(|item| expr.bounding_box(item))
        .collect();
    let mut search = Search { mine, courtyards: own, pads, holes, extent, silk, courtyard_clearance, edge_clearance: settings.copper_edge_clearance.max(0), closed: closed && outline.outline_count() > 0, outline, clearances: HashMap::new(), expr, drc };

    let length = |a: V2, b: V2| f64::from(a.x - b.x).hypot(f64::from(a.y - b.y));
    let mut steps: Vec<(i64, i64, i32, i32)> = (-REACH_STEPS..=REACH_STEPS)
        .flat_map(|dy| (-REACH_STEPS..=REACH_STEPS).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| {
            let at = V2::new(start.x + dx * GRID, start.y + dy * GRID);
            let cost: f64 = wires.iter().map(|(offset, ends)| ends.iter().map(|&end| length(at + *offset, end)).fold(f64::INFINITY, f64::min)).sum();
            (cost.round() as i64, length(at, ideal).round() as i64, at.y, at.x)
        })
        .collect();
    steps.sort_unstable();
    let home = footprint.pos;
    let mut covering: Option<Spot> = None;
    for (cost, _, y, x) in steps {
        if covering.as_ref().is_some_and(|spot| cost > spot.cost) {
            break;
        }
        let by = V2::new(x, y) - home;
        if !search.fits(&found, by) {
            continue;
        }
        if search.silk_clear(&found, side, by) {
            let blockers = if by == start - home { Vec::new() } else { blockers_at(&mut search, &found, start - home) };
            return Ok(Spot { cost, by, edge_checked: search.closed, ideal: start, silk: false, blockers });
        }
        covering.get_or_insert(Spot { cost: cost + SILK_DETOUR, by, edge_checked: search.closed, ideal: start, silk: true, blockers: Vec::new() });
    }
    if let Some(mut spot) = covering {
        if spot.by != start - home {
            spot.blockers = blockers_at(&mut search, &found, start - home);
        }
        return Ok(spot);
    }
    Err({
        let side = if side == B_CU { ("back", "front") } else { ("front", "back") };
        CommandError::Refused(format!(
            "no free spot within {} mm of {} on the {} side: courtyards, copper of other nets or the board edge block every position; next: side: {}, or give a position with at",
            radius / 1_000_000,
            target.name,
            side.0,
            side.1
        ))
    })
}

fn blockers_at(search: &mut Search<'_>, found: &Obstacles, by: V2) -> Vec<String> {
    let mut names = Vec::new();
    for (index, other) in found.courtyards.iter().enumerate() {
        if index == search.mine {
            continue;
        }
        let hit = search.courtyards.iter().zip(other).any(|(mine, theirs)| match (mine, theirs) {
            (Some(mine), Some(theirs)) => near_enough(shifted(mine.bbox, by), theirs.bbox, search.courtyard_clearance) && mine.moved(by).collide_shape(ShapeRef::PolySet(&theirs.poly), search.courtyard_clearance, None, None),
            _ => false,
        });
        if hit {
            names.push(search.expr.board.footprints[index].reference().to_string());
        }
    }
    if search.closed && !search.outline.contains(search.extent.center() + by, -1, 0, false) {
        names.push("the board edge".to_string());
    }
    names
}
