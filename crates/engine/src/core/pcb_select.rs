// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (SelectMultiple, Selectable, itemPassesFilter,
// FilterCollectorForHierarchy, SelectAllItemsOnNet, selectAllItemsOnSheet, selectSameSheet, selectConnections),
// include/project/board_project_settings.h (PCB_SELECTION_FILTER_OPTIONS) and pcbnew/pcb_group.cpp (GetBoundingBox,
// TopLevelGroup, WithinScope), for the board editor with every layer that the board enables visible.

use crate::core::ReadScope;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::geometry_utils::box_hit_test_poly;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::connectivity::items::zone_bbox;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::{Drawing, PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, point_bbox, track_bbox};
use crate::pcb::item_hit::{
    Area, drawing_hit_area, drawing_hit_poly, footprint_hit_area, footprint_hit_poly, pad_hit_area, pad_hit_poly, point_hit_area,
    text_hit_area, text_hit_poly, track_hit_area, track_hit_poly, zone_hit_area, zone_hit_poly,
};
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::text::Field;
use crate::pcb::track::BoardTrack;
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{TeardropType, Zone};

use super::args::{ArgDef, ArgKind, Args};
use super::design::Design;
use super::pcb_expand::{Selection, StopCondition, select_all_connected_tracks};
use super::pcb_item::{self, BoardRef};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const FILTER_DOC: &str = "The selection filter, as an object of booleans that are all true by default: \
     locked_items, footprints, text, tracks, vias, pads, graphics, zones, keepouts, dimensions, points, other_items.";

pub(super) const ENTERED_DOC: &str = "A group to work inside, as after KiCad's Enter Group: items outside it are left \
     out, and its members are returned in place of the group.";

pub(super) const SELECT_BOX: QueryDef = QueryDef {
    name: "board.select_box",
    effects: &[],
    scope: ReadScope::Board,
    title: "Select by box",
    description: "Returns the ids that KiCad's selection tool selects with a box. window takes the items inside the box \
                  (KiCad's drag to the right), crossing the items that touch it (drag to the left). A group comes in \
                  place of its members, and pads only when nothing else is hit. The ids are sorted by position, y and \
                  then x. untested lists items whose geometry is not ported: dimensions, reference images, and the \
                  footprints, groups and tuning patterns that hold them.",
    args: &[
        ArgDef::new("box", ArgKind::Box, "[x1, y1, x2, y2] in nanometres.").required(),
        ArgDef::new("mode", ArgKind::Text, "window or crossing.").values(&["window", "crossing"]).default("\"window\""),
        ArgDef::new("filter", ArgKind::Json, FILTER_DOC),
        ArgDef::new("entered_group", ArgKind::Id, ENTERED_DOC),
    ],
    run: select_box,
};

pub(super) const SELECT_LASSO: QueryDef = QueryDef {
    name: "board.select_lasso",
    effects: &[],
    scope: ReadScope::Board,
    title: "Select by lasso",
    description: "Returns the ids that KiCad's lasso selection selects with a polygon. A clockwise polygon takes the items \
                  inside it, a counterclockwise one the items that touch it; mode tells which. A group comes in place of \
                  its members, and pads only when nothing else is hit. The ids are sorted by position, y and then x. \
                  Targets, points and barcodes are never hit, as in KiCad. untested lists items whose geometry is not \
                  ported: tables, dimensions, reference images, and the footprints, groups and tuning patterns that \
                  hold them.",
    args: &[
        ArgDef::new("points", ArgKind::Points, "The corners of the lasso as [x, y] in nanometres, in drawing order.").required(),
        ArgDef::new("filter", ArgKind::Json, FILTER_DOC),
        ArgDef::new("entered_group", ArgKind::Id, ENTERED_DOC),
    ],
    run: select_lasso,
};

pub(super) const SELECT_NET: QueryDef = QueryDef {
    name: "board.select_net",
    effects: &[],
    scope: ReadScope::Board,
    title: "Select a net",
    description: "Returns the tracks, arcs, vias and copper shapes of one net that pass the selection filter, as \
                  KiCad's Select All Tracks in Net does.",
    args: &[
        ArgDef::new("net", ArgKind::Text, "The net name; an empty name is the unconnected net 0.").required(),
        ArgDef::new("filter", ArgKind::Json, FILTER_DOC),
    ],
    run: select_net,
};

