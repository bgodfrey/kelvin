use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::Engine;
use super::design::Design;
use super::part_limits::LIMITS;
use crate::kiid::Kiid;
use crate::library::manager::LibraryManager;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::pcb::drc::rule_editor;
use crate::pcb::footprint::{FP_BOARD_ONLY, Footprint};
use crate::pcb::pad::PadProp;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::padstack::{ZONE_CONNECTION_FULL, ZONE_CONNECTION_INHERITED};
use crate::pcb::polyline::LineChain;
use crate::pcb::zone::{TeardropType, Zone};
use crate::sch::screen::SchItem;

const PROJECT_SECTIONS: [&str; 7] = ["tuning_profiles.tuning_profiles_impedance_geometric", "erc", "schematic.connection_grid_size", "component_class_settings", "board.design_settings.rules", "board.design_settings.rule_severities", "board.design_settings.drc_exclusions"];
const SAME_REACH_NM: i64 = 100;
const MINIMUMS: [&str; 16] = [
    "min_clearance",
    "min_conn",
    "track_min_width",
    "vias_min_annular_width",
    "vias_min_size",
    "min_through_drill",
    "micro_vias_min_size",
    "micro_vias_min_drill",
    "copper_edge_clearance",
    "hole_clearance",
    "hole_to_hole_min",
    "silk_clearance",
    "min_resolved_spokes",
    "min_silk_text_height",
    "min_silk_text_thickness",
    "min_groove_width",
];

#[derive(Debug, Clone, Default)]
struct PartRules {
    text: String,
    reach: Vec<i64>,
}

impl PartRules {
    fn is_plain(&self) -> bool {
        self.text.is_empty() && self.reach.is_empty()
    }

    fn same(&self, other: &PartRules) -> bool {
        self.text == other.text && self.reach.len() == other.reach.len() && self.reach.iter().zip(&other.reach).all(|(a, b)| (a - b).abs() <= SAME_REACH_NM)
    }
}

#[derive(Debug, Clone)]
struct Part {
    fpid: String,
    reference: String,
    rules: PartRules,
    unwired: bool,
    needs: [Option<i32>; LIMITS.len()],
}

#[derive(Debug, Clone)]
struct Pour {
    clearance: i32,
    name: String,
}

const BOARD_ONLY: &str = "allowed (false, false, true)";

type Facts = BTreeMap<String, Value>;

#[derive(Debug, Default)]
struct Diff(BTreeMap<String, (Option<Value>, Option<Value>)>);

impl Diff {
    fn push(&mut self, path: String, before: Option<Value>, after: Option<Value>) {
        if path == "project.net_settings.classes"
            && let (Some((old_order, old)), Some((new_order, new))) = (named_classes(before.as_ref()), named_classes(after.as_ref()))
        {
            if old_order != new_order {
                self.0.insert("net_classes.order".into(), (Some(json!(old_order)), Some(json!(new_order))));
            }
            for (name, row) in &old {
                self.class(name, Some(row), new.get(name).copied());
            }
            for (name, row) in new {
                if !old.contains_key(name) {
                    self.class(name, None, Some(row));
                }
            }
            return;
        }
        self.0.insert(path, (before, after));
    }

    fn class(&mut self, name: &str, before: Option<&Value>, after: Option<&Value>) {
        if before == after {
            return;
        }
        let path = format!("net_classes[{}]", json!(name));
        if let (Some(Value::Object(a)), Some(Value::Object(b))) = (before, after)
            && a.keys().eq(b.keys())
        {
            for (field, value) in a {
                if value != &b[field] {
                    self.0.insert(format!("{path}[{}]", json!(field)), (Some(value.clone()), Some(b[field].clone())));
                }
            }
        } else {
            self.0.insert(path, (before.cloned(), after.cloned()));
        }
    }

