// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_multichannel_repeat_layout.cpp (DIALOG_MULTICHANNEL_REPEAT_LAYOUT: the reference rule area, the anchor footprint, the target rule areas with their compatibility and the copy options).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::kiid::Kiid;
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Picker, Values, source_value};
use crate::shell::State;
use crate::shell::palette::form::{Form, Input, Pick};

const ROWS: usize = 48;
const NAMES: [&str; ROWS] = [
    "area_0", "area_1", "area_2", "area_3", "area_4", "area_5", "area_6", "area_7", "area_8", "area_9", "area_10", "area_11", "area_12", "area_13", "area_14", "area_15", "area_16", "area_17", "area_18", "area_19", "area_20", "area_21",
    "area_22", "area_23", "area_24", "area_25", "area_26", "area_27", "area_28", "area_29", "area_30", "area_31", "area_32", "area_33", "area_34", "area_35", "area_36", "area_37", "area_38", "area_39", "area_40", "area_41", "area_42",
    "area_43", "area_44", "area_45", "area_46", "area_47",
];
const REFERENCE: &str = "reference";
const COUNT: &str = "area_count";
const ANCHOR: &str = "anchor";
const NO_TARGETS: &str = "No Rule Areas were found to repeat the layout to.";
const NONE_TICKED: &str = "Tick at least one target Rule Area.";
const OPTIONS: [&str; 6] = ["copy_placement", "copy_routing", "connected_routing_only", "copy_other_items", "group_items", "include_locked"];

const fn controls() -> [Control; ROWS + 9] {
    let mut controls = [const { Control::new(ArgDef::new(COUNT, ArgKind::Integer, ""), "", "") }; ROWS + 9];
    controls[0] = Control::new(ArgDef::new(REFERENCE, ArgKind::Text, ""), "", "");
    controls[1] = Control::new(ArgDef::new(COUNT, ArgKind::Integer, ""), "", "");
    controls[2] = Control::new(ArgDef::new(ANCHOR, ArgKind::Text, ""), "Anchor footprint", "Reference area").picker(Picker::None);
    controls[3] = Control::new(ArgDef::new(OPTIONS[0], ArgKind::Bool, "").default("true"), "Copy placement", "Options");
    controls[4] = Control::new(ArgDef::new(OPTIONS[1], ArgKind::Bool, "").default("true"), "Copy routing", "Options");
    controls[5] = Control::new(ArgDef::new(OPTIONS[2], ArgKind::Bool, "").default("false"), "Only copy routing of the matched nets", "Options");
    controls[6] = Control::new(ArgDef::new(OPTIONS[3], ArgKind::Bool, "").default("true"), "Copy zones and graphics", "Options");
    controls[7] = Control::new(ArgDef::new(OPTIONS[4], ArgKind::Bool, "").default("false"), "Group the items of each area", "Options");
    controls[8] = Control::new(ArgDef::new(OPTIONS[5], ArgKind::Bool, "").default("true"), "Include locked items", "Options");
    let mut at = 0;
    while at < ROWS {
        controls[9 + at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Bool, "").default("false"), "", "Target Rule Areas");
        at += 1;
    }
    controls
}

static CONTROLS: [Control; ROWS + 9] = controls();

pub static REPEAT_LAYOUT: Dialog = Dialog {
    title: "Repeat Multichannel Layout",
    command: "board.repeat_layout",
    controls: &CONTROLS,
    args,
    shown,
    check,
    apply: "Repeat Layout",
    load,
    ..Dialog::PLAIN
};

fn count(values: &Values) -> usize {
    values.get(COUNT).and_then(Value::as_u64).unwrap_or(0) as usize
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        REFERENCE | COUNT => false,
        _ => NAMES.iter().position(|row| *row == name).is_none_or(|at| at < count(values)),
    }
}

fn listed_areas(s: &State) -> Vec<Value> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let Ok(listed) = engine.query("board.multichannel_areas", &json!({})) else { return Vec::new() };
    listed["areas"].as_array().cloned().unwrap_or_default()
}

