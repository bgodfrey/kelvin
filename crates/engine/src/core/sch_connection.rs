// Port of KiCad 10.0.8 eeschema/tools/sch_selection_tool.cpp (SelectConnection, expandConnectionWithGraph,
// expandConnectionGraphically, and Selectable with the default selection filter) and eeschema/sch_screen.cpp
// (MarkConnections).

use crate::core::ReadScope;
use std::collections::{BTreeSet, VecDeque};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::ConnectionGraph;
use crate::sch::connectivity::items::{ItemId, ItemType, build_items, symbol_pins};
use crate::sch::items::LineLayer;
use crate::sch::label::LabelKind;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::ShapeKind;
use crate::sch::wires::{self, DEFAULT_BUS_WIDTH, DEFAULT_WIRE_WIDTH};

use super::args::{ArgDef, ArgKind, Args};
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::{CommandError, Engine, sch_delete};

pub(super) const CONNECTION_EXPAND: QueryDef = QueryDef {
    name: "schematic.expand_connection",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Expand connection",
    description: "Returns what KiCad's Select/Expand Connection (Ctrl+4) selects for a selection of items, symbol pins, \
                  and sheet pins on one sheet: through the connection graph, first up to junctions, labels, and pins, \
                  then up to pins, then the whole connection, whichever first adds an item; graphic lines and shapes \
                  follow the lines and shapes whose ends touch theirs. A second call with the result goes one stage \
                  further, as a second key press does. Items of other kinds are ignored. Pins are returned by symbol \
                  and pin number; hidden pins are left out.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The selection: items, symbol pins, and sheet pins of one sheet.").required(),
        ArgDef::new("page", ArgKind::Text, "Page number or sheet path (/uuid/uuid) of the sheet, when several sheets use the document's file. Omitted: the first sheet path."),
    ],
    run: connection_expand,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Node {
    Item(usize),
    Pin(usize, usize),
    SheetPin(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Junction,
    Pin,
    Never,
}

struct Expansion<'a> {
    design: &'a Design,
    doc: DocId,
    screen: &'a Screen,
    screen_index: usize,
    sheet: usize,
    graph: ConnectionGraph<'a>,
}

fn connection_expand(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let (doc, selection) = resolve(design, args.ids("ids"))?;
    let DocId::Screen(screen_index) = doc else { unreachable!("resolve returns a screen") };
    let schematic = design.schematic();
    let sheet = sheet_of(design, screen_index, args.opt_text("page"))?;
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    let expansion = Expansion { design, doc, screen: design.screen(doc), screen_index, sheet, graph };
    let (stop, selected) = expansion.select_connection(&selection);
    Ok(expansion.report(stop, &selected))
}

pub(super) fn sheet_of(design: &Design, screen_index: usize, page: Option<&str>) -> Result<usize, CommandError> {
    let sheet = super::sch_clipboard::current_sheet(design, DocId::Screen(screen_index), page)?;
    Ok(design.schematic().hierarchy.iter().position(|path| path.path == sheet.path).expect("the sheet is in the hierarchy"))
}

pub(super) fn recalculate<'a>(design: &Design, resolver: &'a Resolver<'a>) -> ConnectionGraph<'a> {
    let schematic = design.schematic();
    let aliases = crate::sch::bus_aliases::bus_alias_cache(&schematic.bus_aliases);
    let table = build_items(resolver, DEFAULT_WIRE_WIDTH, DEFAULT_BUS_WIDTH);
    let orders = schematic.screens.iter().map(|loaded| (0..loaded.screen.items.len()).collect()).collect();
    ConnectionGraph::recalculate(resolver, table, aliases, orders)
}