    fn only_stricter(&self, rules: bool, board: bool, named_in_rules: bool, classes: bool, fits_a_new_part: impl Fn(&str, f64, f64) -> bool) -> bool {
        self.0.iter().all(|(path, (before, after))| {
            let name = path.rsplit('.').next().unwrap_or_default();
            if path.starts_with("rule_area.") {
                before.is_none() && !named_in_rules
            } else if path.starts_with("net_classes[") || path == "net_classes.order" || path == "project.net_settings.netclass_patterns" {
                classes && !named_in_rules
            } else if path == "board_setup.enabled_layers" {
                !named_in_rules && keeps_all(before.as_ref(), after.as_ref())
            } else if path == "board_setup.has_stackup" || path.starts_with("board_setup.stackup") {
                !named_in_rules
            } else if path == "drc_rules" {
                rules
            } else if path.starts_with("project.board.design_settings.") {
                board
            } else if path.starts_with("board_settings.drc_severities.") {
                severity(before.as_ref()).zip(severity(after.as_ref())).is_some_and(|(old, new)| new > old)
            } else if name == "solder_paste_margin" || name == "solder_paste_margin_ratio" {
                path.starts_with("board_settings.")
            } else if path.starts_with("board_settings.") && MINIMUMS.contains(&name) {
                before.as_ref().and_then(Value::as_f64).zip(after.as_ref().and_then(Value::as_f64)).is_some_and(|(old, new)| new > old || fits_a_new_part(name, old, new))
            } else {
                false
            }
        })
    }

    fn described(self) -> Vec<Value> {
        let side = |value: &Option<Value>, other: &Option<Value>| match value {
            Some(value) => value.clone(),
            None if *other == Some(Value::Null) => json!("(absent)"),
            None => Value::Null,
        };
        self.0.into_iter().map(|(path, (before, after))| json!({ "path": path, "before": side(&before, &after), "after": side(&after, &before) })).collect()
    }
}

fn severity(value: Option<&Value>) -> Option<usize> {
    let name = value?.as_str()?.to_lowercase();
    ["ignore", "warning", "error"].iter().position(|known| *known == name)
}

fn keeps_all(before: Option<&Value>, after: Option<&Value>) -> bool {
    before.and_then(Value::as_array).zip(after.and_then(Value::as_array)).is_some_and(|(before, after)| before.iter().all(|layer| after.contains(layer)))
}

fn class_clearances(facts: &Facts) -> Option<(f64, f64)> {
    let (_, classes) = named_classes(facts.get("project.net_settings.classes"))?;
    classes.get("Default")?.get("clearance")?.as_f64()?;
    let set = classes.values().filter_map(|class| class.get("clearance").filter(|clearance| !clearance.is_null())).map(Value::as_f64).collect::<Option<Vec<f64>>>()?;
    Some((set.iter().copied().fold(f64::INFINITY, f64::min), set.iter().copied().fold(0.0, f64::max)))
}