pub(super) const SELECT_SHEET: QueryDef = QueryDef {
    name: "board.select_sheet",
    effects: &[],
    scope: ReadScope::Board,
    title: "Select a sheet",
    description: "Returns the footprints of one schematic sheet with their connections, as KiCad's Select Items on \
                  Sheet and Select Same Sheet do: the footprints, the tracks that leave their pads up to another pad, \
                  and the tracks, vias and copper shapes of every net whose pads all belong to these footprints. Name \
                  the sheet by its path, or by a footprint on it.",
    args: &[
        ArgDef::new("sheet", ArgKind::Text, "The sheet path of the footprints, such as / or /<sheet uuid>. Give exactly one of sheet and footprint; omit sheet when giving footprint."),
        ArgDef::new("footprint", ArgKind::Id, "A footprint id whose sheet is selected; give exactly one of footprint and sheet, omitting footprint when giving sheet. A footprint without a sheet path selects nothing."),
        ArgDef::new("filter", ArgKind::Json, "An object of booleans that are all true by default: locked_items, footprints, text, tracks, vias, pads, graphics, zones, keepouts, dimensions, points, other_items; such as {\"zones\":false}. Omit to select every kind."),
    ],
    run: select_sheet,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct SelectionFilter {
    pub locked_items: bool,
    pub footprints: bool,
    pub text: bool,
    pub tracks: bool,
    pub vias: bool,
    pub pads: bool,
    pub graphics: bool,
    pub zones: bool,
    pub keepouts: bool,
    pub dimensions: bool,
    pub points: bool,
    pub other_items: bool,
}

impl SelectionFilter {
    pub(super) const ALL: SelectionFilter = SelectionFilter {
        locked_items: true,
        footprints: true,
        text: true,
        tracks: true,
        vias: true,
        pads: true,
        graphics: true,
        zones: true,
        keepouts: true,
        dimensions: true,
        points: true,
        other_items: true,
    };

    pub(super) fn from_args(args: &Args) -> Result<SelectionFilter, CommandError> {
        let mut filter = SelectionFilter::ALL;
        let Some(value) = args.opt_json("filter").filter(|value| !value.is_null()) else { return Ok(filter) };
        let object = value
            .as_object()
            .ok_or_else(|| CommandError::argument("filter", format!("expected an object of booleans, found {value}")))?;
        for (name, flag) in object {
            let flag = flag.as_bool().ok_or_else(|| CommandError::argument("filter", format!("{name}: expected true or false, found {flag}")))?;
            let field = match name.as_str() {
                "locked_items" => &mut filter.locked_items,
                "footprints" => &mut filter.footprints,
                "text" => &mut filter.text,
                "tracks" => &mut filter.tracks,
                "vias" => &mut filter.vias,
                "pads" => &mut filter.pads,
                "graphics" => &mut filter.graphics,
                "zones" => &mut filter.zones,
                "keepouts" => &mut filter.keepouts,
                "dimensions" => &mut filter.dimensions,
                "points" => &mut filter.points,
                "other_items" => &mut filter.other_items,
                _ => return Err(CommandError::argument("filter", format!("{name:?} is not an option of the selection filter"))),
            };
            *field = flag;
        }
        Ok(filter)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Candidate<'a> {
    Item(BoardRef<'a>),
    Field(&'a Footprint, &'a Field),
    Pad(&'a Footprint, &'a Pad),
    FpDrawing(&'a Footprint, &'a Drawing),
}

impl<'a> Candidate<'a> {
    pub fn uuid(self) -> Kiid {
        match self {
            Candidate::Item(item) => item.uuid(),
            Candidate::Field(_, field) => field.text.uuid,
            Candidate::Pad(_, pad) => pad.uuid,
            Candidate::FpDrawing(_, drawing) => drawing.uuid(),
        }
    }

    fn footprint(self) -> Option<&'a Footprint> {
        match self {
            Candidate::Item(_) => None,
            Candidate::Field(footprint, _) | Candidate::Pad(footprint, _) | Candidate::FpDrawing(footprint, _) => Some(footprint),
        }
    }

    fn start(self) -> Kiid {
        self.footprint().map_or_else(|| self.uuid(), |footprint| footprint.uuid)
    }
}

pub(super) struct Scope<'a> {
    pub board: &'a Board,
    connectivity: Option<&'a ConnectivityData>,
    items: OnceLock<HashMap<Kiid, BoardRef<'a>>>,
    parents: HashMap<Kiid, Kiid>,
    locked_groups: HashSet<Kiid>,
    generators: HashSet<Kiid>,
    pub(super) hidden: Lset,
    pub(super) contrast: Option<Lset>,
    pub filter: SelectionFilter,
    pub entered: Option<Kiid>,
}

impl<'a> Scope<'a> {
    pub fn new(engine: &'a Engine, args: &Args, entered: Option<Kiid>) -> Result<Scope<'a>, CommandError> {
        Scope::with_filter(engine, SelectionFilter::from_args(args)?, entered)
    }

    pub(super) fn with_filter(engine: &'a Engine, filter: SelectionFilter, entered: Option<Kiid>) -> Result<Scope<'a>, CommandError> {
        Scope::with_design(engine.design(), filter, entered)
    }

    pub(super) fn with_design(design: &'a Design, filter: SelectionFilter, entered: Option<Kiid>) -> Result<Scope<'a>, CommandError> {
        let connectivity = design.open_connectivity()?;
        Scope::of_board(design.pcb(), Some(connectivity), filter, entered)
    }

    pub(super) fn of_board(board: &'a Board, connectivity: Option<&'a ConnectivityData>, filter: SelectionFilter, entered: Option<Kiid>) -> Result<Scope<'a>, CommandError> {
        let mut parents = HashMap::new();
        let mut locked_groups = HashSet::new();
        let footprint_groups = board.footprints.iter().flat_map(|footprint| footprint.groups.iter());
        for group in board.groups.iter().chain(footprint_groups) {
            parents.extend(group.members.iter().map(|member| (*member, group.uuid)));
            if group.locked {
                locked_groups.insert(group.uuid);
            }
        }
        for generator in &board.generators {
            parents.extend(generator.members.iter().map(|member| (*member, generator.uuid)));
            if generator.locked {
                locked_groups.insert(generator.uuid);
            }
        }
        if let Some(id) = entered
            && !board.groups.iter().any(|group| group.uuid == id)
        {
            return Err(CommandError::argument("entered_group", format!("{id} is not a group of the board")));
        }
        let generators = board.generators.iter().map(|generator| generator.uuid).collect();
        Ok(Scope { board, connectivity, items: OnceLock::new(), parents, locked_groups, generators, hidden: Lset::EMPTY, contrast: None, filter, entered })
    }

    fn items(&self) -> &HashMap<Kiid, BoardRef<'a>> {
        self.items.get_or_init(|| board_refs(self.board).map(|item| (item.uuid(), item)).collect())
    }

    pub(super) fn connectivity(&self) -> &'a ConnectivityData {
        self.connectivity.expect("a scope of a design holds its connectivity")
    }

    pub(super) fn has_connectivity(&self) -> Option<&'a ConnectivityData> {
        self.connectivity
    }

    pub(super) fn members<'s>(&'s self, members: &'s [Kiid]) -> impl Iterator<Item = BoardRef<'a>> + 's {
        members.iter().filter_map(|id| self.items().get(id).copied())
    }

    pub fn item(&self, id: Kiid) -> Option<BoardRef<'a>> {
        self.items().get(&id).copied()
    }

    pub fn connected(&self, item: ItemRef) -> Candidate<'a> {
        let board = self.board;
        match item {
            ItemRef::Pad { footprint, pad } => {
                let footprint = board.footprint(footprint);
                Candidate::Pad(footprint, &footprint.pads[pad as usize])
            }
            ItemRef::Track(index) => Candidate::Item(BoardRef::Track(board.track(index))),
            ItemRef::Zone(index) => Candidate::Item(BoardRef::Zone(board.zone(index))),
            ItemRef::Shape(index) => Candidate::Item(BoardRef::Drawing(board.drawing(index))),
        }
    }

    fn candidates(&self) -> Vec<Candidate<'a>> {
        let board = self.board;
        let mut list = Vec::new();
        for footprint in &board.footprints {
            list.push(Candidate::Item(BoardRef::Footprint(footprint)));
            list.extend(footprint.fields.iter().map(|field| Candidate::Field(footprint, field)));
            list.extend(footprint.pads.iter().map(|pad| Candidate::Pad(footprint, pad)));
            list.extend(
                footprint.drawings.iter().filter(|drawing| matches!(drawing, Drawing::Text(_))).map(|drawing| Candidate::FpDrawing(footprint, drawing)),
            );
        }
        list.extend(board.drawings.iter().map(|drawing| Candidate::Item(BoardRef::Drawing(drawing))));
        list.extend(board.tracks.iter().map(|track| Candidate::Item(BoardRef::Track(track))));
        list.extend(board.zones.iter().map(|zone| Candidate::Item(BoardRef::Zone(zone))));
        list.extend(board.points.iter().map(|point| Candidate::Item(BoardRef::Point(point))));
        list.extend(board.generators.iter().map(|generator| Candidate::Item(BoardRef::Generator(generator))));
        list
    }

    pub fn find(&self, id: Kiid) -> Option<Candidate<'a>> {
        if let Some(item) = self.item(id) {
            return Some(Candidate::Item(item));
        }
        self.board.footprints.iter().find_map(|footprint| {
            if let Some(field) = footprint.fields.iter().find(|field| field.text.uuid == id) {
                return Some(Candidate::Field(footprint, field));
            }
            if let Some(pad) = footprint.pads.iter().find(|pad| pad.uuid == id) {
                return Some(Candidate::Pad(footprint, pad));
            }
            footprint
                .drawings
                .iter()
                .find(|drawing| matches!(drawing, Drawing::Text(_) | Drawing::Shape(_)) && drawing.uuid() == id)
                .map(|drawing| Candidate::FpDrawing(footprint, drawing))
        })
    }

    fn ancestors(&self, id: Kiid) -> Vec<Kiid> {
        let mut list = Vec::new();
        let mut current = id;
        while let Some(&parent) = self.parents.get(&current) {
            if list.len() == self.parents.len() {
                break;
            }
            list.push(parent);
            current = parent;
        }
        list
    }

    pub fn holders(&self, candidate: Candidate) -> Vec<Kiid> {
        let mut list = self.ancestors(candidate.uuid());
        if let Some(footprint) = candidate.footprint() {
            list.push(footprint.uuid);
            list.extend(self.ancestors(footprint.uuid));
        }
        list
    }

    pub(super) fn locked(&self, candidate: Candidate) -> bool {
        let own = match candidate {
            Candidate::Item(BoardRef::Footprint(footprint)) => return footprint.locked,
            Candidate::Item(item) => item_flag_locked(item),
            Candidate::Field(_, field) => field.text.locked,
            Candidate::Pad(..) => false,
            Candidate::FpDrawing(_, drawing) => drawing_flag_locked(drawing),
        };
        own || self.ancestors(candidate.uuid()).iter().any(|group| self.locked_groups.contains(group))
            || candidate.footprint().is_some_and(|footprint| footprint.locked)
    }

    fn top_level_group(&self, start: Kiid, scope: Option<Kiid>) -> Option<Kiid> {
        let mut group = *self.parents.get(&start)?;
        if Some(group) == scope {
            return None;
        }
        for _ in 0..self.parents.len() {
            match self.parents.get(&group) {
                Some(&parent) if Some(parent) != scope => group = parent,
                _ => break,
            }
        }
        Some(group)
    }

    fn within_scope(&self, start: Kiid, scope: Kiid) -> bool {
        if self.parents.get(&start) == Some(&scope) {
            return true;
        }
        self.top_level_group(start, Some(scope)).is_some_and(|nested| self.parents.get(&nested) == Some(&scope))
    }

    fn in_entered_group(&self, candidate: Candidate) -> bool {
        self.entered.is_none_or(|entered| self.within_scope(candidate.start(), entered))
    }

    pub fn within_entered_group(&self, candidate: Candidate) -> bool {
        match self.entered {
            Some(entered) => self.within_scope(candidate.start(), entered),
            None => !self.parents.contains_key(&candidate.uuid()),
        }
    }

    pub fn parent_generator(&self, id: Kiid) -> Option<Kiid> {
        self.parents.get(&id).copied().filter(|parent| self.generators.contains(parent))
    }

    pub(super) fn visible_layers(&self) -> Lset {
        self.board.enabled_layers.without(self.hidden)
    }

    fn on_contrast_layer(&self, candidate: Candidate<'a>) -> bool {
        self.contrast.is_none_or(|layers| {
            let item = item_id(self.board, candidate);
            layers.seq().any(|layer| item.is_on_layer(self.board, layer))
        })
    }

    pub fn selectable(&self, candidate: Candidate<'a>) -> bool {
        let board = self.board;
        let visible = self.visible_layers();
        if !self.on_contrast_layer(candidate) {
            return false;
        }
        match candidate {
            Candidate::Item(BoardRef::Footprint(footprint)) => footprint_selectable(board, self.contrast.map_or(visible, |layers| visible.and(layers)), footprint),
            Candidate::Item(BoardRef::Group(group)) => self.members(&group.members).any(|member| self.selectable(Candidate::Item(member))),
            _ if self.parent_generator(candidate.uuid()).is_some() => false,
            Candidate::Item(item) => match item {
                BoardRef::Drawing(drawing) => drawing_visible(visible, drawing),
                BoardRef::Track(BoardTrack::Track(track)) => visible.contains(track.layer),
                BoardRef::Track(BoardTrack::Via(via)) => via.board_layer_set(board).and(visible).any(),
                BoardRef::Zone(zone) => zone_visible(board, visible, zone),
                BoardRef::Point(point) => visible.contains(point.layer),
                BoardRef::Footprint(_) | BoardRef::Group(_) | BoardRef::Generator(_) => true,
            },
            Candidate::Field(_, field) => field.text.base.visible && visible.contains(field.text.layer),
            Candidate::Pad(_, pad) => pad_visible(visible, pad),
            Candidate::FpDrawing(_, drawing) => drawing_visible(visible, drawing),
        }
    }

    pub fn passes(&self, candidate: Candidate<'a>, multi_select: bool) -> bool {
        let filter = &self.filter;
        if !filter.locked_items && self.locked(candidate) && (multi_select || !matches!(candidate, Candidate::Pad(..))) {
            return false;
        }
        self.kind_passes(candidate)
    }

    fn kind_passes(&self, candidate: Candidate<'a>) -> bool {
        let filter = &self.filter;
        match candidate {
            Candidate::Item(item) => match item {
                BoardRef::Footprint(_) => filter.footprints,
                BoardRef::Drawing(drawing) => drawing_passes(filter, drawing, false),
                BoardRef::Track(BoardTrack::Track(_)) => filter.tracks,
                BoardRef::Track(BoardTrack::Via(_)) => filter.vias,
                BoardRef::Zone(zone) if zone.is_rule_area => filter.keepouts,
                BoardRef::Zone(_) => filter.zones,
                BoardRef::Point(_) => filter.points,
                BoardRef::Group(_) => filter.other_items,
                BoardRef::Generator(generator) => match self.members(&generator.members).next() {
                    Some(first) => self.kind_passes(Candidate::Item(first)),
                    None => filter.other_items,
                },
            },
            Candidate::Field(..) => filter.text,
            Candidate::Pad(..) => filter.pads,
            Candidate::FpDrawing(_, drawing) => drawing_passes(filter, drawing, true),
        }
    }

    pub(super) fn filter_for_hierarchy(&self, collector: &mut Vec<Candidate<'a>>, multiselect: bool) {
        let candidates: HashSet<Kiid> = if multiselect { collector.iter().map(|candidate| candidate.uuid()).collect() } else { HashSet::new() };
        let mut to_add: Vec<Kiid> = Vec::new();
        collector.retain(|candidate| {
            if !self.in_entered_group(*candidate) {
                return false;
            }
            if let Some(top) = self.top_level_group(candidate.start(), self.entered)
                && top != candidate.uuid()
            {
                if !to_add.contains(&top) {
                    to_add.push(top);
                }
                return false;
            }
            !candidate.footprint().is_some_and(|footprint| candidates.contains(&footprint.uuid))
        });
        for top in to_add {
            if !collector.iter().any(|candidate| candidate.uuid() == top)
                && let Some(item) = self.item(top)
            {
                collector.push(Candidate::Item(item));
            }
        }
    }

    fn hit(&self, candidate: Candidate<'a>, hitter: Hitter<'_>) -> Option<bool> {
        let board = self.board;
        let max_error = board.design.max_error;
        let pad_hit = |footprint: &Footprint, pad: &Pad| match hitter {
            Hitter::Rect(area) => pad_hit_area(pad, area, 0, max_error),
            Hitter::Lasso(poly, contained) => pad_hit_poly(board, pad, poly, contained, &|layer| self.pad_flashes(footprint, pad, layer)),
        };
        let drawing_hit = |footprint: Option<&Footprint>, drawing: &Drawing| match hitter {
            Hitter::Rect(area) => drawing_hit_area(board, footprint, drawing, area, 0),
            Hitter::Lasso(poly, contained) => drawing_hit_poly(board, footprint, drawing, poly, contained),
        };
        match candidate {
            Candidate::Item(item) => match item {
                BoardRef::Footprint(footprint) => match hitter {
                    Hitter::Rect(area) => footprint_hit_area(board, footprint, area, 0),
                    Hitter::Lasso(poly, contained) => footprint_hit_poly(board, footprint, poly, contained, &|pad| pad_hit(footprint, pad)),
                },
                BoardRef::Drawing(drawing) => drawing_hit(None, drawing),
                BoardRef::Track(track) => Some(match hitter {
                    Hitter::Rect(area) => track_hit_area(track, area, 0),
                    Hitter::Lasso(poly, contained) => track_hit_poly(board, track, poly, contained),
                }),
                BoardRef::Zone(zone) => Some(match hitter {
                    Hitter::Rect(area) => zone_hit_area(zone, area, 0),
                    Hitter::Lasso(poly, contained) => zone_hit_poly(zone, poly, contained),
                }),
                BoardRef::Point(point) => Some(match hitter {
                    Hitter::Rect(area) => point_hit_area(point, area, 0),
                    Hitter::Lasso(..) => false,
                }),
                BoardRef::Group(_) => Some(false),
                BoardRef::Generator(generator) => {
                    let contained = hitter.contained();
                    let mut any_items = false;
                    for member in self.members(&generator.members) {
                        any_items = true;
                        let hit = self.hit(Candidate::Item(member), hitter)?;
                        if hit != contained {
                            return Some(hit);
                        }
                    }
                    any_items.then_some(contained)
                }
            },
            Candidate::Field(footprint, field) => Some(match hitter {
                Hitter::Rect(area) => text_hit_area(board, Some(footprint), &field.text, area, 0),
                Hitter::Lasso(poly, contained) => text_hit_poly(board, Some(footprint), &field.text, poly, contained),
            }),
            Candidate::Pad(footprint, pad) => Some(pad_hit(footprint, pad)),
            Candidate::FpDrawing(footprint, drawing) => drawing_hit(Some(footprint), drawing),
        }
    }

    fn pad_flashes(&self, footprint: &Footprint, pad: &Pad, layer: PcbLayerId) -> bool {
        let Some(connectivity) = self.connectivity else { return true };
        let board = self.board;
        let index = board.footprints.iter().position(|item| std::ptr::eq(&**item, footprint)).expect("a footprint of the board");
        let pad = footprint.pads.iter().position(|item| std::ptr::eq(item, pad)).expect("a pad of the footprint");
        connectivity.flash_layer(board, ItemRef::Pad { footprint: index as u32, pad: pad as u32 }, layer)
    }

    pub(super) fn group_bbox(&self, members: &'a [Kiid]) -> Option<Box2I> {
        group_bbox(self.board, &|id| self.item(id), members)
    }

    fn position(&self, candidate: Candidate<'a>) -> Option<V2> {
        match candidate {
            Candidate::Item(BoardRef::Group(group)) => self.group_bbox(&group.members).map(|bbox| bbox.centre()),
            Candidate::Item(item) => pcb_item::position(item),
            Candidate::Field(_, field) => Some(field.text.base.pos),
            Candidate::Pad(_, pad) => Some(pad.pos),
            Candidate::FpDrawing(_, drawing) => pcb_item::position(BoardRef::Drawing(drawing)),
        }
    }
}

