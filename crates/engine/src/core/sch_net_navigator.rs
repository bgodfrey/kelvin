// Port of KiCad 10.0.8 eeschema/net_navigator.cpp (GetNetNavigatorItemText, MakeNetNavigatorNode, RefreshNetNavigator, SelectNextPrevNetNavigatorItem) and of the connection pick of eeschema/tools/sch_editor_control.cpp (highlightNet).

use crate::core::ReadScope;
use std::collections::BTreeSet;

use regex::RegexBuilder;
use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::units::{EdaDataType, EdaUnits, SCH_IU_SCALE, wild_compare_string};
use crate::properties::units::string_from_value;
use crate::sch::bounding_box as bbox;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::{ConnectionGraph, SgId, wx_cmp};
use crate::sch::connectivity::items::{GraphItem, ItemId, ItemTable, ItemType, test_segment_hit};
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::queries::QueryDef;
use super::sch_connection::{recalculate, resolve, sheet_of};
use super::sch_netclass_assign::graph_id;
use super::sch_edit::{Work, label_bbox};
use super::design::{Design, DocId};
use super::{CommandError, Engine};

pub(super) const NET_NAVIGATOR: QueryDef = QueryDef {
    name: "schematic.net_navigator",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Net navigator",
    description: "Returns the tree of KiCad's net navigator: every named net, with the sheets that hold the net and, below \
                  each sheet, the labels, pins, sheet pins and no-connect flags of the net, named as the navigator names \
                  them and sorted by that text. With net (the highlighted connection) the tree holds that net alone and \
                  the filter does not apply. The filter matches the net names as a wildcard pattern (a text without * or ? \
                  is searched as a substring, case ignored), or as a regular expression with regex set; a filter that is not a \
                  valid regular expression comes back with an error text and no nets. Each item has the \
                  id to select, the sheet to show and the centre of its bounding box to focus on.",
    args: &[
        ArgDef::new("net", ArgKind::Text, "Name of the highlighted net, e.g. \"/SCL\"; the tree holds this net alone and filter does not apply. Omitted or empty: every named net."),
        ArgDef::new("filter", ArgKind::Text, "Net name filter, a * and ? pattern or a substring, case ignored. Omitted: no filtering."),
        ArgDef::new("regex", ArgKind::Bool, "Read filter as a regular expression instead. Omitted: false."),
        ArgDef::new("ids", ArgKind::Ids, "Uuids of items of one sheet; the reply names the net of the first connected one. Omitted: selection_net is empty."),
        ArgDef::new("page", ArgKind::Text, "Page number or sheet path of the sheet of ids, when several sheets use the document's file. Omitted: the first sheet path."),
        ArgDef::new("units", ArgKind::Text, "Units of the positions in the item texts. Omitted: mm.").values(&["mm", "mils", "in"]),
    ],
    run: net_navigator,
};

struct Leaf {
    text: String,
    id: Kiid,
    parent: Option<Kiid>,
    sheet: usize,
    at: V2,
}

struct SheetNode {
    text: String,
    sheet: usize,
    leaves: Vec<Leaf>,
}

