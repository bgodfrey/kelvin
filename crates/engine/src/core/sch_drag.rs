// Port of KiCad 10.0.8 eeschema/tools/sch_move_tool.cpp (the DRAG mode of doMoveSelection for one cursor motion by
// the whole offset: initializeMoveOperation, setupItemsForDrag, getConnectedDragItems, getConnectedItems,
// setupItemsForMove, recordRedundantJunctions, migrateHiddenJunctions, finalizeMoveOperation, trimDanglingLines),
// the CanConnect methods of eeschema/sch_*.h, and SCH_LINE::UpdateDanglingState (eeschema/sch_line.cpp) for the
// wires that the drag adds.

mod align;
mod frame;
mod motion;
mod net_collision;
#[cfg(test)]
mod net_collision_tests;
mod split;
#[cfg(test)]
mod tests;

pub(super) use align::ITEM_ALIGN_TO_GRID;
pub use frame::{DragFrame, DragMarkers, DragSession};
pub(super) use net_collision::DRAG_NET_COLLISION;
pub(super) use split::{WIRE_BREAK, WIRE_SLICE};

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{junction_radius, sheet_pin_bbox};
use crate::sch::common::{Color, LineStyle, Stroke};
use crate::sch::connectivity::connection::is_bus_label;
use crate::sch::items::{Junction, Line, LineLayer};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::wires;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_edit::{self, Target, Work};
use super::{CommandError, sch_create, sch_wire};

pub(super) const ITEM_DRAG: CommandDef = CommandDef {
    name: "item.drag",
    effects: &[],
    title: "Drag items",
    description: "Drags schematic items by an offset in nanometres, as KiCad's drag does in its default 90-degree line \
                  mode for one cursor motion: a wire that ends on a dragged item follows it and keeps its angle with \
                  new bends, a pin or a label without a wire end gets a new wire to its old place, a label on a dragged \
                  wire stays on it, and a sheet pin on a dragged wire slides along its sheet's edge. Then the cleanup \
                  of a move: junctions where the items left, overlapping wires trimmed, junctions where needed, and \
                  new wires that connect nothing removed. A named wire moves both ends. The offset is a multiple of \
                  100 nm.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The items to drag; also sheet pins, which slide along their sheet's edge.").required(),
        ArgDef::new("dx", ArgKind::Integer, "The offset to the right, in nanometres.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "The offset down, in nanometres.").default("0"),
        ArgDef::new("end_only", ArgKind::Ids, "Uuids of wires in ids of which only the end point moves; their start points stay. Omitted: each selected wire moves both ends."),
    ],
    kicad_actions: &["eeschema.InteractiveMove.drag"],
    run: item_drag,
};

const SELECTED: u32 = 1;
const STARTPOINT: u32 = 1 << 1;
const ENDPOINT: u32 = 1 << 2;
const SELECTED_BY_DRAG: u32 = 1 << 3;
const IS_NEW: u32 = 1 << 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Drag,
    Break,
    Slice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Item(usize),
    Pin(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Wire,
    Bus,
    Notes,
    Junction,
    NoConnect,
    Symbol,
    Sheet,
    SheetPin,
    Label,
    BusEntry,
    Group,
    Other,
}

struct LabelInfo {
    attached_line: usize,
    original_label_pos: V2,
    original_line_start: V2,
    original_line_end: V2,
    track_moving_end: bool,
}

struct HiddenJunction {
    junction: usize,
    line: usize,
    at_line_start: bool,
}

struct Drag<'a> {
    mode: Mode,
    work: Work<'a>,
    design: &'a Design,
    lib_symbols: &'a BTreeMap<String, LibSymbol>,
    items: Vec<SchItem>,
    removed: Vec<bool>,
    original: usize,
    flags: BTreeMap<Node, u32>,
    ancestor_selected: Vec<bool>,
    user_selection: Vec<Node>,
    selection: Vec<Node>,
    stored_angle: BTreeMap<usize, EdaAngle>,
    stored_pos: BTreeMap<Node, V2>,
    pin_drag_arc: BTreeMap<Node, i64>,
    line_connection_cache: BTreeMap<usize, Vec<Node>>,
    new_drag_lines: Vec<usize>,
    changed_drag_lines: Vec<usize>,
    special_case_labels: BTreeMap<usize, LabelInfo>,
    special_case_sheet_pins: BTreeMap<Node, (usize, bool)>,
    hidden_junctions: Vec<HiddenJunction>,
    prior_dangling: BTreeMap<usize, (bool, bool)>,
    unmoved: Option<(&'a [SchItem], &'a [Box2I])>,
}

