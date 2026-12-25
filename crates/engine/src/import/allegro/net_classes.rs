// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp (applyConstraintSets, applyNetConstraints, resolveMatchGroupName, applyMatchGroups)
// and pcbnew/pcb_io/allegro/convert/allegro_db.cpp (FIELD_LIST, NET::GetNetMinLineWidth, BRD_DB::VisitNets).

use std::collections::{BTreeMap, HashSet};

use crate::io_error::IoError;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::{NetClass, Param, DEFAULT};

use super::block_types::{Block, Net, Substruct};
use super::builder::{data_as, Builder, R};
use super::structs::FmtVer;

const FIELD_MIN_LINE_WIDTH: u16 = 0x55;
const FIELD_PHYS_CONSTRAINT_SET: u16 = 0x1A0;
const ALLEGRO_DEFAULT: &str = "Allegro_Default";

enum FieldValue {
    Text(String),
    Word(u32),
}

struct ConstraintSetDefinition {
    line_width: i32,
    clearance: i32,
    diff_pair_gap: i32,
}

use crate::ctext::eq_ignore_case as compare_no_case;

fn parameter(value: i32, netclass: &NetClass) -> Param {
    Param { value: Some(value), parent: netclass.name() }
}

fn field_value(block: &Block) -> FieldValue {
    let field = data_as!(block, Field);
    match (&field.substruct, field.sub_type) {
        (Substruct::Text(text), 0x68) => FieldValue::Text(super::db::wx(text)),
        (Substruct::Word(word), 0x66) => FieldValue::Word(*word),
        _ => FieldValue::Text(String::new()),
    }
}

impl<'a> Builder<'a> {
    fn visit_nets(&self) -> Vec<(&'a Block, &'a Net)> {
        let list = self.db.header.ll_0x1b_nets;
        let mut nets = Vec::new();
        for block in self.walk(list.head, list.tail) {
            if block.block_type != 0x1B {
                break;
            }
            nets.push((block, data_as!(block, Net)));
        }
        nets
    }