pub(super) fn group_bbox<'a>(board: &'a Board, lookup: &dyn Fn(Kiid) -> Option<BoardRef<'a>>, members: &[Kiid]) -> Option<Box2I> {
    let mut bbox = Box2I::default();
    for member in members.iter().filter_map(|id| lookup(*id)) {
        bbox.merge(&item_bbox(board, lookup, member)?);
    }
    bbox.inflate_by(mm_to_iu(0.25));
    Some(bbox)
}

pub(super) fn item_bbox<'a>(board: &'a Board, lookup: &dyn Fn(Kiid) -> Option<BoardRef<'a>>, item: BoardRef<'a>) -> Option<Box2I> {
    match item {
        BoardRef::Footprint(footprint) => footprint_bbox(board, footprint, true),
        BoardRef::Drawing(drawing) => drawing_bbox(board, None, drawing),
        BoardRef::Track(track) => Some(track_bbox(board, track)),
        BoardRef::Zone(zone) => Some(zone_bbox(zone)),
        BoardRef::Point(point) => Some(point_bbox(point)),
        BoardRef::Group(group) => group_bbox(board, lookup, &group.members),
        BoardRef::Generator(generator) => group_bbox(board, lookup, &generator.members),
    }
}

fn item_flag_locked(item: BoardRef) -> bool {
    match item {
        BoardRef::Footprint(footprint) => footprint.locked,
        BoardRef::Drawing(drawing) => drawing_flag_locked(drawing),
        BoardRef::Track(BoardTrack::Track(track)) => track.locked,
        BoardRef::Track(BoardTrack::Via(via)) => via.locked,
        BoardRef::Zone(zone) => zone.locked,
        BoardRef::Point(_) => false,
        BoardRef::Group(group) => group.locked,
        BoardRef::Generator(generator) => generator.locked,
    }
}

