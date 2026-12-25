// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp (DIALOG_MULTICHANNEL_GENERATE_RULE_AREAS: the sheets, component classes and groups to generate placement rule areas from, Group items and Replace existing placement areas).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, source_value};
use crate::shell::State;
use crate::shell::palette::form::{Form, Input, Pick};

const PER_KIND: usize = 40;
const ROWS: usize = PER_KIND * 3;
const NAMES: [&str; ROWS] = [
    "row_0", "row_1", "row_2", "row_3", "row_4", "row_5", "row_6", "row_7", "row_8", "row_9", "row_10", "row_11", "row_12", "row_13", "row_14", "row_15", "row_16", "row_17", "row_18", "row_19",
    "row_20", "row_21", "row_22", "row_23", "row_24", "row_25", "row_26", "row_27", "row_28", "row_29", "row_30", "row_31", "row_32", "row_33", "row_34", "row_35", "row_36", "row_37", "row_38",
    "row_39", "row_40", "row_41", "row_42", "row_43", "row_44", "row_45", "row_46", "row_47", "row_48", "row_49", "row_50", "row_51", "row_52", "row_53", "row_54", "row_55", "row_56", "row_57",
    "row_58", "row_59", "row_60", "row_61", "row_62", "row_63", "row_64", "row_65", "row_66", "row_67", "row_68", "row_69", "row_70", "row_71", "row_72", "row_73", "row_74", "row_75", "row_76",
    "row_77", "row_78", "row_79", "row_80", "row_81", "row_82", "row_83", "row_84", "row_85", "row_86", "row_87", "row_88", "row_89", "row_90", "row_91", "row_92", "row_93", "row_94", "row_95",
    "row_96", "row_97", "row_98", "row_99", "row_100", "row_101", "row_102", "row_103", "row_104", "row_105", "row_106", "row_107", "row_108", "row_109", "row_110", "row_111", "row_112",
    "row_113", "row_114", "row_115", "row_116", "row_117", "row_118", "row_119"
];
const COUNTS: [&str; 3] = ["sheet_count", "class_count", "group_count"];
const KINDS: [&str; 3] = ["sheet", "component_class", "group"];
const SECTIONS: [&str; 3] = ["Sheets", "Component classes", "Groups"];
const REPLACE: &str = "replace_existing";
const GROUP_ITEMS: &str = "group_items";
const TOO_FEW: &str = "Cannot auto-generate any placement areas because the schematic has only one or no hierarchical sheets, groups, or component classes.";

const fn controls() -> [Control; ROWS + 5] {
    let mut controls = [const { Control::new(ArgDef::new("sheet_count", ArgKind::Integer, ""), "", "") }; ROWS + 5];
    controls[0] = Control::new(ArgDef::new(COUNTS[0], ArgKind::Integer, ""), "", "");
    controls[1] = Control::new(ArgDef::new(COUNTS[1], ArgKind::Integer, ""), "", "");
    controls[2] = Control::new(ArgDef::new(COUNTS[2], ArgKind::Integer, ""), "", "");
    controls[3] = Control::new(ArgDef::new(REPLACE, ArgKind::Bool, "").default("false"), "Replace existing placement areas", "Options");
    controls[4] = Control::new(ArgDef::new(GROUP_ITEMS, ArgKind::Bool, "").default("false"), "Group items with their rule area", "Options");
    let mut at = 0;
    while at < ROWS {
        controls[5 + at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Bool, "").default("false"), "", SECTIONS[at / PER_KIND]);
        at += 1;
    }
    controls
}

static CONTROLS: [Control; ROWS + 5] = controls();

pub static GENERATE_RULE_AREAS: Dialog = Dialog {
    title: "Generate Multichannel Rule Areas",
    command: "board.generate_rule_areas",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Generate",
    load,
    ..Dialog::PLAIN
};

fn count(values: &Values, kind: usize) -> usize {
    values.get(COUNTS[kind]).and_then(Value::as_u64).unwrap_or(0) as usize
}

fn shown(values: &Values, name: &str) -> bool {
    if COUNTS.contains(&name) {
        return false;
    }
    match NAMES.iter().position(|row| *row == name) {
        Some(at) => at % PER_KIND < count(values, at / PER_KIND),
        None => true,
    }
}

fn sources(s: &State) -> Vec<Value> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let Ok(listed) = engine.query("board.rule_area_sources", &json!({})) else { return Vec::new() };
    listed["sources"].as_array().cloned().unwrap_or_default()
}

pub fn why_not(s: &State) -> Option<&'static str> {
    let board = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| board);
    let mut sheets = board.into_iter().flat_map(|board| board.footprints.iter().map(|footprint| footprint.sheetname.as_str()));
    let several_sheets = sheets.next().is_some_and(|first| sheets.any(|sheet| sheet != first));
    (!several_sheets && sources(s).len() <= 1).then_some(TOO_FEW)
}

fn load(s: &State, form: &mut Form) {
    let all = sources(s);
    for (kind, name) in KINDS.iter().enumerate() {
        let rows: Vec<&Value> = all.iter().filter(|source| source["kind"] == *name).take(PER_KIND).collect();
        form.fill(COUNTS[kind], &rows.len().to_string());
        for (at, source) in rows.iter().enumerate() {
            let key = source["key"].as_str().unwrap_or_default();
            let file = source["sheet_file"].as_str().filter(|file| !file.is_empty()).map(|file| format!(" ({file})")).unwrap_or_default();
            let exists = if source["exists"] == true { ", has a rule area" } else { "" };
            let count = source["components"].as_array().map_or(0, Vec::len);
            let row = NAMES[kind * PER_KIND + at];
            if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == row) {
                field.source = Some(Pick { value: key.to_owned(), label: format!("{key}{file}: {count} footprints{exists}"), color: None });
                field.input = Input::Toggle(Some(false));
            }
        }
    }
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    for (kind, key) in ["sheets", "component_classes", "groups"].into_iter().enumerate() {
        let chosen: Vec<Value> = (0..count(values, kind))
            .map(|at| NAMES[kind * PER_KIND + at])
            .filter(|row| values.get(*row).and_then(Value::as_bool) == Some(true))
            .filter_map(|row| source_value(form, row).map(Value::from))
            .collect();
        args.insert(key.into(), Value::Array(chosen));
    }
    for option in [REPLACE, GROUP_ITEMS] {
        args.insert(option.into(), values.get(option).cloned().unwrap_or(Value::Bool(false)));
    }
    args
}
