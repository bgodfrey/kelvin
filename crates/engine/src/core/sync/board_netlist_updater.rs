// Port of KiCad 10.0.8 pcbnew/netlist_reader/board_netlist_updater.cpp (the constructor, estimateFootprintInsertionPosition,
// addNewFootprint, updateComponentClass, replaceFootprint, updateFootprintGroup, updateComponentUnits, fpidsEquivalent,
// updateGroups and UpdateNetlist), with the netlist part of BOARD_COMMIT::Push.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::shared::Shared;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::component_class::ComponentClass;
use crate::pcb::footprint::{FP_BOARD_ONLY, Footprint, LibId, UnitInfo};
use crate::pcb::group::Group;
use crate::pcb::netlist_reader::{Component, Netlist};
use crate::pcb::units::ki_round;
use crate::sch::common::KiidPath;

use super::super::design::Design;
use super::super::pcb_item::{BoardItem, move_item};
use super::exchange::{ExchangeFlags, exchange_footprint, fix_up_pads_for_board, load_library_footprint};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Action,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportRow {
    pub severity: Severity,
    pub kind: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reference: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub uuid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
}

impl ReportRow {
    pub(super) fn new(severity: Severity, kind: &'static str, message: String) -> ReportRow {
        ReportRow { severity, kind, message, reference: String::new(), uuid: String::new(), old: None, new: None }
    }

    pub(super) fn on(mut self, footprint: &Footprint) -> ReportRow {
        self.reference = footprint.reference().to_string();
        self.uuid = footprint.uuid.to_string();
        self
    }

    pub(super) fn item(mut self, uuid: Kiid) -> ReportRow {
        self.uuid = uuid.to_string();
        self
    }