fn selected_with_members(s: &State) -> Vec<Kiid> {
    let mut selected = s.shown_selection();
    if let Some(engine) = s.engine.as_ref() {
        let groups = &engine.design().pcb().groups;
        let members: Vec<_> = groups.iter().filter(|group| selected.contains(&group.uuid)).flat_map(|group| group.members.iter().copied()).collect();
        selected.extend(members);
    }
    selected
}

fn selected_reference(s: &State, areas: &[Value]) -> Vec<String> {
    let selected = selected_with_members(s);
    areas.iter().filter_map(|area| area["id"].as_str()).filter(|id| selected.iter().any(|picked| picked.to_string() == *id)).map(str::to_owned).collect()
}

pub fn needs_reference(s: &State) -> bool {
    selected_reference(s, &listed_areas(s)).len() != 1
}

pub fn is_reference_area(s: &State, id: Kiid) -> bool {
    listed_areas(s).iter().any(|area| area["id"].as_str() == Some(id.to_string().as_str()))
}

pub fn why_not(s: &State) -> Option<&'static str> {
    let Some((_, board)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return None };
    let areas: Vec<Kiid> = board.zones.iter().filter(|zone| zone.is_rule_area && zone.placement_enabled).map(|zone| zone.uuid).collect();
    let selected = selected_with_members(s);
    if areas.iter().filter(|area| selected.contains(area)).count() != 1 {
        None
    } else if areas.len() < 2 {
        Some(NO_TARGETS)
    } else {
        None
    }
}

fn load(s: &State, form: &mut Form) {
    let Some(reference) = selected_reference(s, &listed_areas(s)).into_iter().next() else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    let Ok(checked) = engine.query("board.multichannel_areas", &json!({ "reference": reference })) else { return };
    form.fill(REFERENCE, &reference);
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == ANCHOR) {
        field.pick_empty = "None";
        field.picks = checked["reference"]["components"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|name| Pick { value: name.to_owned(), label: name.to_owned(), color: None }).collect();
    }
    let mut targets: Vec<Value> = checked["targets"].as_array().cloned().unwrap_or_default();
    targets.sort_by(|a, b| b["ok"].as_bool().cmp(&a["ok"].as_bool()).then_with(|| a["name"].as_str().cmp(&b["name"].as_str())));
    targets.truncate(ROWS);
    form.fill(COUNT, &targets.len().to_string());
    for (at, target) in targets.iter().enumerate() {
        let ok = target["ok"].as_bool().unwrap_or(false);
        let name = target["name"].as_str().unwrap_or_default();
        let status = if ok { "OK" } else { target["error"].as_str().unwrap_or_default() };
        if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == NAMES[at]) {
            field.source = Some(Pick { value: target["id"].as_str().unwrap_or_default().to_owned(), label: format!("{name}: {status}"), color: None });
            field.input = Input::Toggle(Some(ok));
        }
    }
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    let ticked = NAMES.iter().take(count(values)).any(|row| values.get(*row).and_then(Value::as_bool) == Some(true));
    (!ticked).then(|| (NAMES[0], NONE_TICKED.to_owned()))
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert(REFERENCE.into(), values.get(REFERENCE).cloned().unwrap_or_default());
    let targets: Vec<Value> = NAMES
        .iter()
        .take(count(values))
        .filter(|row| values.get(**row).and_then(Value::as_bool) == Some(true))
        .filter_map(|row| source_value(form, row).map(Value::from))
        .collect();
    args.insert("targets".into(), Value::Array(targets));
    if let Some(anchor) = values.get(ANCHOR).and_then(Value::as_str).filter(|anchor| !anchor.is_empty()) {
        args.insert(ANCHOR.into(), json!(anchor));
    }
    for option in OPTIONS {
        args.insert(option.into(), values.get(option).cloned().unwrap_or(Value::Bool(false)));
    }
    args
}