pub(super) fn resolve(design: &Design, ids: &[Kiid]) -> Result<(DocId, Vec<Node>), CommandError> {
    let mut doc = None;
    let mut nodes = Vec::new();
    for &id in ids {
        let found = design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).find_map(|candidate| {
            design.screen(candidate).items.iter().enumerate().find_map(|(index, item)| {
                let node = match item {
                    _ if item.uuid() == id => Some(Node::Item(index)),
                    SchItem::Symbol(symbol) => symbol.pins.iter().position(|pin| pin.uuid == id).map(|pin| Node::Pin(index, pin)),
                    SchItem::Sheet(sheet) => sheet.pins.iter().position(|pin| pin.uuid == id).map(|pin| Node::SheetPin(index, pin)),
                    _ => None,
                };
                node.map(|node| (candidate, node))
            })
        });
        let (found_doc, node) = found.ok_or(CommandError::UnknownItem(id))?;
        if doc.is_some_and(|doc| doc != found_doc) {
            return Err(CommandError::argument("ids", "the selection is on more than one sheet".to_string()));
        }
        doc = Some(found_doc);
        let accepted = match node {
            Node::Item(index) => matches!(
                design.screen(found_doc).items[index],
                SchItem::NoConnect(_)
                    | SchItem::Symbol(_)
                    | SchItem::Line(_)
                    | SchItem::BusEntry(_)
                    | SchItem::Label(_)
                    | SchItem::Junction(_)
                    | SchItem::Shape(_)
            ),
            Node::Pin(..) | Node::SheetPin(..) => true,
        };
        if accepted && !nodes.contains(&node) {
            nodes.push(node);
        }
    }
    let doc = doc.ok_or_else(|| CommandError::argument("ids", "the selection is empty".to_string()))?;
    Ok((doc, nodes))
}