fn drawing_flag_locked(drawing: &Drawing) -> bool {
    match drawing {
        Drawing::Shape(shape) => shape.locked,
        Drawing::Text(text) => text.locked,
        Drawing::Dimension(dimension) => dimension.text.locked,
        Drawing::Target(_) => false,
        Drawing::TextBox(text_box) => text_box.locked,
        Drawing::ReferenceImage(image) => image.locked,
        Drawing::Table(table) => table.locked,
        Drawing::Barcode(barcode) => barcode.locked,
    }
}

fn drawing_passes(filter: &SelectionFilter, drawing: &Drawing, in_footprint: bool) -> bool {
    match drawing {
        Drawing::Shape(_) | Drawing::Target(_) => filter.graphics,
        Drawing::ReferenceImage(_) => filter.graphics && !in_footprint,
        Drawing::Text(_) | Drawing::TextBox(_) | Drawing::Table(_) => filter.text,
        Drawing::Dimension(_) => filter.dimensions,
        Drawing::Barcode(_) => filter.other_items,
    }
}

fn drawing_visible(visible: Lset, drawing: &Drawing) -> bool {
    match drawing {
        Drawing::Target(_) => true,
        _ => visible.contains(drawing.layer()),
    }
}

fn zone_visible(board: &Board, visible: Lset, zone: &Zone) -> bool {
    !(zone.teardrop_type != TeardropType::None && !board.legacy_teardrops) && zone.layers.and(visible).any()
}

