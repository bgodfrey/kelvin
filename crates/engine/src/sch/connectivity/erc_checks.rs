// Port of KiCad 10.0.8 eeschema/connection_graph.cpp: CONNECTION_GRAPH::RunERC with its ercCheck* functions, and
// GetResolvedSubgraphName.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::sch::common::unescape_string;
use crate::sch::erc::describe::shown_text;
use crate::sch::erc::item::{ErcCode, ErcItem, ItemRef, Marker, Part};
use crate::sch::erc::screens::{SCH_DIRECTIVE_LABEL_T, SCH_GLOBAL_LABEL_T, SCH_HIER_LABEL_T, SCH_SHEET_T, Screens};
use crate::sch::erc::settings::ErcSettings;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::PinType;
use crate::sch::screen::SchItem;

use super::connection::{ConnId, escape_net_name, is_bus_label};
use super::dangling::Dangling;
use super::graph::{ConnectionGraph, Priority, SgId, Subgraph};
use super::items::{ItemId, ItemType, PinData};

struct Run<'s> {
    settings: &'s ErcSettings,
    dangling: &'s Dangling,
    screens: &'s mut Screens,
    no_connect_nets: std::collections::HashMap<String, (usize, usize)>,
}

impl Run<'_> {
    fn enabled(&self, code: ErcCode) -> bool {
        self.settings.is_test_enabled(code)
    }

    fn add(&mut self, item: ErcItem, position: V2, screen: usize) {
        self.screens.add(Marker { item, position, screen, excluded: false, comment: String::new() });
    }
}