impl Expansion<'_> {
    fn select_connection(&self, selection: &[Node]) -> (Option<Stop>, BTreeSet<Node>) {
        if selection.is_empty() {
            return (None, BTreeSet::new());
        }
        let (mut graphical, connectable): (Vec<Node>, Vec<Node>) = selection.iter().copied().partition(|&node| self.is_graphical(node));
        let mut stop_used = None;
        let mut graph_added = BTreeSet::new();
        if !connectable.is_empty() {
            for stop in [Stop::Junction, Stop::Pin, Stop::Never] {
                graph_added = self.expand_connection_with_graph(&connectable, stop);
                stop_used = Some(stop);
                if graph_added.iter().any(|node| !connectable.contains(node)) {
                    break;
                }
            }
        }
        if graph_added.is_empty() && !connectable.is_empty() {
            graphical = connectable.iter().chain(&graphical).copied().collect();
        }
        let mut selected = graph_added;
        for &node in &graphical {
            let Node::Item(index) = node else { continue };
            let second_pass = self.is_connectable(node);
            selected.extend(self.mark_connections(index, second_pass).into_iter().map(Node::Item));
        }
        selected.extend(selection.iter().copied());
        (stop_used, selected)
    }

    fn is_graphical(&self, node: Node) -> bool {
        match node {
            Node::Item(index) => match &self.screen.items[index] {
                SchItem::Line(line) => line.layer == LineLayer::Notes,
                SchItem::Shape(_) => true,
                _ => false,
            },
            _ => false,
        }
    }

    fn is_connectable(&self, node: Node) -> bool {
        match node {
            Node::Item(index) => match &self.screen.items[index] {
                SchItem::Line(line) => line.layer != LineLayer::Notes,
                SchItem::Shape(_) => false,
                _ => true,
            },
            _ => true,
        }
    }

    fn graph_id(&self, node: Node) -> Option<ItemId> {
        let first = |index: usize| self.graph.table.first[self.screen_index][index];
        match node {
            Node::Item(index) => first(index).filter(|&id| self.graph.item(id).ty != ItemType::Notes),
            Node::Pin(index, pin) | Node::SheetPin(index, pin) => first(index).map(|id| id + pin),
        }
    }

    fn node(&self, id: ItemId) -> Node {
        let item = self.graph.item(id);
        match item.ty {
            ItemType::Pin => Node::Pin(item.index, item.sub),
            ItemType::SheetPin => Node::SheetPin(item.index, item.sub),
            _ => Node::Item(item.index),
        }
    }

    fn symbol_pins(&self, index: usize) -> Vec<ItemId> {
        let SchItem::Symbol(symbol) = &self.screen.items[index] else { return Vec::new() };
        symbol_pins(&self.graph.table, self.graph.design, self.screen_index, index, symbol, self.sheet)
    }

    fn is_connected(&self, id: ItemId, point: V2) -> bool {
        let item = self.graph.item(id);
        match item.ty {
            ItemType::Pin | ItemType::Label(LabelKind::Directive) | ItemType::Notes => false,
            ItemType::Wire | ItemType::Bus | ItemType::BusWireEntry => item.start == point || item.end == point,
            _ => item.start == point,
        }
    }

    fn selectable(&self, id: ItemId) -> bool {
        self.graph.item(id).pin.as_ref().is_none_or(|pin| pin.visible)
    }

    fn is_stop_point(&self, point: V2, stop: Stop, pin_positions: &BTreeSet<V2>) -> bool {
        if stop == Stop::Never {
            return false;
        }
        if pin_positions.contains(&point) {
            return true;
        }
        if stop == Stop::Pin {
            return false;
        }
        let lib_symbols = &self.screen.lib_symbols;
        if wires::is_junction(&self.screen.items, lib_symbols, point) || wires::is_explicit_junction(&self.screen.items, lib_symbols, point) {
            return true;
        }
        self.screen.items.iter().any(|item| match item {
            SchItem::Label(label) => label.kind != LabelKind::Directive && label.text.pos == point,
            SchItem::NoConnect(no_connect) => no_connect.position == point,
            _ => false,
        })
    }

    fn expand_connection_with_graph(&self, selection: &[Node], stop: Stop) -> BTreeSet<Node> {
        let mut start = Vec::new();
        for &node in selection {
            match node {
                Node::Item(index) if matches!(self.screen.items[index], SchItem::Symbol(_)) => start.extend(self.symbol_pins(index)),
                node if self.is_connectable(node) => start.extend(self.graph_id(node)),
                _ => {}
            }
        }
        if start.is_empty() {
            return BTreeSet::new();
        }
        let start_symbols = start.iter().any(|&id| self.graph.item(id).ty == ItemType::Pin);
        let pin_positions: BTreeSet<V2> = (0..self.screen.items.len())
            .flat_map(|index| self.symbol_pins(index))
            .map(|id| self.graph.item(id).start)
            .collect();
        let pull_in_symbols = stop != Stop::Junction || start_symbols;
        let mut added = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        for id in start {
            if visited.insert(id) {
                queue.push_back(id);
            }
        }
        while let Some(id) = queue.pop_front() {
            let item = self.graph.item(id);
            if item.ty == ItemType::Pin && pull_in_symbols {
                added.insert(Node::Item(item.index));
            }
            let gated = matches!(item.ty, ItemType::Wire | ItemType::Bus) && stop != Stop::Never;
            let open: Vec<V2> = if gated {
                [item.start, item.end].into_iter().filter(|&point| !self.is_stop_point(point, stop, &pin_positions)).collect()
            } else {
                Vec::new()
            };
            for neighbor in self.graph.connected_items(id, self.sheet) {
                if gated && !open.iter().any(|&point| self.is_connected(neighbor, point)) {
                    continue;
                }
                if visited.insert(neighbor) {
                    queue.push_back(neighbor);
                }
            }
            if self.selectable(id) {
                added.insert(self.node(id));
            }
        }
        added
    }

    fn mark_connections(&self, start: usize, second_pass: bool) -> BTreeSet<usize> {
        let items = &self.screen.items;
        let mut found = BTreeSet::new();
        if end_points(&items[start]).is_empty() {
            return found;
        }
        let mut processed = vec![false; items.len()];
        let mut stack = vec![start];
        while let Some(index) = stack.pop() {
            if processed[index] {
                continue;
            }
            processed[index] = true;
            for candidate in 0..items.len() {
                if processed[candidate] {
                    continue;
                }
                let points = end_points(&items[candidate]);
                if points.is_empty() || layer(&items[index]) != layer(&items[candidate]) {
                    continue;
                }
                let mut shares_end_point = false;
                for &point in &points {
                    if !is_end_point(&items[index], point) {
                        continue;
                    }
                    shares_end_point = true;
                    if second_pass
                        && is_connected_line(&items[index], point)
                        && let Some(junction) = sch_delete::junction_at(self.design, self.doc, point)
                        && let Some(junction) = items.iter().position(|item| item.uuid() == junction)
                    {
                        found.insert(junction);
                    }
                }
                if shares_end_point {
                    stack.push(candidate);
                    found.insert(candidate);
                }
            }
        }
        found
    }

    fn report(&self, stop: Option<Stop>, selected: &BTreeSet<Node>) -> Value {
        let mut items = Vec::new();
        let mut pins = Vec::new();
        for &node in selected {
            match node {
                Node::Item(index) => items.push(self.screen.items[index].uuid().to_string()),
                Node::SheetPin(index, pin) => {
                    let SchItem::Sheet(sheet) = &self.screen.items[index] else { unreachable!("a sheet pin belongs to a sheet") };
                    items.push(sheet.pins[pin].uuid.to_string());
                }
                Node::Pin(index, pin) => {
                    let SchItem::Symbol(symbol) = &self.screen.items[index] else { unreachable!("a pin belongs to a symbol") };
                    pins.push(json!({ "symbol": symbol.uuid.to_string(), "pin": symbol.pins[pin].number, "uuid": symbol.pins[pin].uuid.to_string() }));
                }
            }
        }
        let stop = stop.map(|stop| match stop {
            Stop::Junction => "junction",
            Stop::Pin => "pin",
            Stop::Never => "never",
        });
        json!({ "stop": stop, "items": items, "pins": pins })
    }
}