fn net_navigator(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let schematic = design.schematic();
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    let units = match args.opt_text("units") {
        Some("mils") => EdaUnits::Mils,
        Some("in") => EdaUnits::Inch,
        _ => EdaUnits::Mm,
    };
    let single_sheet = schematic.hierarchy.len() == 1;
    let highlighted = args.opt_text("net").filter(|net| !net.is_empty());
    let mut nets = Vec::new();
    let mut regex_error: Option<String> = None;
    let root = match highlighted {
        Some(net) => {
            nets.push(net_node(&graph, &resolver, engine, net, units, single_sheet));
            unescape_string(net)
        }
        None => {
            let filter = args.opt_text("filter").unwrap_or("");
            let use_wildcard = !args.opt_bool("regex").unwrap_or(false);
            let glob = if filter.contains('*') || filter.contains('?') { filter.to_string() } else { format!("*{filter}*") };
            let regex = if filter.is_empty() || use_wildcard {
                None
            } else {
                match RegexBuilder::new(filter).case_insensitive(true).build() {
                    Ok(regex) => Some(regex),
                    Err(error) => {
                        regex_error = Some(error.to_string());
                        None
                    }
                }
            };
            for ((name, _), _) in graph.net_map.iter() {
                if name.is_empty() {
                    continue;
                }
                let display = unescape_string(name);
                if !filter.is_empty() {
                    let matches = if use_wildcard { wild_compare_string(&glob, &display, false) } else { regex.as_ref().is_some_and(|regex| regex.is_match(&display)) };
                    if !matches {
                        continue;
                    }
                }
                nets.push(net_node(&graph, &resolver, engine, name, units, single_sheet));
            }
            "Nets".to_string()
        }
    };
    let selection_net = match args.opt_ids("ids").filter(|ids| !ids.is_empty()) {
        Some(ids) => selection_net(design, &graph, ids, args.opt_text("page"))?,
        None => String::new(),
    };
    let mut reply = json!({ "root": root, "single_net": highlighted.is_some(), "selection_net": selection_net, "nets": nets });
    if let Some(error) = regex_error {
        reply["error"] = json!(error);
    }
    Ok(reply)
}

fn selection_net(design: &super::design::Design, graph: &ConnectionGraph, ids: &[Kiid], page: Option<&str>) -> Result<String, CommandError> {
    let (doc, nodes) = resolve(design, ids)?;
    let DocId::Screen(screen_index) = doc else { unreachable!("resolve returns a screen") };
    let sheet = sheet_of(design, screen_index, page)?;
    for node in nodes {
        let Some(id) = graph_id(graph, design.screen(doc), screen_index, node) else { continue };
        let Some(conn) = graph.connection(id, sheet) else { continue };
        let name = graph.conns.name(conn, false);
        if !name.is_empty() {
            return Ok(name.to_string());
        }
    }
    Ok(String::new())
}

