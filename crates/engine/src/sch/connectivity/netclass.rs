// Port of KiCad 10.0.8 common/project/net_settings.cpp (GetEffectiveNetClass, makeEffectiveNetclass,
// addMissingDefaults, ForEachBusMember), the CTX_NETCLASS matchers of common/eda_pattern_match.cpp, and the
// net class assignment of eeschema/connection_graph.cpp (GetNetclassesForDriver, checkNetclassDrivers).

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;

use crate::project::project_file::{NetClass, NetSettings};
use crate::sch::connectivity::connection::{parse_bus_group, parse_bus_vector};
use crate::sch::connectivity::graph::{ConnectionGraph, SgId, wx_cmp};
use crate::sch::connectivity::items::ItemId;
use crate::sch::connectivity::rule_area::RuleArea;
use crate::sch::field::FieldParent;
use crate::sch::label::{Label, LabelKind};
use crate::sch::screen::SchItem;

pub const DEFAULT: &str = "Default";

const PARAMETERS: usize = 10;

#[derive(Debug, Clone)]
struct Class {
    name: String,
    priority: i32,
    has: [bool; PARAMETERS],
    has_tuning_profile: bool,
}

impl Class {
    fn read(class: &NetClass) -> Class {
        let has = [
            class.clearance.is_some(),
            class.track_width.is_some(),
            class.via_diameter.is_some(),
            class.via_drill.is_some(),
            class.microvia_diameter.is_some(),
            class.microvia_drill.is_some(),
            class.diff_pair_width.is_some(),
            class.diff_pair_gap.is_some(),
            class.wire_width.is_some(),
            class.bus_width.is_some(),
        ];
        Class {
            name: class.name.clone(),
            priority: class.priority.map_or(-1, |p| p as i32),
            has,
            has_tuning_profile: class.tuning_profile.as_deref().is_some_and(|t| !t.is_empty()),
        }
    }

    fn implicit(name: &str) -> Class {
        Class { name: name.to_string(), priority: i32::MAX - 1, has: [false; PARAMETERS], has_tuning_profile: false }
    }
}

#[derive(Debug, Clone)]
pub struct Matcher {
    pub pattern: String,
    regex: Option<Regex>,
    wildcard: Vec<char>,
}

impl Matcher {
    pub fn new(pattern: &str) -> Matcher {
        let mut anchored = pattern.to_string();
        if !anchored.starts_with('^') {
            anchored.insert(0, '^');
        }
        if !anchored.ends_with('$') {
            anchored.push('$');
        }
        let regex = if quantifiers_have_operands(&anchored) { Regex::new(&anchored).ok() } else { None };
        Matcher { pattern: pattern.to_string(), regex, wildcard: pattern.chars().collect() }
    }

    pub fn starts_with(&self, term: &str, term_chars: &[char]) -> bool {
        self.regex.as_ref().is_some_and(|r| r.find(term).is_some_and(|m| m.start() == 0)) || crate::core::sch_find::wildcard_matches(term_chars, &self.wildcard)
    }
}

fn quantifiers_have_operands(pattern: &str) -> bool {
    let mut chars = pattern.chars().peekable();
    let mut operand = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
                operand = true;
            }
            '[' => {
                if chars.peek() == Some(&'^') {
                    chars.next();
                }
                if chars.peek() == Some(&']') {
                    chars.next();
                }
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
                operand = true;
            }
            '*' | '+' | '?' => {
                if !operand {
                    return false;
                }
                if chars.peek() == Some(&'?') {
                    chars.next();
                }
                operand = false;
            }
            '{' if chars.peek().is_some_and(char::is_ascii_digit) => {
                if !operand {
                    return false;
                }
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                }
                operand = false;
            }
            '^' | '$' | '|' | '(' => operand = false,
            _ => operand = true,
        }
    }
    true
}

pub fn for_each_bus_member(pattern: &str, function: &mut dyn FnMut(&str)) {
    if let Some((_, members)) = parse_bus_vector(pattern) {
        for member in &members {
            function(member);
        }
    } else if let Some((_, members)) = parse_bus_group(pattern) {
        for member in &members {
            for_each_bus_member(member, function);
        }
    } else {
        function(pattern);
    }
}

#[derive(Debug)]
pub struct NetClasses {
    default: Class,
    classes: BTreeMap<String, Class>,
    patterns: Vec<(Matcher, String)>,
    label_assignments: BTreeMap<String, BTreeSet<String>>,
}

impl NetClasses {
    pub fn new(settings: &NetSettings, label_assignments: BTreeMap<String, BTreeSet<String>>) -> NetClasses {
        let mut default = Class { name: DEFAULT.to_string(), priority: -1, has: [true; PARAMETERS], has_tuning_profile: false };
        let mut classes = BTreeMap::new();
        for class in &settings.classes {
            let class = Class::read(class);
            if class.name == DEFAULT {
                default = class;
            } else {
                classes.insert(class.name.clone(), class);
            }
        }
        let mut patterns: Vec<(Matcher, String)> = Vec::new();
        for entry in &settings.netclass_patterns {
            for_each_bus_member(&entry.pattern, &mut |member| {
                if !patterns.iter().any(|(matcher, netclass)| matcher.pattern == member && *netclass == entry.netclass) {
                    patterns.push((Matcher::new(member), entry.netclass.clone()));
                }
            });
        }
        NetClasses { default, classes, patterns, label_assignments }
    }