fn end_points(item: &SchItem) -> Vec<V2> {
    match item {
        SchItem::Line(line) => vec![line.start, line.end],
        SchItem::Shape(shape) => match shape.kind {
            ShapeKind::Arc | ShapeKind::Bezier => vec![shape.start, shape.end],
            ShapeKind::Rectangle => rect_corners(shape.start, shape.end),
            ShapeKind::Poly => shape.points.clone(),
            ShapeKind::Circle => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn rect_corners(start: V2, end: V2) -> Vec<V2> {
    vec![start, V2 { x: end.x, y: start.y }, end, V2 { x: start.x, y: end.y }]
}

fn is_end_point(item: &SchItem, point: V2) -> bool {
    end_points(item).contains(&point)
}

fn is_connected_line(item: &SchItem, point: V2) -> bool {
    matches!(item, SchItem::Line(line) if line.layer != LineLayer::Notes && (line.start == point || line.end == point))
}

fn layer(item: &SchItem) -> LineLayer {
    match item {
        SchItem::Line(line) => line.layer,
        _ => LineLayer::Notes,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::sheet_fixture_tests::open_sheet;
    use super::super::Engine;

    const W1: &str = "eeeeeeee-0000-4000-8000-000000000001";
    const W2: &str = "eeeeeeee-0000-4000-8000-000000000002";
    const W3: &str = "eeeeeeee-0000-4000-8000-000000000003";
    const JUNCTION: &str = "eeeeeeee-0000-4000-8000-000000000004";
    const L1: &str = "eeeeeeee-0000-4000-8000-000000000005";
    const L2: &str = "eeeeeeee-0000-4000-8000-000000000006";
    const L3: &str = "eeeeeeee-0000-4000-8000-000000000007";

    fn line(kind: &str, id: &str, start: (f64, f64), end: (f64, f64)) -> String {
        let style = if kind == "polyline" { "(stroke (width 0) (type default)) (fill (type none))" } else { "(stroke (width 0) (type default))" };
        format!("({kind} (pts (xy {} {}) (xy {} {})) {style} (uuid \"{id}\"))", start.0, start.1, end.0, end.1)
    }

    fn engine(name: &str) -> Engine {
        let dir = crate::test_ref::scratch(&format!("sch-connection-{name}"));
        let file = dir.join("t.kicad_sch");
        let items = [
            line("wire", W1, (0.0, 0.0), (12.7, 0.0)),
            line("wire", W2, (12.7, 0.0), (25.4, 0.0)),
            line("wire", W3, (12.7, 0.0), (12.7, 12.7)),
            format!("(junction (at 12.7 0) (diameter 0) (color 0 0 0 0) (uuid \"{JUNCTION}\"))"),
            line("polyline", L1, (0.0, 50.8), (12.7, 50.8)),
            line("polyline", L2, (12.7, 50.8), (12.7, 63.5)),
            line("polyline", L3, (25.4, 50.8), (38.1, 50.8)),
        ];
        open_sheet(&file, "eeeeeeee-0000-4000-8000-0000000000ff", "", &items.join(" "))
    }

    fn expand(engine: &Engine, ids: &[&str]) -> (serde_json::Value, Vec<String>) {
        let result = engine.query("schematic.expand_connection", &json!({ "ids": ids })).unwrap();
        let mut items: Vec<String> = result["items"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_string()).collect();
        items.sort();
        (result["stop"].clone(), items)
    }

    #[test]
    fn a_junction_ends_the_first_stage_and_the_pin_stage_passes_it() {
        let engine = engine("junction");
        assert_eq!(expand(&engine, &[W1]), (json!("pin"), vec![W1.to_string(), W2.to_string(), W3.to_string(), JUNCTION.to_string()]));
        assert_eq!(expand(&engine, &[W1, W2, W3, JUNCTION]).1.len(), 4);
    }

    #[test]
    fn graphic_lines_follow_the_ends_that_touch() {
        let engine = engine("lines");
        assert_eq!(expand(&engine, &[L2]), (json!(null), vec![L1.to_string(), L2.to_string()]));
    }
}