fn net_node(graph: &ConnectionGraph, resolver: &Resolver, engine: &Engine, name: &str, units: EdaUnits, single_sheet: bool) -> Value {
    let mut subgraphs: BTreeSet<SgId> = graph.net_name_to_subgraphs.get(name).into_iter().flatten().copied().collect();
    let mut pending: Vec<SgId> = subgraphs.iter().copied().collect();
    while let Some(sg) = pending.pop() {
        for (_, bus_sgs) in &graph.subgraphs[sg].bus_parents {
            for &bus_sg in bus_sgs {
                for &found in graph.net_name_to_subgraphs.get(&graph.subgraph_net_name(bus_sg)).into_iter().flatten() {
                    if subgraphs.insert(found) {
                        pending.push(found);
                    }
                }
            }
        }
    }
    let design = engine.design();
    let mut sheets: Vec<SheetNode> = Vec::new();
    for &sg in &subgraphs {
        let subgraph = &graph.subgraphs[sg];
        if subgraph.items.is_empty() {
            continue;
        }
        let text = sheet_text(resolver, subgraph.sheet);
        let position = match sheets.iter().position(|node| node.text == text) {
            Some(position) => position,
            None => {
                sheets.push(SheetNode { text, sheet: subgraph.sheet, leaves: Vec::new() });
                sheets.len() - 1
            }
        };
        for &id in &subgraph.items {
            if let Some(leaf) = leaf_of(resolver, design, graph.item(id), subgraph.sheet, units) {
                sheets[position].leaves.push(leaf);
            }
        }
    }
    for node in &mut sheets {
        node.leaves.sort_by(|a, b| wx_cmp(&a.text, &b.text));
    }
    sheets.sort_by(|a, b| wx_cmp(&a.text, &b.text));
    json!({
        "name": unescape_string(name),
        "net": name,
        "expanded": single_sheet,
        "sheets": sheets.iter().map(|node| json!({
            "path": node.text,
            "sheet": node.sheet,
            "items": node.leaves.iter().map(|leaf| json!({
                "text": leaf.text,
                "id": leaf.id,
                "parent": leaf.parent,
                "sheet": leaf.sheet,
                "at": [leaf.at.x, leaf.at.y],
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn sheet_text(resolver: &Resolver, sheet: usize) -> String {
    let info = &resolver.sheets[sheet];
    let top = resolver.schematic.top_levels[info.top].screen;
    let mut text = resolver.schematic.screens[top].file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    for level in 1..info.path.0.len() {
        text.push('/');
        text.push_str(&resolver.sheet_name(sheet, level));
    }
    text
}

fn distance(units: EdaUnits, value: i32) -> String {
    string_from_value(&SCH_IU_SCALE, units, f64::from(value), true, EdaDataType::Distance)
}

fn leaf_of(resolver: &Resolver, design: &super::design::Design, item: &GraphItem, sheet: usize, units: EdaUnits) -> Option<Leaf> {
    let screen = resolver.screen(item.screen);
    let at = |x: V2| format!("({}, {})", distance(units, x.x), distance(units, x.y));
    match (item.ty, &screen.items[item.index]) {
        (ItemType::Label(kind), SchItem::Label(label)) => {
            let first_sheet = resolver.schematic.hierarchy.iter().position(|path| path.screen == item.screen);
            let name = match kind {
                LabelKind::Local => "Label",
                LabelKind::Global => "Global label",
                LabelKind::Hierarchical => "Hierarchical label",
                LabelKind::Directive => "Netclass label",
            };
            Some(Leaf {
                text: format!("{name} '{}' at {}", unescape_string(&label.text.text), at(label.text.pos)),
                id: label.uuid,
                parent: None,
                sheet,
                at: label_bbox(resolver, first_sheet, label, &design.drawing).centre(),
            })
        }
        (ItemType::NoConnect, SchItem::NoConnect(no_connect)) => {
            Some(Leaf { text: format!("No-Connect at {}", at(no_connect.position)), id: no_connect.uuid, parent: None, sheet, at: bbox::no_connect_bbox(no_connect, &design.drawing).centre() })
        }
        (ItemType::SheetPin, SchItem::Sheet(sch_sheet)) => {
            let pin = &sch_sheet.pins[item.sub];
            Some(Leaf {
                text: format!("Sheet '{}' pin '{}'", sch_sheet.name(), unescape_string(&pin.text.text)),
                id: pin.uuid,
                parent: Some(sch_sheet.uuid),
                sheet,
                at: bbox::sheet_pin_bbox(pin, &design.drawing).centre(),
            })
        }
        (ItemType::Pin, SchItem::Symbol(symbol)) => {
            let data = item.pin.as_ref()?;
            let pin = &symbol.pins[item.sub];
            let mut text = format!("Symbol '{}' pin '{}'", resolver.symbol_ref(item.screen, symbol, sheet, true), unescape_string(&pin.number));
            let shown = if data.shown_name == "~" { String::new() } else { unescape_string(&data.shown_name) };
            if !shown.is_empty() {
                text.push_str(&format!(" ({shown})"));
            }
            let lib = resolver.lib_symbol(item.screen, symbol);
            let lib_pin = pin.lib_pin.and_then(|i| lib.and_then(|lib| lib.items.get(i))).and_then(|lib_item| match lib_item {
                LibItem::Pin(lib_pin) => Some(lib_pin),
                _ => None,
            });
            let centre = match (lib, lib_pin) {
                (Some(lib), Some(lib_pin)) => bbox::symbol_pin_bbox(symbol, lib, lib_pin).centre(),
                _ => item.start,
            };
            Some(Leaf { text, id: pin.uuid, parent: Some(symbol.uuid), sheet, at: centre })
        }
        _ => None,
    }
}

pub(crate) struct SchConnections {
    table: ItemTable,
    nets: rustc_hash::FxHashMap<(ItemId, usize), String>,
}

impl SchConnections {
    fn build(design: &Design) -> SchConnections {
        let schematic = design.schematic();
        let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
        let mut graph = recalculate(design, &resolver);
        let mut nets = rustc_hash::FxHashMap::default();
        for id in 0..graph.table.items.len() {
            let screen = graph.table.items[id].screen;
            for sheet in (0..schematic.hierarchy.len()).filter(|&sheet| schematic.hierarchy[sheet].screen == screen) {
                let name = graph.connection(id, sheet).map(|conn| graph.conns.name(conn, false));
                if let Some(name) = name.filter(|name| !name.is_empty()) {
                    nets.insert((id, sheet), name.to_string());
                }
            }
        }
        let table = std::mem::replace(&mut graph.table, ItemTable { items: Vec::new(), first: Vec::new() });
        SchConnections { table, nets }
    }
}

impl Engine {
    fn sch_connections(&self) -> std::sync::Arc<SchConnections> {
        let design = self.design();
        self.sch_connections.get(self.revision, || SchConnections::build(design))
    }
}

pub(super) const CONNECTION_AT: QueryDef = QueryDef {
    name: "schematic.connection_at",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Connection at a point",
    description: "Returns the name of the connection that KiCad's Highlight Net action finds under a point of a sheet: the                   pin or sheet pin whose box holds the point first, then a label, then a wire or bus, then a junction.                   The name is empty when no connected item is there. The sheet is the index of the sheet in the hierarchy.",
    args: &[
        ArgDef::new("sheet", ArgKind::Integer, "Index, from 0, of the sheet in the sheet hierarchy.").required(),
        ArgDef::new("at", ArgKind::Point, "Point [x, y] in schematic units (100 nm).").required(),
        ArgDef::new("slop", ArgKind::Length, "Reach of a hit in schematic units (100 nm), not negative. Omitted: 0 (wires and buses still reach half their width)."),
    ],
    run: connection_at,
};

fn connection_at(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let schematic = design.schematic();
    let sheet = usize::try_from(args.int("sheet")).ok().filter(|&sheet| sheet < schematic.hierarchy.len()).ok_or_else(|| CommandError::bad_argument("sheet", "no such sheet"))?;
    let point = args.v2("at");
    let slop = args.opt_length("slop").unwrap_or(0);
    if slop < 0 {
        return Err(CommandError::bad_argument("slop", "the reach is not negative"));
    }
    let connections = engine.sch_connections();
    let table = &connections.table;
    let screen_index = schematic.hierarchy[sheet].screen;
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let screen = resolver.screen(screen_index);
    let work = Work::new(design, DocId::Screen(screen_index));
    let near = |bbox: crate::geom::box2::Box2I| bbox.inflated_by(slop).contains(point);
    let mut best: Option<(u8, String)> = None;
    for (id, item) in table.items.iter().enumerate().filter(|(_, item)| item.screen == screen_index) {
        let rank = match (item.ty, &screen.items[item.index]) {
            (ItemType::Pin, SchItem::Symbol(symbol)) => {
                let lib = resolver.lib_symbol(item.screen, symbol);
                let lib_pin = symbol.pins[item.sub].lib_pin.and_then(|i| lib.and_then(|lib| lib.items.get(i))).and_then(|lib_item| match lib_item {
                    LibItem::Pin(lib_pin) => Some(lib_pin),
                    _ => None,
                });
                match (lib, lib_pin) {
                    (Some(lib), Some(lib_pin)) if near(bbox::symbol_pin_bbox(symbol, lib, lib_pin)) => Some(0),
                    _ => None,
                }
            }
            (ItemType::SheetPin, SchItem::Sheet(sch_sheet)) => near(bbox::sheet_pin_bbox(&sch_sheet.pins[item.sub], &design.drawing)).then_some(0),
            (ItemType::Label(_), label @ SchItem::Label(_)) => near(work.bbox(label)).then_some(1),
            (ItemType::Wire | ItemType::Bus, _) => test_segment_hit(point, item.start, item.end, slop.max(item.pen_width / 2)).then_some(2),
            (ItemType::Junction, junction @ SchItem::Junction(_)) => near(work.bbox(junction)).then_some(3),
            _ => None,
        };
        let Some(rank) = rank else { continue };
        if best.as_ref().is_some_and(|(held, _)| *held <= rank) {
            continue;
        }
        if let Some(name) = connections.nets.get(&(id, sheet)) {
            best = Some((rank, name.clone()));
        }
    }
    Ok(json!({ "net": best.map(|(_, name)| name).unwrap_or_default() }))
}