fn pad_visible(visible: Lset, pad: &Pad) -> bool {
    matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth) || pad.padstack.layer_set.and(visible).any()
}

fn footprint_selectable(board: &Board, visible: Lset, footprint: &Footprint) -> bool {
    if footprint.drawings.is_empty() && footprint.pads.is_empty() && footprint.zones.is_empty() && footprint.points.is_empty() {
        return true;
    }
    footprint.drawings.iter().any(|drawing| drawing_visible(visible, drawing))
        || footprint.pads.iter().any(|pad| pad_visible(visible, pad))
        || footprint.zones.iter().any(|zone| zone_visible(board, visible, zone))
        || footprint.points.iter().any(|point| visible.contains(point.layer))
}

pub(super) fn item_id(board: &Board, candidate: Candidate) -> ItemId {
    let index = |found: Option<usize>| found.expect("a candidate is an item of the board") as u32;
    let footprint_index = |footprint: &Footprint| index(board.footprints.iter().position(|item| std::ptr::eq(&**item, footprint)));
    match candidate {
        Candidate::Field(footprint, field) => {
            ItemId::Field { footprint: footprint_index(footprint), field: index(footprint.fields.iter().position(|item| std::ptr::eq(item, field))) }
        }
        Candidate::Pad(footprint, pad) => {
            ItemId::Pad { footprint: footprint_index(footprint), pad: index(footprint.pads.iter().position(|item| std::ptr::eq(item, pad))) }
        }
        Candidate::FpDrawing(footprint, drawing) => ItemId::FpDrawing {
            footprint: footprint_index(footprint),
            drawing: index(footprint.drawings.iter().position(|item| std::ptr::eq(item, drawing))),
        },
        Candidate::Item(item) => match item {
            BoardRef::Footprint(footprint) => ItemId::Footprint(footprint_index(footprint)),
            BoardRef::Drawing(drawing) => ItemId::Drawing(index(board.drawings.iter().position(|item| std::ptr::eq(item, drawing)))),
            BoardRef::Track(track) => ItemId::Track(index(board.tracks.iter().position(|item| std::ptr::eq(item, track)))),
            BoardRef::Zone(zone) => ItemId::Zone(index(board.zones.iter().position(|item| std::ptr::eq(&**item, zone)))),
            BoardRef::Point(point) => ItemId::Point(index(board.points.iter().position(|item| std::ptr::eq(item, point)))),
            BoardRef::Group(group) => ItemId::Group(index(board.groups.iter().position(|item| std::ptr::eq(item, group)))),
            BoardRef::Generator(generator) => ItemId::Generator(index(board.generators.iter().position(|item| std::ptr::eq(item, generator)))),
        },
    }
}

