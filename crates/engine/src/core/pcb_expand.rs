// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (expandConnection, selectAllConnectedTracks,
// selectAllConnectedShapes, select, unselect), pcbnew/collectors.cpp (GENERAL_COLLECTOR::Inspect for PCB_SHAPE_T) and
// pcbnew/connectivity/connectivity_data.cpp (GetConnectedItems with EXCLUDE_ZONES and IGNORE_NETS).

use crate::pcb::board::indices;
use crate::core::ReadScope;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::connectivity::items::ItemId;
use crate::pcb::item::{Drawing, PCB_ZONE_T};
use crate::pcb::item_hit::shape_hit_point;
use crate::pcb::layer::Lset;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::units::ki_round;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_item::BoardRef;
use super::pcb_select::{Candidate, ENTERED_DOC, FILTER_DOC, Scope};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const EXPAND_CONNECTION: QueryDef = QueryDef {
    name: "board.expand_connection",
    effects: &[],
    scope: ReadScope::Board,
    title: "Expand a connection",
    description: "Returns the selection after KiCad's Select/Expand Connection on a selection of board items: the \
                  tracks, arcs, vias and copper shapes that the selection's tracks, vias, pads, footprints and tuning \
                  patterns reach, first up to a junction, a via or another pad, then, if that adds nothing, up to \
                  another pad, then without a stop. A selection with no connected item but with open graphic lines, \
                  arcs or curves off copper grows instead by the open graphic shapes of the same layer, of the board \
                  or of a footprint, that touch an end of a selected one within 5 screen pixels. The given ids come \
                  first. A selection with neither is refused: KiCad then selects at the cursor.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The selection: board items, or footprint fields, pads, texts and graphic shapes.").required(),
        ArgDef::new("pixel", ArgKind::Number, "The size of a screen pixel in nanometres, from the zoom.").required(),
        ArgDef::new("filter", ArgKind::Json, FILTER_DOC),
        ArgDef::new("entered_group", ArgKind::Id, ENTERED_DOC),
    ],
    run: expand_connection,
};

#[derive(Debug, Default)]
pub(super) struct Selection {
    pub ids: Vec<Kiid>,
    set: HashSet<Kiid>,
}

impl Selection {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    fn add(&mut self, id: Kiid) {
        if self.set.insert(id) {
            self.ids.push(id);
        }
    }

    fn remove(&mut self, id: Kiid) {
        if self.set.remove(&id) {
            self.ids.retain(|selected| *selected != id);
        }
    }

    pub fn is_selected(&self, scope: &Scope, candidate: Candidate) -> bool {
        self.set.contains(&candidate.uuid()) || scope.holders(candidate).iter().any(|holder| self.set.contains(holder))
    }

