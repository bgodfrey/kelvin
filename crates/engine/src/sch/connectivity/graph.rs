// Port of KiCad 10.0.8 eeschema/connection_graph.cpp: CONNECTION_SUBGRAPH, Recalculate, updateItemConnectivity,
// buildItemSubGraphs, collectAllDriverValues, generateGlobalPowerPinSubGraphs and
// generateBusAliasMembers.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::V2;
use crate::geom::stl_unordered_map::{StlUnorderedMap, hash_int, hash_wstring};
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;
use crate::sch::std_sort;

use super::connection::{ConnId, ConnectionType, Connections, DriverKind, NO_NET};
use super::design::Design;
use super::grid::SegmentGrid;
use super::items::{GraphItem, ItemId, ItemTable, ItemType, PinData, default_net_name, is_point_on_segment, symbol_pins, test_segment_hit};

pub type SgId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EndType {
    Wire,
    Bus,
    Junction,
    Pin,
    Label,
    WireEntry,
    SheetLabel,
    NoConnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Invalid = -1,
    None = 0,
    Pin,
    SheetPin,
    HierLabel,
    LocalLabel,
    LocalPowerPin,
    GlobalPowerPin,
    Global,
}

#[derive(Debug, Clone, Default)]
pub struct Subgraph {
    pub dirty: bool,
    pub absorbed: bool,
    pub is_bus_member: bool,
    pub absorbed_by: Option<SgId>,
    pub absorbed_subgraphs: BTreeSet<SgId>,
    pub code: i64,
    pub multiple_drivers: bool,
    pub strong_driver: bool,
    pub local_driver: bool,
    pub bus_entry: Option<ItemId>,
    pub drivers: BTreeSet<ItemId>,
    pub bus_neighbors: Vec<(ConnId, Vec<SgId>)>,
    pub bus_parents: Vec<(ConnId, Vec<SgId>)>,
    pub hier_pins: BTreeSet<ItemId>,
    pub hier_ports: BTreeSet<ItemId>,
    pub hier_parent: Option<SgId>,
    pub hier_children: Vec<SgId>,
    pub driver: Option<ItemId>,
    pub items: BTreeSet<ItemId>,
    pub no_connect: Option<ItemId>,
    pub sheet: usize,
    pub driver_connection: Option<ConnId>,
    pub name_cache: HashMap<ItemId, String>,
}

pub fn insert_unique<T: PartialEq>(list: &mut Vec<T>, value: T) {
    if !list.contains(&value) {
        list.push(value);
    }
}

pub fn map_entry<K: PartialEq + Copy, V: Default>(map: &mut Vec<(K, V)>, key: K) -> &mut V {
    let at = map.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
        map.push((key, V::default()));
        map.len() - 1
    });
    &mut map[at].1
}

pub(super) fn bus_prefix_only(name: &str) -> String {
    let prefix = name.split_once('[').map_or(name, |(prefix, _)| prefix);
    format!("{prefix}[]")
}

pub struct ConnectionGraph<'a> {
    pub design: &'a Design<'a>,
    pub table: ItemTable,
    pub conns: Connections,
    pub subgraphs: Vec<Subgraph>,
    pub driver_subgraphs: Vec<SgId>,
    item_conns: Vec<Vec<(usize, ConnId)>>,
    connected: Vec<Vec<(usize, Vec<ItemId>)>>,
    candidate: Vec<bool>,
    m_items: Vec<ItemId>,
    pub(super) sheet_to_subgraphs: HashMap<usize, Vec<SgId>>,
    global_power_pins: Vec<(usize, ItemId)>,
    net_name_to_code: HashMap<String, i32>,
    pub(super) bus_name_to_code: HashMap<String, i32>,
    global_label_cache: HashMap<String, Vec<SgId>>,
    local_label_cache: BTreeMap<(usize, String), Vec<SgId>>,
    pub net_name_to_subgraphs: HashMap<String, Vec<SgId>>,
    item_to_subgraph: HashMap<ItemId, Vec<SgId>>,
    pub net_map: StlUnorderedMap<(String, i32), Vec<SgId>>,
    last_net_code: i32,
    pub(super) last_bus_code: i32,
    last_subgraph_code: i64,
    pub item_orders: Vec<Vec<usize>>,
    screen_lines: Vec<Vec<ItemId>>,
    line_grids: Vec<SegmentGrid>,
}

