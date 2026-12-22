// Port of KiCad 10.0.8 eeschema/connection_graph.cpp: processSubGraphs, the steps of buildConnectionGraph after it,
// propagateToNeighbors, getDefaultConnection, matchBusMember, recacheSubgraphName, CONNECTION_SUBGRAPH::Absorb and
// CONNECTION_SUBGRAPH::UpdateItemConnections.

use std::collections::{HashMap, HashSet};

use crate::sch::label::LabelKind;

use super::candidates::SheetCandidates;
use super::connection::{ConnId, ConnectionType};
use super::graph::{ConnectionGraph, Priority, SgId, insert_unique, map_entry, wx_cmp, wx_less};
use super::items::{ItemId, ItemType, default_net_name};

impl ConnectionGraph<'_> {
    pub(super) fn driver_conn(&self, sg: SgId) -> ConnId {
        self.subgraphs[sg].driver_connection.expect("a driven subgraph has a driver connection")
    }

    fn conn_name(&self, conn: ConnId) -> String {
        self.conns.name(conn, false).to_string()
    }

    fn resolve_absorbed(&self, mut sg: SgId) -> SgId {
        while self.subgraphs[sg].absorbed {
            sg = self.subgraphs[sg].absorbed_by.expect("an absorbed subgraph knows its absorber");
        }
        sg
    }

    pub(super) fn process_subgraphs(&mut self) {
        for sg in self.driver_subgraphs.clone() {
            let sheet = self.subgraphs[sg].sheet;
            self.sheet_to_subgraphs.entry(sheet).or_default().push(sg);
        }
        let mut invalidated: Vec<SgId> = Vec::new();
        let mut sheet_candidates: HashMap<usize, SheetCandidates> = HashMap::new();
        for sg in self.driver_subgraphs.clone() {
            if self.subgraphs[sg].absorbed {
                continue;
            }
            let connection = self.driver_conn(sg);
            let sheet = self.subgraphs[sg].sheet;
            let mut name = self.conn_name(connection);
            let base_name = name.clone();
            let mut suffix = 1u32;
            if !self.subgraphs[sg].strong_driver {
                let mut key = self.net_name_to_subgraphs.contains_key(&name).then(|| name.clone());
                let len = |graph: &Self, key: &Option<String>| key.as_ref().map_or(0, |k| graph.net_name_to_subgraphs[k].len());
                if len(self, &key) <= 1 && self.conns.kind(connection) == ConnectionType::Bus {
                    let prefix_only = format!("{}[]", name.split('[').next().unwrap_or(""));
                    if self.net_name_to_subgraphs.contains_key(&prefix_only) {
                        key = Some(prefix_only);
                    }
                }
                if len(self, &key) > 1 {
                    let mut new_name = self.create_new_name(connection, &base_name, &mut suffix);
                    while self.net_name_to_subgraphs.contains_key(&new_name) {
                        new_name = self.create_new_name(connection, &base_name, &mut suffix);
                    }
                    let key = key.expect("a name with several subgraphs is in the map");
                    if let Some(list) = self.net_name_to_subgraphs.get_mut(&key) {
                        list.retain(|&s| s != sg);
                    }
                    self.net_name_to_subgraphs.entry(new_name.clone()).or_default().push(sg);
                    name = new_name;
                    self.promote_sheet_pin_driver(sg, connection);
                } else if self.subgraphs[sg].driver.is_some() {
                    self.promote_sheet_pin_driver(sg, connection);
                }
            }
            if self.conns.is_bus(connection) {
                let code = match self.bus_name_to_code.get(&name) {
                    Some(&code) => code,
                    None => {
                        let code = self.last_bus_code;
                        self.last_bus_code += 1;
                        self.bus_name_to_code.insert(name.clone(), code);
                        code
                    }
                };
                self.conns.list[connection].bus_code = code;
                self.assign_net_codes_to_bus(connection);
            } else {
                self.assign_new_net_code(connection);
            }
            self.subgraphs[sg].dirty = true;
            if !self.subgraphs[sg].strong_driver {
                continue;
            }
            let mut candidates = sheet_candidates.remove(&sheet).unwrap_or_else(|| self.sheet_candidates(sheet));
            let mut absorbed_any = false;
            let mut to_check = vec![self.conns.copy(connection)];
            self.add_connections_to_check(sg, &mut to_check);
            let mut checked: HashSet<ConnId> = HashSet::new();
            let mut i = 0;
            while i < to_check.len() {
                let member = to_check[i];
                i += 1;
                if !checked.insert(member) {
                    continue;
                }
                if self.conns.is_bus(member) {
                    to_check.extend(self.conns.members(member));
                }
                let test_name = self.conns.name(member, true).to_string();
                #[cfg(debug_assertions)]
                self.assert_candidates_match_a_scan(sg, sheet, candidates.named(&test_name), &test_name);
                for &(_, candidate) in candidates.named(&test_name) {
                    if self.subgraphs[candidate].absorbed || candidate == sg || !self.candidate_matches(sg, candidate, &test_name) {
                        continue;
                    }
                    let candidate_conn = self.driver_conn(candidate);
                    let connection_is_bus = self.conns.is_bus(connection);
                    if connection_is_bus && self.conns.is_net(candidate_conn) {
                        insert_unique(map_entry(&mut self.subgraphs[sg].bus_neighbors, member), candidate);
                        insert_unique(map_entry(&mut self.subgraphs[candidate].bus_parents, member), sg);
                    } else if (!connection_is_bus && !self.conns.is_bus(candidate_conn))
                        || self.conns.kind(connection) == self.conns.kind(candidate_conn)
                    {
                        self.add_connections_to_check(candidate, &mut to_check);
                        self.absorb(sg, candidate);
                        insert_unique(&mut invalidated, sg);
                        absorbed_any = true;
                    }
                }
            }
            if absorbed_any {
                self.add_candidate(&mut candidates, sg);
            }
            sheet_candidates.insert(sheet, candidates);
        }
        for sg in invalidated {
            if self.subgraphs[sg].absorbed || !self.resolve_drivers(sg) {
                continue;
            }
            let conn = self.driver_conn(sg);
            if self.conns.is_bus(conn) {
                self.assign_net_codes_to_bus(conn);
            } else {
                self.assign_new_net_code(conn);
            }
        }
    }

    fn candidate_matches(&mut self, sg: SgId, candidate: SgId, test_name: &str) -> bool {
        self.conns.name(self.driver_conn(candidate), true) == test_name
            || (self.subgraphs[candidate].multiple_drivers && self.secondary_driver_matches(sg, candidate, test_name))
    }

    #[cfg(debug_assertions)]
    fn assert_candidates_match_a_scan(&mut self, sg: SgId, sheet: usize, found: &[(usize, SgId)], test_name: &str) {
        let matching = |graph: &mut Self, list: Vec<SgId>| -> Vec<SgId> {
            list.into_iter()
                .filter(|&c| c != sg && !graph.subgraphs[c].absorbed && graph.subgraphs[c].strong_driver && graph.candidate_matches(sg, c, test_name))
                .collect()
        };
        let scanned = matching(self, self.sheet_to_subgraphs[&sheet].clone());
        let indexed = matching(self, found.iter().map(|&(_, c)| c).collect());
        assert_eq!(indexed, scanned, "candidates named {test_name} on sheet {sheet}");
    }

    fn secondary_driver_matches(&mut self, sg: SgId, candidate: SgId, test_name: &str) -> bool {
        let sheet = self.subgraphs[sg].sheet;
        let chosen = self.subgraphs[candidate].driver;
        for driver in self.subgraphs[candidate].drivers.clone() {
            if Some(driver) == chosen {
                continue;
            }
            match self.table.items[driver].ty {
                ItemType::SheetPin => continue,
                ItemType::Pin => {
                    let power = self.table.items[driver].pin.as_ref().is_some_and(|p| p.is_power());
                    if power && default_net_name(&self.table, self.design, driver, sheet, false) == test_name {
                        return true;
                    }
                }
                _ => {
                    if self.name_for_driver(sg, driver) == test_name {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn create_new_name(&mut self, conn: ConnId, base_name: &str, suffix: &mut u32) -> String {
        if self.conns.kind(conn) == ConnectionType::BusGroup {
            let bus_prefix = self.conns.get(conn).bus_prefix.clone();
            let prefix = if bus_prefix.is_empty() { "BUS".to_string() } else { bus_prefix.to_string() };
            let members: Vec<u16> = base_name.encode_utf16().skip(bus_prefix.encode_utf16().count()).collect();
            let new_name = format!("{prefix}_{suffix}{}", String::from_utf16_lossy(&members));
            self.conns.configure_from_label(conn, &new_name);
        } else {
            self.conns.set_suffix(conn, &format!("_{suffix}"));
        }
        *suffix += 1;
        self.conn_name(conn)
    }

    fn promote_sheet_pin_driver(&mut self, sg: SgId, conn: ConnId) {
        let Some(driver) = self.subgraphs[sg].driver else { return };
        if self.table.items[driver].ty != ItemType::SheetPin {
            return;
        }
        let sheet = self.subgraphs[sg].sheet;
        if let Some(list) = self.net_name_to_subgraphs.get(self.conns.name(conn, true))
            && list.iter().any(|&c| self.subgraphs[c].sheet == sheet)
        {
            return;
        }
        self.subgraphs[sg].strong_driver = true;
    }

    fn add_connections_to_check(&mut self, sg: SgId, to_check: &mut Vec<ConnId>) {
        let driver = self.subgraphs[sg].driver;
        let driver_conn = self.driver_conn(sg);
        for item in self.subgraphs[sg].items.clone() {
            if Some(item) == driver {
                continue;
            }
            let Some(c) = self.get_default_connection(item, sg) else { continue };
            if self.conns.kind(c) != self.conns.kind(driver_conn) || self.conns.name(c, true) == self.conns.name(driver_conn, true) {
                continue;
            }
            to_check.push(c);
        }
    }

    fn get_default_connection(&mut self, item: ItemId, sg: SgId) -> Option<ConnId> {
        let g = &self.table.items[item];
        let wanted = match g.ty {
            ItemType::Pin => g.pin.as_ref().is_some_and(|p| p.is_power()),
            ItemType::Label(LabelKind::Global | LabelKind::Hierarchical | LabelKind::Local) => true,
            _ => false,
        };
        if !wanted {
            return None;
        }
        let sheet = self.subgraphs[sg].sheet;
        let c = self.conns.create(Some(item), sheet);
        let name = self.name_for_driver(sg, item);
        self.conns.configure_from_label(c, &name);
        Some(c)
    }

    fn absorb(&mut self, sg: SgId, other: SgId) {
        let (sheet, code) = (self.subgraphs[sg].sheet, self.subgraphs[sg].code);
        for item in self.subgraphs[other].items.clone() {
            let conn = self.connection(item, sheet).expect("a subgraph item has a connection on its sheet");
            self.conns.list[conn].subgraph_code = code;
            self.add_item(sg, item);
        }
        let o = self.subgraphs[other].clone();
        let this = &mut self.subgraphs[sg];
        this.absorbed_subgraphs.insert(other);
        this.absorbed_subgraphs.extend(o.absorbed_subgraphs.iter().copied());
        for (key, value) in o.bus_neighbors {
            if !this.bus_neighbors.iter().any(|(k, _)| *k == key) {
                this.bus_neighbors.push((key, value));
            }
        }
        for (key, value) in o.bus_parents {
            if !this.bus_parents.iter().any(|(k, _)| *k == key) {
                this.bus_parents.push((key, value));
            }
        }
        this.multiple_drivers |= o.multiple_drivers;
        let o = &mut self.subgraphs[other];
        o.absorbed = true;
        o.dirty = false;
        o.driver = None;
        o.driver_connection = None;
        self.set_absorbed_by(other, sg);
    }

    fn set_absorbed_by(&mut self, child: SgId, by: SgId) {
        self.subgraphs[child].absorbed_by = Some(by);
        for sub in self.subgraphs[child].absorbed_subgraphs.clone() {
            self.set_absorbed_by(sub, by);
        }
    }

    fn update_item_connections(&mut self, sg: SgId) {
        let Some(driver_conn) = self.subgraphs[sg].driver_connection else { return };
        let sheet = self.subgraphs[sg].sheet;
        let items = std::mem::take(&mut self.subgraphs[sg].items);
        for &item in &items {
            let Some(item_conn) = self.get_or_init_connection(item, sheet) else { continue };
            if (self.conns.is_bus(driver_conn) && self.conns.is_net(item_conn)) || (self.conns.is_net(driver_conn) && self.conns.is_bus(item_conn)) {
                continue;
            }
            self.conns.clone_from(item_conn, driver_conn);
        }
        self.subgraphs[sg].items = items;
    }

    pub(super) fn finish_connection_graph(&mut self) {
        let subgraphs = &self.subgraphs;
        self.driver_subgraphs.retain(|&sg| !subgraphs[sg].absorbed);
        let global_subgraphs: Vec<SgId> = self.driver_subgraphs.iter().copied().filter(|&sg| !self.subgraphs[sg].local_driver).collect();
        self.sheet_to_subgraphs.clear();
        for sg in self.driver_subgraphs.clone() {
            let sheet = self.subgraphs[sg].sheet;
            self.sheet_to_subgraphs.entry(sheet).or_default().push(sg);
            self.update_item_connections(sg);
        }
        if !global_subgraphs.is_empty() {
            self.canonicalize_global_names(&global_subgraphs);
        }
        for sg in self.driver_subgraphs.clone() {
            if !self.subgraphs[sg].dirty {
                continue;
            }
            if !self.subgraphs[sg].local_driver && self.subgraphs[sg].multiple_drivers {
                self.promote_secondary_globals(sg, &global_subgraphs);
            }
            self.propagate_to_neighbors(sg, false);
        }
        for sg in self.driver_subgraphs.clone() {
            if self.subgraphs[sg].dirty {
                self.propagate_to_neighbors(sg, true);
            }
        }
        self.link_multiple_bus_parents();
        for sg in self.driver_subgraphs.clone() {
            self.update_item_connections_task(sg);
        }
        self.net_name_to_subgraphs.clear();
        let mut keys = Vec::new();
        for sg in self.driver_subgraphs.clone() {
            let conn = self.driver_conn(sg);
            keys.push(((self.subgraph_net_name(sg), self.conns.get(conn).net_code), sg));
            self.net_name_to_subgraphs.entry(self.conn_name(conn)).or_default().push(sg);
        }
        self.refill_net_map_as_the_second_load_pass(&keys);
    }

    fn refill_net_map_as_the_second_load_pass(&mut self, keys: &[((String, i32), SgId)]) {
        for _ in 0..2 {
            self.net_map.clear();
            for (key, sg) in keys {
                self.net_map_push(key.clone(), *sg);
            }
        }
    }

    fn promote_secondary_globals(&mut self, sg: SgId, global_subgraphs: &[SgId]) {
        let chosen = self.subgraphs[sg].driver;
        for driver in self.subgraphs[sg].drivers.clone() {
            if Some(driver) == chosen {
                continue;
            }
            let secondary_name = self.name_for_driver(sg, driver);
            if secondary_name == self.conn_name(self.driver_conn(sg)) {
                continue;
            }
            let secondary_is_global = self.driver_priority(Some(driver)) >= Priority::GlobalPowerPin;
            for &candidate in global_subgraphs {
                if candidate == sg || (!secondary_is_global && self.subgraphs[candidate].sheet != self.subgraphs[sg].sheet) {
                    continue;
                }
                for candidate_driver in self.subgraphs[candidate].drivers.clone() {
                    if self.name_for_driver(candidate, candidate_driver) == secondary_name {
                        let (to, from) = (self.driver_conn(candidate), self.driver_conn(sg));
                        self.conns.clone_from(to, from);
                        self.subgraphs[candidate].dirty = false;
                        self.propagate_to_neighbors(candidate, false);
                    }
                }
            }
        }
    }

    fn canonicalize_global_names(&mut self, global_subgraphs: &[SgId]) {
        let mut name_to_sgs: HashMap<String, Vec<SgId>> = HashMap::new();
        for &sg in global_subgraphs {
            for driver in self.subgraphs[sg].drivers.clone() {
                if self.driver_priority(Some(driver)) < Priority::GlobalPowerPin {
                    continue;
                }
                let name = self.name_for_driver(sg, driver);
                name_to_sgs.entry(name).or_default().push(sg);
            }
        }
        let mut root: HashMap<SgId, SgId> = HashMap::new();
        let find = |root: &HashMap<SgId, SgId>, mut sg: SgId| {
            while let Some(&up) = root.get(&sg) {
                if up == sg {
                    break;
                }
                sg = up;
            }
            sg
        };
        for sgs in name_to_sgs.values().filter(|sgs| sgs.len() >= 2) {
            for &other in &sgs[1..] {
                root.entry(sgs[0]).or_insert(sgs[0]);
                root.entry(other).or_insert(other);
                let (a, b) = (find(&root, sgs[0]), find(&root, other));
                if a == b {
                    continue;
                }
                if self.prefer_as_representative(a, b) {
                    root.insert(b, a);
                } else {
                    root.insert(a, b);
                }
            }
        }
        for &sg in root.keys() {
            let representative = find(&root, sg);
            if sg == representative {
                continue;
            }
            let (to, from) = (self.driver_conn(sg), self.driver_conn(representative));
            if self.conns.name(to, false) != self.conns.name(from, false) {
                self.conns.clone_from(to, from);
            }
        }
    }

    fn prefer_as_representative(&self, a: SgId, b: SgId) -> bool {
        let (pa, pb) = (self.driver_priority(self.subgraphs[a].driver), self.driver_priority(self.subgraphs[b].driver));
        if pa != pb {
            return pa > pb;
        }
        wx_less(self.conns.name(self.driver_conn(a), false), self.conns.name(self.driver_conn(b), false))
    }

    fn bus_subgraphs_sharing_name(&self, sg: SgId) -> Vec<SgId> {
        let mut subgraphs = vec![sg];
        let name = self.conns.name(self.driver_conn(sg), false);
        let Some(list) = self.net_name_to_subgraphs.get(name) else { return subgraphs };
        for &candidate in list {
            let candidate = self.resolve_absorbed(candidate);
            let conn = self.driver_conn(candidate);
            if candidate != sg && self.conns.is_bus(conn) && self.conns.name(conn, false) == name {
                subgraphs.push(candidate);
            }
        }
        subgraphs
    }

    fn link_multiple_bus_parents(&mut self) {
        for sg in self.driver_subgraphs.clone() {
            if self.subgraphs[sg].bus_parents.len() < 2 {
                continue;
            }
            let conn = self.driver_conn(sg);
            if !self.conns.is_net(conn) {
                continue;
            }
            for (link_member, parents) in self.subgraphs[sg].bus_parents.clone() {
                for parent in parents {
                    let parent = self.resolve_absorbed(parent);
                    for bus_sg in self.bus_subgraphs_sharing_name(parent) {
                        let bus_conn = self.driver_conn(bus_sg);
                        let Some(matched) = self.match_bus_member(bus_conn, link_member) else { continue };
                        if self.conns.name(conn, false) == self.conns.name(matched, false) {
                            continue;
                        }
                        let old_name = self.conn_name(matched);
                        let mut stale: Vec<SgId> = Vec::new();
                        for (key, neighbors) in self.subgraphs[bus_sg].bus_neighbors.clone() {
                            if self.match_bus_member(bus_conn, key) != Some(matched) {
                                continue;
                            }
                            for neighbor in neighbors {
                                if self.driver_priority(self.subgraphs[neighbor].driver) < Priority::GlobalPowerPin {
                                    stale.push(neighbor);
                                }
                            }
                        }
                        self.conns.clone_from(matched, conn);
                        if let Some(list) = self.net_name_to_subgraphs.get(&old_name) {
                            stale.extend(list.iter().copied());
                        }
                        for old_sg in stale {
                            let old_sg = self.resolve_absorbed(old_sg);
                            let old_conn = self.driver_conn(old_sg);
                            let old_sg_name = self.conn_name(old_conn);
                            self.conns.clone_from(old_conn, conn);
                            if old_sg_name != self.conns.name(old_conn, false) {
                                self.recache_subgraph_name(old_sg, &old_sg_name);
                            }
                        }
                    }
                }
            }
        }
    }

    fn update_item_connections_task(&mut self, sg: SgId) {
        let conn = self.driver_conn(sg);
        let (sheet, driver) = (self.subgraphs[sg].sheet, self.subgraphs[sg].driver);
        let single_pin = driver.filter(|&d| self.table.items[d].ty == ItemType::Pin);
        if !self.subgraphs[sg].strong_driver
            && self.subgraphs[sg].drivers.len() == 1
            && let Some(pin) = single_pin
        {
            let name = default_net_name(&self.table, self.design, pin, sheet, true);
            self.conns.configure_from_label(conn, &name);
        }
        self.subgraphs[sg].dirty = false;
        self.update_item_connections(sg);
        if self.conns.is_bus(conn) {
            return;
        }
        let Some(driver) = driver.filter(|&d| self.table.items[d].ty == ItemType::SheetPin) else { return };
        let pin = &self.table.items[driver];
        let Some(child) = self.design.child_sheet(sheet, (pin.screen, pin.index)) else { return };
        let pin_text = self.design.field_shown_text(&pin.text, sheet);
        let child_screen = self.design.sheets[child].screen;
        let label = self.table.first[child_screen].iter().flatten().copied().find(|&id| {
            let item = &self.table.items[id];
            item.ty == ItemType::Label(LabelKind::Hierarchical) && self.design.field_shown_text(&item.text, sheet) == pin_text
        });
        if let Some(label) = label
            && self.connection(label, child).is_some_and(|c| self.conns.is_bus(c))
        {
            self.conns.set_type(conn, ConnectionType::Bus);
        }
    }

    fn recache_subgraph_name(&mut self, sg: SgId, old_name: &str) {
        if let Some(list) = self.net_name_to_subgraphs.get_mut(old_name) {
            list.retain(|&s| s != sg);
        }
        let name = self.conn_name(self.driver_conn(sg));
        self.net_name_to_subgraphs.entry(name).or_default().push(sg);
    }

    fn match_bus_member(&self, bus: ConnId, search: ConnId) -> Option<ConnId> {
        if !self.conns.is_bus(bus) {
            return None;
        }
        let s = self.conns.get(search);
        let members = &self.conns.get(bus).members;
        if self.conns.kind(bus) == ConnectionType::Bus {
            return members.iter().copied().find(|&m| self.conns.get(m).vector_index == s.vector_index);
        }
        let mut matched = None;
        for &c in members {
            if self.conns.kind(c) == ConnectionType::Bus {
                if let Some(m) = self.conns.get(c).members.iter().copied().find(|&m| self.conns.get(m).local_name == s.local_name) {
                    matched = Some(m);
                }
            } else if self.conns.get(c).local_name == s.local_name {
                matched = Some(c);
                break;
            }
        }
        if matched.is_some() || s.vector_index < 0 {
            return matched;
        }
        let mut flat = 0;
        for &c in members {
            let nested = if self.conns.kind(c) == ConnectionType::Bus { self.conns.get(c).members.clone() } else { vec![c] };
            for m in nested {
                if flat == s.vector_index {
                    return Some(m);
                }
                flat += 1;
            }
        }
        None
    }

    pub(super) fn propagate_to_neighbors(&mut self, sg: SgId, force: bool) {
        let mut stale = Vec::new();
        if self.conns.is_bus(self.driver_conn(sg)) {
            self.propagate_bus_neighbors(sg, force, &mut stale);
        }
        let has_ports = !self.subgraphs[sg].hier_ports.is_empty();
        let has_pins = !self.subgraphs[sg].hier_pins.is_empty();
        if !force && has_ports && has_pins {
            return;
        }
        if !has_ports && !has_pins {
            self.subgraphs[sg].dirty = false;
            return;
        }
        let mut visited = vec![sg];
        let mut search_list: Vec<SgId> = Vec::new();
        self.visit(sg, &visited, &mut search_list);
        let mut i = 0;
        while i < search_list.len() {
            let child = search_list[i];
            i += 1;
            if !visited.contains(&child) {
                visited.push(child);
                self.visit(child, &visited, &mut search_list);
            }
            self.subgraphs[child].dirty = false;
        }
        let best = self.best_driver(sg, &visited);
        let conn = self.driver_conn(best);
        for &subgraph in &visited {
            let sub_conn = self.driver_conn(subgraph);
            let old_name = self.conn_name(sub_conn);
            self.conns.clone_from(sub_conn, conn);
            if old_name != self.conns.name(conn, false) {
                self.recache_subgraph_name(subgraph, &old_name);
            }
            if self.conns.is_bus(conn) {
                self.propagate_bus_neighbors(subgraph, force, &mut stale);
            }
        }
        if self.conns.is_bus(conn) && !stale.is_empty() {
            for (stale_member, neighbor) in stale.clone() {
                let source = self.conns.copy(neighbor);
                for &subgraph in &visited {
                    let Some(member) = self.match_bus_member(self.driver_conn(subgraph), stale_member) else { continue };
                    self.conns.clone_from(member, source);
                    self.propagate_bus_neighbors(subgraph, force, &mut stale);
                }
            }
        }
        self.subgraphs[sg].dirty = false;
    }

    fn best_driver(&self, sg: SgId, visited: &[SgId]) -> SgId {
        let mut best = sg;
        let mut highest = self.driver_priority(self.subgraphs[sg].driver);
        let mut best_is_strong = highest >= Priority::HierLabel;
        let mut best_name = self.conn_name(self.driver_conn(sg));
        if highest >= Priority::GlobalPowerPin {
            return best;
        }
        let depth = |s: SgId| self.design.sheets[self.subgraphs[s].sheet].path.0.len();
        for &candidate in visited {
            if candidate == sg {
                continue;
            }
            let priority = self.driver_priority(self.subgraphs[candidate].driver);
            let candidate_strong = priority >= Priority::HierLabel;
            let candidate_name = self.conn_name(self.driver_conn(candidate));
            let shorter_path = depth(candidate) < depth(best);
            let as_good_path = depth(candidate) <= depth(best);
            if priority >= Priority::GlobalPowerPin
                || (!best_is_strong && candidate_strong)
                || (priority > highest && candidate_strong)
                || (priority == highest && candidate_strong && shorter_path)
                || (best_is_strong == candidate_strong && as_good_path && priority == highest && wx_less(&candidate_name, &best_name))
            {
                best = candidate;
                highest = priority;
                best_is_strong = candidate_strong;
                best_name = candidate_name;
            }
        }
        best
    }

    fn visit(&mut self, parent: SgId, visited: &[SgId], search_list: &mut Vec<SgId>) {
        let parent_sheet = self.subgraphs[parent].sheet;
        for pin in self.subgraphs[parent].hier_pins.clone() {
            let (screen, index) = (self.table.items[pin].screen, self.table.items[pin].index);
            let Some(child) = self.design.child_sheet(parent_sheet, (screen, index)) else { continue };
            let Some(candidates) = self.sheet_to_subgraphs.get(&child).cloned() else { continue };
            for candidate in candidates {
                if !self.subgraphs[candidate].strong_driver || self.subgraphs[candidate].hier_ports.is_empty() || visited.contains(&candidate) {
                    continue;
                }
                for label in self.subgraphs[candidate].hier_ports.clone() {
                    if self.name_for_driver(candidate, label) == self.name_for_driver(parent, pin) {
                        self.subgraphs[candidate].hier_parent = Some(parent);
                        insert_unique(&mut self.subgraphs[parent].hier_children, candidate);
                        search_list.push(candidate);
                        break;
                    }
                }
            }
        }
        let Some(up) = self.design.parent_sheet(parent_sheet) else { return };
        let parent_kind = self.conns.kind(self.driver_conn(parent));
        let last_parent_uuid = self.design.last_uuid(parent_sheet);
        for label in self.subgraphs[parent].hier_ports.clone() {
            let Some(candidates) = self.sheet_to_subgraphs.get(&up).cloned() else { continue };
            for candidate in candidates {
                if self.subgraphs[candidate].hier_pins.is_empty()
                    || visited.contains(&candidate)
                    || self.conns.kind(self.driver_conn(candidate)) != parent_kind
                {
                    continue;
                }
                for pin in self.subgraphs[candidate].hier_pins.clone() {
                    let (screen, index) = (self.table.items[pin].screen, self.table.items[pin].index);
                    if self.design.sheet_item(screen, index).uuid != last_parent_uuid
                        || self.design.child_sheet(up, (screen, index)) != Some(parent_sheet)
                    {
                        continue;
                    }
                    if self.name_for_driver(parent, label) == self.name_for_driver(candidate, pin) {
                        insert_unique(&mut self.subgraphs[parent].hier_children, candidate);
                        search_list.push(candidate);
                        break;
                    }
                }
            }
        }
    }

    fn propagate_bus_neighbors(&mut self, parent_graph: SgId, force: bool, stale: &mut Vec<(ConnId, ConnId)>) {
        let mut sorted: Vec<ConnId> = self.subgraphs[parent_graph].bus_neighbors.iter().map(|(k, _)| *k).collect();
        sorted.sort_by(|&a, &b| wx_cmp(self.conns.name(a, false), self.conns.name(b, false)));
        for member_conn in sorted {
            let Some(neighbors) =
                self.subgraphs[parent_graph].bus_neighbors.iter().find(|(k, _)| *k == member_conn).map(|(_, v)| v.clone())
            else {
                continue;
            };
            for &neighbor in &neighbors {
                let neighbor = self.resolve_absorbed(neighbor);
                let parent = self.driver_conn(parent_graph);
                let mut member = self.match_bus_member(parent, member_conn);
                if member.is_none() {
                    member = self.match_secondary_driver(parent, &neighbors);
                }
                let Some(member) = member else { continue };
                let Some(neighbor_conn) = self.subgraphs[neighbor].driver_connection else { continue };
                let neighbor_name = self.conn_name(neighbor_conn);
                if neighbor_name == self.conns.name(member, false) {
                    continue;
                }
                if self.conns.get(neighbor_conn).sheet != self.subgraphs[neighbor].sheet {
                    if self.conns.get(neighbor_conn).sheet != self.conns.get(parent).sheet {
                        continue;
                    }
                    if self.conns.get(parent).members.iter().any(|&m| self.conns.name(m, false) == neighbor_name) {
                        continue;
                    }
                }
                if !self.conns.is_net(neighbor_conn) {
                    continue;
                }
                if self.driver_priority(self.subgraphs[neighbor].driver) >= Priority::GlobalPowerPin {
                    self.conns.clone_from(member, neighbor_conn);
                    *map_entry(stale, member) = neighbor_conn;
                } else {
                    self.conns.clone_from(neighbor_conn, member);
                    self.recache_subgraph_name(neighbor, &neighbor_name);
                    self.subgraphs[neighbor].dirty = true;
                    self.propagate_to_neighbors(neighbor, force);
                    if self.conns.name(neighbor_conn, false) != self.conns.name(member, false) {
                        self.conns.clone_from(member, neighbor_conn);
                        *map_entry(stale, member) = neighbor_conn;
                    }
                }
            }
        }
    }

    fn match_secondary_driver(&mut self, parent: ConnId, neighbors: &[SgId]) -> Option<ConnId> {
        for &sg in neighbors {
            if !self.subgraphs[sg].multiple_drivers {
                continue;
            }
            for driver in self.subgraphs[sg].drivers.clone() {
                let member = self.get_default_connection(driver, sg).and_then(|c| self.match_bus_member(parent, c));
                if member.is_some() {
                    return member;
                }
            }
        }
        None
    }
}
