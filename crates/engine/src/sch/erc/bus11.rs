// Port of KiCad 11.0.0-rc1 eeschema/connectivity/conn_engine_erc.cpp (BusBusConflicts) and conn_claims.cpp.

use std::cmp::Reverse;
use std::collections::HashSet;

use crate::sch::connectivity::connection::{ConnectionType, Connections, escape_net_name};
use crate::sch::connectivity::graph::Priority;
use crate::sch::connectivity::items::{ItemId, ItemType};
use crate::sch::label::LabelShape;

use super::Erc;
use super::item::{ErcCode, ErcItem};
use super::report::item_uuid;

struct Claim {
    id: ItemId,
    priority: Priority,
    name: String,
    shape: ConnectionType,
    leaves: HashSet<String>,
}

impl Erc<'_, '_> {
    pub(super) fn bus_conflicts(&mut self) {
        let graph = &self.netlist.graph;
        let mut buses = Connections { aliases: graph.conns.aliases.clone(), ..Connections::default() };
        let mut conflicts = Vec::new();
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = graph.design.sheets[sheet].screen;
            let mut seen = HashSet::new();
            for (start, item) in graph.table.items.iter().enumerate() {
                if item.screen != screen || !matches!(item.ty, ItemType::Label(_) | ItemType::SheetPin) || !seen.insert(start) {
                    continue;
                }
                let mut claims = Vec::new();
                let mut pending = vec![start];
                while let Some(id) = pending.pop() {
                    pending.extend(graph.connected_items(id, sheet).iter().copied().filter(|&other| seen.insert(other)));
                    let item = graph.item(id);
                    let scope = match item.ty {
                        ItemType::SheetPin => graph.design.child_sheet(sheet, (screen, item.index)).unwrap_or(sheet),
                        ItemType::Label(_) if graph.driver_priority(Some(id)) != Priority::None => sheet,
                        _ => continue,
                    };
                    let name = escape_net_name(&graph.design.field_shown_text(&item.text, scope));
                    buses.list.clear();
                    let root = buses.create(None, 0);
                    buses.configure_from_label(root, &name);
                    if buses.is_bus(root) {
                        let leaves = buses.list.iter().enumerate().filter(|(_, c)| c.kind == ConnectionType::Net).map(|(i, _)| buses.name(i, true).to_owned()).collect();
                        claims.push(Claim { id, priority: graph.driver_priority(Some(id)), name, shape: buses.get(root).kind, leaves });
                    }
                }
                if claims.len() < 2 {
                    continue;
                }
                claims.sort_by_key(|claim| {
                    let output = claim.priority == Priority::SheetPin && graph.item(claim.id).label_shape == LabelShape::Output;
                    (Reverse(claim.priority), !output, claim.name.contains("-Pad"), claim.name.clone(), item_uuid(self.netlist, graph.item_ref(claim.id)))
                });
                let mut canonical = &claims[0];
                while let Some(wider) = claims.iter().find(|other| {
                    other.priority == canonical.priority && other.leaves.len() > canonical.leaves.len() && other.leaves.is_superset(&canonical.leaves)
                }) {
                    canonical = wider;
                }
                let mixed = claims.iter().find(|other| other.shape != canonical.shape);
                let conflict = mixed.or_else(|| claims.iter().find(|other| other.id != canonical.id && other.leaves.is_disjoint(&canonical.leaves)));
                if let Some(other) = conflict {
                    let mut marker = ErcItem::new(ErcCode::BusToBusConflict).sheet_specific(sheet).items(Some(graph.item_ref(canonical.id)), Some(graph.item_ref(other.id)));
                    if mixed.is_some() {
                        marker = marker.message("Bus vector and bus group are graphically connected".to_owned());
                    }
                    conflicts.push((marker, graph.item(canonical.id).start, screen));
                }
            }
        }
        for (marker, position, screen) in conflicts {
            self.add_marker(marker, position, screen);
        }
    }
}
