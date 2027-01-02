// Port of KiCad 10.0.8 eeschema/sch_screen.cpp (TestDanglingEnds) with the UpdateDanglingState of eeschema/sch_line.cpp,
// sch_bus_entry.cpp (SCH_BUS_WIRE_ENTRY) and sch_label.cpp (SCH_LABEL_BASE, also for sheet pins), and the
// m_connected_bus_item part of CONNECTION_GRAPH::updateItemConnectivity in eeschema/connection_graph.cpp.

use std::collections::HashMap;

use crate::geom::V2;
use crate::sch::screen::SchItem;

use super::graph::ConnectionGraph;
use super::grid::SegmentGrid;
use super::items::{ItemId, ItemType, is_point_on_segment, symbol_pins, test_segment_hit};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum End {
    Wire,
    Bus,
    Junction,
    Pin,
    Label,
    WireEntry,
    SheetLabel,
    NoConnect,
}

pub struct Dangling {
    pub start: Vec<bool>,
    pub end: Vec<bool>,
    pub connected_bus_item: Vec<Option<ItemId>>,
}

impl ConnectionGraph<'_> {
    pub fn dangling(&self) -> Dangling {
        let count = self.table.items.len();
        let mut state = Dangling { start: vec![true; count], end: vec![true; count], connected_bus_item: vec![None; count] };
        let screens = self.design.schematic.screens.len();
        let mut items_of_screen: Vec<Vec<ItemId>> = vec![Vec::new(); screens];
        for (id, item) in self.table.items.iter().enumerate() {
            items_of_screen[item.screen].push(id);
        }
        for (screen, items) in items_of_screen.iter().enumerate() {
            let Some(sheet) = self.design.sheets.iter().rposition(|s| s.screen == screen) else { continue };
            self.screen_dangling(sheet, &mut state);
            self.connected_bus_items(screen, &mut state, items);
        }
        state
    }

    fn screen_dangling(&self, sheet: usize, state: &mut Dangling) {
        let screen_index = self.design.sheets[sheet].screen;
        let screen = self.design.screen(screen_index);
        let mut ends: Vec<(End, ItemId, V2)> = Vec::new();
        let mut updated: Vec<ItemId> = Vec::new();
        for &index in &self.item_orders[screen_index] {
            let Some(first) = self.table.first[screen_index][index] else { continue };
            let item = self.item(first);
            match &screen.items[index] {
                SchItem::Line(_) => {
                    let ty = match item.ty {
                        ItemType::Wire => End::Wire,
                        ItemType::Bus => End::Bus,
                        _ => continue,
                    };
                    ends.push((ty, first, item.start));
                    ends.push((ty, first, item.end));
                    updated.push(first);
                }
                SchItem::Label(_) => {
                    ends.push((End::Label, first, item.start));
                    updated.push(first);
                }
                SchItem::Sheet(sheet_item) => {
                    for id in first..first + sheet_item.pins.len() {
                        ends.push((End::SheetLabel, id, self.item(id).start));
                        updated.push(id);
                    }
                }
                SchItem::Symbol(symbol) => {
                    for pin in symbol_pins(&self.table, self.design, screen_index, index, symbol, sheet) {
                        ends.push((End::Pin, pin, self.item(pin).start));
                    }
                }
                SchItem::Junction(_) => ends.push((End::Junction, first, item.start)),
                SchItem::NoConnect(_) => ends.push((End::NoConnect, first, item.start)),
                SchItem::BusEntry(_) => {
                    ends.push((End::WireEntry, first, item.start));
                    ends.push((End::WireEntry, first, item.end));
                    updated.push(first);
                }
                _ => {}
            }
        }
        let mut by_pos = ends.clone();
        crate::sch::std_sort::sort_by(&mut by_pos, |a, b| if a.2.y != b.2.y { a.2.y < b.2.y } else { a.2.x < b.2.x });
        ends.sort_by_key(|&(ty, _, _)| ty);
        let at = |point: V2| {
            let start = by_pos.partition_point(|&(_, _, p)| (p.y, p.x) < (point.y, point.x));
            by_pos[start..].iter().take_while(move |&&(_, _, p)| p == point)
        };
        let segment_pairs = |wanted: End| -> Vec<(V2, V2)> {
            let pairs = ends.as_chunks::<2>().0.iter();
            pairs.filter(|[(ty, _, _), _]| *ty == wanted).map(|&[(_, _, from), (_, _, to)]| (from, to)).collect()
        };
        let (bus_pairs, wire_pairs) = (segment_pairs(End::Bus), segment_pairs(End::Wire));
        let bus_grid = SegmentGrid::new(bus_pairs.iter().map(|&(from, to)| (from, to, 1)));
        let wire_grid = SegmentGrid::new(wire_pairs.iter().map(|&(from, to)| (from, to, 1)));
        let kicad11 = self.design.schematic.kicad11_rules_note().is_some();
        for id in updated {
            let item = self.item(id);
            match item.ty {
                ItemType::Wire | ItemType::Bus => {
                    let wire = item.ty == ItemType::Wire;
                    let attaches = |&&(ty, other, _): &&(End, ItemId, V2)| {
                        other != id
                            && if wire { ty != End::Bus } else { ty != End::Wire && ty != End::Pin }
                    };
                    // Forced by Backplane's KiCad 10.99 (eeschema/connectivity/conn_islands.cpp, ClosesDangling): an end inside a line of its own kind touches it.
                    let inside_line = |point: V2| {
                        let (grid, pairs) = if wire { (&wire_grid, &wire_pairs) } else { (&bus_grid, &bus_pairs) };
                        crate::backplane::compatible()
                            && grid.near(point).map(|index| pairs[index as usize]).any(|(from, to)| point != from && point != to && is_point_on_segment(from, to, point))
                    };
                    let dangling = |point| {
                        !at(point).any(|e| attaches(&e))
                            && !inside_line(point)
                            && !(kicad11 && self.buses_and_wires_through(screen_index, point).any(|other| self.item(other).ty == item.ty))
                    };
                    state.start[id] = dangling(item.start);
                    state.end[id] = dangling(item.end);
                }
                ItemType::BusWireEntry => {
                    let wire_at = |point: V2| at(point).any(|&(ty, other, _)| ty == End::Wire && other != id);
                    let on_bus = |point: V2, excluded: Option<V2>| {
                        bus_grid.near_of(&bus_pairs, point).any(|&(from, to)| {
                            is_point_on_segment(from, to, point) && excluded.is_none_or(|excluded| !is_point_on_segment(from, to, excluded))
                        })
                    };
                    let (start_wire, end_wire) = (wire_at(item.start), item.end != item.start && wire_at(item.end));
                    let (start_bus, end_bus) = (on_bus(item.start, None), on_bus(item.end, Some(item.start)));
                    let (start, end) = if (start_wire && end_bus) || (end_wire && start_bus) {
                        (false, false)
                    } else if start_wire || start_bus {
                        (false, true)
                    } else if end_wire || end_bus {
                        (true, false)
                    } else {
                        (true, true)
                    };
                    state.start[id] = start;
                    state.end[id] = end;
                }
                _ => {
                    let mut dangling = true;
                    let mut pin_or_no_connect = false;
                    for &(ty, other, _) in at(item.start) {
                        if other == id {
                            continue;
                        }
                        match ty {
                            End::Pin | End::NoConnect => {
                                pin_or_no_connect = true;
                                dangling = false;
                            }
                            End::Label | End::SheetLabel => dangling = false,
                            _ => {}
                        }
                        if pin_or_no_connect {
                            break;
                        }
                    }
                    if !pin_or_no_connect {
                        let hits = |grid: &SegmentGrid, pairs: &[(V2, V2)]| {
                            grid.near_of(pairs, item.start).any(|&(from, to)| test_segment_hit(item.start, from, to, 1))
                        };
                        if hits(&bus_grid, &bus_pairs) || hits(&wire_grid, &wire_pairs) {
                            dangling = false;
                        }
                    }
                    state.start[id] = dangling;
                }
            }
        }
    }

    fn connected_bus_items(&self, screen: usize, state: &mut Dangling, screen_items: &[ItemId]) {
        let mut at_point: HashMap<V2, Vec<ItemId>> = HashMap::new();
        for &id in screen_items {
            let item = self.item(id);
            if item.ty == ItemType::Notes {
                continue;
            }
            let mut points = item.connection_points();
            points.dedup();
            for point in points {
                at_point.entry(point).or_default().push(id);
            }
        }
        for &entry in screen_items.iter().filter(|&&id| self.item(id).ty == ItemType::BusWireEntry) {
            let item = self.item(entry);
            let mut points = vec![item.start, item.end];
            points.sort();
            points.dedup();
            let mut connected = None;
            for point in points {
                let mut others = at_point.get(&point).into_iter().flatten().copied().filter(|&other| other != entry).peekable();
                let bus_line = self.get_bus(screen, point);
                if others.peek().is_none() && bus_line.is_some() {
                    connected = bus_line;
                }
                if let Some(bus) = others.rfind(|&o| self.item(o).ty == ItemType::Bus) {
                    connected = Some(bus);
                }
                if connected.is_none() {
                    connected = bus_line;
                }
            }
            state.connected_bus_item[entry] = connected;
        }
    }
}