    fn explicit(&self, name: &str) -> Option<&Class> {
        if name == DEFAULT { Some(&self.default) } else { self.classes.get(name) }
    }

    pub fn effective_name(&self, net_name: &str) -> String {
        self.effective_constituents(net_name).join(",")
    }

    pub fn effective_constituents(&self, net_name: &str) -> Vec<String> {
        if net_name.is_empty() {
            return vec![self.default.name.clone()];
        }
        let mut resolved: Vec<Class> = Vec::new();
        let mut resolve = |name: &str| {
            if !resolved.iter().any(|class| class.name == name) {
                resolved.push(self.explicit(name).cloned().unwrap_or_else(|| Class::implicit(name)));
            }
        };
        if let Some(names) = self.label_assignments.get(net_name) {
            for name in names {
                resolve(name);
            }
        }
        let term: Vec<char> = net_name.chars().collect();
        for (matcher, name) in &self.patterns {
            if matcher.starts_with(net_name, &term) {
                resolve(name);
            }
        }
        if resolved.is_empty() {
            return vec![self.bus_member_class(net_name).unwrap_or_else(|| self.default.name.clone())];
        }
        resolved.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| wx_cmp(&a.name, &b.name)));
        let missing_parameter = (0..PARAMETERS).any(|i| !resolved.iter().any(|class| class.has[i]));
        let missing_tuning_profile = !resolved.iter().any(|class| class.has_tuning_profile) && self.default.has_tuning_profile;
        if missing_parameter || missing_tuning_profile {
            resolved.push(self.default.clone());
        }
        resolved.into_iter().map(|class| class.name).collect()
    }

    fn bus_member_class(&self, net_name: &str) -> Option<String> {
        let mut shared: Option<String> = None;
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
            let name = self.effective_name(member);
            match &shared {
                None => shared = Some(name),
                Some(first) if *first != name => all_same = false,
                Some(_) => {}
            }
        });
        shared.filter(|name| is_bus_pattern && all_same && name != DEFAULT)
    }
}

pub fn label_assignments(graph: &ConnectionGraph, rule_areas: &[Vec<RuleArea>]) -> BTreeMap<String, BTreeSet<String>> {
    let mut net_name_to_subgraphs: BTreeMap<String, Vec<SgId>> = BTreeMap::new();
    for &sg in &graph.driver_subgraphs {
        let conn = graph.subgraphs[sg].driver_connection.expect("a driver subgraph has a driver connection");
        net_name_to_subgraphs.entry(graph.conns.name(conn, false).to_string()).or_default().push(sg);
    }
    let mut assignments: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (net_name, subgraphs) in &net_name_to_subgraphs {
        let netclasses: BTreeSet<String> = subgraphs
            .iter()
            .flat_map(|&sg| {
                let sheet = graph.subgraphs[sg].sheet;
                graph.subgraphs[sg].items.iter().flat_map(|&item| netclasses_for_driver(graph, rule_areas, item, sheet)).collect::<Vec<_>>()
            })
            .collect();
        if netclasses.is_empty() {
            continue;
        }
        for &sg in subgraphs {
            let conn = graph.subgraphs[sg].driver_connection.expect("a driver subgraph has a driver connection");
            if !graph.conns.is_bus(conn) {
                continue;
            }
            for member in graph.conns.members(conn) {
                let leaves = if graph.conns.is_bus(member) { graph.conns.members(member) } else { vec![member] };
                for leaf in leaves {
                    assignments.entry(graph.conns.name(leaf, false).to_string()).or_default().extend(netclasses.iter().cloned());
                }
            }
        }
        assignments.entry(net_name.clone()).or_default().extend(netclasses);
    }
    assignments
}

fn netclasses_for_driver(graph: &ConnectionGraph, rule_areas: &[Vec<RuleArea>], item: ItemId, sheet: usize) -> Vec<String> {
    let g = graph.item(item);
    let items = &graph.design.screen(g.screen).items;
    let mut labels: Vec<&Label> = rule_areas[g.screen].iter().filter(|area| area.contains(g, items)).flat_map(|area| area.directives.iter().copied()).collect();
    if g.is_label() {
        let SchItem::Label(label) = &items[g.index] else {
            panic!("item {} of screen {} is a label", g.index, g.screen);
        };
        labels.push(label);
    }
    labels
        .iter()
        .flat_map(|label| {
            let parent = if label.kind == LabelKind::Global { FieldParent::GlobalLabel } else { FieldParent::Label };
            label.fields.iter().filter(move |field| field.canonical_name(parent) == "Netclass")
        })
        .map(|field| graph.design.field_shown_text(&field.text.text, sheet))
        .filter(|text| !text.is_empty())
        .collect()
}
