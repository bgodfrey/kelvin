// Port of KiCad 10.0.8 eeschema/tools/sch_editor_control.cpp (SCH_EDITOR_CONTROL::UpdateNetHighlighting), with
// eeschema/connection_graph.cpp (FindSubgraphByName, FindFirstSubgraphByName, GetAllSubgraphs),
// eeschema/sch_connection.cpp (AllMembers) and eeschema/cross-probing.cpp (the `$NET:` command).

use std::collections::{HashMap, HashSet};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::connectivity::graph::ConnectionGraph;
use kelvin_engine::sch::connectivity::items::ItemType;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::lib_symbol::PowerKind;
use kelvin_engine::sch::screen::SchItem;

use super::inputs::{Connectivity, ItemState};
use super::nets::with_graph;
use super::settings::SchematicSettings;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetHighlight {
    pub items: HashSet<Kiid>,
    pub fields: HashSet<(Kiid, FieldId)>,
}

impl NetHighlight {
    pub fn apply(&self, connectivity: &mut Connectivity) {
        for state in connectivity.states.values_mut() {
            state.brightened = false;
        }
        for &uuid in &self.items {
            connectivity.states.entry(uuid).or_default().brightened = true;
        }
        connectivity.field_states = self.fields.iter().map(|&key| (key, ItemState { selected: false, brightened: true })).collect::<HashMap<_, _>>();
    }
}

pub fn net_highlights(
    schematic: &Schematic,
    settings: &SchematicSettings,
    selected: &str,
    highlight_bus_members: bool,
) -> Vec<NetHighlight> {
    with_graph(schematic, settings, |graph| {
        (0..graph.design.sheets.len()).map(|sheet| graph_highlight(graph, sheet, selected, highlight_bus_members)).collect()
    })
}

pub fn nets_highlights(schematic: &Schematic, settings: &SchematicSettings, selected: &[String]) -> Vec<NetHighlight> {
    with_graph(schematic, settings, |graph| {
        (0..graph.design.sheets.len())
            .map(|sheet| {
                let mut merged = NetHighlight::default();
                for name in selected {
                    let one = graph_highlight(graph, sheet, name, false);
                    merged.items.extend(one.items);
                    merged.fields.extend(one.fields);
                }
                merged
            })
            .collect()
    })
}

pub fn cross_probe_connection(schematic: &Schematic, settings: &SchematicSettings, net_name: &str) -> String {
    with_graph(schematic, settings, |graph| {
        let first = graph.net_name_to_subgraphs.get(net_name).and_then(|subgraphs| subgraphs.first());
        first.and_then(|&sg| graph.subgraphs[sg].driver_connection).map(|conn| graph.conns.name(conn, false).to_owned()).unwrap_or_default()
    })
}

pub struct Connected {
    pub id: Kiid,
    pub net: String,
    pub sheet_pin: bool,
}

pub fn connected_items(schematic: &Schematic, settings: &SchematicSettings) -> Vec<Vec<Connected>> {
    with_graph(schematic, settings, |graph| {
        let mut sheets = Vec::new();
        for sheet in 0..graph.design.sheets.len() {
            let index = graph.design.sheets[sheet].screen;
            let screen = graph.design.screen(index);
            let mut connected = Vec::new();
            for (at, entry) in graph.table.items.iter().enumerate().filter(|(_, entry)| entry.screen == index) {
                let Some(conn) = graph.connection(at, sheet) else { continue };
                let id = match &screen.items[entry.index] {
                    SchItem::Symbol(symbol) => symbol.pins[entry.sub].uuid,
                    SchItem::Sheet(sheet) => sheet.pins[entry.sub].uuid,
                    other => other.uuid(),
                };
                connected.push(Connected { id, net: graph.conns.name(conn, false).to_owned(), sheet_pin: entry.ty == ItemType::SheetPin });
            }
            sheets.push(connected);
        }
        sheets
    })
}

fn all_members(graph: &ConnectionGraph, conn: usize) -> Vec<usize> {
    let members = graph.conns.members(conn);
    let mut out = members.clone();
    for member in members {
        if graph.conns.is_bus(member) {
            out.extend(graph.conns.members(member));
        }
    }
    out
}

fn connection_names(graph: &ConnectionGraph, sheet: usize, selected: &str, highlight_bus_members: bool) -> HashSet<String> {
    let mut names = HashSet::new();
    if selected.is_empty() {
        return names;
    }
    names.insert(selected.to_owned());
    let subgraphs = graph.net_name_to_subgraphs.get(selected).cloned().unwrap_or_default();
    let found = subgraphs.iter().copied().find(|&sg| {
        let subgraph = &graph.subgraphs[sg];
        subgraph.sheet == sheet && subgraph.driver_connection.is_some_and(|conn| graph.conns.name(conn, false) == selected)
    });
    if let (Some(sg), true) = (found, highlight_bus_members) {
        for &item in &graph.subgraphs[sg].items {
            if let Some(conn) = graph.connection(item, sheet) {
                names.extend(all_members(graph, conn).into_iter().map(|member| graph.conns.name(member, false).to_owned()));
            }
        }
    }
    for sg in subgraphs {
        for (_, bus_subgraphs) in &graph.subgraphs[sg].bus_parents {
            names.extend(bus_subgraphs.iter().map(|&bus_sg| graph.subgraph_net_name(bus_sg)));
        }
    }
    names
}

fn graph_highlight(graph: &ConnectionGraph, sheet: usize, selected: &str, highlight_bus_members: bool) -> NetHighlight {
    let names = connection_names(graph, sheet, selected, highlight_bus_members);
    let design = graph.design;
    let screen_index = design.sheets[sheet].screen;
    let screen = design.screen(screen_index);
    let lit = |id: usize| graph.connection(id, sheet).is_some_and(|conn| names.contains(graph.conns.name(conn, false)));
    let mut out = NetHighlight::default();
    for (index, item) in screen.items.iter().enumerate() {
        let Some(first) = graph.table.first[screen_index][index] else { continue };
        let ids: Vec<usize> = (first..graph.table.items.len())
            .take_while(|&id| graph.table.items[id].screen == screen_index && graph.table.items[id].index == index)
            .collect();
        match item {
            SchItem::Symbol(symbol) => {
                for &id in &ids {
                    if graph.table.items[id].ty == ItemType::Pin && lit(id) {
                        out.items.insert(symbol.pins[graph.table.items[id].sub].uuid);
                    }
                }
                let power = design.lib_symbol(screen_index, symbol).is_some_and(|lib| lib.power != PowerKind::Normal);
                if power && ids.first().is_some_and(|&id| lit(id)) {
                    for field in symbol.fields.iter().filter(|f| matches!(f.id, FieldId::Reference | FieldId::Value) && f.text.visible) {
                        out.fields.insert((symbol.uuid, field.id));
                    }
                }
            }
            SchItem::Sheet(sheet_item) => {
                for &id in &ids {
                    if lit(id) {
                        out.items.insert(sheet_item.pins[graph.table.items[id].sub].uuid);
                    }
                }
            }
            other => {
                if ids.first().is_some_and(|&id| lit(id)) {
                    out.items.insert(other.uuid());
                }
            }
        }
    }
    out
}