impl ConnectionGraph<'_> {
    pub fn run_erc(&mut self, settings: &ErcSettings, dangling: &Dangling, screens: &mut Screens) {
        let mut run = Run { settings, dangling, screens, no_connect_nets: std::collections::HashMap::new() };
        let mut seen_drivers = BTreeSet::new();
        for sg in 0..self.subgraphs.len() {
            let subgraph = &self.subgraphs[sg];
            if subgraph.absorbed || subgraph.driver.is_some_and(|driver| !seen_drivers.insert(driver)) {
                continue;
            }
            if run.enabled(ErcCode::DriverConflict) {
                self.erc_check_multiple_drivers(sg, &mut run);
            }
            self.resolve_drivers(sg);
            if run.enabled(ErcCode::BusToNetConflict) {
                self.erc_check_bus_to_net_conflicts(sg, &mut run);
            }
            if run.enabled(ErcCode::BusEntryConflict) {
                self.erc_check_bus_to_bus_entry_conflicts(sg, &mut run);
            }
            if run.enabled(ErcCode::BusToBusConflict) && self.design.schematic.kicad11_rules_note().is_none() {
                self.erc_check_bus_to_bus_conflicts(sg, &mut run);
            }
            if run.enabled(ErcCode::WireDangling) {
                self.erc_check_floating_wires(sg, &mut run);
            }
            if run.enabled(ErcCode::UnconnectedWireEndpoint) {
                self.erc_check_dangling_wire_endpoints(sg, &mut run);
            }
            if run.enabled(ErcCode::NoconnectConnected) || run.enabled(ErcCode::NoconnectNotConnected) || run.enabled(ErcCode::PinNotConnected) {
                self.erc_check_no_connects(sg, &mut run);
            }
            if run.enabled(ErcCode::LabelNotConnected) || run.enabled(ErcCode::LabelSinglePin) {
                self.erc_check_labels(sg, &mut run);
            }
        }
        if run.enabled(ErcCode::LabelNotConnected) {
            self.erc_check_directive_labels(&mut run);
        }
        if run.enabled(ErcCode::HierachicalLabel) || run.enabled(ErcCode::PinNotConnected) {
            self.erc_check_hier_sheets(&mut run);
        }
        if run.enabled(ErcCode::SingleGlobalLabel) {
            self.erc_check_single_global_label(&mut run);
        }
    }

    pub fn item_ref(&self, id: ItemId) -> ItemRef {
        let item = self.item(id);
        let part = match item.ty {
            ItemType::Pin => Part::Pin(item.sub),
            ItemType::SheetPin => Part::SheetPin(item.sub),
            _ => Part::Whole,
        };
        ItemRef { screen: item.screen, index: item.index, part }
    }

    fn sheet_screen_index(&self, sheet: usize) -> usize {
        self.design.sheets[sheet].screen
    }

    pub fn resolved_subgraph_name(&self, sg: SgId) -> String {
        self.net_name_to_subgraphs
            .iter()
            .find(|(_, subgraphs)| subgraphs.contains(&sg))
            .map_or_else(|| self.subgraph_net_name(sg), |(name, _)| name.clone())
    }

    fn erc_check_multiple_drivers(&mut self, sg: SgId, run: &mut Run) {
        let Subgraph { multiple_drivers: true, driver: Some(primary), sheet, .. } = self.subgraphs[sg] else { return };
        for driver in self.subgraphs[sg].drivers.clone() {
            if driver == primary {
                continue;
            }
            let item = self.item(driver);
            let named = matches!(item.ty, ItemType::Label(LabelKind::Global | LabelKind::Hierarchical | LabelKind::Local))
                || (item.ty == ItemType::Pin && item.pin.as_ref().is_some_and(|p| p.is_power()));
            if !named {
                continue;
            }
            let primary_name = self.name_for_driver(sg, primary);
            let secondary_name = self.name_for_driver(sg, driver);
            if primary_name == secondary_name {
                continue;
            }
            let message = format!(
                "Both {primary_name} and {secondary_name} are attached to the same items; {primary_name} will be used in the netlist"
            );
            let erc = ErcItem::new(ErcCode::DriverConflict)
                .items(Some(self.item_ref(primary)), Some(self.item_ref(driver)))
                .sheet_specific(sheet)
                .sheets(sheet, Some(sheet))
                .message(message);
            run.add(erc, self.item(driver).start, self.sheet_screen_index(sheet));
            return;
        }
    }

    fn erc_check_bus_to_net_conflicts(&self, sg: SgId, run: &mut Run) {
        let Subgraph { sheet, ref items, .. } = self.subgraphs[sg];
        let (mut net_item, mut bus_item) = (None, None);
        for &id in items {
            let item = self.item(id);
            let is_bus = match item.ty {
                ItemType::Wire | ItemType::Bus | ItemType::Notes => item.ty == ItemType::Bus,
                ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical) => {
                    is_bus_label(&escape_net_name(&shown_text(self.design, &item.text, sheet)))
                }
                ItemType::SheetPin => {
                    let child = self.design.child_sheet(sheet, (item.screen, item.index)).unwrap_or(sheet);
                    is_bus_label(&escape_net_name(&shown_text(self.design, &item.text, child)))
                }
                _ => continue,
            };
            if is_bus {
                bus_item.get_or_insert(id);
            } else {
                net_item.get_or_insert(id);
            }
        }
        if let (Some(net), Some(bus)) = (net_item, bus_item) {
            let erc = ErcItem::new(ErcCode::BusToNetConflict).sheet_specific(sheet).items(Some(self.item_ref(net)), Some(self.item_ref(bus)));
            run.add(erc, self.item(net).start, self.sheet_screen_index(sheet));
        }
    }


    fn erc_check_bus_to_bus_conflicts(&self, sg: SgId, run: &mut Run) {
        let Subgraph { sheet, ref items, .. } = self.subgraphs[sg];
        let (mut label, mut port) = (None, None);
        for &id in items {
            let is_bus = || self.connection(id, sheet).is_some_and(|c| self.conns.is_bus(c));
            match self.item(id).ty {
                ItemType::Label(LabelKind::Global) if label.is_none() && is_bus() => label = Some(id),
                ItemType::SheetPin | ItemType::Label(LabelKind::Hierarchical) if port.is_none() && is_bus() => port = Some(id),
                _ => {}
            }
        }
        let (Some(label), Some(port)) = (label, port) else { return };
        let (Some(label_conn), Some(port_conn)) = (self.connection(label, sheet), self.connection(port, sheet)) else { return };
        let port_members = &self.conns.get(port_conn).members;
        let matched = self.conns.get(label_conn).members.iter().any(|&member| {
            port_members.iter().any(|&test| test != member && self.conns.name(member, false) == self.conns.name(test, false))
        });
        if !matched {
            let erc = ErcItem::new(ErcCode::BusToBusConflict).sheet_specific(sheet).items(Some(self.item_ref(label)), Some(self.item_ref(port)));
            run.add(erc, self.item(label).start, self.sheet_screen_index(sheet));
        }
    }

    fn erc_check_bus_to_bus_entry_conflicts(&mut self, sg: SgId, run: &mut Run) {
        let subgraph = &self.subgraphs[sg];
        let Some(driver_conn) = subgraph.driver_connection else { return };
        let (sheet, driver) = (subgraph.sheet, subgraph.driver);
        let Some(entry) = subgraph.items.iter().copied().find(|&id| self.item(id).ty == ItemType::BusWireEntry) else { return };
        let Some(wire) = run.dangling.connected_bus_item[entry] else { return };
        let (Some(entry_conn), Some(wire_conn)) = (self.connection(entry, sheet), self.connection(wire, sheet)) else { return };
        let mut test_names = BTreeSet::from([self.conns.full_local_name(entry_conn)]);
        let base_name = self.design.path_human_readable(sheet, false, false);
        for driver in subgraph.drivers.clone() {
            test_names.insert(format!("{base_name}{}", self.name_for_driver(sg, driver)));
        }
        let named = |member: ConnId| test_names.contains(&self.conns.full_local_name(member));
        let is_member = self.conns.get(wire_conn).members.iter().any(|&member| {
            if self.conns.is_bus(member) { self.conns.get(member).members.iter().any(|&sub| named(sub)) } else { named(member) }
        });
        if is_member || self.driver_priority(driver) >= Priority::GlobalPowerPin {
            return;
        }
        let message = format!(
            "Net {} is graphically connected to bus {} but is not a member of that bus",
            unescape_string(self.conns.name(driver_conn, false)),
            unescape_string(self.conns.name(wire_conn, false))
        );
        let erc = ErcItem::new(ErcCode::BusEntryConflict)
            .sheet_specific(sheet)
            .items(Some(self.item_ref(entry)), Some(self.item_ref(wire)))
            .message(message);
        run.add(erc, self.item(entry).start, self.sheet_screen_index(sheet));
    }

    fn erc_check_no_connects(&self, sg: SgId, run: &mut Run) {
        let subgraph = &self.subgraphs[sg];
        let sheet = subgraph.sheet;
        let screen = self.sheet_screen_index(sheet);
        let kicad11 = self.design.schematic.kicad11_rules_note().is_some();
        let flag = if kicad11 {
            subgraph.items.iter().copied().find(|&id| self.item(id).ty == ItemType::NoConnect).or(subgraph.no_connect)
        } else {
            subgraph.no_connect
        };
        if let Some(no_connect) = flag {
            let net_name = self.resolved_subgraph_name(sg);
            let group = self.net_name_to_subgraphs.get(&net_name);
            let (unique_pins, unique_labels) = match group {
                Some(subgraphs) => *run.no_connect_nets.entry(net_name).or_insert_with(|| self.unique_pins_and_labels(subgraphs)),
                None => self.unique_pins_and_labels(&[sg]),
            };
            if kicad11 {
                self.check_flags(sg, unique_pins, unique_labels, run);
                return;
            }
            let pin = if group.is_some_and(|subgraphs| !subgraphs.contains(&sg)) {
                None
            } else {
                subgraph.items.iter().rev().find(|&&id| self.item(id).ty == ItemType::Pin).copied()
            };
            if !subgraph.hier_pins.is_empty() || !subgraph.hier_ports.is_empty() {
                let clean = subgraph.items.iter().all(|&id| {
                    !matches!(
                        self.item(id).ty,
                        ItemType::Pin | ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Directive)
                    )
                });
                if clean {
                    return;
                }
            }
            let no_connect_pos = self.table.items[no_connect].start;
            if subgraph.hier_pins.iter().chain(&subgraph.hier_ports).any(|&id| self.item(id).start == no_connect_pos) {
                return;
            }
            if self.nc_pin_at(screen, sheet, no_connect_pos) {
                return;
            }
            if unique_pins > 1 && run.enabled(ErcCode::NoconnectConnected) {
                let erc = ErcItem::new(ErcCode::NoconnectConnected).sheet_specific(sheet).sheets(sheet, None);
                let (erc, position) = match pin {
                    Some(pin) => (erc.items(Some(self.item_ref(pin)), Some(self.item_ref(no_connect))), self.item(pin).start),
                    None => (erc.item(self.item_ref(no_connect)), no_connect_pos),
                };
                run.add(erc, position, screen);
            }
            if unique_pins == 0 && unique_labels == 0 && run.enabled(ErcCode::NoconnectNotConnected) {
                let erc = ErcItem::new(ErcCode::NoconnectNotConnected).item(self.item_ref(no_connect)).sheet_specific(sheet).sheets(sheet, None);
                run.add(erc, no_connect_pos, screen);
            }
            return;
        }
        let mut has_other_connections = false;
        let mut pins: Vec<ItemId> = Vec::new();
        for &id in &subgraph.items {
            let item = self.item(id);
            if item.ty == ItemType::Pin {
                let data = self.pin_data(id);
                let parent_power = data.parent_global_power || data.parent_local_power;
                if !has_other_connections && !pins.is_empty() && !parent_power && pins.iter().any(|&other| !self.is_stacked(id, other)) {
                    has_other_connections = true;
                }
                pins.push(id);
            } else if self.driver_priority(Some(id)) != Priority::None {
                has_other_connections = true;
            }
        }
        let unpowered = |&&p: &&ItemId| self.pin_data(p).electrical == PinType::PowerIn && !self.pin_data(p).is_power();
        if let Some(&pin) = pins.iter().find(unpowered).or(pins.first()) {
            let data = self.pin_data(pin);
            let lib_parent_power = data.lib_parent_global_power() || data.lib_parent_local_power();
            if !has_other_connections
                && !data.is_power()
                && !lib_parent_power
                && let Some(conn) = self.connection(pin, sheet)
                && self.label_cache_has(self.conns.name(conn, false), sheet, self.conns.name(conn, true))
            {
                has_other_connections = true;
            }
            if !has_other_connections && !matches!(data.electrical, PinType::Nc | PinType::Nic) && run.enabled(ErcCode::PinNotConnected) {
                let erc = ErcItem::new(ErcCode::PinNotConnected).sheet_specific(sheet).sheets(sheet, None).item(self.item_ref(pin));
                run.add(erc, self.item(pin).start, screen);
            }
        }
        if pins.len() > 1 {
            for &test in &pins {
                let data = self.pin_data(test);
                let lib_parent_power = data.lib_parent_global_power() || data.lib_parent_local_power();
                if lib_parent_power && self.connected_items(test, sheet).is_empty() && run.enabled(ErcCode::PinNotConnected) {
                    let erc = ErcItem::new(ErcCode::PinNotConnected).sheet_specific(sheet).sheets(sheet, None).item(self.item_ref(test));
                    run.add(erc, self.item(test).start, screen);
                }
            }
        }
    }

    pub fn pin_data(&self, id: ItemId) -> &PinData {
        self.item(id).pin.as_ref().expect("a pin item has pin data")
    }

    fn check_flags(&self, sg: SgId, pin_count: usize, labels: usize, run: &mut Run) {
        let Subgraph { sheet, ref items, .. } = self.subgraphs[sg];
        let screen = self.sheet_screen_index(sheet);
        let code = match pin_count {
            0 if labels == 0 => ErcCode::NoconnectNotConnected,
            0 | 1 => return,
            _ => ErcCode::NoconnectConnected,
        };
        if !run.enabled(code) {
            return;
        }
        let mut seen = BTreeSet::new();
        for &start in items {
            if self.item(start).ty != ItemType::NoConnect || !seen.insert(start) {
                continue;
            }
            let mut pending = vec![start];
            let mut island = Vec::new();
            while let Some(id) = pending.pop() {
                island.push(id);
                pending.extend(self.connected_items(id, sheet).iter().copied().filter(|&other| seen.insert(other)));
            }
            let flag = island.iter().copied().filter(|&id| self.item(id).ty == ItemType::NoConnect)
                .min_by_key(|&id| self.design.screen(screen).items[self.item(id).index].uuid()).expect("island starts with a flag");
            let position = self.item(flag).start;
            if self.connection(flag, sheet).is_some_and(|c| self.conns.is_bus(c)) {
                continue;
            }
            let mut hierarchy = false;
            let mut attached = false;
            let mut clean = true;
            let mut pins = Vec::new();
            for id in island {
                let item = self.item(id);
                match item.ty {
                    ItemType::SheetPin | ItemType::Label(LabelKind::Hierarchical) => {
                        hierarchy = true;
                        attached |= item.start == position;
                    }
                    ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Directive) => clean = false,
                    ItemType::Pin => {
                        let pin = self.pin_data(id);
                        attached |= pin.electrical == PinType::Nc && item.start == position;
                        if pin.electrical != PinType::PowerOut || !(pin.parent_global_power || pin.parent_local_power) {
                            clean = false;
                            pins.push(id);
                        }
                    }
                    _ => {}
                }
            }
            if attached || (hierarchy && clean) {
                continue;
            }
            let pin = pins.into_iter().min_by_key(|&id| {
                let item = self.item(id);
                self.design.symbol(screen, item.index).pins[item.sub].uuid
            });
            let erc = ErcItem::new(code).sheet_specific(sheet).sheets(sheet, None);
            if let Some(pin) = pin.filter(|_| pin_count > 1) {
                run.add(erc.items(Some(self.item_ref(pin)), Some(self.item_ref(flag))), self.item(pin).start, screen);
            } else {
                run.add(erc.item(self.item_ref(flag)), position, screen);
            }
        }
    }

    fn unique_pins_and_labels(&self, subgraphs: &[SgId]) -> (usize, usize) {
        let kicad11 = self.design.schematic.kicad11_rules_note().is_some();
        let mut groups = std::collections::HashSet::new();
        let mut unique_pins: Vec<ItemId> = Vec::new();
        let mut unique_labels = 0;
        for &graph in subgraphs {
            for &id in &self.subgraphs[graph].items {
                match self.item(id).ty {
                    ItemType::Pin if kicad11 => {
                        let item = self.item(id);
                        let pin = self.pin_data(id);
                        if !pin.parent_global_power && !pin.parent_local_power {
                            let symbol = self.design.symbol(item.screen, item.index);
                            let joined = self.design.lib_symbol(item.screen, symbol).is_some_and(|lib| lib.duplicate_pin_numbers_are_jumpers);
                            let contact = if joined { V2::ZERO } else { item.start };
                            groups.insert((self.subgraphs[graph].sheet, item.index, &pin.number, contact, (pin.electrical == PinType::Nc).then_some(id)));
                        }
                    }
                    ItemType::Pin => {
                        if !unique_pins.iter().any(|&other| self.is_stacked(id, other)) {
                            unique_pins.push(id);
                        }
                    }
                    ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical) => unique_labels += 1,
                    _ => {}
                }
            }
        }
        (unique_pins.len() + groups.len(), unique_labels)
    }

    pub fn is_stacked(&self, a: ItemId, b: ItemId) -> bool {
        let (ia, ib, pa, pb) = (self.item(a), self.item(b), self.pin_data(a), self.pin_data(b));
        let passive_or_nic = |t: PinType| matches!(t, PinType::Passive | PinType::Nic);
        (ia.screen, ia.index) == (ib.screen, ib.index)
            && ia.start == ib.start
            && pa.shown_name == pb.shown_name
            && (pa.electrical == pb.electrical || passive_or_nic(pa.electrical) || passive_or_nic(pb.electrical))
    }

    fn nc_pin_at(&self, screen: usize, sheet: usize, point: V2) -> bool {
        self.design.screen(screen).items.iter().enumerate().any(|(index, item)| {
            let SchItem::Symbol(symbol) = item else { return false };
            let Some(first) = self.table.first[screen][index] else { return false };
            let unit = self.design.unit_selection(symbol, sheet);
            (first..first + symbol.pins.len())
                .map(|id| (self.item(id).start, self.pin_data(id)))
                .find(|&(start, pin)| !(pin.unit > 0 && pin.unit != unit) && start == point)
                .is_some_and(|(_, pin)| pin.electrical == PinType::Nc)
        })
    }

    fn erc_check_dangling_wire_endpoints(&self, sg: SgId, run: &mut Run) {
        let Subgraph { sheet, ref items, .. } = self.subgraphs[sg];
        let screen = self.sheet_screen_index(sheet);
        for &id in items {
            let item = self.item(id);
            let message = match item.ty {
                ItemType::Wire => "Unconnected wire endpoint",
                ItemType::BusWireEntry => "Unconnected wire to bus entry",
                _ => continue,
            };
            for (dangling, point) in [(run.dangling.start[id], item.start), (run.dangling.end[id], item.end)] {
                if dangling {
                    let erc = ErcItem::new(ErcCode::UnconnectedWireEndpoint).item(self.item_ref(id)).sheet_specific(sheet).message(message.to_string());
                    run.add(erc, point, screen);
                }
            }
        }
    }

    fn erc_check_floating_wires(&self, sg: SgId, run: &mut Run) {
        let subgraph = &self.subgraphs[sg];
        if subgraph.driver.is_some() {
            return;
        }
        let mut wires = subgraph.items.iter().copied().filter(|&id| matches!(self.item(id).ty, ItemType::Wire | ItemType::BusWireEntry));
        if let Some(first) = wires.next() {
            let erc = ErcItem::new(ErcCode::WireDangling).sheet_specific(subgraph.sheet).items(Some(self.item_ref(first)), wires.next().map(|w| self.item_ref(w)));
            run.add(erc, self.item(first).start, self.sheet_screen_index(subgraph.sheet));
        }
    }

    fn erc_check_labels(&mut self, sg: SgId, run: &mut Run) {
        let subgraph = &self.subgraphs[sg];
        let Some(driver_conn) = subgraph.driver_connection else { return };
        if self.conns.is_bus(driver_conn) {
            return;
        }
        let sheet = subgraph.sheet;
        let screen = self.sheet_screen_index(sheet);
        let mut has_nc = subgraph.no_connect.is_some();
        let count_pins = |graph: &ConnectionGraph, subgraph: &Subgraph| subgraph.items.iter().filter(|&&id| graph.item(id).ty == ItemType::Pin).count();
        let report = |run: &mut Run, graph: &ConnectionGraph, text: ItemId, code: ErcCode| {
            if run.enabled(code) {
                let erc = ErcItem::new(code).sheet_specific(sheet).item(graph.item_ref(text));
                run.add(erc, graph.item(text).start, screen);
            }
        };
        let pin_count = count_pins(self, subgraph);
        let mut label_map: BTreeMap<u8, Vec<ItemId>> = BTreeMap::new();
        for &id in &subgraph.items {
            let rank = match self.item(id).ty {
                ItemType::Label(LabelKind::Local) => 0,
                ItemType::Label(LabelKind::Global) => 1,
                ItemType::Label(LabelKind::Hierarchical) => 2,
                _ => continue,
            };
            label_map.entry(rank).or_default().push(id);
            if run.dangling.start[id] {
                report(run, self, id, ErcCode::LabelNotConnected);
                return;
            }
        }
        if label_map.is_empty() {
            return;
        }
        has_nc |= subgraph.bus_parents.iter().flat_map(|(_, parents)| parents).any(|&parent| {
            let mut chain = std::iter::successors(Some(&self.subgraphs[parent]), |s| s.hier_parent.map(|h| &self.subgraphs[h]));
            chain.any(|s| s.no_connect.is_some())
        });
        let net_name = self.resolved_subgraph_name(sg);
        if pin_count > 1 {
            return;
        }
        let in_hierarchy = |s: &Subgraph| !s.hier_pins.is_empty() || !s.hier_ports.is_empty();
        for (rank, labels) in label_map {
            for text in labels {
                let (mut all_pins, mut local_pins) = (pin_count, pin_count);
                let mut has_local_hierarchy = false;
                if in_hierarchy(&self.subgraphs[sg]) {
                    let ports = self.subgraphs[sg].hier_ports.clone();
                    let port_names: BTreeSet<String> = ports.into_iter().map(|port| self.name_for_driver(sg, port)).collect();
                    let subgraph = &self.subgraphs[sg];
                    has_local_hierarchy = subgraph.hier_pins.len() + port_names.len() > 1
                        || subgraph.bus_parents.iter().flat_map(|(_, parents)| parents).any(|&parent| {
                            let p = &self.subgraphs[parent];
                            p.sheet == sheet && in_hierarchy(p)
                        });
                }
                if let Some(neighbors) = self.net_name_to_subgraphs.get(&net_name) {
                    for &neighbor in neighbors {
                        if neighbor == sg {
                            continue;
                        }
                        let n = &self.subgraphs[neighbor];
                        if n.no_connect.is_some() {
                            has_nc = true;
                        }
                        let neighbor_pins = count_pins(self, n);
                        all_pins += neighbor_pins;
                        if n.sheet == sheet {
                            local_pins += neighbor_pins;
                            has_local_hierarchy |= in_hierarchy(n);
                        }
                    }
                }
                if all_pins == 1 && !has_nc {
                    report(run, self, text, ErcCode::LabelSinglePin);
                }
                if all_pins == 0 || (rank == 0 && local_pins == 0 && all_pins > 1 && !has_nc && !has_local_hierarchy) {
                    report(run, self, text, ErcCode::LabelNotConnected);
                }
            }
        }
    }

    fn erc_check_single_global_label(&self, run: &mut Run) {
        let mut label_data: BTreeMap<String, (usize, Option<ItemId>, usize)> = BTreeMap::new();
        for sheet in 0..self.design.sheets.len() {
            let screen = self.sheet_screen_index(sheet);
            for index in run.screens.items_of_type(screen, SCH_GLOBAL_LABEL_T) {
                let id = self.label_id(screen, index);
                let name = escape_net_name(&shown_text(self.design, &self.item(id).text, sheet));
                label_data
                    .entry(name)
                    .and_modify(|(count, item, last_sheet)| (*count, *item, *last_sheet) = (*count + 1, None, sheet))
                    .or_insert((1, Some(id), sheet));
            }
        }
        for (count, item, sheet) in label_data.into_values() {
            if count == 1
                && let Some(item) = item
            {
                let erc = ErcItem::new(ErcCode::SingleGlobalLabel).item(self.item_ref(item)).sheet_specific(sheet).sheets(sheet, None);
                run.add(erc, self.item(item).start, self.sheet_screen_index(sheet));
            }
        }
    }

    fn label_id(&self, screen: usize, index: usize) -> ItemId {
        self.table.first[screen][index].expect("a label is a graph item")
    }

    fn erc_check_directive_labels(&self, run: &mut Run) {
        for sheet in 0..self.design.sheets.len() {
            let screen = self.sheet_screen_index(sheet);
            let mut cursor = run.screens.of_type(screen, SCH_DIRECTIVE_LABEL_T);
            while let Some(index) = run.screens.current(screen, &cursor) {
                let id = self.label_id(screen, index.expect("OfType gives no marker"));
                if run.dangling.start[id] {
                    let erc = ErcItem::new(ErcCode::LabelNotConnected).sheet_specific(sheet).item(self.item_ref(id));
                    run.add(erc, self.item(id).start, screen);
                }
                run.screens.advance(screen, &mut cursor);
            }
        }
    }

    fn erc_check_hier_sheets(&self, run: &mut Run) {
        let design = self.design;
        for sheet in 0..design.sheets.len() {
            let screen = self.sheet_screen_index(sheet);
            if design.sheets[sheet].path.0.len() == 1 {
                let mut cursor = run.screens.of_type(screen, SCH_HIER_LABEL_T);
                while let Some(index) = run.screens.current(screen, &cursor) {
                    let id = self.label_id(screen, index.expect("OfType gives no marker"));
                    let message = format!(
                        "Hierarchical label '{}' in root sheet cannot be connected to non-existent parent sheet",
                        shown_text(design, &self.item(id).text, sheet)
                    );
                    let erc = ErcItem::new(ErcCode::PinNotConnected).item(self.item_ref(id)).message(message);
                    run.add(erc, self.item(id).start, screen);
                    run.screens.advance(screen, &mut cursor);
                }
            }
            let mut cursor = run.screens.of_type(screen, SCH_SHEET_T);
            while let Some(index) = run.screens.current(screen, &cursor) {
                let index = index.expect("OfType gives no marker");
                self.erc_check_sheet_pins(sheet, screen, index, run);
                run.screens.advance(screen, &mut cursor);
            }
        }
    }

    fn erc_check_sheet_pins(&self, sheet: usize, screen: usize, index: usize, run: &mut Run) {
        let design = self.design;
        let items = &design.screen(screen).items;
        let SchItem::Sheet(sheet_item) = &items[index] else { return };
        let child = design.child_sheet(sheet, (screen, index));
        let text_sheet = child.unwrap_or(sheet);
        let mut pins: BTreeMap<String, ItemId> = BTreeMap::new();
        let first = self.table.first[screen][index];
        for (sub, pin) in sheet_item.pins.iter().enumerate() {
            let id = first.expect("a sheet with pins has items") + sub;
            if run.enabled(ErcCode::HierachicalLabel) {
                pins.insert(shown_text(design, &pin.text.text, text_sheet), id);
            }
            if run.dangling.start[id] && run.enabled(ErcCode::PinNotConnected) {
                let erc = ErcItem::new(ErcCode::PinNotConnected).item(self.item_ref(id)).sheet_specific(sheet).sheets(sheet, None);
                run.add(erc, self.item(id).start, screen);
            }
        }
        if !run.enabled(ErcCode::HierachicalLabel) {
            return;
        }
        let mut labels: BTreeMap<String, ItemId> = BTreeMap::new();
        let mut matched = BTreeSet::new();
        let child_screen = self.design.schematic.sheet_screens[screen]
            .get(items.iter().take(index).filter(|i| matches!(i, SchItem::Sheet(_))).count())
            .copied();
        if let Some(child_screen) = child_screen {
            for index in run.screens.items_of_type(child_screen, SCH_HIER_LABEL_T) {
                let id = self.label_id(child_screen, index);
                let text = shown_text(design, &self.item(id).text, text_sheet);
                if pins.contains_key(&text) {
                    matched.insert(text);
                } else {
                    labels.insert(text, id);
                }
            }
        }
        for name in &matched {
            pins.remove(name);
        }
        for (name, pin) in pins {
            let message = format!(
                "Sheet pin {} has no matching hierarchical label inside the sheet",
                unescape_string(&name)
            );
            let erc = ErcItem::new(ErcCode::HierachicalLabel).item(self.item_ref(pin)).message(message).sheet_specific(sheet).sheets(sheet, None);
            run.add(erc, self.item(pin).start, screen);
        }
        let (Some(child), Some(child_screen)) = (child, child_screen) else { return };
        for (name, label) in labels {
            let message = format!(
                "Hierarchical label {} has no matching sheet pin in the parent sheet",
                unescape_string(&name)
            );
            let erc = ErcItem::new(ErcCode::HierachicalLabel).item(self.item_ref(label)).message(message).sheet_specific(child).sheets(child, None);
            run.add(erc, self.item(label).start, child_screen);
        }
    }
}
