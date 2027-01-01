// Port of KiCad 10.0.8 common/project/net_settings.cpp (the board side: loading with schema migrations, pattern and
// label assignments, GetEffectiveNetClass) and pcbnew/board.cpp (SetProject for legacy net classes,
// SynchronizeNetsAndNetClasses).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::project::project_file::ProjectFile;
use crate::settings::color4d::Color4d;
use crate::sch::connectivity::graph::wx_cmp;
use crate::sch::connectivity::netclass::{for_each_bus_member, Matcher};

use super::legacy_settings::{LegacyNetClassValues, LegacySettings, LoadedNetSettings};
use super::netclass::{NetClass, DEFAULT};
use super::overbar::convert_to_new_overbar_notation;
use super::units::mm_to_iu;

const NET_SETTINGS_SCHEMA_VERSION: i64 = 5;

#[derive(Clone)]
pub struct NetSettings {
    pub default_net_class: NetClass,
    pub net_classes: BTreeMap<String, NetClass>,
    pub label_assignments: BTreeMap<String, BTreeSet<String>>,
    pub(crate) net_chain_classes: BTreeMap<String, String>,
    patterns: Vec<(Matcher, String)>,
}

impl Default for NetSettings {
    fn default() -> NetSettings {
        let mut default_net_class = NetClass::new(DEFAULT, true);
        default_net_class.priority = i32::MAX;
        NetSettings { default_net_class, net_classes: BTreeMap::new(), label_assignments: BTreeMap::new(), net_chain_classes: BTreeMap::new(), patterns: Vec::new() }
    }
}

impl NetSettings {
    pub fn load(project: Option<&ProjectFile>, legacy: &LegacySettings) -> NetSettings {
        let mut settings = NetSettings::default();
        if let Some(Value::Object(json)) = project.and_then(|p| p.get("net_settings")) {
            let mut json = json.clone();
            let version = json.get("meta").and_then(|meta| meta.get("version")).and_then(Value::as_i64);
            if let Some(version) = version.filter(|&v| v >= 0 && v < NET_SETTINGS_SCHEMA_VERSION) {
                migrate(&mut json, version);
            }
            settings.read(&json);
        }
        if !legacy.net_classes.is_empty() {
            settings.take_legacy(legacy);
        }
        if let Some(loaded) = &legacy.loaded_net_settings {
            settings.take_loaded(loaded);
        }
        settings
    }

    pub fn loaded(&self) -> LoadedNetSettings {
        LoadedNetSettings {
            default_net_class: self.default_net_class.clone(),
            net_classes: self.net_classes.clone(),
            pattern_assignments: self.patterns.iter().map(|(matcher, name)| (matcher.pattern.clone(), name.clone())).collect(),
        }
    }

    fn take_loaded(&mut self, loaded: &LoadedNetSettings) {
        self.default_net_class = loaded.default_net_class.clone();
        self.net_classes = loaded.net_classes.clone();
        self.patterns.clear();
        for (pattern, netclass) in &loaded.pattern_assignments {
            self.set_netclass_pattern_assignment(pattern, netclass);
        }
    }

    fn read(&mut self, json: &Map<String, Value>) {
        if let Some(Value::Object(classes)) = json.get("net_chain_classes") {
            self.net_chain_classes = classes.iter().filter_map(|(chain, class)| Some((chain.clone(), class.as_str()?.to_owned()))).collect();
        }
        if let Some(Value::Array(entries)) = json.get("classes") {
            self.net_classes.clear();
            for entry in entries {
                let Some(name) = entry.as_object().and_then(|e| e.get("name")) else { continue };
                let nc = read_net_class(name.as_str().unwrap_or_default(), entry);
                if nc.is_default() {
                    self.default_net_class = nc;
                } else {
                    self.net_classes.insert(nc.name(), nc);
                }
            }
        }
        if let Some(Value::Object(assignments)) = json.get("netclass_assignments") {
            self.label_assignments.clear();
            for (net, classes) in assignments {
                let names = self.label_assignments.entry(net.clone()).or_default();
                let classes: &[Value] = match classes {
                    Value::Array(list) => list,
                    Value::Null => &[],
                    single => std::slice::from_ref(single),
                };
                for class in classes {
                    names.insert(class.as_str().unwrap_or_default().to_string());
                }
            }
        }
        if let Some(Value::Array(entries)) = json.get("netclass_patterns") {
            self.patterns.clear();
            for entry in entries {
                let pattern = entry.get("pattern").and_then(Value::as_str);
                let netclass = entry.get("netclass").and_then(Value::as_str);
                if let (Some(pattern), Some(netclass)) = (pattern, netclass) {
                    self.set_netclass_pattern_assignment(pattern, netclass);
                }
            }
        }
    }