fn named_classes(value: Option<&Value>) -> Option<(Vec<&str>, BTreeMap<&str, &Value>)> {
    let rows = value?.as_array()?;
    let mut names = Vec::with_capacity(rows.len());
    let mut classes = BTreeMap::new();
    for row in rows {
        let name = row.get("name")?.as_str()?;
        if classes.insert(name, row).is_some() {
            return None;
        }
        names.push(name);
    }
    Some((names, classes))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RuleState {
    shared: Facts,
    names_matter: bool,
    stands_alone: bool,
    layer_names: Vec<String>,
    areas: BTreeMap<String, BTreeSet<String>>,
    parts: BTreeMap<Kiid, Part>,
    pours: BTreeMap<Kiid, Pour>,
}

fn no_symbols(design: &Design) -> bool {
    design.schematic.as_ref().is_none_or(|schematic| schematic.screens.iter().all(|held| !held.screen.items.iter().any(|item| matches!(item, SchItem::Symbol(_)))))
}

impl RuleState {
    pub(crate) fn of(engine: &Engine) -> RuleState {
        let design = engine.design();
        let project = engine.project.as_ref().map(|project| &project.file);
        let mut state = RuleState { names_matter: design.drc_rules.is_some(), stands_alone: no_symbols(design), ..RuleState::default() };
        for section in PROJECT_SECTIONS {
            if let Some(value) = project.and_then(|file| file.get(section)) {
                flatten(&mut state.shared, &format!("project.{section}"), value);
            }
        }
        if let Some(mut classes) = project.and_then(|file| file.get("net_settings")).cloned() {
            if let Some(classes) = classes.as_object_mut() {
                classes.remove("net_colors");
            }
            flatten(&mut state.shared, "project.net_settings", &classes);
        }
        if let Some(rules) = &design.drc_rules {
            state.shared.insert("drc_rules".to_owned(), json!(rules));
        }
        if let Some((_, board)) = &design.board {
            let settings = BoardDesignSettings::load(project, board);
            fields(&mut state.shared, "board_settings", &pretty(&settings));
            let setup = &board.design;
            state.shared.insert("board_setup.allow_soldermask_bridges_in_fps".to_owned(), json!(setup.allow_soldermask_bridges_in_fps));
            state.shared.insert("board_setup.tent_vias_front".to_owned(), json!(setup.tent_vias_front));
            state.shared.insert("board_setup.tent_vias_back".to_owned(), json!(setup.tent_vias_back));
            state.shared.insert("board_setup.enabled_layers".to_owned(), json!(board.enabled_layers.ui_order().into_iter().map(|layer| layer.name()).collect::<Vec<_>>()));
            let implicit = (!setup.has_stackup && setup.stackup == Default::default())
                .then(|| crate::pcb::board_stackup::build_default_stackup_list(board));
            state.shared.insert("board_setup.has_stackup".to_owned(), json!(setup.has_stackup));
            super::setup::stackup_facts(implicit.as_ref().unwrap_or(&setup.stackup), &mut state.shared);
            state.layer_names = board.layers.iter().enumerate().map(|(id, layer)| if layer.user_name == PcbLayerId(id as i32).standard_name() { String::new() } else { layer.user_name.clone() }).collect();
            state.read(board, &settings);
        }
        state
    }

    fn read(&mut self, board: &Board, settings: &BoardDesignSettings) {
        for footprint in &board.footprints {
            let rules = part_rules(footprint);
            let part = self.parts.entry(footprint.uuid).or_insert_with(|| Part { fpid: footprint.fpid.format(), reference: footprint.reference().to_owned(), rules: PartRules::default(), unwired: footprint.pads.iter().all(|pad| pad.net == 0), needs: [None; LIMITS.len()] });
            for (need, limit) in part.needs.iter_mut().zip(&LIMITS).filter(|(_, limit)| limit.lowered(settings)) {
                *need = limit.need(board, footprint);
            }
            part.rules.text.push_str(&rules.text);
            part.rules.reach.extend(rules.reach);
        }
        for zone in board.zones.iter() {
            if zone.is_rule_area {
                self.areas.entry(zone.uuid.to_string()).or_default().insert(area_text(zone));
            } else if zone.teardrop_type == TeardropType::None {
                self.pours.insert(zone.uuid, Pour { clearance: zone.clearance, name: zone.name.clone() });
            }
        }
    }

    fn fits_a_new_part(&self, before: &RuleState, setting: &str, old: f64, new: f64) -> bool {
        let Some((index, limit)) = LIMITS.iter().enumerate().find(|(_, limit)| limit.setting == setting) else { return false };
        let need = self.parts.iter().filter(|(uuid, _)| !before.parts.contains_key(uuid)).filter_map(|(_, part)| part.needs[index]).min();
        limit.is_usual(old) && need.is_some_and(|need| new >= f64::from(need))
    }

    fn only_adds_tighter_rules(&self, before: &RuleState) -> bool {
        fn text(state: &RuleState) -> &str {
            state.shared.get("drc_rules").and_then(Value::as_str).unwrap_or("(version 1)")
        }
        let (was, is) = (text(before), text(self));
        let rules = |text: &str| rule_editor::parse_rules_text(text, "drc_rules").ok();
        let (Some(old), Some(new)) = (rules(was), rules(is)) else { return false };
        fn lines(text: &str) -> impl Iterator<Item = &str> {
            text.lines().map(str::trim).filter(|line| !line.is_empty())
        }
        if !lines(is).zip(lines(was)).all(|(is, was)| is == was) || new.len() < old.len() {
            return false;
        }
        let setting = |name: &str| before.shared.get(&format!("board_settings.{name}")).and_then(Value::as_f64);
        let floor = |ty: DrcConstraintType| match ty {
            DrcConstraintType::Clearance => setting("min_clearance").zip(class_clearances(&before.shared)).map(|(board, (_, class))| board.max(class * 1e6)),
            DrcConstraintType::HoleClearance => setting("hole_clearance"),
            DrcConstraintType::HoleToHole => setting("hole_to_hole_min"),
            DrcConstraintType::EdgeClearance => setting("copper_edge_clearance"),
            DrcConstraintType::SilkClearance => setting("silk_clearance"),
            DrcConstraintType::TrackWidth => setting("track_min_width"),
            DrcConstraintType::AnnularWidth => setting("vias_min_annular_width"),
            DrcConstraintType::ViaDiameter => setting("vias_min_size"),
            DrcConstraintType::Creepage | DrcConstraintType::PhysicalClearance | DrcConstraintType::PhysicalHoleClearance | DrcConstraintType::Disallow => Some(0.0),
            _ => None,
        };
        let tightens = |constraint: &rule_editor::Constraint| {
            let held = old.iter().flat_map(|rule| &rule.constraints).filter(|earlier| earlier.ty == constraint.ty);
            let held = held.map(|earlier| if constraint.ty == DrcConstraintType::Disallow { f64::INFINITY } else { f64::from(earlier.value.min()) }).fold(0.0, f64::max);
            floor(constraint.ty).is_some_and(|floor| f64::from(constraint.value.min()) >= floor.max(held))
        };
        new[old.len()..].iter().all(|rule| matches!(rule.severity, Severity::Undefined | Severity::Error) && rule.constraints.iter().all(tightens))
    }

    pub(crate) fn changed_from(&self, before: &RuleState, libraries: &LibraryManager) -> (Vec<String>, Option<Vec<Value>>) {
        let mut changed = Vec::new();
        let mut diff = Diff::default();
        let tighter = self.only_adds_tighter_rules(before);
        let both_alone = before.stands_alone && self.stands_alone;
        let names_matter = before.names_matter || self.names_matter && !tighter;
        let renamed = names_matter && self.layer_names != before.layer_names;
        if self.shared != before.shared || renamed {
            changed.push("the design rules or board settings".to_owned());
            for path in self.shared.keys().chain(before.shared.keys()) {
                let (old, new) = (before.shared.get(path), self.shared.get(path));
                if old != new {
                    diff.push(path.clone(), old.cloned(), new.cloned());
                }
            }
            if renamed {
                diff.push("board.layer_names".to_owned(), Some(json!(before.layer_names)), Some(json!(self.layer_names)));
            }
        }
        if self.areas != before.areas {
            changed.push("a rule area of the board".to_owned());
            for uuid in self.areas.keys().chain(before.areas.keys()) {
                let (old, new) = (before.areas.get(uuid), self.areas.get(uuid));
                if old != new {
                    diff.push(format!("rule_area.{uuid}"), old.map(|old| json!(old)), new.map(|new| json!(new)));
                }
            }
        }
        for (uuid, part) in &self.parts {
            let old = before.parts.get(uuid);
            match old.filter(|old| old.fpid == part.fpid) {
                Some(old) if old.rules.same(&part.rules) => continue,
                None if old.is_some_and(|old| old.rules.same(&part.rules)) => continue,
                Some(_) => changed.push(format!("the check settings of {}", part.reference)),
                None if part.rules.is_plain() || (part.unwired || both_alone) && part.rules.text == BOARD_ONLY && part.rules.reach.is_empty() => continue,
                None if libraries.footprint(&part.fpid).is_ok_and(|original| part_rules(&original).same(&part.rules)) => continue,
                None => changed.push(format!("{} carries check settings that its library footprint does not", part.reference)),
            }
            diff.push(format!("footprint.{uuid}.check_settings"), old.map(Part::described), Some(part.described()));
        }
        let mut poured = false;
        for (uuid, pour) in &self.pours {
            let Some(old) = before.pours.get(uuid) else { continue };
            if old.clearance != pour.clearance || names_matter && old.name != pour.name {
                poured = true;
                diff.push(format!("copper_pour.{uuid}"), Some(old.described()), Some(pour.described()));
            }
        }
        if poured {
            changed.push("the clearance or name of a copper pour".to_owned());
        }
        let clearances = class_clearances(&before.shared).zip(class_clearances(&self.shared));
        if diff.only_stricter(tighter, [before, self].iter().all(|side| side.shared.contains_key("board_settings.min_clearance")), names_matter, clearances.is_some_and(|((_, highest), (lowest, _))| lowest >= highest), |name, old, new| self.fits_a_new_part(before, name, old, new)) {
            return (Vec::new(), None);
        }
        let described = (!changed.is_empty()).then(|| diff.described());
        (changed, described)
    }
}

impl Part {
    fn described(&self) -> Value {
        json!({ "reference": self.reference, "footprint": self.fpid, "settings": self.rules.text, "reach_nm": self.rules.reach })
    }
}

impl Pour {
    fn described(&self) -> Value {
        json!({ "clearance_nm": self.clearance, "name": self.name })
    }
}

fn flatten(facts: &mut Facts, path: &str, value: &Value) {
    match value.as_object() {
        Some(map) if !map.is_empty() => {
            for (key, value) in map {
                flatten(facts, &format!("{path}.{}", key.replace('\\', "\\\\").replace('.', "\\.")), value);
            }
        }
        _ => {
            facts.insert(path.to_owned(), value.clone());
        }
    }
}

fn pretty(value: &impl std::fmt::Debug) -> String {
    format!("{value:#?}")
}

fn fields(facts: &mut Facts, path: &str, debug: &str) {
    let lines: Vec<&str> = debug.lines().collect();
    debug_fields(facts, path, &lines);
}

fn debug_fields(facts: &mut Facts, path: &str, lines: &[&str]) {
    let indent = |line: &str| line.len() - line.trim_start().len();
    if let [first, inner @ .., _] = lines
        && first.ends_with('{')
        && let Some(depth) = inner.first().map(|line| indent(line))
    {
        let starts: Vec<usize> = (0..inner.len()).filter(|&at| indent(inner[at]) == depth && !inner[at].trim_start().starts_with(['}', ']', ')'])).collect();
        let named: Option<Vec<(&str, &str)>> = starts
            .iter()
            .map(|&at| inner[at].trim_start().split_once(": ").filter(|(name, _)| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')))
            .collect();
        if let Some(named) = named {
            for (n, (name, head)) in named.into_iter().enumerate() {
                let end = starts.get(n + 1).copied().unwrap_or(inner.len());
                let mut child = vec![head];
                child.extend_from_slice(&inner[starts[n] + 1..end]);
                debug_fields(facts, &format!("{path}.{name}"), &child);
            }
            return;
        }
    }
    let joined = lines.iter().map(|line| line.trim()).collect::<Vec<_>>().join(" ");
    let text = joined.strip_suffix(',').unwrap_or(&joined);
    facts.insert(path.to_owned(), serde_json::from_str(text).unwrap_or_else(|_| json!(text)));
}

fn area_text(zone: &Zone) -> String {
    let banned = forbidden(zone).into_iter().zip(["tracks", "vias", "pads", "zone fills", "footprints"]).filter_map(|(on, name)| on.then_some(name)).collect::<Vec<_>>();
    let layers = zone.layers.seq().into_iter().map(|layer| layer.standard_name()).collect::<Vec<_>>();
    let corners = |chain: &LineChain| chain.points.iter().map(|point| format!("{},{}", f64::from(point.x) / 1e6, f64::from(point.y) / 1e6)).collect::<Vec<_>>().join(" ");
    let outline = zone.outline.iter().map(corners).collect::<Vec<_>>().join(" / ");
    let name = if zone.name.is_empty() { String::new() } else { format!("{:?} ", zone.name) };
    format!("{name}on {} forbids {}, corners mm {outline}", layers.join(" "), if banned.is_empty() { "nothing".to_owned() } else { banned.join(" ") })
}

fn forbidden(zone: &Zone) -> [bool; 5] {
    [zone.do_not_allow_tracks, zone.do_not_allow_vias, zone.do_not_allow_pads, zone.do_not_allow_zone_fills, zone.do_not_allow_footprints]
}

fn harmless_connection(to: i32) -> bool {
    matches!(to, ZONE_CONNECTION_INHERITED | ZONE_CONNECTION_FULL)
}

fn part_rules(footprint: &Footprint) -> PartRules {
    let mut text = Vec::new();
    let own = (footprint.clearance, footprint.solder_mask_margin, (!harmless_connection(footprint.zone_connection)).then_some(footprint.zone_connection));
    if own != (None, None, None) {
        text.push(format!("own {own:?}"));
    }
    let left_out_of_parity = footprint.attributes & FP_BOARD_ONLY != 0 && footprint.pads.iter().any(|pad| !pad.number.is_empty());
    let allowed = (footprint.allow_solder_mask_bridges, footprint.allow_missing_courtyard, left_out_of_parity);
    if allowed != (false, false, false) {
        text.push(format!("allowed {allowed:?}"));
    }
    if !footprint.net_tie_pad_groups.is_empty() || footprint.duplicate_pad_numbers_are_jumpers || !footprint.jumper_pad_groups.is_empty() {
        text.push(format!("tied {:?} {} {:?}", footprint.net_tie_pad_groups, footprint.duplicate_pad_numbers_are_jumpers, footprint.jumper_pad_groups));
    }
    let mut pads: Vec<String> = footprint
        .pads
        .iter()
        .filter_map(|pad| {
            let mut layers: Vec<_> = pad.padstack.copper_props.values().map(|props| (props.clearance, props.zone_connection.filter(|&to| !harmless_connection(to)))).filter(|props| *props != (None, None)).collect();
            layers.sort();
            layers.dedup();
            let mut masks = [pad.padstack.solder_mask_margin, pad.padstack.back_solder_mask_margin];
            masks.sort();
            let die = (pad.pad_to_die_length, pad.pad_to_die_delay);
            (!layers.is_empty() || masks != [None, None] || die != (0, 0) || pad.property != PadProp::None).then(|| format!("pad {} {layers:?} {masks:?} {die:?} {:?}", pad.number, pad.property))
        })
        .collect();
    pads.sort();
    text.extend(pads);
    let mut reach = Vec::new();
    for zone in &footprint.zones {
        text.push(format!("zone {} {} {} {:?}", zone.is_rule_area, zone.name, zone.clearance, forbidden(zone)));
        let mut corners: Vec<i64> = zone.outline.iter().flat_map(|ring| &ring.points).map(|corner| f64::from(corner.x - footprint.pos.x).hypot(f64::from(corner.y - footprint.pos.y)).round() as i64).collect();
        corners.sort_unstable();
        reach.extend(corners);
    }
    PartRules { text: text.join("; "), reach }
}

#[test]
fn a_class_approval_shows_only_changed_fields_without_losing_order_or_unknown_settings() {
    let receipt = |before: Value, after: Value| {
        let mut diff = Diff::default();
        diff.push("project.net_settings.classes".into(), Some(before), Some(after));
        diff.described()
    };
    let kept = json!({"name":"Power","width":1});
    let first = json!({"name":"A.B","width":0.2,"other":{"key":1}});
    let last = json!({"name":"A.B","width":0.3,"other":{"key":2}});
    let got = receipt(json!([first, kept]), json!([kept, last]));
    assert_eq!(got, [
        json!({"path":"net_classes.order","before":["A.B","Power"],"after":["Power","A.B"]}),
        json!({"path":r#"net_classes["A.B"]["other"]"#,"before":{"key":1},"after":{"key":2}}),
        json!({"path":r#"net_classes["A.B"]["width"]"#,"before":0.2,"after":0.3}),
    ]);
    assert_eq!(receipt(json!([first, first]), json!([last, first])),
        [json!({"path":"project.net_settings.classes","before":[first,first],"after":[last,first]})]);
}

#[test]
fn a_setting_absent_on_one_side_and_null_on_the_other_keeps_the_rule_diff_approvable() {
    let mut diff = Diff::default();
    diff.push("added".into(), None, Some(Value::Null));
    diff.push("removed".into(), Some(Value::Null), None);
    diff.push("width".into(), None, Some(json!(1)));
    assert_eq!(diff.described(), [
        json!({"path":"added","before":"(absent)","after":null}),
        json!({"path":"removed","before":null,"after":"(absent)"}),
        json!({"path":"width","before":null,"after":1}),
    ]);
}

#[test]
fn a_rule_change_counts_as_stricter_only_when_no_error_can_disappear() {
    let state = |clearance: f64, class: f64, severity: &str| RuleState {
        shared: [
            ("board_settings.min_clearance", json!(clearance)),
            ("board_settings.drc_severities.Clearance", json!(severity)),
            ("project.net_settings.classes", json!([{"name":"Default","clearance":0.2},{"name":"Power","clearance":class}])),
        ].map(|(path, value)| (path.to_owned(), value)).into(),
        ..RuleState::default()
    };
    let libraries = LibraryManager::new(Default::default(), None, None, None);
    let held = |after: &RuleState, before: &RuleState| !after.changed_from(before, &libraries).0.is_empty();
    let before = state(100.0, 0.2, "Warning");
    assert!(!held(&state(150.0, 0.3, "Error"), &before));
    for looser in [state(50.0, 0.3, "Error"), state(150.0, 0.1, "Error"), state(150.0, 0.3, "Ignore")] {
        assert!(held(&looser, &before), "{:?}", looser.shared);
    }
    let mut kept_out = before.clone();
    kept_out.areas.insert("area".into(), BTreeSet::from(["keepout".to_owned()]));
    assert!(!held(&kept_out, &before) && held(&before, &kept_out));
}