    pub(super) fn change(mut self, old: impl Into<String>, new: impl Into<String>) -> ReportRow {
        self.old = Some(old.into());
        self.new = Some(new.into());
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateOptions {
    pub lookup_by_timestamp: bool,
    pub delete_unused_footprints: bool,
    pub replace_footprints: bool,
    pub transfer_groups: bool,
    pub override_locks: bool,
    pub update_fields: bool,
    pub remove_extra_fields: bool,
}

impl Default for UpdateOptions {
    fn default() -> UpdateOptions {
        UpdateOptions {
            lookup_by_timestamp: true,
            delete_unused_footprints: false,
            replace_footprints: true,
            transfer_groups: false,
            override_locks: false,
            update_fields: true,
            remove_extra_fields: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Fp {
    Board(usize),
    Added(usize),
    Exchanged(usize),
}

pub(super) struct Updater<'a> {
    pub(super) design: &'a Design,
    pub(super) options: UpdateOptions,
    pub(super) dry_run: bool,
    pub(super) board: Board,
    added: Vec<Footprint>,
    exchanged: Vec<(usize, Footprint)>,
    removed: Vec<usize>,
    removed_groups: Vec<Kiid>,
    pub(super) pad_nets: HashMap<(Fp, usize), String>,
    pub(super) old_to_new_nets: BTreeMap<String, String>,
    pub(super) added_nets: BTreeSet<String>,
    pub(super) schematic_net_names: BTreeSet<String>,
    pub(super) zone_connections: BTreeMap<usize, Vec<(usize, usize)>>,
    pub(super) current: Vec<bool>,
    pub(super) paths: Vec<KiidPath>,
    pub(super) rows: Vec<ReportRow>,
    pub(super) warning_count: i32,
    pub(super) error_count: i32,
    pub(super) only: Option<BTreeSet<String>>,
    text_style: &'a dyn Fn(crate::pcb::layer::PcbLayerId) -> crate::core::pcb_text::TextDefaults,
}

pub(super) fn fpids_equivalent(board_fpid: &LibId, schematic_fpid: &LibId) -> bool {
    if is_legacy(schematic_fpid) {
        return board_fpid.item == schematic_fpid.item;
    }
    board_fpid == schematic_fpid
}

fn is_legacy(id: &LibId) -> bool {
    id.library.is_empty() && !id.item.is_empty()
}

pub(super) fn lib_id_empty(id: &LibId) -> bool {
    id.library.is_empty() && id.item.is_empty()
}

impl<'a> Updater<'a> {
    pub(super) fn new(
        design: &'a Design,
        options: UpdateOptions,
        dry_run: bool,
        text_style: &'a dyn Fn(crate::pcb::layer::PcbLayerId) -> crate::core::pcb_text::TextDefaults,
    ) -> Updater<'a> {
        let board = design.pcb().clone();
        Updater {
            design,
            options,
            dry_run,
            current: vec![true; board.nets.len()],
            paths: board.footprints.iter().map(|footprint| KiidPath::parse(&footprint.path)).collect(),
            board,
            added: Vec::new(),
            exchanged: Vec::new(),
            removed: Vec::new(),
            removed_groups: Vec::new(),
            pad_nets: HashMap::new(),
            old_to_new_nets: BTreeMap::new(),
            added_nets: BTreeSet::new(),
            schematic_net_names: BTreeSet::new(),
            zone_connections: BTreeMap::new(),
            rows: Vec::new(),
            warning_count: 0,
            error_count: 0,
            only: None,
            text_style,
        }
    }

    pub(super) fn fp(&self, fp: Fp) -> &Footprint {
        match fp {
            Fp::Board(index) => &self.board.footprints[index],
            Fp::Added(index) => &self.added[index],
            Fp::Exchanged(index) => &self.exchanged[index].1,
        }
    }

    pub(super) fn fp_mut(&mut self, fp: Fp) -> &mut Footprint {
        match fp {
            Fp::Board(index) => &mut self.board.footprints[index],
            Fp::Added(index) => &mut self.added[index],
            Fp::Exchanged(index) => &mut self.exchanged[index].1,
        }
    }

    pub(super) fn text_style(&self, layer: crate::pcb::layer::PcbLayerId) -> crate::core::pcb_text::TextDefaults {
        (self.text_style)(layer)
    }

    pub(super) fn report(&mut self, row: ReportRow) {
        match row.severity {
            Severity::Warning => self.warning_count += 1,
            Severity::Error => self.error_count += 1,
            Severity::Info | Severity::Action => {}
        }
        self.rows.push(row);
    }

    pub(super) fn verb(&self, dry: String, done: String) -> String {
        if self.dry_run { dry } else { done }
    }

    pub(super) fn net_name(&self, net: i32) -> &str {
        usize::try_from(net).ok().and_then(|code| self.board.nets.get(code)).map_or("", String::as_str)
    }

    pub(super) fn find_net(&self, name: &str) -> Option<i32> {
        self.board.nets.iter().position(|net| net == name).map(|code| code as i32)
    }

    fn estimate_footprint_insertion_position(&self) -> crate::geom::V2 {
        let board = &self.board;
        let empty = board.drawings.is_empty() && board.footprints.is_empty() && board.tracks.is_empty() && board.zones.is_empty() && board.points.is_empty();
        if !empty {
            let bbox = board_edges_bbox(board);
            if bbox.width() != 0 || bbox.height() != 0 {
                return crate::geom::V2::new(bbox.centre().x, bbox.bottom() + 10_000_000);
            }
            return crate::geom::V2::default();
        }
        let mils = 25_400.0;
        crate::geom::V2::new(ki_round(board.page.width_mils * mils) / 2, ki_round(board.page.height_mils * mils) / 2)
    }

    fn load_footprint(&self, id: &LibId) -> Option<Footprint> {
        load_library_footprint(self.design, id).ok()
    }

    fn add_new_footprint(&mut self, component: &Component, id: &LibId) -> Option<Fp> {
        if lib_id_empty(id) {
            let message = format!("Cannot add {} (no footprint assigned).", component.reference);
            self.report(ReportRow::new(Severity::Error, "no_footprint", message));
            return None;
        }
        let Some(mut footprint) = self.load_footprint(id) else {
            let message = format!("Cannot add {} (footprint '{}' not found).", component.reference, id.format());
            self.report(ReportRow::new(Severity::Error, "footprint_not_found", message).change("", id.format()));
            return None;
        };
        footprint.component_classes.clear();
        let added = if self.dry_run {
            let message = format!("Add {} (footprint '{}').", component.reference, id.format());
            self.report(ReportRow::new(Severity::Action, "add_footprint", message).change("", id.format()));
            None
        } else {
            let position = self.estimate_footprint_insertion_position();
            let mut item = BoardItem::Footprint(footprint);
            let BoardItem::Footprint(footprint) = &item else { unreachable!("the item is a footprint") };
            let delta = position - footprint.pos;
            move_item(&mut item, delta);
            let BoardItem::Footprint(footprint) = item else { unreachable!("the item is a footprint") };
            let uuid = footprint.uuid;
            self.added.push(footprint);
            let message = format!("Added {} (footprint '{}').", component.reference, id.format());
            self.report(ReportRow::new(Severity::Action, "add_footprint", message).item(uuid).change("", id.format()));
            Some(Fp::Added(self.added.len() - 1))
        };
        added
    }

    fn update_component_class(&mut self, fp: Fp, component: &Component) -> bool {
        let footprint = self.fp(fp);
        let current = ComponentClass::of(footprint.component_classes.iter().map(String::as_str));
        let new = ComponentClass::of(component.component_class_names.iter().map(String::as_str));
        let (current_name, new_name) = (current.name(), new.name());
        if current_name == new_name {
            return false;
        }
        let reference = footprint.reference().to_string();
        let message = match (current_name.is_empty(), new_name.is_empty(), self.dry_run) {
            (true, false, true) => format!("Change {reference} component class to '{new_name}'."),
            (false, true, true) => format!("Remove {reference} component class (currently '{current_name}')."),
            (_, _, true) => format!("Change {reference} component class from '{current_name}' to '{new_name}'."),
            (true, false, false) => format!("Changed {reference} component class to '{new_name}'."),
            (false, true, false) => format!("Removed {reference} component class (was '{current_name}')."),
            (_, _, false) => format!("Changed {reference} component class from '{current_name}' to '{new_name}'."),
        };
        let row = ReportRow::new(Severity::Action, "change_component_class", message).on(footprint).change(current_name, new_name);
        if !self.dry_run {
            self.fp_mut(fp).component_classes = new.constituents().to_vec();
        }
        self.report(row);
        true
    }

    fn replace_footprint(&mut self, fp: Fp, component: &Component) -> Option<Fp> {
        if lib_id_empty(&component.fpid) {
            let message = format!("Cannot update {} (no footprint assigned).", component.reference);
            self.report(ReportRow::new(Severity::Error, "no_footprint", message));
            return None;
        }
        let Some(mut new) = self.load_footprint(&component.fpid) else {
            let message = format!("Cannot update {} (footprint '{}' not found).", component.reference, component.fpid.format());
            self.report(ReportRow::new(Severity::Error, "footprint_not_found", message).change("", component.fpid.format()));
            return None;
        };
        let existing = self.fp(fp);
        let (reference, old_id, new_id) = (existing.reference().to_string(), existing.fpid.format(), component.fpid.format());
        let locked = existing.locked && !self.options.override_locks;
        if locked {
            let message = self.verb(
                format!("Cannot change {reference} footprint from '{old_id}' to '{new_id}' (footprint is locked)."),
                format!("Could not change {reference} footprint from '{old_id}' to '{new_id}' (footprint is locked)."),
            );
            let row = ReportRow::new(Severity::Warning, "footprint_locked", message).on(existing).change(old_id, new_id);
            self.report(row);
            return None;
        }
        let row = ReportRow::new(Severity::Action, "change_footprint", String::new()).on(existing).change(old_id.clone(), new_id.clone());
        if self.dry_run {
            self.report(ReportRow { message: format!("Change {reference} footprint from '{old_id}' to '{new_id}'."), ..row });
            return None;
        }
        fix_up_pads_for_board(&mut new, &self.board);
        let Fp::Board(index) = fp else { unreachable!("only a footprint of the board is replaced") };
        let exchanged = exchange_footprint(&self.board, existing, new, &ExchangeFlags::ALL, &mut false);
        self.exchanged.push((index, exchanged));
        self.report(ReportRow { message: format!("Changed {reference} footprint from '{old_id}' to '{new_id}'."), ..row });
        Some(Fp::Exchanged(self.exchanged.len() - 1))
    }

    fn parent_group(&self, id: Kiid) -> Option<usize> {
        self.board.groups.iter().position(|group| group.members.contains(&id))
    }

    fn update_footprint_group(&mut self, fp: Fp, component: &Component, netlist: &Netlist) -> bool {
        if !self.options.transfer_groups {
            return false;
        }
        let netlist_group = component.group.map(|index| &netlist.groups[index]);
        let new_uuid = netlist_group.map_or(Kiid::NIL, |group| group.uuid);
        let footprint = self.fp(fp);
        let (id, reference) = (footprint.uuid, footprint.reference().to_string());
        let existing = self.parent_group(id);
        let existing_uuid = existing.map_or(Kiid::NIL, |index| self.board.groups[index].uuid);
        let new_group = self.board.groups.iter().position(|group| group.uuid == new_uuid);
        if new_uuid == existing_uuid {
            return false;
        }
        let mut changed = false;
        if let Some(existing) = existing {
            let name = self.board.groups[existing].name.clone();
            let message = self.verb(format!("Remove {reference} from group '{name}'."), format!("Removed {reference} from group '{name}'."));
            if !self.dry_run {
                changed = true;
                let group = &mut self.board.groups[existing];
                group.members.retain(|member| *member != id);
                if group.members.len() < 2 {
                    group.members.clear();
                    self.removed_groups.push(group.uuid);
                }
            }
            let row = ReportRow::new(Severity::Action, "remove_from_group", message).on(self.fp(fp)).change(name, "");
            self.report(row);
        }
        if let Some(netlist_group) = netlist_group {
            let name = netlist_group.name.clone();
            let message = self.verb(format!("Add {reference} to group '{name}'."), format!("Added {reference} to group '{name}'."));
            if !self.dry_run {
                changed = true;
                let index = match new_group {
                    Some(index) => index,
                    None => {
                        self.board.groups.push(Group { name: name.clone(), uuid: new_uuid, locked: false, lib_id: None, members: Vec::new() });
                        self.board.groups.len() - 1
                    }
                };
                for group in &mut self.board.groups {
                    group.members.retain(|member| *member != id);
                }
                self.board.groups[index].members.push(id);
            }
            let row = ReportRow::new(Severity::Action, "add_to_group", message).on(self.fp(fp)).change("", name);
            self.report(row);
        }
        changed
    }

    fn update_component_units(&mut self, fp: Fp, component: &Component) -> bool {
        let units: Vec<UnitInfo> = component.units.iter().map(|unit| UnitInfo { name: unit.unit_name.clone(), pins: unit.pins.clone() }).collect();
        let footprint = self.fp(fp);
        if footprint.units == units {
            return false;
        }
        let reference = footprint.reference().to_string();
        let message = self.verb(format!("Update {reference} unit metadata."), format!("Updated {reference} unit metadata."));
        let row = ReportRow::new(Severity::Action, "update_units", message).on(footprint);
        self.report(row);
        if self.dry_run {
            return false;
        }
        self.fp_mut(fp).units = units;
        true
    }

    fn update_groups(&mut self, netlist: &Netlist) {
        if !self.options.transfer_groups {
            return;
        }
        for index in 0..self.board.groups.len() {
            let Some(netlist_group) = netlist.group_by_uuid(self.board.groups[index].uuid) else { continue };
            let group = &self.board.groups[index];
            if netlist_group.name != group.name {
                let (old, new) = (group.name.clone(), netlist_group.name.clone());
                let message = self.verb(format!("Change group name from '{old}' to '{new}'."), format!("Changed group name from '{old}' to '{new}'."));
                if !self.dry_run {
                    self.board.groups[index].name = new.clone();
                }
                let uuid = self.board.groups[index].uuid;
                self.report(ReportRow::new(Severity::Action, "change_group_name", message).item(uuid).change(old, new));
            }
            let group = &self.board.groups[index];
            let current = group.lib_id.as_deref().map(LibId::parse).unwrap_or_default();
            if netlist_group.lib_id != current {
                let (old, new) = (current.format(), netlist_group.lib_id.format());
                let message = self.verb(
                    format!("Change group library link from '{old}' to '{new}'."),
                    format!("Changed group library link from '{old}' to '{new}'."),
                );
                if !self.dry_run {
                    self.board.groups[index].lib_id = (!netlist_group.lib_id.item.is_empty()).then(|| new.clone());
                }
                let uuid = self.board.groups[index].uuid;
                self.report(ReportRow::new(Severity::Action, "change_group_library_link", message).item(uuid).change(old, new));
            }
            for member in &netlist_group.members {
                if member.0.is_empty() {
                    continue;
                }
                let member_uuid = if member.0.len() == 1 { member.0[0] } else { Kiid::from_name(&member.as_string()) };
                let Some(child) = self.board.groups.iter().position(|candidate| candidate.uuid == member_uuid) else { continue };
                let parent_uuid = self.board.groups[index].uuid;
                if child == index || self.parent_group(member_uuid) == Some(index) {
                    continue;
                }
                let (child_name, name) = (self.board.groups[child].name.clone(), self.board.groups[index].name.clone());
                let message =
                    self.verb(format!("Add group '{child_name}' to group '{name}'."), format!("Added group '{child_name}' to group '{name}'."));
                if !self.dry_run {
                    for group in &mut self.board.groups {
                        group.members.retain(|id| *id != member_uuid);
                    }
                    self.board.groups[index].members.push(member_uuid);
                }
                self.report(ReportRow::new(Severity::Action, "add_group_to_group", message).item(parent_uuid).change("", child_name));
            }
        }
    }

    pub(super) fn update_netlist(&mut self, netlist: &Netlist) -> Vec<usize> {
        let mut used: BTreeSet<Fp> = BTreeSet::new();
        let mut footprint_map: Vec<Option<Fp>> = vec![None; netlist.components.len()];
        self.cache_copper_zone_connections();
        if !self.dry_run {
            self.current = (0..self.board.nets.len()).map(|code| code == 0).collect();
        }
        for component in &netlist.components {
            self.schematic_net_names.extend(component.nets.iter().map(|net| net.net_name.clone()));
        }
        for (index, component) in netlist.components.iter().enumerate() {
            if component.properties.contains_key("exclude_from_board") || self.only.as_ref().is_some_and(|only| !only.contains(&component.reference)) {
                continue;
            }
            let message = format!("Processing symbol '{}:{}'.", component.reference, component.fpid.format());
            self.report(ReportRow::new(Severity::Info, "processing_symbol", message));
            let base_fpid = &component.fpid;
            let has_base_fpid = !lib_id_empty(base_fpid);
            if is_legacy(base_fpid) {
                let message = format!(
                    "Warning: {} footprint '{}' is missing a library name. Use the full 'Library:Footprint' format to avoid \
                     repeated update notifications.",
                    component.reference,
                    base_fpid.format()
                );
                self.report(ReportRow::new(Severity::Warning, "legacy_footprint_id", message));
            }

            let same_reference = |i: &usize| self.board.footprints[*i].reference().to_lowercase() == component.reference.to_lowercase();
            let mut matching: Vec<Fp> = (0..self.board.footprints.len())
                .filter(|i| {
                    if self.options.lookup_by_timestamp {
                        component.kiids.iter().any(|&uuid| {
                            let mut base = component.path.clone();
                            base.0.push(uuid);
                            self.paths[*i] == base
                        })
                    } else {
                        same_reference(i)
                    }
                })
                .map(Fp::Board)
                .collect();
            if matching.is_empty() && self.only.is_some() {
                matching = (0..self.board.footprints.len()).filter(|i| self.paths[*i].0.is_empty() && same_reference(i)).map(Fp::Board).collect();
            }

            let mut expected: Vec<LibId> = Vec::new();
            let mut add_expected = |id: LibId| {
                if !lib_id_empty(&id) && !expected.iter().any(|e| e.format() == id.format()) {
                    expected.push(id);
                }
            };
            add_expected(base_fpid.clone());
            for variant in &component.variants {
                if let Some((_, value)) = variant.fields.iter().find(|(name, _)| name == "Footprint").filter(|(_, value)| !value.is_empty()) {
                    add_expected(LibId::parse(value));
                }
            }
            let is_expected = |id: &LibId| {
                !lib_id_empty(id) && expected.iter().any(|e| e.format() == id.format() || fpids_equivalent(id, e))
            };
            let take_matching = |updater: &Updater, used: &BTreeSet<Fp>, id: &LibId| {
                matching.iter().copied().find(|fp| !used.contains(fp) && fpids_equivalent(&updater.fp(*fp).fpid, id))
            };

            let mut base: Option<Fp> = if has_base_fpid {
                take_matching(self, &used, base_fpid)
            } else {
                matching.first().copied()
            };
            if base.is_none() && self.options.replace_footprints && !matching.is_empty() {
                let candidate = matching.iter().copied().find(|fp| !used.contains(fp) && !is_expected(&self.fp(*fp).fpid));
                if let Some(candidate) = candidate {
                    base = Some(self.replace_footprint(candidate, component).unwrap_or(candidate));
                }
            }
            if base.is_none() && !self.options.replace_footprints {
                base = matching.iter().copied().find(|fp| !used.contains(fp) && !is_expected(&self.fp(*fp).fpid));
            }
            if base.is_none() && (has_base_fpid || expected.is_empty()) {
                base = self.add_new_footprint(component, base_fpid);
            }
            let mut component_footprints: Vec<Fp> = Vec::new();
            if let Some(base) = base {
                component_footprints.push(base);
                used.insert(base);
                footprint_map[index] = Some(base);
            }
            for id in &expected {
                if fpids_equivalent(id, base_fpid) || fpids_equivalent(base_fpid, id) {
                    continue;
                }
                let footprint = match take_matching(self, &used, id) {
                    Some(footprint) => Some(footprint),
                    None => self.add_new_footprint(component, id),
                };
                if let Some(footprint) = footprint {
                    component_footprints.push(footprint);
                    used.insert(footprint);
                }
            }
            for &fp in &component_footprints {
                self.update_footprint_parameters(fp, component);
                self.update_footprint_group(fp, component, netlist);
                self.update_component_pad_connections(fp, component);
                self.update_component_class(fp, component);
                self.update_component_units(fp, component);
            }
            if !component_footprints.is_empty() {
                self.apply_component_variants(component, &component_footprints, base_fpid);
            }
        }

        if self.only.is_some() {
            return if self.dry_run { Vec::new() } else { self.push() };
        }
        self.update_copper_zone_nets(netlist);
        self.update_groups(netlist);

        for i in 0..self.board.footprints.len() {
            let footprint = &self.board.footprints[i];
            let mut matched = false;
            let mut do_delete = self.options.delete_unused_footprints;
            if footprint.attributes & FP_BOARD_ONLY > 0 {
                do_delete = false;
            }
            let mut stale_variant_footprint = false;
            if used.contains(&Fp::Board(i)) {
                matched = true;
            } else {
                let component = if self.options.lookup_by_timestamp {
                    netlist.component_index_by_path(&self.paths[i]).map(|index| &netlist.components[index])
                } else {
                    netlist.component_by_reference(footprint.reference())
                };
                if let Some(component) = component.filter(|component| !component.properties.contains_key("exclude_from_board")) {
                    if self.options.replace_footprints && !component.variants.is_empty() {
                        stale_variant_footprint = true;
                    } else {
                        matched = true;
                    }
                }
            }
            if stale_variant_footprint {
                do_delete = true;
            }
            let reference = footprint.reference().to_string();
            if do_delete && !matched && footprint.locked && !self.options.override_locks {
                let message = self.verb(
                    format!("Cannot remove unused footprint {reference} (footprint is locked)."),
                    format!("Could not remove unused footprint {reference} (footprint is locked)."),
                );
                let row = ReportRow::new(Severity::Warning, "footprint_locked", message).on(&self.board.footprints[i]);
                self.report(row);
                do_delete = false;
            }
            if do_delete && !matched {
                let message = self.verb(format!("Remove unused footprint {reference}."), format!("Removed unused footprint {reference}."));
                if !self.dry_run {
                    self.removed.push(i);
                }
                let row = ReportRow::new(Severity::Action, "remove_footprint", message).on(&self.board.footprints[i]);
                self.report(row);
            } else if !self.dry_run {
                let footprint = &mut self.board.footprints[i];
                if !matched {
                    footprint.path.clear();
                }
                for pad in &footprint.pads {
                    if let Some(current) = usize::try_from(pad.net).ok().and_then(|code| self.current.get_mut(code)) {
                        *current = true;
                    }
                }
            }
        }

        if self.dry_run {
            return Vec::new();
        }
        self.test_connectivity(netlist, &footprint_map);
        let mut unused: Vec<usize> = (0..self.current.len()).filter(|&code| !self.current[code]).collect();
        unused.sort_by(|&a, &b| self.board.nets[a].cmp(&self.board.nets[b]));
        for code in unused {
            let name = self.board.nets[code].clone();
            self.report(ReportRow::new(Severity::Action, "remove_net", format!("Removed unused net {name}.")).change(name, ""));
        }
        self.remove_unused_nets();
        self.update_variant_registry(netlist);
        self.push()
    }

    fn push(&mut self) -> Vec<usize> {
        let replaced: Vec<usize> = self.exchanged.iter().map(|(index, _)| *index).collect();
        for (index, footprint) in std::mem::take(&mut self.exchanged) {
            self.board.footprints[index] = footprint.into();
        }
        let mut removed: Vec<usize> = self.removed.iter().copied().filter(|index| !replaced.contains(index)).collect();
        removed.sort_unstable();
        removed.dedup();
        for &index in removed.iter().rev() {
            let id = self.board.footprints.remove(index).uuid;
            for group in &mut self.board.groups {
                group.members.retain(|member| *member != id);
            }
        }
        let removed_groups = std::mem::take(&mut self.removed_groups);
        self.board.groups.retain(|group| !removed_groups.contains(&group.uuid));
        let first = self.board.footprints.len();
        self.board.footprints.extend(self.added.drain(..).map(Shared::new));
        (first..self.board.footprints.len()).collect()
    }

    pub(super) fn finish(&mut self) {
        self.rows.push(ReportRow::new(Severity::Action, "blank", String::new()));
        self.rows.push(ReportRow::new(Severity::Action, "blank", String::new()));
        let message = format!("Total warnings: {}, errors: {}.", self.warning_count, self.error_count);
        self.rows.push(ReportRow::new(Severity::Info, "totals", message));
    }
}