    fn take_legacy(&mut self, legacy: &LegacySettings) {
        let mut legacy_settings = NetSettings::default();
        apply_legacy_values(&mut legacy_settings.default_net_class, &legacy.default_net_class);
        for class in &legacy.net_classes {
            let mut nc = NetClass::new(&class.name, true);
            apply_legacy_values(&mut nc, &class.values);
            for net in &class.nets {
                legacy_settings.set_netclass_pattern_assignment(net, &class.name);
            }
            if class.name == DEFAULT {
                legacy_settings.default_net_class = nc;
            } else {
                legacy_settings.net_classes.insert(class.name.clone(), nc);
            }
        }
        self.default_net_class = legacy_settings.default_net_class;
        self.net_classes = legacy_settings.net_classes;
        self.patterns = legacy_settings.patterns;
    }

    pub fn pattern_assignments(&self) -> impl Iterator<Item = (&str, &str)> {
        self.patterns.iter().map(|(matcher, name)| (matcher.pattern.as_str(), name.as_str()))
    }

    pub fn clear_pattern_assignments(&mut self) {
        self.patterns.clear();
    }

    pub fn remove_pattern_assignment(&mut self, pattern: &str) {
        let mut named = vec![pattern.to_owned()];
        for_each_bus_member(pattern, &mut |member| named.push(member.to_owned()));
        self.patterns.retain(|(matcher, _)| !named.contains(&matcher.pattern));
    }

    pub fn set_netclass_pattern_assignment(&mut self, pattern: &str, netclass: &str) {
        for_each_bus_member(pattern, &mut |member| {
            if !self.patterns.iter().any(|(matcher, name)| matcher.pattern == member && name == netclass) {
                self.patterns.push((Matcher::new(member), netclass.to_string()));
            }
        });
    }

    pub fn net_class_by_name(&self, name: &str) -> Option<&NetClass> {
        if name == DEFAULT { Some(&self.default_net_class) } else { self.net_classes.get(name) }
    }

    fn explicit_or_implicit(&self, name: &str) -> NetClass {
        self.net_class_by_name(name).cloned().unwrap_or_else(|| {
            let mut nc = NetClass::new(name, false);
            nc.priority = i32::MAX - 1;
            nc
        })
    }

    pub fn effective_net_class(&self, net_name: &str) -> NetClass {
        if net_name.is_empty() {
            return self.default_net_class.clone();
        }
        let mut resolved: Vec<NetClass> = Vec::new();
        let mut resolve = |nc: NetClass| {
            if !resolved.iter().any(|r| r.name() == nc.name()) {
                resolved.push(nc);
            }
        };
        if let Some(names) = self.label_assignments.get(net_name) {
            for name in names {
                resolve(self.explicit_or_implicit(name));
            }
        }
        let term: Vec<char> = net_name.chars().collect();
        for (matcher, name) in &self.patterns {
            if matcher.starts_with(net_name, &term) {
                resolve(self.explicit_or_implicit(name));
            }
        }
        if resolved.is_empty() {
            return self.bus_member_net_class(net_name).unwrap_or_else(|| self.default_net_class.clone());
        }
        let mut effective = NetClass::new(&format!("Effective for net: {net_name}"), false);
        self.make_effective_net_class(&mut effective, &mut resolved);
        if resolved.len() == 1 {
            return resolved.remove(0);
        }
        effective.set_constituents(resolved.iter().map(NetClass::name).collect());
        effective
    }

    fn bus_member_net_class(&self, net_name: &str) -> Option<NetClass> {
        let mut shared: Option<NetClass> = None;
        let mut all_same = true;
        let mut is_bus_pattern = false;
        for_each_bus_member(net_name, &mut |member| {
            if member == net_name {
                return;
            }
            is_bus_pattern = true;
            if !all_same {
                return;
            }
            let member_nc = self.effective_net_class(member);
            match &shared {
                None => shared = Some(member_nc),
                Some(first) if first.name() != member_nc.name() => all_same = false,
                Some(_) => {}
            }
        });
        shared.filter(|nc| is_bus_pattern && all_same && nc.name() != DEFAULT)
    }

    fn make_effective_net_class(&self, effective: &mut NetClass, constituents: &mut Vec<NetClass>) {
        constituents.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| wx_cmp(&a.name(), &b.name())));
        for nc in constituents.iter().rev() {
            effective.take_set_parameters(nc);
        }
        if effective.add_missing_defaults(&self.default_net_class) {
            constituents.push(self.default_net_class.clone());
        }
    }

    pub fn synchronize(&self, nets: &[String]) -> Vec<NetClass> {
        nets.iter().map(|net| self.effective_net_class(net)).collect()
    }
}