fn item_drag(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, targets) = sch_edit::selection(commit, args.ids("ids"))?;
    let delta = commit.design().offset(doc, args.int("dx"), args.int("dy"))?;
    let mut drag = Drag::new(commit.design(), doc, &targets, Mode::Drag);
    drag.select_only_end_points(args.opt_ids("end_only").unwrap_or_default());
    let result = drag.run(doc, delta);
    result.apply(commit, doc)
}

pub(super) fn drag_end_points(commit: &mut Commit, ids: &[Kiid], dx: i64, dy: i64) -> Result<(), CommandError> {
    let (doc, targets) = sch_edit::selection(commit, ids)?;
    let delta = commit.design().offset(doc, dx, dy)?;
    let mut drag = Drag::new(commit.design(), doc, &targets, Mode::Drag);
    drag.select_only_end_points(ids);
    let result = drag.run(doc, delta);
    result.apply(commit, doc)
}

fn new_line(layer: LineLayer, start: V2, end: V2) -> Line {
    Line { endings: Default::default(), layer, start, end, stroke: Stroke::new(0, LineStyle::Default), uuid: Kiid::random() }
}

fn mid_point(line: &Line) -> V2 {
    let half = |a: i32, b: i32| crate::geom::util::ki_round((f64::from(a) + f64::from(b)) / 2.0);
    V2::new(half(line.start.x, line.end.x), half(line.start.y, line.end.y))
}

fn line_angle(line: &Line) -> EdaAngle {
    EdaAngle::from_vector(line.end - line.start)
}

fn sheet_border_arc(sheet: &Sheet, side: crate::sch::sheet::SheetSide, position: V2) -> i64 {
    use crate::sch::sheet::SheetSide;
    let (left, top) = (i64::from(sheet.position.x), i64::from(sheet.position.y));
    let (w, h) = (i64::from(sheet.size.x), i64::from(sheet.size.y));
    let (right, bottom) = (left + w, top + h);
    let (x, y) = (i64::from(position.x), i64::from(position.y));
    match side {
        SheetSide::Top => x - left,
        SheetSide::Right => w + (y - top),
        SheetSide::Bottom => w + h + (right - x),
        SheetSide::Left => 2 * w + h + (bottom - y),
    }
}

impl<'a> Drag<'a> {
    fn prepare(&mut self, delta: V2) -> Vec<V2> {
        self.setup_items_for_drag();
        let internal_points = self.setup_items_for_move();
        self.record_redundant_junctions();
        self.store_positions();
        self.perform_item_move(delta);
        internal_points
    }

    fn run(mut self, doc: DocId, delta: V2) -> DragResult {
        let internal_points = self.prepare(delta);
        let mut result = self.result(doc);
        result.internal_points = internal_points;
        result
    }

