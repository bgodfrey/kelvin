// Port of KiCad 10.0.8 eeschema/connection_graph.cpp: CONNECTION_SUBGRAPH::GetDriverPriority, GetNameForDriver,
// ResolveDrivers, and CONNECTION_GRAPH::resolveAllDrivers.

use std::borrow::Cow;
use std::collections::BTreeSet;

use crate::sch::field::FieldId;
use crate::sch::label::{LabelKind, LabelShape};
use crate::sch::lib_symbol::PinType;
use crate::sch::std_sort;

use super::connection::escape_net_name;
use super::graph::{ConnectionGraph, Priority, SgId, wx_less};
use super::items::{ItemId, ItemType, default_net_name};

impl ConnectionGraph<'_> {
    pub fn driver_priority(&self, driver: Option<ItemId>) -> Priority {
        let Some(driver) = driver else { return Priority::None };
        let item = self.item(driver);
        match item.ty {
            ItemType::SheetPin => Priority::SheetPin,
            ItemType::Label(LabelKind::Hierarchical) => Priority::HierLabel,
            ItemType::Label(LabelKind::Local) => Priority::LocalLabel,
            ItemType::Label(LabelKind::Global) => Priority::Global,
            ItemType::Pin => {
                let pin = item.pin.as_ref().expect("a pin item has pin data");
                let symbol = self.design.symbol(item.screen, item.index);
                let is_virtual = || {
                    let reference = self.design.lib_symbol(item.screen, symbol).and_then(|lib| lib.field(FieldId::Reference));
                    reference.is_some_and(|f| f.text.text.starts_with('#'))
                };
                if pin.is_global_power() {
                    Priority::GlobalPowerPin
                } else if pin.is_local_power() {
                    Priority::LocalPowerPin
                } else if symbol.excluded_from_board || is_virtual() {
                    Priority::None
                } else {
                    Priority::Pin
                }
            }
            _ => Priority::None,
        }
    }

    fn driver_name(&self, sg: SgId, item: ItemId) -> String {
        let subgraph = &self.subgraphs[sg];
        let g = &self.table.items[item];
        match g.ty {
            ItemType::Pin => default_net_name(&self.table, self.design, item, subgraph.sheet, subgraph.no_connect.is_some()),
            ItemType::Label(_) => escape_net_name(&self.design.field_shown_text(&g.text, subgraph.sheet)),
            ItemType::SheetPin => {
                let child = self.design.child_sheet(subgraph.sheet, (g.screen, g.index)).unwrap_or(subgraph.sheet);
                escape_net_name(&self.design.field_shown_text(&g.text, child))
            }
            _ => String::new(),
        }
    }

    pub fn name_for_driver(&mut self, sg: SgId, item: ItemId) -> String {
        let g = &self.table.items[item];
        if g.is_label() && !g.text.contains("${") {
            return escape_net_name(&g.text);
        }
        if let Some(name) = self.subgraphs[sg].name_cache.get(&item) {
            return name.clone();
        }
        let name = self.driver_name(sg, item);
        self.subgraphs[sg].name_cache.insert(item, name.clone());
        name
    }

    pub(super) fn resolve_drivers(&mut self, sg: SgId) -> bool {
        let mut highest = Priority::Invalid;
        let mut candidates: Vec<ItemId> = Vec::new();
        let mut strong_drivers: BTreeSet<ItemId> = BTreeSet::new();
        for &item in &self.subgraphs[sg].drivers {
            let priority = self.driver_priority(Some(item));
            if priority >= Priority::HierLabel {
                strong_drivers.insert(item);
            }
            if priority > highest {
                candidates.clear();
                candidates.push(item);
                highest = priority;
            } else if !candidates.is_empty() && priority == highest {
                candidates.push(item);
            }
        }
        if candidates.len() > 1 {
            for &c in &candidates {
                self.name_for_driver(sg, c);
            }
        }
        let sheet = self.subgraphs[sg].sheet;
        std_sort::sort_by(&mut candidates, |&a, &b| self.candidate_less(sg, sheet, a, b));
        let driver = candidates.first().copied();
        let conn = driver.map(|driver| self.connection(driver, sheet).expect("a driver has a connection on its subgraph's sheet"));
        let subgraph = &mut self.subgraphs[sg];
        subgraph.driver = driver;
        subgraph.strong_driver |= highest >= Priority::HierLabel;
        subgraph.local_driver = highest < Priority::GlobalPowerPin;
        subgraph.multiple_drivers |= strong_drivers.len() > 1;
        if subgraph.strong_driver {
            subgraph.drivers = strong_drivers;
        }
        if conn.is_some() || !subgraph.is_bus_member {
            subgraph.driver_connection = conn;
        }
        if let (Some(driver), Some(conn)) = (driver, conn) {
            let name = self.name_for_driver(sg, driver);
            self.conns.configure_from_label(conn, &name);
            self.set_driver(conn, Some(driver));
        }
        driver.is_some()
    }

    fn candidate_less(&self, sg: SgId, sheet: usize, a: ItemId, b: ItemId) -> bool {
        let ac = self.connection(a, sheet).expect("a driver has a connection");
        let bc = self.connection(b, sheet).expect("a driver has a connection");
        if self.conns.is_bus(ac) && self.conns.is_bus(bc) {
            if self.conns.is_subset_of(bc, ac) && !self.conns.is_subset_of(ac, bc) {
                return true;
            }
            if !self.conns.is_subset_of(bc, ac) && self.conns.is_subset_of(ac, bc) {
                return false;
            }
        }
        let (ia, ib) = (&self.table.items[a], &self.table.items[b]);
        if ia.ty == ItemType::Pin && ib.ty == ItemType::Pin {
            let (pa, pb) = (ia.pin.as_ref().expect("pin data"), ib.pin.as_ref().expect("pin data"));
            let (a_global, b_global) = (pa.lib_parent_global_power(), pb.lib_parent_global_power());
            if a_global != b_global {
                return a_global;
            }
            let (a_local, b_local) = (pa.lib_parent_local_power(), pb.lib_parent_local_power());
            if a_local != b_local {
                return a_local;
            }
        }
        if ia.ty == ItemType::SheetPin && ib.ty == ItemType::SheetPin && ia.label_shape != ib.label_shape {
            if ia.label_shape == LabelShape::Output {
                return true;
            }
            if ib.label_shape == LabelShape::Output {
                return false;
            }
        }
        let name = |item: ItemId| -> Cow<str> {
            let g = &self.table.items[item];
            if g.is_label() && !g.text.contains("${") {
                escape_net_name(&g.text).into()
            } else {
                self.subgraphs[sg].name_cache.get(&item).map_or_else(|| self.driver_name(sg, item).into(), |name| name.as_str().into())
            }
        };
        let (a_name, b_name) = (name(a), name(b));
        let (a_low, b_low) = (a_name.contains("-Pad"), b_name.contains("-Pad"));
        if a_low != b_low {
            return !a_low;
        }
        wx_less(&a_name, &b_name)
    }

    pub(super) fn resolve_all_drivers(&mut self) {
        for sg in 0..self.subgraphs.len() {
            let subgraph = &mut self.subgraphs[sg];
            if !std::mem::take(&mut subgraph.dirty) {
                continue;
            }
            for &id in &subgraph.items {
                let item = &self.table.items[id];
                match item.ty {
                    ItemType::NoConnect => subgraph.no_connect = Some(id),
                    ItemType::BusWireEntry => subgraph.bus_entry = Some(id),
                    ItemType::Pin if item.pin.as_ref().is_some_and(|p| p.electrical == PinType::Nc) => subgraph.no_connect = Some(id),
                    _ => {}
                }
            }
            self.resolve_drivers(sg);
        }
        self.driver_subgraphs = (0..).zip(&self.subgraphs).filter(|(_, subgraph)| subgraph.driver.is_some()).map(|(sg, _)| sg).collect();
    }
}