fn read_net_class(name: &str, entry: &Value) -> NetClass {
    let mut nc = NetClass::new(name, false);
    if let Some(priority) = entry.get("priority").filter(|p| p.is_number()) {
        nc.priority = priority.as_i64().unwrap_or_else(|| priority.as_f64().unwrap_or_default() as i64) as i32;
    }
    if let Some(color) = entry.get("pcb_color").and_then(Color4d::from_json) {
        nc.pcb_color = color;
    }
    if let Some(color) = entry.get("schematic_color").and_then(Color4d::from_json) {
        nc.schematic_color = color;
    }
    if let Some(profile) = entry.get("tuning_profile").and_then(Value::as_str) {
        nc.tuning_profile = profile.to_string();
    }
    let pcb = |key: &str| entry.get(key).and_then(Value::as_f64).map(mm_to_iu);
    let sch = |key: &str| entry.get(key).and_then(Value::as_f64).map(|mils| (mils as i32) * 254);
    let params = [
        (&mut nc.clearance, pcb("clearance")),
        (&mut nc.track_width, pcb("track_width")),
        (&mut nc.via_diameter, pcb("via_diameter")),
        (&mut nc.via_drill, pcb("via_drill")),
        (&mut nc.uvia_diameter, pcb("microvia_diameter")),
        (&mut nc.uvia_drill, pcb("microvia_drill")),
        (&mut nc.diff_pair_width, pcb("diff_pair_width")),
        (&mut nc.diff_pair_gap, pcb("diff_pair_gap")),
        (&mut nc.diff_pair_via_gap, pcb("diff_pair_via_gap")),
        (&mut nc.wire_width, sch("wire_width")),
        (&mut nc.bus_width, sch("bus_width")),
        (&mut nc.line_style, entry.get("line_style").filter(|v| v.is_number()).and_then(Value::as_f64).map(|v| v as i32)),
    ];
    for (param, value) in params {
        if value.is_some() {
            param.value = value;
        }
    }
    nc
}

fn apply_legacy_values(nc: &mut NetClass, values: &LegacyNetClassValues) {
    let params = [
        (&mut nc.clearance, values.clearance),
        (&mut nc.track_width, values.track_width),
        (&mut nc.via_diameter, values.via_diameter),
        (&mut nc.via_drill, values.via_drill),
        (&mut nc.uvia_diameter, values.uvia_diameter),
        (&mut nc.uvia_drill, values.uvia_drill),
        (&mut nc.diff_pair_width, values.diff_pair_width),
        (&mut nc.diff_pair_gap, values.diff_pair_gap),
    ];
    for (param, value) in params {
        if value.is_some() {
            param.value = value;
        }
    }
}

fn migrate(json: &mut Map<String, Value>, version: i64) {
    let classes = |json: &mut Map<String, Value>| -> Option<Vec<Value>> {
        json.get("classes").and_then(Value::as_array).cloned()
    };
    if version < 1 {
        if let Some(mut list) = classes(json) {
            for class in &mut list {
                if let Some(Value::Array(nets)) = class.get_mut("nets") {
                    for net in nets.iter_mut() {
                        *net = Value::String(convert_to_new_overbar_notation(net.as_str().unwrap_or_default()));
                    }
                }
            }
            json.insert("classes".into(), Value::Array(list));
        }
    }
    if version < 3 {
        if let Some(list) = classes(json) {
            let mut patterns = Vec::new();
            for class in &list {
                let (Some(name), Some(Value::Array(nets))) = (class.get("name"), class.get("nets")) else { continue };
                for net in nets {
                    patterns.push(serde_json::json!({ "pattern": net, "netclass": name }));
                }
            }
            json.insert("netclass_patterns".into(), Value::Array(patterns));
        }
    }
    if version < 4 {
        if let Some(mut list) = classes(json) {
            let mut priority = 0;
            for class in &mut list {
                let is_default = class.get("name").and_then(Value::as_str) == Some(DEFAULT);
                let value = if is_default { i32::MAX } else { priority };
                if !is_default {
                    priority += 1;
                }
                if let Some(object) = class.as_object_mut() {
                    object.insert("priority".into(), value.into());
                }
            }
            json.insert("classes".into(), Value::Array(list));
        }
        if let Some(Value::Object(assignments)) = json.get("netclass_assignments") {
            let migrated: Map<String, Value> = assignments
                .iter()
                .map(|(net, class)| {
                    let class = class.as_str().unwrap_or_default();
                    let list = if class.is_empty() { Vec::new() } else { vec![Value::String(class.to_string())] };
                    (net.clone(), Value::Array(list))
                })
                .collect();
            json.insert("netclass_assignments".into(), Value::Object(migrated));
        }
    }
    if version < 5 {
        if let Some(mut list) = classes(json) {
            for class in &mut list {
                if let Some(object) = class.as_object_mut() {
                    object.insert("tuning_profile".into(), Value::String(String::new()));
                }
            }
            json.insert("classes".into(), Value::Array(list));
        }
    }
}