fn ids_json(ids: impl IntoIterator<Item = Kiid>) -> Json {
    json!(ids.into_iter().collect::<Vec<Kiid>>())
}

fn to_i32(value: i64) -> Result<i32, CommandError> {
    i32::try_from(value).map_err(|_| CommandError::argument("box", format!("{value} is outside the board's coordinate range")))
}

#[derive(Debug, Clone, Copy)]
pub enum Hitter<'p> {
    Rect(Area),
    Lasso(&'p ShapeLineChain, bool),
}

impl<'p> Hitter<'p> {
    pub fn on_board(self, board: &'p Board, connectivity: Option<&'p ConnectivityData>) -> impl Fn(ItemId) -> Option<bool> + 'p {
        let scope = Scope::of_board(board, connectivity, SelectionFilter::ALL, None).expect("no entered group needs resolving");
        move |item| {
            if let ItemId::FpZone { footprint, zone } = item {
                let zone = board.footprints.get(footprint as usize)?.zones.get(zone as usize)?;
                return Some(match self {
                    Hitter::Rect(area) => zone_hit_area(zone, area, 0),
                    Hitter::Lasso(poly, contained) => zone_hit_poly(zone, poly, contained),
                });
            }
            scope.hit(super::pcb_select_point::candidate_of(board, item)?, self)
        }
    }

    fn contained(self) -> bool {
        match self {
            Hitter::Rect(area) => area.contained,
            Hitter::Lasso(_, contained) => contained,
        }
    }

    fn contains_box(self, bbox: &Box2I) -> bool {
        match self {
            Hitter::Rect(area) => area.rect.contains_box(bbox),
            Hitter::Lasso(poly, _) => box_hit_test_poly(poly, bbox, true),
        }
    }
}