fn net_name_code_hash(key: &(String, i32)) -> u64 {
    hash_wstring(&key.0) ^ hash_int(key.1).wrapping_mul(19937)
}

impl<'a> ConnectionGraph<'a> {
    pub fn recalculate(
        design: &'a Design<'a>,
        table: ItemTable,
        aliases: HashMap<String, Vec<String>>,
        item_orders: Vec<Vec<usize>>,
    ) -> ConnectionGraph<'a> {
        let item_count = table.items.len();
        let sheet_paths = (0..design.sheets.len()).map(|s| design.path_human_readable(s, false, true)).collect();
        let mut screen_lines = vec![Vec::new(); design.schematic.screens.len()];
        for (id, item) in table.items.iter().enumerate() {
            if matches!(item.ty, ItemType::Wire | ItemType::Bus | ItemType::Notes) {
                screen_lines[item.screen].push(id);
            }
        }
        let line_grids = screen_lines
            .iter()
            .map(|lines| {
                SegmentGrid::new(lines.iter().map(|&id| {
                    let item = &table.items[id];
                    (item.start, item.end, item.pen_width / 2 + 1)
                }))
            })
            .collect();
        let mut graph = ConnectionGraph {
            design,
            table,
            conns: Connections { list: Vec::new(), sheet_paths, aliases, scratch: String::new(), no_net: NO_NET.into() },
            subgraphs: Vec::new(),
            driver_subgraphs: Vec::new(),
            item_conns: vec![Vec::new(); item_count],
            connected: vec![Vec::new(); item_count],
            candidate: vec![false; item_count],
            m_items: Vec::new(),
            sheet_to_subgraphs: HashMap::new(),
            global_power_pins: Vec::new(),
            net_name_to_code: HashMap::new(),
            bus_name_to_code: HashMap::new(),
            global_label_cache: HashMap::new(),
            local_label_cache: BTreeMap::new(),
            net_name_to_subgraphs: HashMap::new(),
            item_to_subgraph: HashMap::new(),
            net_map: StlUnorderedMap::new(net_name_code_hash),
            last_net_code: 1,
            last_bus_code: 1,
            last_subgraph_code: 1,
            item_orders,
            screen_lines,
            line_grids,
        };
        crate::trace::mark("graph: start");
        graph.mark_bus_junctions();
        for sheet in 0..design.sheets.len() {
            let entries = graph.sheet_items(sheet);
            graph.update_item_connectivity(sheet, &entries);
            graph.test_dangling_ends(sheet);
        }
        graph.build_connection_graph();
        graph
    }

    pub fn item(&self, id: ItemId) -> &GraphItem {
        &self.table.items[id]
    }

    pub fn subgraph_for_item(&self, item: ItemId) -> Option<SgId> {
        let mut id = *self.item_to_subgraph.get(&item)?.last()?;
        loop {
            let sg = &self.subgraphs[id];
            if !sg.absorbed {
                return Some(id);
            }
            id = sg.absorbed_by?;
        }
    }

    pub(super) fn label_cache_has(&self, name: &str, sheet: usize, local_name: &str) -> bool {
        self.global_label_cache.contains_key(name) || self.local_label_cache.contains_key(&(sheet, local_name.to_string()))
    }

    fn mark_bus_junctions(&mut self) {
        for id in 0..self.table.items.len() {
            let item = &self.table.items[id];
            if item.ty == ItemType::Junction {
                self.table.items[id].bus_junction = self.get_bus(item.screen, item.start).is_some();
            }
        }
    }

    fn sheet_items(&self, sheet: usize) -> Vec<usize> {
        let screen_index = self.design.sheets[sheet].screen;
        let screen = self.design.screen(screen_index);
        let first = &self.table.first[screen_index];
        self.item_orders[screen_index]
            .iter()
            .copied()
            .filter(|&i| match &screen.items[i] {
                SchItem::Line(_) => first[i].is_some_and(|id| matches!(self.item(id).ty, ItemType::Wire | ItemType::Bus)),
                SchItem::BusEntry(_) | SchItem::Junction(_) | SchItem::NoConnect(_) | SchItem::Label(_) => true,
                SchItem::Sheet(_) | SchItem::Symbol(_) => true,
                _ => false,
            })
            .collect()
    }

    pub fn connection(&self, item: ItemId, sheet: usize) -> Option<ConnId> {
        self.item_conns[item].iter().find(|(s, _)| *s == sheet).map(|(_, c)| *c)
    }

    fn connectable(&self, item: ItemId) -> bool {
        self.table.items[item].ty != ItemType::Notes
    }

    fn initialize_connection(&mut self, item: ItemId, sheet: usize) -> ConnId {
        let conn = match self.connection(item, sheet) {
            Some(conn) => {
                self.conns.reset(conn);
                conn
            }
            None => {
                let conn = self.conns.create(Some(item), sheet);
                self.item_conns[item].push((sheet, conn));
                conn
            }
        };
        self.conns.set_sheet(conn, sheet);
        conn
    }

    pub(super) fn get_or_init_connection(&mut self, item: ItemId, sheet: usize) -> Option<ConnId> {
        if !self.connectable(item) {
            return None;
        }
        Some(match self.connection(item, sheet) {
            Some(conn) => conn,
            None => self.initialize_connection(item, sheet),
        })
    }

    fn clear_connected_items(&mut self, item: ItemId, sheet: usize) {
        if let Some((_, list)) = self.connected[item].iter_mut().find(|(at, _)| *at == sheet) {
            list.clear();
        }
    }

    fn add_connection_to(&mut self, item: ItemId, sheet: usize, other: ItemId) {
        let sheets = &mut self.connected[item];
        let at = sheets.iter().position(|(at, _)| *at == sheet).unwrap_or_else(|| {
            sheets.reserve_exact(1);
            sheets.push((sheet, Vec::new()));
            sheets.len() - 1
        });
        let list = &mut sheets[at].1;
        if let Err(at) = list.binary_search(&other) {
            list.insert(at, other);
        }
    }

    pub fn connected_items(&self, item: ItemId, sheet: usize) -> &[ItemId] {
        self.connected[item].iter().find(|(at, _)| *at == sheet).map_or(&[], |(_, list)| list)
    }

    fn lines_near(&self, screen: usize, point: V2) -> impl Iterator<Item = ItemId> + '_ {
        self.line_grids[screen].near_of(&self.screen_lines[screen], point).copied()
    }

    pub(super) fn get_bus(&self, screen: usize, point: V2) -> Option<ItemId> {
        self.lines_near(screen, point).find(|&id| {
            let item = &self.table.items[id];
            item.ty == ItemType::Bus && item.line_hit_test(point, 1)
        })
    }

    pub(super) fn buses_and_wires_through(&self, screen: usize, point: V2) -> impl Iterator<Item = ItemId> + '_ {
        self.lines_near(screen, point).filter(move |&id| {
            let item = self.item(id);
            matches!(item.ty, ItemType::Wire | ItemType::Bus) && !item.is_end_point(point) && is_point_on_segment(item.start, item.end, point)
        })
    }

    fn driver_kind(&self, item: Option<ItemId>) -> DriverKind {
        let Some(item) = item else { return DriverKind::Other };
        let item = &self.table.items[item];
        match item.ty {
            ItemType::Label(LabelKind::Global) => DriverKind::GlobalLabel,
            ItemType::Pin => DriverKind::Pin { local_power: item.pin.as_ref().is_some_and(|p| p.is_local_power()) },
            _ => DriverKind::Other,
        }
    }

    pub(super) fn set_driver(&mut self, conn: ConnId, driver: Option<ItemId>) {
        let kind = self.driver_kind(driver);
        self.conns.set_driver(conn, driver, kind);
    }

    fn update_item_connectivity(&mut self, sheet: usize, entries: &[usize]) {
        let screen_index = self.design.sheets[sheet].screen;
        let screen = self.design.screen(screen_index);
        let mut connection_map: BTreeMap<V2, Vec<ItemId>> = BTreeMap::new();
        for &index in entries {
            match &screen.items[index] {
                SchItem::Sheet(sheet_item) => {
                    let Some(first) = self.table.first[screen_index][index] else { continue };
                    for id in first..first + sheet_item.pins.len() {
                        self.initialize_connection(id, sheet);
                        self.clear_connected_items(id, sheet);
                        connection_map.entry(self.table.items[id].start).or_default().push(id);
                        self.m_items.push(id);
                    }
                }
                SchItem::Symbol(symbol) => self.update_symbol_connectivity(sheet, screen_index, index, symbol, &mut connection_map),
                _ => {
                    let Some(id) = self.table.first[screen_index][index] else { continue };
                    self.update_generic_item_connectivity(sheet, id, &mut connection_map);
                    let GraphItem { ty, start: point, .. } = self.table.items[id];
                    match ty {
                        ItemType::Label(_) => {
                            let overlapping: Vec<ItemId> = self
                                .lines_near(screen_index, point)
                                .filter(|&other| {
                                    let o = self.item(other);
                                    matches!(o.ty, ItemType::Wire | ItemType::Bus | ItemType::Notes) && o.line_hit_test(point, -1)
                                })
                                .collect();
                            if overlapping.len() >= 2 {
                                connection_map.entry(point).or_default().extend(overlapping);
                            }
                        }
                        ItemType::Junction => {
                            connection_map.entry(point).or_default().extend(self.buses_and_wires_through(screen_index, point));
                        }
                        _ => {}
                    }
                }
            }
        }
        if crate::backplane::compatible() {
            // Forced by Backplane's KiCad 10.99 (eeschema/connectivity/conn_islands.cpp): a connection point inside a wire or bus touches it.
            for (&point, connection_vec) in connection_map.iter_mut() {
                connection_vec.extend(self.buses_and_wires_through(screen_index, point));
            }
        }
        for (point, mut connection_vec) in connection_map {
            connection_vec.sort_unstable();
            connection_vec.dedup();
            let bus_line = self.get_bus(screen_index, point);
            for &connected_item in &connection_vec {
                let connected = &mut self.table.items[connected_item];
                if connected.ty == ItemType::Junction {
                    connected.bus_junction = bus_line.is_some();
                }
                for &test_item in &connection_vec {
                    if test_item == connected_item {
                        continue;
                    }
                    let (a, b) = (self.item(connected_item), self.item(test_item));
                    let bus_connection_ok = match (a.ty, b.ty) {
                        (ItemType::BusWireEntry, other) | (other, ItemType::BusWireEntry) => bus_line.is_none() || other == ItemType::Bus,
                        _ => true,
                    };
                    if a.connection_propagates_to(b) && b.connection_propagates_to(a) && bus_connection_ok {
                        self.add_connection_to(connected_item, sheet, test_item);
                    }
                }
            }
        }
    }

    fn test_dangling_ends(&mut self, sheet: usize) {
        let screen_index = self.design.sheets[sheet].screen;
        let screen = self.design.screen(screen_index);
        let mut ends: Vec<(EndType, Option<ItemId>, V2)> = Vec::new();
        let mut labels: Vec<ItemId> = Vec::new();
        for &index in &self.item_orders[screen_index] {
            let Some(first) = self.table.first[screen_index][index] else { continue };
            let item = self.item(first);
            match &screen.items[index] {
                SchItem::Line(_) => {
                    let ty = match item.ty {
                        ItemType::Wire => EndType::Wire,
                        ItemType::Bus => EndType::Bus,
                        _ => continue,
                    };
                    ends.push((ty, Some(first), item.start));
                    ends.push((ty, Some(first), item.end));
                }
                SchItem::Label(_) => {
                    ends.push((EndType::Label, Some(first), item.start));
                    labels.push(first);
                }
                SchItem::Sheet(sheet_item) => {
                    for id in first..first + sheet_item.pins.len() {
                        ends.push((EndType::SheetLabel, Some(id), self.item(id).start));
                        labels.push(id);
                    }
                }
                SchItem::Symbol(symbol) => {
                    for pin in symbol_pins(&self.table, self.design, screen_index, index, symbol, sheet) {
                        ends.push((EndType::Pin, None, self.item(pin).start));
                    }
                }
                SchItem::Junction(_) => ends.push((EndType::Junction, None, item.start)),
                SchItem::NoConnect(_) => ends.push((EndType::NoConnect, Some(first), item.start)),
                SchItem::BusEntry(_) => {
                    ends.push((EndType::WireEntry, None, item.start));
                    ends.push((EndType::WireEntry, None, item.end));
                }
                _ => {}
            }
        }
        let mut by_pos = ends.clone();
        std_sort::sort_by(&mut by_pos, |a, b| if a.2.y != b.2.y { a.2.y < b.2.y } else { a.2.x < b.2.x });
        ends.sort_by_key(|&(ty, _, _)| ty);
        let line_pairs = [EndType::Bus, EndType::Wire].map(|wanted| {
            let segments: Vec<(Option<ItemId>, V2, V2)> = ends
                .as_chunks::<2>()
                .0
                .iter()
                .filter(|[(ty, _, _), _]| *ty == wanted)
                .map(|&[(_, line, start), (_, _, end)]| (line, start, end))
                .collect();
            let grid = SegmentGrid::new(segments.iter().map(|&(_, start, end)| (start, end, 1)));
            (segments, grid)
        });
        for label in labels {
            let position = self.item(label).start;
            let mut pin_or_no_connect = false;
            let start = by_pos.partition_point(|&(_, _, p)| (p.y, p.x) < (position.y, position.x));
            for &(ty, item, _) in by_pos[start..].iter().take_while(|&&(_, _, p)| p == position) {
                if item == Some(label) {
                    continue;
                }
                match ty {
                    EndType::Pin => pin_or_no_connect = true,
                    EndType::NoConnect | EndType::Label | EndType::SheetLabel => {
                        pin_or_no_connect = ty == EndType::NoConnect;
                        self.add_connection_to(label, sheet, item.expect("a label end names its item"));
                    }
                    _ => {}
                }
                if pin_or_no_connect {
                    break;
                }
            }
            if pin_or_no_connect {
                continue;
            }
            for (segments, grid) in &line_pairs {
                let hit = grid.near_of(segments, position).find(|&&(_, start, end)| test_segment_hit(position, start, end, 1));
                if let Some(&(Some(line), ..)) = hit {
                    self.add_connection_to(label, sheet, line);
                    self.add_connection_to(line, sheet, label);
                    break;
                }
            }
        }
    }

    fn update_symbol_connectivity(
        &mut self,
        sheet: usize,
        screen: usize,
        index: usize,
        symbol: &crate::sch::symbol::Symbol,
        connection_map: &mut BTreeMap<V2, Vec<ItemId>>,
    ) {
        let pins = symbol_pins(&self.table, self.design, screen, index, symbol, sheet);
        let mut pin_number_map: BTreeMap<String, Vec<ItemId>> = BTreeMap::new();
        for &pin in &pins {
            self.m_items.push(pin);
            let conn = self.initialize_connection(pin, sheet);
            self.update_pin(sheet, pin, conn);
            let item = self.item(pin);
            connection_map.entry(item.start).or_default().push(pin);
            let number = item.pin.as_ref().expect("a pin item has pin data").number.clone();
            pin_number_map.entry(number).or_default().push(pin);
        }
        let link = |graph: &mut ConnectionGraph, group: &[ItemId]| {
            let mut rest = group;
            while let Some((&a, others)) = rest.split_first() {
                for &b in others {
                    graph.add_connection_to(a, sheet, b);
                    graph.add_connection_to(b, sheet, a);
                }
                rest = others;
            }
        };
        let Some(lib) = self.design.lib_symbol(screen, symbol) else { return };
        if lib.duplicate_pin_numbers_are_jumpers {
            for group in pin_number_map.values() {
                link(self, group);
            }
        }
        let first = self.table.first[screen][index];
        for group in &lib.jumper_pin_groups {
            let mut members: Vec<ItemId> = Vec::new();
            for number in group {
                let all = first.map(|f| f..f + symbol.pins.len()).into_iter().flatten();
                let pin = |id: ItemId| self.item(id).pin.as_ref();
                let found = all
                    .into_iter()
                    .find(|&id| pin(id).is_some_and(|p| &p.number == number))
                    .or_else(|| pins.iter().copied().find(|&id| pin(id).is_some_and(|p| p.stacked_numbers().contains(number))));
                if let Some(found) = found {
                    insert_unique(&mut members, found);
                }
            }
            link(self, &members);
        }
    }

    fn update_pin(&mut self, sheet: usize, pin: ItemId, conn: ConnId) {
        self.conns.set_type(conn, ConnectionType::Net);
        let name = default_net_name(&self.table, self.design, pin, sheet, false);
        self.clear_connected_items(pin, sheet);
        if self.item(pin).pin.as_ref().is_some_and(PinData::is_global_power) {
            self.conns.set_name(conn, &name);
            self.global_power_pins.push((sheet, pin));
        }
    }

    fn update_generic_item_connectivity(&mut self, sheet: usize, item: ItemId, connection_map: &mut BTreeMap<V2, Vec<ItemId>>) {
        self.clear_connected_items(item, sheet);
        self.m_items.push(item);
        let conn = self.initialize_connection(item, sheet);
        let graph_item = &self.table.items[item];
        match graph_item.ty {
            ItemType::Wire | ItemType::BusWireEntry => self.conns.set_type(conn, ConnectionType::Net),
            ItemType::Bus => self.conns.set_type(conn, ConnectionType::Bus),
            _ => {}
        }
        for point in graph_item.connection_points() {
            connection_map.entry(point).or_default().push(item);
        }
    }

    fn build_item_subgraphs(&mut self) {
        for item in self.m_items.clone() {
            let mut ordered = self.item_conns[item].clone();
            ordered.sort_by_key(|(sheet, _)| *sheet);
            for (sheet, conn) in ordered {
                if self.conns.get(conn).subgraph_code != 0 {
                    continue;
                }
                let (sg, code) = self.new_subgraph(Subgraph { sheet, ..Subgraph::default() });
                self.add_item(sg, item);
                self.conns.list[conn].subgraph_code = code;
                self.item_to_subgraph.entry(item).or_default().push(sg);
                let mut memberlist: Vec<ItemId> = Vec::new();
                self.gather_connected_items(item, sheet, &mut memberlist);
                let mut visited = 0;
                while let Some(&connected_item) = memberlist.get(visited) {
                    visited += 1;
                    if self.item(connected_item).ty == ItemType::NoConnect {
                        self.subgraphs[sg].no_connect = Some(connected_item);
                    }
                    let Some(connected_conn) = self.connection(connected_item, sheet) else { continue };
                    let connected_code = &mut self.conns.list[connected_conn].subgraph_code;
                    if *connected_code == 0 {
                        *connected_code = code;
                        self.item_to_subgraph.entry(connected_item).or_default().push(sg);
                        self.add_item(sg, connected_item);
                        self.gather_connected_items(connected_item, sheet, &mut memberlist);
                    }
                }
                for connected_item in memberlist {
                    self.candidate[connected_item] = false;
                }
                self.subgraphs[sg].dirty = true;
            }
        }
    }

    fn new_subgraph(&mut self, subgraph: Subgraph) -> (SgId, i64) {
        let code = self.last_subgraph_code;
        self.last_subgraph_code += 1;
        self.subgraphs.push(Subgraph { code, ..subgraph });
        (self.subgraphs.len() - 1, code)
    }

    fn gather_connected_items(&mut self, item: ItemId, sheet: usize, memberlist: &mut Vec<ItemId>) {
        let Some(slot) = self.connected[item].iter().position(|(at, _)| *at == sheet) else { return };
        let connected = std::mem::take(&mut self.connected[item][slot].1);
        memberlist.extend(connected.iter().copied().filter(|&other| self.get_items(other, sheet)));
        self.connected[item][slot].1 = connected;
    }

    fn get_items(&mut self, item: ItemId, sheet: usize) -> bool {
        let conn = self.get_or_init_connection(item, sheet);
        let unique = !self.candidate[item];
        if let Some(conn) = conn
            && self.conns.get(conn).subgraph_code == 0
        {
            self.candidate[item] = true;
        }
        unique && conn.is_some_and(|conn| self.conns.get(conn).subgraph_code == 0)
    }

    pub(super) fn add_item(&mut self, sg: SgId, item: ItemId) {
        // Forced by Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/connectivity/conn_facts.cpp: a pin of a part outside the netlist names no net.
        let names_nothing = crate::backplane::compatible() && self.table.items[item].ty == ItemType::Pin && self.driver_priority(Some(item)) == Priority::None;
        let subgraph = &mut self.subgraphs[sg];
        let graph_item = &self.table.items[item];
        subgraph.items.insert(item);
        if graph_item.is_driver() && !names_nothing {
            subgraph.drivers.insert(item);
        }
        match graph_item.ty {
            ItemType::SheetPin => {
                subgraph.hier_pins.insert(item);
            }
            ItemType::Label(LabelKind::Hierarchical) => {
                subgraph.hier_ports.insert(item);
            }
            _ => {}
        }
    }

    fn collect_all_driver_values(&mut self) {
        for sg in self.driver_subgraphs.clone() {
            let conn = self.driver_conn(sg);
            let full_name = self.conns.name(conn, false).to_string();
            if self.conns.kind(conn) == ConnectionType::Bus {
                self.net_name_to_subgraphs.entry(bus_prefix_only(&full_name)).or_default().push(sg);
            }
            self.net_name_to_subgraphs.entry(full_name).or_default().push(sg);
            let subgraph = &mut self.subgraphs[sg];
            subgraph.dirty = true;
            if subgraph.strong_driver {
                let driver = subgraph.driver.expect("a driven subgraph has a driver");
                let sheet = subgraph.sheet;
                let name = self.conns.name(conn, true).to_string();
                let item = &self.table.items[driver];
                match item.ty {
                    ItemType::Label(LabelKind::Local | LabelKind::Hierarchical) => {
                        self.local_label_cache.entry((sheet, name)).or_default().push(sg);
                    }
                    ItemType::Label(LabelKind::Global) => self.global_label_cache.entry(name).or_default().push(sg),
                    ItemType::Pin => {
                        let pin = item.pin.as_ref().expect("pin data");
                        if pin.is_global_power() {
                            self.global_label_cache.entry(name).or_default().push(sg);
                        } else if pin.is_local_power() {
                            self.local_label_cache.entry((sheet, name)).or_default().push(sg);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn generate_global_power_pin_subgraphs(&mut self) {
        let key = |&(sheet, pin): &(usize, ItemId)| {
            let item = self.item(pin);
            let symbol = self.design.symbol(item.screen, item.index);
            let reference = self.design.symbol_ref(item.screen, symbol, sheet, false);
            (&self.design.sheets[sheet].path, reference, &item.pin.as_ref().expect("pin data").number)
        };
        let mut keyed: Vec<_> = self.global_power_pins.iter().map(|p| (key(p), *p)).collect();
        keyed.sort_by(|((pa, ra, na), _), ((pb, rb, nb), _)| pa.cmp(pb).then_with(|| wx_cmp(ra, rb)).then_with(|| wx_cmp(na, nb)));
        let pins: Vec<(usize, ItemId)> = keyed.into_iter().map(|(_, pin)| pin).collect();
        let mut by_code: HashMap<i32, SgId> = HashMap::new();
        for (sheet, pin) in pins {
            let lib_global = self.item(pin).pin.as_ref().expect("pin data").lib_parent_global_power();
            if !self.connected_items(pin, sheet).is_empty() && !lib_global {
                continue;
            }
            let Some(conn) = self.get_or_init_connection(pin, sheet) else { continue };
            if self.conns.get(conn).subgraph_code > 0 {
                continue;
            }
            let item = &self.table.items[pin];
            if lib_global {
                let symbol = self.design.symbol(item.screen, item.index);
                self.conns.set_name(conn, &self.design.symbol_value(item.screen, symbol, sheet));
            } else {
                self.conns.set_name(conn, &item.pin.as_ref().expect("pin data").shown_name);
            }
            let code = self.assign_new_net_code(conn);
            let sg = match by_code.get(&code) {
                Some(&sg) => {
                    self.add_item(sg, pin);
                    sg
                }
                None => {
                    let (sg, _) = self.new_subgraph(Subgraph { sheet, ..Subgraph::default() });
                    self.add_item(sg, pin);
                    self.resolve_drivers(sg);
                    let net_name = self.subgraph_net_name(sg);
                    self.net_map_push((net_name, code), sg);
                    self.driver_subgraphs.push(sg);
                    by_code.insert(code, sg);
                    sg
                }
            };
            self.conns.list[conn].subgraph_code = self.subgraphs[sg].code;
        }
    }

    pub(super) fn net_map_push(&mut self, key: (String, i32), sg: SgId) {
        self.net_map.entry(key, Vec::new).push(sg);
    }

    fn generate_bus_alias_members(&mut self) {
        let mut new_subgraphs = Vec::new();
        for sg in self.driver_subgraphs.clone() {
            for item in self.all_bus_labels(sg) {
                let sheet = self.subgraphs[sg].sheet;
                let dummy = self.conns.create(Some(item), sheet);
                let text = self.design.field_shown_text(&self.item(item).text, sheet);
                self.conns.configure_from_label(dummy, &text);
                for member in self.conns.members(dummy) {
                    if !self.conns.is_net(member) {
                        continue;
                    }
                    let name = self.conns.full_local_name(member);
                    let new_conn = self.conns.create(Some(item), sheet);
                    self.conns.set_name(new_conn, &name);
                    self.conns.set_type(new_conn, ConnectionType::Net);
                    let code = self.assign_new_net_code(new_conn);
                    let (new_sg, _) = self.new_subgraph(Subgraph {
                        driver_connection: Some(new_conn),
                        sheet,
                        is_bus_member: true,
                        strong_driver: true,
                        ..Subgraph::default()
                    });
                    let net_name = self.subgraph_net_name(new_sg);
                    self.net_map_push((net_name, code), new_sg);
                    self.net_name_to_subgraphs.entry(name).or_default().push(new_sg);
                    new_subgraphs.push(new_sg);
                }
            }
        }
        self.driver_subgraphs.extend(new_subgraphs);
    }

    fn all_bus_labels(&self, sg: SgId) -> Vec<ItemId> {
        let subgraph = &self.subgraphs[sg];
        subgraph
            .drivers
            .iter()
            .copied()
            .filter(|&item| {
                matches!(self.item(item).ty, ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical))
                    && self.connection(item, subgraph.sheet).is_some_and(|c| self.conns.is_bus(c))
            })
            .collect()
    }

    pub fn subgraph_net_name(&self, sg: SgId) -> String {
        let subgraph = &self.subgraphs[sg];
        let Some(driver) = subgraph.driver else { return String::new() };
        if subgraph.dirty {
            return String::new();
        }
        match self.connection(driver, subgraph.sheet) {
            Some(conn) => self.conns.name(conn, false).to_string(),
            None => String::new(),
        }
    }

    pub(super) fn get_or_create_net_code(&mut self, name: &str) -> i32 {
        if let Some(&code) = self.net_name_to_code.get(name) {
            return code;
        }
        let code = self.last_net_code;
        self.last_net_code += 1;
        self.net_name_to_code.insert(name.to_string(), code);
        code
    }

    pub(super) fn assign_new_net_code(&mut self, conn: ConnId) -> i32 {
        let name = self.conns.name(conn, false).to_string();
        let code = self.get_or_create_net_code(&name);
        self.conns.list[conn].net_code = code;
        code
    }

    pub(super) fn assign_net_codes_to_bus(&mut self, conn: ConnId) {
        let mut to_check = self.conns.members(conn);
        let mut checked = 0;
        while let Some(&member) = to_check.get(checked) {
            checked += 1;
            if self.conns.is_bus(member) {
                to_check.extend(self.conns.members(member));
                continue;
            }
            self.assign_new_net_code(member);
        }
    }

    fn build_connection_graph(&mut self) {
        crate::trace::mark("graph: item connectivity");
        self.build_item_subgraphs();
        crate::trace::mark("graph: item subgraphs");
        self.resolve_all_drivers();
        crate::trace::mark("graph: resolve drivers");
        self.collect_all_driver_values();
        crate::trace::mark("graph: collect driver values");
        self.generate_global_power_pin_subgraphs();
        self.generate_bus_alias_members();
        crate::trace::mark("graph: power pins, bus aliases");
        self.process_subgraphs();
        crate::trace::mark("graph: process subgraphs");
        self.finish_connection_graph();
        crate::trace::mark("graph: finish");
    }
}

pub fn wx_less(a: &str, b: &str) -> bool {
    wx_cmp(a, b).is_lt()
}

pub fn wx_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