    fn new(design: &'a Design, doc: DocId, targets: &[Target], mode: Mode) -> Drag<'a> {
        let screen = design.screen(doc);
        let items = screen.items.clone();
        let index_of = |id: Kiid| items.iter().position(|item| item.uuid() == id).expect("a selected item is on the screen");
        let mut selection = Vec::new();
        for &target in targets {
            match target {
                Target::Item(id) => selection.push(Node::Item(index_of(id))),
                Target::SheetPin { sheet, pin } => {
                    let index = index_of(sheet);
                    let SchItem::Sheet(found) = &items[index] else { unreachable!("a sheet pin belongs to a sheet") };
                    let pin = found.pins.iter().position(|p| p.uuid == pin).expect("the pin is on its sheet");
                    selection.push(Node::Pin(index, pin));
                }
            }
        }
        let selected_ids: BTreeSet<Kiid> = targets
            .iter()
            .filter_map(|target| match target {
                Target::Item(id) => Some(*id),
                Target::SheetPin { .. } => None,
            })
            .collect();
        let ancestor_selected = items
            .iter()
            .map(|item| {
                let mut id = item.uuid();
                while let Some(group) = design.parent_group(doc, id) {
                    if selected_ids.contains(&group) {
                        return true;
                    }
                    id = group;
                }
                false
            })
            .collect();
        let count = items.len();
        let mut drag = Drag {
            mode,
            work: Work::new(design, doc),
            design,
            lib_symbols: &screen.lib_symbols,
            items,
            removed: vec![false; count],
            original: count,
            flags: BTreeMap::new(),
            ancestor_selected,
            user_selection: selection.clone(),
            selection: Vec::new(),
            stored_angle: BTreeMap::new(),
            stored_pos: BTreeMap::new(),
            pin_drag_arc: BTreeMap::new(),
            line_connection_cache: BTreeMap::new(),
            new_drag_lines: Vec::new(),
            changed_drag_lines: Vec::new(),
            special_case_labels: BTreeMap::new(),
            special_case_sheet_pins: BTreeMap::new(),
            hidden_junctions: Vec::new(),
            prior_dangling: BTreeMap::new(),
            unmoved: None,
        };
        for node in selection {
            drag.add_to_selection(node);
            if let Node::Item(index) = node
                && matches!(drag.items[index], SchItem::Line(_))
            {
                drag.set_flags(node, STARTPOINT | ENDPOINT);
            }
        }
        drag
    }

    fn select_only_end_points(&mut self, ids: &[Kiid]) {
        for index in 0..self.items.len() {
            if matches!(self.items[index], SchItem::Line(_)) && ids.contains(&self.items[index].uuid()) {
                self.flags.entry(Node::Item(index)).and_modify(|flags| *flags &= !STARTPOINT);
            }
        }
    }

    fn flags_of(&self, node: Node) -> u32 {
        self.flags.get(&node).copied().unwrap_or(0)
    }

    fn has(&self, node: Node, flag: u32) -> bool {
        self.flags_of(node) & flag == flag
    }

    fn set_flags(&mut self, node: Node, flag: u32) {
        *self.flags.entry(node).or_insert(0) |= flag;
    }

    fn is_selected(&self, node: Node) -> bool {
        self.has(node, SELECTED)
    }

    fn add_to_selection(&mut self, node: Node) {
        if !self.selection.contains(&node) {
            self.selection.push(node);
        }
        self.set_flags(node, SELECTED);
        if let Node::Item(index) = node
            && let SchItem::Sheet(sheet) = &self.items[index]
        {
            for pin in 0..sheet.pins.len() {
                self.set_flags(Node::Pin(index, pin), SELECTED);
            }
        }
    }

    fn line(&self, index: usize) -> &Line {
        match &self.items[index] {
            SchItem::Line(line) => line,
            _ => unreachable!("the node is a line"),
        }
    }

    fn line_mut(&mut self, index: usize) -> &mut Line {
        match &mut self.items[index] {
            SchItem::Line(line) => line,
            _ => unreachable!("the node is a line"),
        }
    }

    fn sheet(&self, index: usize) -> &Sheet {
        match &self.items[index] {
            SchItem::Sheet(sheet) => sheet,
            _ => unreachable!("the node is a sheet"),
        }
    }

    fn kind(&self, node: Node) -> Kind {
        let Node::Item(index) = node else { return Kind::SheetPin };
        match &self.items[index] {
            SchItem::Line(line) => match line.layer {
                LineLayer::Wire => Kind::Wire,
                LineLayer::Bus => Kind::Bus,
                LineLayer::Notes => Kind::Notes,
            },
            SchItem::Junction(_) => Kind::Junction,
            SchItem::NoConnect(_) => Kind::NoConnect,
            SchItem::Symbol(_) => Kind::Symbol,
            SchItem::Sheet(_) => Kind::Sheet,
            SchItem::Label(_) => Kind::Label,
            SchItem::BusEntry(_) => Kind::BusEntry,
            SchItem::Group(_) => Kind::Group,
            _ => Kind::Other,
        }
    }

    fn is_line(&self, node: Node) -> bool {
        matches!(self.kind(node), Kind::Wire | Kind::Bus | Kind::Notes)
    }

    fn position(&self, node: Node) -> V2 {
        match node {
            Node::Item(index) => super::sch_item::position(&self.items[index]).unwrap_or(V2::ZERO),
            Node::Pin(sheet, pin) => self.sheet(sheet).pins[pin].text.pos,
        }
    }

    fn label_text(&self, node: Node) -> Option<&str> {
        match node {
            Node::Item(index) => match &self.items[index] {
                SchItem::Label(label) => Some(&label.text.text),
                _ => None,
            },
            Node::Pin(sheet, pin) => Some(&self.sheet(sheet).pins[pin].text.text),
        }
    }

    fn in_selected_group(&self, node: Node) -> bool {
        match node {
            Node::Item(index) => self.ancestor_selected.get(index).copied().unwrap_or(false),
            Node::Pin(sheet, _) => self.ancestor_selected[sheet],
        }
    }

    fn bbox(&self, node: Node) -> Box2I {
        match node {
            Node::Item(index) => match self.unmoved {
                Some((items, boxes)) if items.get(index) == Some(&self.items[index]) => boxes[index],
                _ => self.work.bbox(&self.items[index]),
            },
            Node::Pin(sheet, pin) => sheet_pin_bbox(&self.sheet(sheet).pins[pin], &self.design.drawing),
        }
    }

    fn overlapping(&self, area: &Box2I) -> Vec<usize> {
        (0..self.items.len()).filter(|&index| !self.removed[index] && self.bbox(Node::Item(index)).intersects(area)).collect()
    }

    fn connection_points(&self, node: Node) -> Vec<V2> {
        match node {
            Node::Item(index) => wires::connection_points(&self.items[index], self.lib_symbols),
            Node::Pin(..) => vec![self.position(node)],
        }
    }

    fn is_connected(&self, node: Node, point: V2) -> bool {
        match node {
            Node::Item(index) => wires::is_connected(&self.items[index], self.lib_symbols, point),
            Node::Pin(..) => self.position(node) == point,
        }
    }

    fn is_bus_junction(&self, index: usize) -> bool {
        let position = self.position(Node::Item(index));
        self.items.iter().enumerate().any(|(other, item)| {
            !self.removed[other] && matches!(item, SchItem::Line(line) if line.layer == LineLayer::Bus && (line.start == position || line.end == position))
        })
    }

    fn can_connect(&self, this: Node, other: Node) -> bool {
        let (a, b) = (self.kind(this), self.kind(other));
        let wire_or_bus = matches!(b, Kind::Wire | Kind::Bus);
        let label = matches!(b, Kind::Label | Kind::SheetPin);
        match a {
            Kind::Wire | Kind::Bus | Kind::Notes => match b {
                Kind::NoConnect | Kind::Symbol => a == Kind::Wire,
                Kind::Junction | Kind::Label | Kind::BusEntry | Kind::Sheet | Kind::SheetPin => a != Kind::Notes,
                _ => a == b,
            },
            Kind::Junction => wire_or_bus || b == Kind::Symbol || b == Kind::Label,
            Kind::NoConnect => b == Kind::Wire || b == Kind::Symbol || b == Kind::Sheet,
            Kind::Symbol => matches!(b, Kind::Wire | Kind::NoConnect | Kind::Junction | Kind::Symbol | Kind::Label),
            Kind::Sheet => wire_or_bus || b == Kind::NoConnect || b == Kind::Symbol,
            Kind::Label | Kind::SheetPin => wire_or_bus || b == Kind::BusEntry || b == Kind::Symbol || label,
            Kind::BusEntry => wire_or_bus,
            Kind::Group | Kind::Other => false,
        }
    }

    fn push_item(&mut self, item: SchItem, flags: u32) -> usize {
        self.items.push(item);
        self.removed.push(false);
        let index = self.items.len() - 1;
        self.set_flags(Node::Item(index), flags);
        index
    }

    fn make_new_wire(&mut self, fixed: Node, selected: Node, start: V2, end: V2) -> usize {
        let bus_label = [fixed, selected].iter().any(|&node| self.label_text(node).is_some_and(is_bus_label));
        let fixed_bus = match fixed {
            Node::Item(index) => match self.kind(fixed) {
                Kind::Bus => true,
                Kind::Junction => self.is_bus_junction(index),
                _ => false,
            },
            Node::Pin(..) => false,
        };
        let layer = if fixed_bus || self.kind(selected) == Kind::Bus || bus_label { LineLayer::Bus } else { LineLayer::Wire };
        self.push_item(SchItem::Line(new_line(layer, start, end)), IS_NEW)
    }

    fn make_new_junction(&mut self, point: V2) {
        let junction = Junction { position: point, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() };
        self.push_item(SchItem::Junction(junction), IS_NEW);
    }

    fn setup_items_for_drag(&mut self) {
        if self.mode == Mode::Slice {
            return;
        }
        let mut connected: Vec<Node> = Vec::new();
        let mut stage_two = Vec::new();
        for node in self.selection.clone() {
            let points = match self.kind(node) {
                Kind::Label => {
                    stage_two.push(node);
                    continue;
                }
                Kind::Wire | Kind::Bus | Kind::Notes => {
                    let Node::Item(index) = node else { unreachable!("a line is an item") };
                    let line = self.line(index);
                    let mut points = Vec::new();
                    if self.has(node, STARTPOINT) {
                        points.push(line.start);
                    }
                    if self.has(node, ENDPOINT) {
                        points.push(line.end);
                    }
                    points
                }
                _ => self.connection_points(node),
            };
            for point in points {
                self.get_connected_drag_items(node, point, &mut connected);
            }
        }
        for node in stage_two {
            for point in self.connection_points(node) {
                self.get_connected_drag_items(node, point, &mut connected);
            }
        }
        for node in connected {
            self.add_to_selection(node);
        }
        for node in self.selection.clone() {
            let Node::Item(index) = node else { continue };
            if !self.is_line(node) {
                continue;
            }
            let line = self.line(index).clone();
            if line.start != line.end {
                self.stored_angle.insert(index, line_angle(&line));
            }
            for point in [line.start, line.end] {
                let found = self.get_connected_items(index, point);
                self.line_connection_cache.entry(index).or_default().extend(found);
            }
        }
    }

    fn get_connected_drag_items(&mut self, selected: Node, point: V2, list: &mut Vec<Node>) {
        let mut candidates: BTreeSet<usize> = self.overlapping(&self.bbox(selected)).into_iter().collect();
        if self.kind(selected) == Kind::Label || self.kind(selected) == Kind::SheetPin {
            let mut area = Box2I::from_size(point, V2::ZERO);
            area.inflate_by(1);
            candidates.extend(self.overlapping(&area));
        }
        let mut connectable: Vec<Node> = Vec::new();
        for index in candidates {
            let node = Node::Item(index);
            if self.kind(node) == Kind::Sheet {
                if self.in_selected_group(node) {
                    continue;
                }
                for pin in 0..self.sheet(index).pins.len() {
                    let pin_node = Node::Pin(index, pin);
                    if !self.is_selected(pin_node) && self.position(pin_node) == point && self.can_connect(pin_node, selected) {
                        connectable.push(pin_node);
                    }
                }
                continue;
            }
            if node == selected
                || (!self.is_line(node) && (self.is_selected(node) || self.in_selected_group(node)))
                || !self.can_connect(node, selected)
            {
                continue;
            }
            connectable.push(node);
        }
        let point_has_unselected_junction = connectable
            .iter()
            .any(|&node| self.kind(node) == Kind::Junction && self.is_connected(node, point) && !self.is_selected(node));
        let mut new_wire: Option<usize> = None;
        for test in connectable {
            match self.kind(test) {
                Kind::Wire | Kind::Bus | Kind::Notes => {
                    if point_has_unselected_junction {
                        continue;
                    }
                    let Node::Item(index) = test else { unreachable!("a line is an item") };
                    let in_group = self.in_selected_group(test);
                    let line = self.line(index).clone();
                    let end_flag = if line.start == point {
                        Some(STARTPOINT)
                    } else if line.end == point {
                        Some(ENDPOINT)
                    } else {
                        None
                    };
                    match end_flag {
                        Some(flag) => {
                            if !in_group {
                                self.set_flags(test, flag);
                            }
                            if self.has(test, SELECTED) || self.has(test, SELECTED_BY_DRAG) || in_group {
                                continue;
                            }
                            self.set_flags(test, SELECTED_BY_DRAG);
                            list.push(test);
                        }
                        None => {
                            let takes_any_point = matches!(self.kind(selected), Kind::BusEntry | Kind::Label);
                            if takes_any_point
                                && wires::line_hit_test(&line, point, 1)
                                && !self.has(test, SELECTED)
                                && !self.has(test, SELECTED_BY_DRAG)
                            {
                                let wire = self.make_new_wire(test, selected, point, point);
                                new_wire = Some(wire);
                                self.set_flags(Node::Item(wire), SELECTED_BY_DRAG | STARTPOINT);
                                self.stored_angle.insert(wire, (line_angle(&line) + EdaAngle::degrees(90.0)).normalized());
                                list.push(Node::Item(wire));
                                if point != line.start && point != line.end {
                                    let old_end = line.end;
                                    self.line_mut(index).end = point;
                                    self.make_new_wire(test, test, point, old_end);
                                    self.make_new_junction(point);
                                } else {
                                    self.line_connection_cache.insert(wire, vec![test]);
                                    self.line_connection_cache.insert(index, vec![Node::Item(wire)]);
                                }
                            }
                            continue;
                        }
                    }
                    let line = self.line(index).clone();
                    for item in self.overlapping(&self.bbox(test)) {
                        let label = Node::Item(item);
                        if self.kind(label) != Kind::Label || self.is_selected(label) || self.has(label, SELECTED_BY_DRAG) {
                            continue;
                        }
                        let position = self.position(label);
                        if self.can_connect(label, test) && wires::line_hit_test(&line, position, 1) {
                            self.set_flags(label, SELECTED_BY_DRAG);
                            list.push(label);
                            self.special_case_labels.insert(item, self.label_info(index, position));
                        }
                    }
                }
                Kind::Symbol | Kind::Junction => {
                    if self.is_connected(test, point) && new_wire.is_none() {
                        let wire = self.make_new_wire(test, selected, point, point);
                        new_wire = Some(wire);
                        self.set_flags(Node::Item(wire), SELECTED_BY_DRAG | STARTPOINT);
                        list.push(Node::Item(wire));
                    }
                }
                Kind::NoConnect => {
                    if !self.has(test, SELECTED_BY_DRAG) && self.is_connected(test, point) {
                        list.push(test);
                        self.set_flags(test, SELECTED_BY_DRAG);
                    }
                }
                Kind::Label | Kind::SheetPin => {
                    if self.has(test, SELECTED_BY_DRAG) {
                        continue;
                    }
                    if self.is_line(selected) && self.can_connect(test, selected) {
                        let Node::Item(line_index) = selected else { unreachable!("a line is an item") };
                        let line = self.line(line_index).clone();
                        let one_end_fixed = !self.has(selected, STARTPOINT) || !self.has(selected, ENDPOINT);
                        let position = self.position(test);
                        if wires::line_hit_test(&line, position, 1) {
                            if (!self.has(selected, STARTPOINT) && position == line.start) || (!self.has(selected, ENDPOINT) && position == line.end) {
                                continue;
                            }
                            self.set_flags(test, SELECTED_BY_DRAG);
                            list.push(test);
                            if one_end_fixed && let Node::Item(label) = test {
                                self.special_case_labels.insert(label, self.label_info(line_index, position));
                            }
                        }
                    } else if self.is_connected(test, point) && new_wire.is_none() {
                        let wire = self.make_new_wire(test, selected, point, point);
                        new_wire = Some(wire);
                        self.set_flags(Node::Item(wire), SELECTED_BY_DRAG | STARTPOINT);
                        list.push(Node::Item(wire));
                    }
                }
                Kind::BusEntry => {
                    if self.has(test, SELECTED_BY_DRAG) || !(self.is_line(selected) && self.can_connect(test, selected)) {
                        continue;
                    }
                    let Node::Item(line_index) = selected else { unreachable!("a line is an item") };
                    let line = self.line(line_index).clone();
                    if (!self.has(selected, STARTPOINT) && self.is_connected(test, line.start))
                        || (!self.has(selected, ENDPOINT) && self.is_connected(test, line.end))
                    {
                        continue;
                    }
                    let ends = self.connection_points(test);
                    for &end in &ends {
                        if wires::line_hit_test(&line, end, 1) {
                            self.set_flags(test, SELECTED_BY_DRAG);
                            list.push(test);
                            let other_end = if ends[0] == end { ends[1] } else { ends[0] };
                            self.get_connected_drag_items(test, other_end, list);
                            break;
                        }
                    }
                }
                Kind::Sheet | Kind::Group | Kind::Other => {}
            }
        }
    }

    fn label_info(&self, line: usize, label_position: V2) -> LabelInfo {
        let attached = self.line(line);
        LabelInfo {
            attached_line: line,
            original_label_pos: label_position,
            original_line_start: attached.start,
            original_line_end: attached.end,
            track_moving_end: false,
        }
    }

    fn get_connected_items(&mut self, original: usize, point: V2) -> Vec<Node> {
        let original_node = Node::Item(original);
        let overlapping = self.overlapping(&self.bbox(original_node));
        let mut found_junction = None;
        let mut found_symbol = None;
        for &index in &overlapping {
            if index != original && self.is_connected(Node::Item(index), point) {
                match self.kind(Node::Item(index)) {
                    Kind::Junction => found_junction = Some(index),
                    Kind::Symbol => found_symbol = Some(index),
                    _ => {}
                }
            }
        }
        if let (Some(symbol), Some(_)) = (found_symbol, found_junction) {
            return vec![Node::Item(symbol)];
        }
        if let Some(junction) = found_junction {
            return vec![Node::Item(junction)];
        }
        let line = self.line(original).clone();
        let mut list = Vec::new();
        for index in overlapping {
            let test = Node::Item(index);
            if index == original || !self.can_connect(test, original_node) {
                continue;
            }
            match self.kind(test) {
                Kind::Wire | Kind::Bus | Kind::Notes => {
                    let other = self.line(index);
                    if (self.has(test, STARTPOINT) && point == other.start) || (self.has(test, ENDPOINT) && point == other.end) {
                        continue;
                    }
                    if self.is_connected(test, point) {
                        list.push(test);
                    }
                }
                Kind::Sheet => {
                    for pin in 0..self.sheet(index).pins.len() {
                        let pin_node = Node::Pin(index, pin);
                        if self.position(pin_node) == point {
                            if self.is_selected(pin_node) {
                                self.special_case_sheet_pins.insert(pin_node, (original, line.start == point));
                            }
                            list.push(pin_node);
                        }
                    }
                }
                Kind::Symbol | Kind::Junction | Kind::NoConnect => {
                    if self.is_connected(test, point) {
                        list.push(test);
                    }
                }
                Kind::Label => {
                    if wires::line_hit_test(&line, self.position(test), 1) {
                        list.push(test);
                    }
                }
                Kind::BusEntry => {
                    if wires::line_hit_test(&line, point, 1) {
                        list.push(test);
                    }
                }
                Kind::SheetPin | Kind::Group | Kind::Other => {}
            }
        }
        list
    }

    fn end_points(&self, node: Node) -> Vec<(V2, bool)> {
        match node {
            Node::Pin(..) => vec![(self.position(node), false)],
            Node::Item(index) => match &self.items[index] {
                SchItem::Line(line) if line.layer != LineLayer::Notes => {
                    let bus = line.layer == LineLayer::Bus;
                    vec![(line.start, bus), (line.end, bus)]
                }
                SchItem::Line(_) => Vec::new(),
                item => wires::connection_points(item, self.lib_symbols).into_iter().map(|point| (point, false)).collect(),
            },
        }
    }

    fn setup_items_for_move(&mut self) -> Vec<V2> {
        let ends: Vec<(Node, V2, bool)> =
            self.selection.iter().flat_map(|&node| self.end_points(node).into_iter().map(move |(point, bus)| (node, point, bus))).collect();
        for &node in &self.selection {
            let Node::Item(index) = node else { continue };
            if self.kind(node) != Kind::Wire || !self.has(node, IS_NEW) {
                continue;
            }
            let line = self.line(index);
            let dangling = |point: V2| !ends.iter().any(|&(other, at, bus)| other != node && at == point && !bus);
            self.prior_dangling.insert(index, (dangling(line.start), dangling(line.end)));
        }
        ends.into_iter().map(|(_, point, _)| point).collect()
    }

    fn record_redundant_junctions(&mut self) {
        let others: Vec<SchItem> = (0..self.items.len())
            .filter(|&index| !self.removed[index] && !self.selection.contains(&Node::Item(index)))
            .map(|index| self.items[index].clone())
            .collect();
        for node in self.selection.clone() {
            let Node::Item(line) = node else { continue };
            if !self.is_line(node) {
                continue;
            }
            let (start, end) = (self.line(line).start, self.line(line).end);
            for point in [start, end] {
                let Some(junction) = self.junction_at(point) else { continue };
                if self.is_selected(Node::Item(junction)) || self.hidden_junctions.iter().any(|hidden| hidden.junction == junction) {
                    continue;
                }
                if !wires::analyze_point(&others, self.lib_symbols, point, false).is_junction {
                    self.hidden_junctions.push(HiddenJunction { junction, line, at_line_start: point == start });
                }
            }
        }
    }

    fn junction_at(&self, point: V2) -> Option<usize> {
        (0..self.items.len()).find(|&index| {
            let SchItem::Junction(junction) = &self.items[index] else { return false };
            if self.removed[index] {
                return false;
            }
            let radius = i64::from(junction_radius(junction, &self.design.drawing));
            let (dx, dy) = (i64::from(point.x) - i64::from(junction.position.x), i64::from(point.y) - i64::from(junction.position.y));
            let distance = dx * dx + dy * dy;
            distance == 0 || distance < radius * radius
        })
    }

    fn store_positions(&mut self) {
        for node in self.selection.clone() {
            self.stored_pos.insert(node, self.position(node));
            if let Node::Pin(sheet, pin) = node
                && !self.is_selected(Node::Item(sheet))
            {
                let sheet_item = self.sheet(sheet);
                let pin_item = &sheet_item.pins[pin];
                self.pin_drag_arc.insert(node, sheet_border_arc(sheet_item, pin_item.side, pin_item.text.pos));
            }
        }
    }

    fn uuid(&self, node: Node) -> Kiid {
        match node {
            Node::Item(index) => self.items[index].uuid(),
            Node::Pin(sheet, _) => self.items[sheet].uuid(),
        }
    }

    fn result(self, doc: DocId) -> DragResult {
        let screen = self.design.screen(doc);
        let changed = (0..self.original).filter(|&index| self.items[index] != screen.items[index]).map(|index| self.items[index].clone()).collect();
        let added = (self.original..self.items.len()).filter(|&index| !self.removed[index]).map(|index| self.items[index].clone()).collect();
        let new_lines = (self.original..self.items.len())
            .filter(|&index| {
                !self.removed[index]
                    && self.has(Node::Item(index), IS_NEW)
                    && !self.new_drag_lines.contains(&index)
                    && matches!(self.items[index], SchItem::Line(_))
            })
            .map(|index| (self.items[index].uuid(), self.prior_dangling.get(&index).copied().unwrap_or((false, false))))
            .collect();
        let mut selection_copy: Vec<Node> = self.user_selection.clone();
        selection_copy.extend(self.new_drag_lines.iter().chain(&self.changed_drag_lines).map(|&index| Node::Item(index)));
        let trim_points = selection_copy
            .iter()
            .filter(|&&node| match node {
                Node::Item(index) => wires::is_connectable(&self.items[index]) && !self.is_line(node),
                Node::Pin(..) => true,
            })
            .map(|&node| self.connection_points(node))
            .collect();
        let junction_ids = selection_copy.iter().map(|&node| self.uuid(node)).collect();
        let hidden_junctions = self
            .hidden_junctions
            .iter()
            .map(|hidden| (self.items[hidden.junction].uuid(), self.items[hidden.line].uuid(), hidden.at_line_start))
            .collect();
        let user_selected = self.user_selection.iter().map(|&node| self.uuid(node)).collect();
        let trim_dangling = self.mode != Mode::Slice;
        DragResult {
            internal_points: Vec::new(),
            changed,
            added,
            new_lines,
            trim_points,
            junction_ids,
            hidden_junctions,
            user_selected,
            trim_dangling,
        }
    }
}

struct DragResult {
    internal_points: Vec<V2>,
    trim_dangling: bool,
    changed: Vec<SchItem>,
    added: Vec<SchItem>,
    new_lines: BTreeMap<Kiid, (bool, bool)>,
    trim_points: Vec<Vec<V2>>,
    junction_ids: Vec<Kiid>,
    hidden_junctions: Vec<(Kiid, Kiid, bool)>,
    user_selected: BTreeSet<Kiid>,
}

impl DragResult {
    fn apply(self, commit: &mut Commit, doc: DocId) -> Result<(), CommandError> {
        sch_edit::apply(commit, doc, self.changed)?;
        for item in self.added {
            commit.add(doc, Item::Sch(item))?;
        }
        for &point in &self.internal_points {
            let screen = commit.design().screen(doc);
            if wires::is_explicit_junction_needed(&screen.items, &screen.lib_symbols, point) {
                sch_wire::add_junction(commit, doc, point)?;
            }
        }
        sch_create::trim_overlapping_wires(commit, doc, &self.trim_points)?;
        migrate_hidden_junctions(commit, doc, &self.hidden_junctions)?;
        let screen = commit.design().screen(doc);
        let present: Vec<Kiid> = self.junction_ids.into_iter().filter(|&id| screen.items.iter().any(|item| item.uuid() == id)).collect();
        let ids: Vec<Kiid> = commit.expand_groups(&present)?.into_iter().map(|(_, id)| id).collect();
        sch_create::add_junctions_if_needed(commit, doc, &ids)?;
        if self.trim_dangling {
            sch_wire::clean_up(commit, doc)?;
            trim_dangling_lines(commit, doc, &self.new_lines, &self.user_selected)?;
        }
        sch_wire::clean_up(commit, doc)
    }
}

fn migrate_hidden_junctions(commit: &mut Commit, doc: DocId, hidden: &[(Kiid, Kiid, bool)]) -> Result<(), CommandError> {
    for &(junction, line, at_line_start) in hidden {
        let screen = commit.design().screen(doc);
        let Some(SchItem::Line(line)) = screen.items.iter().find(|item| item.uuid() == line) else { continue };
        let Some(SchItem::Junction(found)) = screen.items.iter().find(|item| item.uuid() == junction) else { continue };
        let new_position = if at_line_start { line.start } else { line.end };
        if new_position != found.position
            && !wires::is_explicit_junction(&screen.items, &screen.lib_symbols, found.position)
            && wires::is_explicit_junction_needed(&screen.items, &screen.lib_symbols, new_position)
        {
            commit.modify(doc, junction, |item| {
                if let Item::Sch(SchItem::Junction(junction)) = item {
                    junction.position = new_position;
                }
            })?;
        }
    }
    Ok(())
}

fn trim_dangling_lines(commit: &mut Commit, doc: DocId, new_lines: &BTreeMap<Kiid, (bool, bool)>, user_selected: &BTreeSet<Kiid>) -> Result<(), CommandError> {
    let screen = commit.design().screen(doc);
    let mut danglers = Vec::new();
    for (index, item) in screen.items.iter().enumerate() {
        let SchItem::Line(line) = item else { continue };
        let Some(&prior) = new_lines.get(&line.uuid) else { continue };
        if line.layer != LineLayer::Wire || user_selected.contains(&line.uuid) {
            continue;
        }
        let state = (wire_end_dangling(&screen.items, &screen.lib_symbols, index, line.start), wire_end_dangling(&screen.items, &screen.lib_symbols, index, line.end));
        if state != prior && state.0 && state.1 {
            danglers.push(line.uuid);
        }
    }
    for id in danglers {
        commit.remove(doc, id)?;
    }
    Ok(())
}

fn wire_end_dangling(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, own: usize, point: V2) -> bool {
    !items.iter().enumerate().any(|(index, item)| {
        index != own
            && match item {
                SchItem::Line(line) => line.layer == LineLayer::Wire && (line.start == point || line.end == point),
                item => wires::connection_points(item, lib_symbols).contains(&point),
            }
    })
}