fn select_multiple(scope: &Scope, hitter: Hitter) -> (Json, Json) {
    let contained = hitter.contained();
    let mut collector = Vec::new();
    let mut pads = Vec::new();
    let mut group_items = HashSet::new();
    let mut untested = Vec::new();
    for group in &scope.board.groups {
        if scope.entered == Some(group.uuid) {
            continue;
        }
        let members: Vec<BoardRef> = scope.members(&group.members).collect();
        if contained && !members.is_empty() {
            match scope.group_bbox(&group.members) {
                Some(bbox) if hitter.contains_box(&bbox) => {
                    for &member in &members {
                        if scope.selectable(Candidate::Item(member)) {
                            collector.push(Candidate::Item(members[0]));
                        }
                    }
                }
                Some(_) => {}
                None => untested.push(group.uuid),
            }
        }
        group_items.extend(group.members.iter().copied());
    }
    for candidate in scope.candidates() {
        if !scope.selectable(candidate) || (contained && group_items.contains(&candidate.uuid())) {
            continue;
        }
        match scope.hit(candidate, hitter) {
            Some(true) if matches!(candidate, Candidate::Pad(..)) => pads.push(candidate),
            Some(true) => collector.push(candidate),
            Some(false) => {}
            None => untested.push(candidate.uuid()),
        }
    }
    collector.retain(|candidate| scope.passes(*candidate, true));
    scope.filter_for_hierarchy(&mut collector, true);
    if collector.is_empty() {
        collector = pads;
        collector.retain(|candidate| scope.passes(*candidate, true));
        scope.filter_for_hierarchy(&mut collector, true);
    }
    let mut keyed: Vec<(Option<V2>, Candidate)> = collector.into_iter().map(|candidate| (scope.position(candidate), candidate)).collect();
    keyed.sort_by(|(a, _), (b, _)| match (a, b) {
        (Some(a), Some(b)) => (a.y, a.x).cmp(&(b.y, b.x)),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    let mut selection = Selection::default();
    for (_, candidate) in keyed {
        selection.select(scope, candidate);
    }
    (ids_json(selection.ids), ids_json(untested))
}

fn select_box(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::new(engine, args, args.opt_id("entered_group"))?;
    let [x1, y1, x2, y2] = args.opt_box("box").expect("box is required");
    let rect = Box2I::by_corners(V2::new(to_i32(x1)?, to_i32(y1)?), V2::new(to_i32(x2)?, to_i32(y2)?));
    let contained = args.text("mode") == "window";
    let (ids, untested) = select_multiple(&scope, Hitter::Rect(Area { rect, contained }));
    Ok(json!({ "ids": ids, "untested": untested }))
}

fn select_lasso(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::new(engine, args, args.opt_id("entered_group"))?;
    let mut poly = ShapeLineChain::new();
    poly.set_closed(true);
    for &[x, y] in args.points("points") {
        poly.append(V2::new(to_i32(x)?, to_i32(y)?), false);
    }
    let contained = poly.area(false) > 0.0;
    let (ids, untested) = select_multiple(&scope, Hitter::Lasso(&poly, contained));
    Ok(json!({ "ids": ids, "mode": if contained { "inside" } else { "touching" }, "untested": untested }))
}

fn select_net(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::new(engine, args, None)?;
    let net = super::pcb_net_query::net_code(scope.board, args.text("net"))?;
    let mut selection = Selection::default();
    for item in scope.connectivity().net_items(net, &[PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_SHAPE_T]) {
        let candidate = scope.connected(item);
        if scope.passes(candidate, true) {
            selection.select(&scope, candidate);
        }
    }
    Ok(json!({ "ids": ids_json(selection.ids) }))
}

fn sheet_path(footprint: &Footprint) -> &str {
    match footprint.path.rfind('/') {
        Some(0) | None => "/",
        Some(end) => &footprint.path[..end],
    }
}

fn select_sheet(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::new(engine, args, None)?;
    let board = scope.board;
    let sheet = match (args.opt_text("sheet"), args.opt_id("footprint")) {
        (Some(sheet), None) => sheet.to_string(),
        (None, Some(id)) => {
            let footprint = board
                .footprints
                .iter()
                .find(|footprint| footprint.uuid == id)
                .ok_or_else(|| CommandError::argument("footprint", format!("{id} is not a footprint of the board")))?;
            if footprint.path.is_empty() {
                return Ok(json!({ "ids": [] }));
            }
            sheet_path(footprint).to_string()
        }
        _ => return Err(CommandError::bad_argument("sheet", "name either sheet or footprint")),
    };
    let footprints: Vec<usize> = (0..board.footprints.len()).filter(|&index| sheet_path(&board.footprints[index]) == sheet).collect();
    let mut selection = Selection::default();
    for &index in &footprints {
        selection.select(&scope, Candidate::Item(BoardRef::Footprint(&board.footprints[index])));
    }
    select_connections(&scope, &mut selection, &footprints)?;
    Ok(json!({ "ids": ids_json(selection.ids) }))
}

fn select_connections(scope: &Scope, selection: &mut Selection, footprints: &[usize]) -> Result<(), CommandError> {
    let board = scope.board;
    let mut pads: Vec<ItemRef> = Vec::new();
    for &index in footprints {
        pads.extend((0..board.footprints[index].pads.len()).map(|pad| ItemRef::Pad { footprint: index as u32, pad: pad as u32 }));
    }
    select_pad_connections(scope, selection, pads)
}

pub(super) fn select_pad_connections(scope: &Scope, selection: &mut Selection, mut pads: Vec<ItemRef>) -> Result<(), CommandError> {
    let board = scope.board;
    let mut nets: BTreeMap<_, Vec<ItemRef>> = pads.iter().map(|&pad| (board.item_net(pad), Vec::new())).collect();
    pads.sort();
    select_all_connected_tracks(scope, selection, &pads, StopCondition::StopAtPad)?;
    let list = &scope.connectivity().algo.list;
    for &id in &list.order {
        if nets.is_empty() {
            break;
        }
        let item = &list.items[id];
        if !item.valid() {
            continue;
        }
        match item.kicad_type {
            PCB_PAD_T if pads.binary_search(&item.parent).is_err() => {
                nets.remove(&item.net());
            }
            PCB_TRACE_T | PCB_ARC_T | PCB_VIA_T | PCB_SHAPE_T => {
                if let Some(items) = nets.get_mut(&item.net()) {
                    items.push(item.parent);
                }
            }
            _ => {}
        }
    }
    let mut seen = HashSet::new();
    for mut items in nets.into_values() {
        items.sort_unstable();
        for item in items {
            if seen.insert(item) {
                selection.select(scope, scope.connected(item));
            }
        }
    }
    Ok(())
}

pub(super) fn board_refs(board: &Board) -> impl Iterator<Item = BoardRef<'_>> {
    let footprints = board.footprints.iter().map(|footprint| BoardRef::Footprint(footprint));
    let drawings = board.drawings.iter().map(BoardRef::Drawing);
    let tracks = board.tracks.iter().map(BoardRef::Track);
    let zones = board.zones.iter().map(|zone| BoardRef::Zone(zone));
    let points = board.points.iter().map(BoardRef::Point);
    let groups = board.groups.iter().map(BoardRef::Group);
    let generators = board.generators.iter().map(BoardRef::Generator);
    footprints.chain(drawings).chain(tracks).chain(zones).chain(points).chain(groups).chain(generators)
}