    fn net_field_chain(&self, block: &Block, net: &Net) -> R<Vec<&'a Block>> {
        let (head, tail) = (net.fields_ptr, block.key);
        let mut chain = Vec::new();
        if head == tail || head == 0 {
            return Ok(chain);
        }
        let db = self.db;
        let mut visited = HashSet::new();
        let mut current = db.db_object_by_key(head);
        while let Some(object) = current {
            chain.push(object);
            let next = object.primary_next();
            if !visited.insert(next) {
                return Err(IoError::new(format!("Detected loop in DB_REF_CHAIN at key {next:#010x} for m_FieldsChain")));
            }
            if next == tail || next == 0 {
                break;
            }
            current = db.db_object_by_key(next);
        }
        Ok(chain)
    }

    fn net_field(&self, block: &Block, net: &Net, code: u16) -> R<Option<&'a Block>> {
        Ok(self.net_field_chain(block, net)?.into_iter().find(|field| field.block_type == 0x03 && data_as!(field, Field).hdr1 == code))
    }

    fn net_min_line_width(&self, block: &Block, net: &Net) -> R<Option<i32>> {
        let Some(field) = self.net_field(block, net, FIELD_MIN_LINE_WIDTH)? else { return Ok(None) };
        match field_value(field) {
            FieldValue::Word(word) => Ok(Some(word as i32)),
            FieldValue::Text(_) => Err(IoError::new(format!("FIELD code {FIELD_MIN_LINE_WIDTH:#04x} is not an integer (subtype: {:#04x} )", data_as!(field, Field).sub_type))),
        }
    }

    fn constraint_set_name_from_field(&self, field_key: u32) -> String {
        let Some(block) = self.db.object_by_key(field_key).filter(|block| block.block_type == 0x03) else { return String::new() };
        let Substruct::Text(text) = &data_as!(block, Field).substruct else { return String::new() };
        let Some(separator) = text.windows(2).position(|pair| pair == b":\\") else { return String::new() };
        let mut extracted = text[separator + 2..].to_vec();
        if extracted.last() == Some(&b'\\') {
            extracted.pop();
        }
        super::db::wx(&extracted)
    }

    fn assign_net_class(&self, net_settings: &mut NetSettings, net_classes: &mut BTreeMap<u32, String>, net_key: u32, netclass: &str) {
        let Some(&code) = self.net_cache.get(&net_key) else { return };
        let net_name = self.board.nets[(code - 1) as usize].clone();
        net_settings.set_netclass_pattern_assignment(&net_name, netclass);
        net_classes.insert(net_key, netclass.to_string());
    }

    pub fn apply_constraint_sets(&mut self, net_settings: &mut NetSettings, net_classes: &mut BTreeMap<u32, String>) -> R<()> {
        let is_v172_plus = self.db.fmt_ver >= FmtVer::V172;
        let mut constraint_sets: BTreeMap<String, ConstraintSetDefinition> = BTreeMap::new();
        let mut key_to_set_name: BTreeMap<u32, String> = BTreeMap::new();
        let mut index = 0;
        let list = self.db.header.ll_0x1d_0x1e_0x1f;
        for block in self.walk(list.head, list.tail) {
            if block.block_type != 0x1D {
                continue;
            }
            let constraint_set = data_as!(block, ConstraintSet);
            let mut name = self.db.string(constraint_set.name_str_key);
            if name.is_empty() && constraint_set.field_ptr != 0 {
                name = self.constraint_set_name_from_field(constraint_set.field_ptr);
            }
            if name.is_empty() {
                name = format!("CS_{index}");
            }
            index += 1;
            let Some(record) = constraint_set.data_b.first() else { continue };
            let mut fields = [0i32; 14];
            for (field, &bytes) in fields.iter_mut().zip(record.as_chunks().0) {
                *field = i32::from_le_bytes(bytes);
            }
            let (line_width, clearance) = if is_v172_plus { (self.scale_int(fields[1]), self.scale_int(fields[4])) } else { (self.scale_int(fields[0]), self.scale_int(fields[1])) };
            let definition = ConstraintSetDefinition { line_width, clearance, diff_pair_gap: self.scale_int(fields[7]) };
            constraint_sets.insert(name.clone(), definition);
            key_to_set_name.insert(constraint_set.name_str_key, name);
        }
        if constraint_sets.is_empty() {
            return Ok(());
        }
        for (name, definition) in &constraint_sets {
            let netclass_name = if compare_no_case(name, DEFAULT) { ALLEGRO_DEFAULT.to_string() } else { name.clone() };
            if net_settings.net_classes.contains_key(&netclass_name) {
                continue;
            }
            let mut netclass = NetClass::new(&netclass_name, false);
            if definition.line_width > 0 {
                netclass.track_width = parameter(definition.line_width, &netclass);
            }
            if definition.clearance > 0 {
                netclass.clearance = parameter(definition.clearance, &netclass);
            }
            if definition.diff_pair_gap > 0 {
                netclass.diff_pair_gap = parameter(definition.diff_pair_gap, &netclass);
                if definition.line_width > 0 {
                    netclass.diff_pair_width = parameter(definition.line_width, &netclass);
                }
            }
            net_settings.net_classes.insert(netclass_name, netclass);
        }
        let default_set_name = constraint_sets.keys().find(|name| compare_no_case(name, "DEFAULT")).cloned().unwrap_or_default();
        for (block, net) in self.visit_nets() {
            let mut assigned = String::new();
            match self.net_field(block, net, FIELD_PHYS_CONSTRAINT_SET)?.map(field_value) {
                Some(FieldValue::Word(word)) => {
                    if let Some(name) = key_to_set_name.get(&word) {
                        assigned = name.clone();
                    }
                }
                Some(FieldValue::Text(text)) => {
                    if constraint_sets.contains_key(&text) {
                        assigned = text;
                    }
                }
                None => {}
            }
            if assigned.is_empty() && !default_set_name.is_empty() {
                assigned = default_set_name.clone();
            }
            if assigned.is_empty() {
                continue;
            }
            let netclass_name = if compare_no_case(&assigned, DEFAULT) { ALLEGRO_DEFAULT.to_string() } else { assigned };
            if !net_settings.net_classes.contains_key(&netclass_name) {
                continue;
            }
            self.assign_net_class(net_settings, net_classes, block.key, &netclass_name);
        }
        Ok(())
    }

    pub fn apply_net_constraints(&mut self, net_settings: &mut NetSettings, net_classes: &mut BTreeMap<u32, String>) -> R<()> {
        let mut width_to_net_keys: BTreeMap<i32, Vec<u32>> = BTreeMap::new();
        for (block, net) in self.visit_nets() {
            let Some(min_width) = self.net_min_line_width(block, net)?.filter(|&width| width > 0) else { continue };
            width_to_net_keys.entry(self.scale_int(min_width)).or_default().push(block.key);
        }
        for (width, net_keys) in width_to_net_keys {
            let width_mils = (width + 12700) / 25400;
            let netclass_name = format!("W{width_mils}mil");
            if net_settings.net_classes.contains_key(&netclass_name) {
                continue;
            }
            let mut netclass = NetClass::new(&netclass_name, false);
            netclass.track_width = parameter(width, &netclass);
            net_settings.net_classes.insert(netclass_name.clone(), netclass);
            for net_key in net_keys {
                self.assign_net_class(net_settings, net_classes, net_key, &netclass_name);
            }
        }
        Ok(())
    }

    fn match_group_name(&self, net: &Net) -> String {
        if net.match_group_ptr == 0 {
            return String::new();
        }
        let Some(block) = self.db.object_by_key(net.match_group_ptr) else { return String::new() };
        let table_key = match block.block_type {
            0x26 => {
                let mut table_key = data_as!(block, MatchGroup).group_ptr;
                if table_key != 0 && let Some(next) = self.db.object_by_key(table_key).filter(|next| next.block_type == 0x26) {
                    table_key = data_as!(next, MatchGroup).group_ptr;
                }
                table_key
            }
            0x2C => net.match_group_ptr,
            _ => return String::new(),
        };
        if table_key == 0 {
            return String::new();
        }
        let Some(table_block) = self.db.object_by_key(table_key).filter(|table| table.block_type == 0x2C) else { return String::new() };
        let table = data_as!(table_block, Table);
        if table.string_ptr == 0 {
            return String::new();
        }
        self.db.string(table.string_ptr)
    }

    pub fn apply_match_groups(&mut self, net_settings: &mut NetSettings, net_classes: &mut BTreeMap<u32, String>) {
        let mut group_to_net_keys: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        let list = self.db.header.ll_0x1b_nets;
        for block in self.walk(list.head, list.tail) {
            if block.block_type != 0x1B {
                continue;
            }
            let name = self.match_group_name(data_as!(block, Net));
            if !name.is_empty() {
                group_to_net_keys.entry(name).or_default().push(block.key);
            }
        }
        for (group_name, net_keys) in group_to_net_keys {
            let prefix = if net_keys.len() == 2 { "DP_" } else { "MG_" };
            let netclass_name = format!("{prefix}{group_name}");
            if net_settings.net_classes.contains_key(&netclass_name) {
                continue;
            }
            let mut netclass = NetClass::new(&netclass_name, false);
            for net_key in &net_keys {
                if !self.net_cache.contains_key(net_key) {
                    continue;
                }
                let existing = net_classes.get(net_key).and_then(|name| net_settings.net_class_by_name(name));
                if let Some(existing) = existing.filter(|existing| existing.name() != DEFAULT) {
                    if existing.clearance.has() {
                        netclass.clearance = parameter(existing.clearance.get(), &netclass);
                    }
                    if existing.track_width.has() {
                        netclass.track_width = parameter(existing.track_width.get(), &netclass);
                    }
                    if existing.diff_pair_gap.has() {
                        netclass.diff_pair_gap = parameter(existing.diff_pair_gap.get(), &netclass);
                    }
                    if existing.diff_pair_width.has() {
                        netclass.diff_pair_width = parameter(existing.diff_pair_width.get(), &netclass);
                    }
                    break;
                }
            }
            net_settings.net_classes.insert(netclass_name.clone(), netclass);
            for net_key in net_keys {
                self.assign_net_class(net_settings, net_classes, net_key, &netclass_name);
            }
        }
    }
}
