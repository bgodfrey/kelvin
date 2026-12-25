// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_map_layers.cpp (DIALOG_MAP_LAYERS: the imported layers, the KiCad layer that takes each, Auto-Match Layers, the required layers and Keep KiCad layer names).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::layer::PcbLayerId;
use serde_json::{Value, json};

use crate::dialogs::{Button, Control, Dialog, Picker, Values, source_value};
use crate::shell::State;
use crate::shell::model::LayerId;
use crate::shell::palette::form::{Form, Pick};

const ROWS: usize = 96;
const REQUIRED_MARK: &str = " *";
const UNMATCHED: &str = "Unmatched";
const MUST_MATCH: &str = "All required layers (marked with '*') must be matched. Click Auto-Match Layers to match the remaining layers.";

const fn names() -> [&'static str; ROWS] {
    let mut names = [""; ROWS];
    let mut at = 0;
    while at < ROWS {
        names[at] = row_name(at);
        at += 1;
    }
    names
}

const fn row_name(at: usize) -> &'static str {
    const ALL: [&str; ROWS] = [
        "layer_0", "layer_1", "layer_2", "layer_3", "layer_4", "layer_5", "layer_6", "layer_7", "layer_8", "layer_9", "layer_10", "layer_11", "layer_12", "layer_13", "layer_14", "layer_15", "layer_16", "layer_17", "layer_18", "layer_19",
        "layer_20", "layer_21", "layer_22", "layer_23", "layer_24", "layer_25", "layer_26", "layer_27", "layer_28", "layer_29", "layer_30", "layer_31", "layer_32", "layer_33", "layer_34", "layer_35", "layer_36", "layer_37", "layer_38",
        "layer_39", "layer_40", "layer_41", "layer_42", "layer_43", "layer_44", "layer_45", "layer_46", "layer_47", "layer_48", "layer_49", "layer_50", "layer_51", "layer_52", "layer_53", "layer_54", "layer_55", "layer_56", "layer_57",
        "layer_58", "layer_59", "layer_60", "layer_61", "layer_62", "layer_63", "layer_64", "layer_65", "layer_66", "layer_67", "layer_68", "layer_69", "layer_70", "layer_71", "layer_72", "layer_73", "layer_74", "layer_75", "layer_76",
        "layer_77", "layer_78", "layer_79", "layer_80", "layer_81", "layer_82", "layer_83", "layer_84", "layer_85", "layer_86", "layer_87", "layer_88", "layer_89", "layer_90", "layer_91", "layer_92", "layer_93", "layer_94", "layer_95",
    ];
    ALL[at]
}

const NAMES: [&str; ROWS] = names();

const KEEP: &str = "keep_kicad_layer_names";
const COUNT: &str = "layer_count";
const REQUIRED: &str = "required_layers";

const fn rows() -> [Control; ROWS + 3] {
    let mut controls = [const { Control::new(ArgDef::new(COUNT, ArgKind::Integer, ""), "", "") }; ROWS + 3];
    let mut at = 0;
    while at < ROWS {
        controls[at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Text, ""), "", "Imported Layers").picker(Picker::None);
        at += 1;
    }
    controls[ROWS] = Control::new(ArgDef::new(KEEP, ArgKind::Bool, "").default("false"), "Keep KiCad layer names", "Options");
    controls[ROWS + 1] = Control::new(ArgDef::new(COUNT, ArgKind::Integer, ""), "", "");
    controls[ROWS + 2] = Control::new(ArgDef::new(REQUIRED, ArgKind::Text, ""), "", "");
    controls
}

static CONTROLS: [Control; ROWS + 3] = rows();

pub static IMPORTED_LAYERS: Dialog = Dialog {
    title: "Edit Mapping of Imported Layers",
    command: "board.import_layers",
    controls: &CONTROLS,
    args,
    shown,
    check,
    apply: "Import",
    buttons: &[Button { label: "Auto-Match Layers", press: auto_match }],
    load,
    ..Dialog::PLAIN
};

fn count(values: &Values) -> usize {
    values.get(COUNT).and_then(Value::as_u64).unwrap_or(0) as usize
}

fn shown(values: &Values, name: &str) -> bool {
    if name == KEEP {
        return true;
    }
    NAMES.iter().position(|row| *row == name).is_some_and(|at| at < count(values))
}

fn picks_of(s: &State, permitted: &[Value]) -> Vec<Pick> {
    permitted
        .iter()
        .filter_map(Value::as_str)
        .map(|name| Pick { value: name.to_owned(), label: name.to_owned(), color: PcbLayerId::name_to_layer(name).map(|layer| s.layer_color(LayerId(layer.0 as u8))) })
        .collect()
}

fn load(s: &State, form: &mut Form) {
    let Some(pending) = s.palette.import_layers.as_ref() else { return };
    let rows = pending.layers.len().min(ROWS);
    form.fill(COUNT, &rows.to_string());
    form.toggle(KEEP, s.ui.pcbnew.import_keep_kicad_layer_names);
    let required: String = pending.layers.iter().take(rows).map(|layer| if layer["required"] == true { '1' } else { '0' }).collect();
    form.fill(REQUIRED, &required);
    for (at, layer) in pending.layers.iter().take(rows).enumerate() {
        let name = layer["name"].as_str().unwrap_or_default();
        let mark = if layer["required"] == true { REQUIRED_MARK } else { "" };
        let permitted = layer["permitted"].as_array().cloned().unwrap_or_default();
        if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == NAMES[at]) {
            field.pick_empty = UNMATCHED;
            field.picks = picks_of(s, &permitted);
            field.source = Some(Pick { value: name.to_owned(), label: format!("{name}{mark}"), color: None });
        }
        form.fill(NAMES[at], layer["auto"].as_str().unwrap_or_default());
    }
}

fn auto_match(s: &mut State) {
    let Some(autos) = s.palette.import_layers.as_ref().map(|pending| pending.layers.iter().map(|layer| layer["auto"].as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>()) else { return };
    let Some(form) = s.palette.form.as_mut() else { return };
    for (at, auto) in autos.iter().enumerate().take(ROWS) {
        form.fill(NAMES[at], auto);
    }
    crate::shell::palette::form::check(s);
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    let required = values.get(REQUIRED).and_then(Value::as_str).unwrap_or_default();
    required
        .chars()
        .enumerate()
        .find(|(at, mark)| *mark == '1' && values.get(NAMES[*at]).and_then(Value::as_str).is_none_or(str::is_empty))
        .map(|(at, _)| (NAMES[at], MUST_MATCH.to_owned()))
}

fn args(values: &Values, form: &Form) -> Values {
    let mut layers = serde_json::Map::new();
    for row in NAMES.iter().take(count(values)) {
        let Some(name) = source_value(form, row).map(str::to_owned) else { continue };
        let kicad = values.get(*row).and_then(Value::as_str).unwrap_or_default();
        layers.insert(name, json!(kicad));
    }
    let mut args = Values::new();
    args.insert("layers".into(), Value::Object(layers));
    args.insert(KEEP.into(), json!(values.get(KEEP).and_then(Value::as_bool).unwrap_or(false)));
    args
}