    pub fn select(&mut self, scope: &Scope, candidate: Candidate) {
        if !self.is_selected(scope, candidate) {
            self.add(candidate.uuid());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StopCondition {
    StopAtJunction,
    StopAtPad,
    StopAtSegment,
    StopNever,
}

fn connected_items(data: &ConnectivityData, entries: &[ItemId]) -> Vec<ItemId> {
    let list = &data.algo.list;
    let items = &list.items;
    let usable = |id: ItemId| items[id].valid() && items[id].kicad_type != PCB_ZONE_T;
    let cluster = |root: ItemId| {
        let mut visited = HashSet::from([root]);
        let mut queue = VecDeque::from([root]);
        let mut order = Vec::new();
        while let Some(current) = queue.pop_front() {
            order.push(current);
            for &next in items[current].connected_items() {
                if usable(next) && visited.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        order
    };
    let mut roots = BTreeSet::new();
    for &entry in entries {
        if usable(entry) {
            roots.insert(*cluster(entry).iter().min().expect("a cluster holds its root"));
        }
    }
    roots.into_iter().flat_map(cluster).collect()
}

struct ConnectionMaps {
    track_map: BTreeMap<(i32, i32), Vec<ItemRef>>,
    via_map: BTreeMap<(i32, i32), ItemRef>,
    pad_map: BTreeMap<(i32, i32), ItemRef>,
    shape_map: BTreeMap<(i32, i32), Vec<ItemRef>>,
}

fn connection_maps(board: &Board, ids: &[ItemId], data: &ConnectivityData) -> ConnectionMaps {
    let mut track_map: BTreeMap<(i32, i32), Vec<ItemRef>> = BTreeMap::new();
    let mut via_map: BTreeMap<(i32, i32), ItemRef> = BTreeMap::new();
    let mut pad_map: BTreeMap<(i32, i32), ItemRef> = BTreeMap::new();
    let mut shape_map: BTreeMap<(i32, i32), Vec<ItemRef>> = BTreeMap::new();
    for &id in ids {
        let item = data.algo.list.items[id].parent;
        match board.item(item) {
            Item::Track(track) => {
                track_map.entry(key(track.start)).or_default().push(item);
                track_map.entry(key(track.end)).or_default().push(item);
            }
            Item::Via(via) => {
                via_map.insert(key(via.pos), item);
            }
            Item::Pad(pad) => {
                pad_map.insert(key(pad.pos), item);
            }
            Item::Shape(shape) => {
                for point in shape.connection_points(board.design.max_error) {
                    shape_map.entry(key(point)).or_default().push(item);
                }
            }
            Item::Zone(_) => {}
        }
    }
    ConnectionMaps { track_map, via_map, pad_map, shape_map }
}

fn key(point: V2) -> (i32, i32) {
    (point.x, point.y)
}

fn squared_distance(a: V2, b: V2) -> i64 {
    let (dx, dy) = (i64::from(a.x) - i64::from(b.x), i64::from(a.y) - i64::from(b.y));
    dx * dx + dy * dy
}

pub(super) fn select_all_connected_tracks(
    scope: &Scope,
    selection: &mut Selection,
    start_items: &[ItemRef],
    stop: StopCondition,
) -> Result<(), CommandError> {
    let board = scope.board;
    let max_error = board.design.max_error;
    let cu = Lset::all_cu();
    let via_width = |via: ItemRef, layer| match board.item(via) {
        Item::Via(via) => via.width(layer),
        _ => unreachable!("the via map holds vias"),
    };
    let select_if_free = |selection: &mut Selection, item: ItemRef| {
        let candidate = scope.connected(item);
        if !selection.is_selected(scope, candidate) && scope.within_entered_group(candidate) {
            selection.select(scope, candidate);
        }
    };
    let mut start_pads = BTreeSet::new();
    for &start in start_items {
        if matches!(start, ItemRef::Pad { .. }) {
            start_pads.insert(start);
        }
        if matches!(start, ItemRef::Track(_)) {
            let candidate = scope.connected(start);
            if scope.passes(candidate, true) && scope.within_entered_group(candidate) {
                selection.select(scope, candidate);
            }
        }
    }
    let mut visited: BTreeSet<ItemRef> = BTreeSet::new();
    let mut members = HashSet::new();
    let mut saved = None;
    for (index, &start) in start_items.iter().enumerate() {
        if visited.contains(&start) {
            continue;
        }
        let data = scope.connectivity();
        if data.algo.list.is_dirty() {
            return Err(CommandError::Refused("the board connectivity is not up to date".to_string()));
        }
        let entries = data.algo.item_entry(start);
        let local;
        let maps: &ConnectionMaps = if let [id] = entries
            && members.contains(id)
        {
            saved.as_ref().expect("cached members have connection maps")
        } else {
            let ids = connected_items(data, entries);
            let maps = connection_maps(board, &ids, data);
            if entries.len() == 1 && ids.len() >= 512 && ids.len() > members.len() && index + 1 < start_items.len() {
                members.clear();
                members.extend(ids);
                saved.insert(maps)
            } else {
                local = maps;
                &local
            }
        };
        let ConnectionMaps { track_map, via_map, pad_map, shape_map } = maps;
        let start_layers = board.item_layer_set(start);
        let mut active: Vec<(V2, Lset)> = match board.item(start) {
            Item::Track(track) => vec![(track.start, start_layers), (track.end, start_layers)],
            Item::Via(via) => vec![(via.pos, start_layers)],
            Item::Pad(pad) => vec![(pad.pos, start_layers)],
            Item::Shape(shape) => shape.connection_points(max_error).into_iter().map(|point| (point, start_layers)).collect(),
            Item::Zone(_) => Vec::new(),
        };
        let mut expand = true;
        let mut fail_safe = 0;
        while expand && fail_safe < 100_000 {
            fail_safe += 1;
            expand = false;
            let mut i = active.len();
            while i > 0 {
                i -= 1;
                let (point, layers) = active[i];
                let layers_cu = layers.and(cu);
                let mut hit_via = via_map.get(&key(point)).copied().filter(|&via| board.item_layer_set(via).and(layers_cu).any());
                if hit_via.is_none() {
                    hit_via = via_map.iter().find_map(|(&(x, y), &via)| {
                        let shared = board.item_layer_set(via).and(layers_cu);
                        shared
                            .cu_stack()
                            .into_iter()
                            .any(|layer| {
                                let radius = i64::from(via_width(via, layer) / 2);
                                squared_distance(point, V2::new(x, y)) <= radius * radius
                            })
                            .then_some(via)
                    });
                }
                let pad = pad_map.get(&key(point)).copied().filter(|&pad| board.item_layer_set(pad).and(layers_cu).any());
                let got_non_start_pad = pad.is_some_and(|pad| !start_pads.contains(&pad));
                if pad.is_some_and(|pad| !scope.passes(scope.connected(pad), true))
                    || hit_via.is_some_and(|via| !scope.passes(scope.connected(via), true))
                {
                    active.remove(i);
                    continue;
                }
                let stops = match stop {
                    StopCondition::StopAtJunction => {
                        let count = track_map.get(&key(point)).map_or(0, |tracks| {
                            tracks
                                .iter()
                                .filter(|&&track| match board.item(track) {
                                    Item::Track(track) => track.start != track.end && layers_cu.contains(track.layer),
                                    _ => false,
                                })
                                .count()
                        });
                        count > 2 || hit_via.is_some() || got_non_start_pad
                    }
                    StopCondition::StopAtPad => got_non_start_pad,
                    StopCondition::StopAtSegment | StopCondition::StopNever => false,
                };
                if stops {
                    active.remove(i);
                    continue;
                }
                if let Some(pad) = pad
                    && visited.insert(pad)
                {
                    let Item::Pad(item) = board.item(pad) else { unreachable!("the pad map holds pads") };
                    active.push((item.pos, board.item_layer_set(pad)));
                    expand = true;
                }
                for &track in track_map.get(&key(point)).into_iter().flatten() {
                    let Item::Track(item) = board.item(track) else { unreachable!("the track map holds tracks") };
                    if !layers_cu.contains(item.layer) || !scope.passes(scope.connected(track), true) {
                        continue;
                    }
                    select_if_free(selection, track);
                    if visited.insert(track) {
                        let other = if item.start == point { item.end } else { item.start };
                        active.push((other, board.item_layer_set(track)));
                        if stop != StopCondition::StopAtSegment {
                            expand = true;
                        }
                    }
                }
                for &shape in shape_map.get(&key(point)).into_iter().flatten() {
                    let Item::Shape(item) = board.item(shape) else { unreachable!("the shape map holds shapes") };
                    if !layers_cu.contains(item.layer) || !scope.passes(scope.connected(shape), true) {
                        continue;
                    }
                    select_if_free(selection, shape);
                    if visited.insert(shape) {
                        for next in item.connection_points(max_error) {
                            if next != point {
                                active.push((next, board.item_layer_set(shape)));
                            }
                        }
                        if stop != StopCondition::StopAtSegment {
                            expand = true;
                        }
                    }
                }
                if let Some(via) = hit_via {
                    select_if_free(selection, via);
                    if visited.insert(via) {
                        let Item::Via(item) = board.item(via) else { unreachable!("the via map holds vias") };
                        let via_layers = board.item_layer_set(via);
                        let max_radius = via_layers.cu_stack().into_iter().map(|layer| item.width(layer) / 2).max().unwrap_or(0).max(0);
                        let max_radius = i64::from(max_radius) * i64::from(max_radius);
                        for (&(x, y), tracks) in track_map {
                            let track_point = V2::new(x, y);
                            let distance = squared_distance(track_point, item.pos);
                            if distance > max_radius {
                                continue;
                            }
                            let inside = tracks.iter().any(|&track| {
                                let Item::Track(track) = board.item(track) else { return false };
                                if !via_layers.contains(track.layer) {
                                    return false;
                                }
                                let radius = i64::from(item.width(track.layer) / 2);
                                distance <= radius * radius
                            });
                            if inside {
                                active.push((track_point, via_layers));
                            }
                        }
                        if stop != StopCondition::StopAtSegment {
                            expand = true;
                        }
                    }
                }
                active.remove(i);
            }
        }
    }
    let mut to_deselect = Vec::new();
    let mut to_select = Vec::new();
    for &id in &selection.ids {
        if let Some(generator) = scope.parent_generator(id) {
            to_deselect.push(id);
            if !selection.set.contains(&generator) && !to_select.contains(&generator) {
                to_select.push(generator);
            }
        }
    }
    for id in to_deselect {
        selection.remove(id);
    }
    for id in to_select {
        if let Some(generator) = scope.item(id) {
            selection.select(scope, Candidate::Item(generator));
        }
    }
    Ok(())
}

pub(super) fn connected_refs(scope: &Scope) -> HashMap<Kiid, ItemRef> {
    let board = scope.board;
    let mut refs = HashMap::new();
    for (index, footprint) in (0..).zip(board.footprints.iter()) {
        for (pad, item) in (0..).zip(footprint.pads.iter()) {
            refs.insert(item.uuid, ItemRef::Pad { footprint: index, pad });
        }
    }
    for (index, track) in (0..).zip(board.tracks.iter()) {
        refs.insert(track.uuid(), ItemRef::Track(index));
    }
    for (index, zone) in (0..).zip(board.zones.iter()) {
        refs.insert(zone.uuid, ItemRef::Zone(index));
    }
    for (index, drawing) in (0..).zip(board.drawings.iter()) {
        if let Drawing::Shape(shape) = drawing {
            refs.insert(shape.uuid, ItemRef::Shape(index));
        }
    }
    refs
}

fn counts_as_connected(candidate: Candidate) -> bool {
    match candidate {
        Candidate::Item(item) => match item {
            BoardRef::Footprint(_) | BoardRef::Generator(_) | BoardRef::Track(_) => true,
            BoardRef::Zone(zone) => !zone.is_rule_area,
            BoardRef::Drawing(Drawing::Shape(shape)) => shape.layer.is_copper(),
            BoardRef::Drawing(_) | BoardRef::Point(_) | BoardRef::Group(_) => false,
        },
        Candidate::Pad(..) => true,
        Candidate::Field(..) | Candidate::FpDrawing(..) => false,
    }
}

fn graphic_shape(candidate: Candidate<'_>) -> Option<&Shape> {
    match candidate {
        Candidate::Item(BoardRef::Drawing(Drawing::Shape(shape))) | Candidate::FpDrawing(_, Drawing::Shape(shape)) => Some(shape),
        _ => None,
    }
}

fn expandable_graphic(candidate: Candidate) -> bool {
    let Some(shape) = graphic_shape(candidate) else { return false };
    match shape.base.shape {
        ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier => !shape.layer.is_copper(),
        ShapeType::Poly => !shape.layer.is_copper() && !shape.base.poly.first().and_then(|outline| outline.first()).is_some_and(|chain| chain.closed),
        _ => false,
    }
}

fn visit_shapes(board: &Board) -> Vec<Candidate<'_>> {
    let footprint_shapes = board.footprints.iter().flat_map(|footprint| footprint.drawings.iter().map(move |drawing| Candidate::FpDrawing(footprint, drawing)));
    let board_shapes = board.drawings.iter().map(|drawing| Candidate::Item(BoardRef::Drawing(drawing)));
    footprint_shapes.chain(board_shapes).filter(|candidate| graphic_shape(*candidate).is_some()).collect()
}

fn select_all_connected_shapes<'a>(scope: &Scope<'a>, selection: &mut Selection, start_shapes: Vec<Candidate<'a>>, accuracy: i32) {
    let max_error = scope.board.design.max_error;
    let shapes = visit_shapes(scope.board);
    let mut to_search = start_shapes;
    let mut searched = HashSet::new();
    while let Some(candidate) = to_search.pop() {
        if !searched.insert(candidate.uuid()) || !scope.passes(candidate, true) {
            continue;
        }
        selection.select(scope, candidate);
        let shape = graphic_shape(candidate).expect("the search holds graphic shapes");
        for position in [shape.base.start, shape.base.end] {
            for &other in &shapes {
                let hit = graphic_shape(other)
                    .is_some_and(|other| other.layer == shape.layer && shape_hit_point(&other.base, position, accuracy, max_error));
                if hit && expandable_graphic(other) {
                    to_search.push(other);
                }
            }
        }
    }
}

fn ids_json(selection: &Selection) -> Json {
    json!({ "ids": selection.ids })
}

fn expand_connection(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let pixel = args.number("pixel");
    if pixel <= 0.0 {
        return Err(CommandError::argument("pixel", format!("{pixel} is not a positive size")));
    }
    let scope = Scope::new(engine, args, args.opt_id("entered_group"))?;
    let mut selection = Selection::default();
    let mut initial_count = 0;
    let mut start_shapes = Vec::new();
    for &id in args.ids("ids") {
        let candidate = scope.find(id).ok_or_else(|| CommandError::argument("ids", format!("{id} is not a selectable board item")))?;
        initial_count += usize::from(counts_as_connected(candidate));
        if expandable_graphic(candidate) {
            start_shapes.push(candidate);
        }
        selection.add(id);
    }
    if initial_count == 0 {
        if start_shapes.is_empty() {
            return Err(CommandError::Refused("No selected item is connected to other items, so there is nothing to expand.".to_string()));
        }
        select_all_connected_shapes(&scope, &mut selection, start_shapes, ki_round(5.0 * pixel));
        return Ok(ids_json(&selection));
    }
    let refs = connected_refs(&scope);
    let board = scope.board;
    for stop in [StopCondition::StopAtJunction, StopCondition::StopAtPad, StopCondition::StopNever] {
        let mut start_items = Vec::new();
        for &id in &selection.ids {
            match scope.find(id) {
                Some(Candidate::Item(BoardRef::Footprint(footprint))) => {
                    let index = board.footprints.iter().position(|item| item.uuid == footprint.uuid).expect("a found footprint is on the board");
                    start_items.extend(indices(&footprint.pads).map(|pad| ItemRef::Pad { footprint: index as u32, pad }));
                }
                Some(Candidate::Item(BoardRef::Generator(generator))) => {
                    start_items.extend(generator.members.iter().filter_map(|member| refs.get(member).copied()));
                }
                _ => start_items.extend(refs.get(&id).copied()),
            }
        }
        select_all_connected_tracks(&scope, &mut selection, &start_items, stop)?;
        if selection.len() > initial_count {
            break;
        }
    }
    Ok(ids_json(&selection))
}
