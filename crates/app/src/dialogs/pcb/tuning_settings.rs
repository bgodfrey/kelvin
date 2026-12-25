// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_tuning_pattern_properties.cpp (the amplitude, spacing, corner style and
// target length of the length tuning tools).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::Value;

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Values, text};
use crate::shell::palette::form::Form;

const KEEP: &str = "The value in force; the project's tuning defaults until you change it.";

static CONTROLS: [Control; 10] = [
    Control::new(ArgDef::new("override_custom_rules", ArgKind::Bool, "").default("false"), "Override custom rules", "Target"),
    Control::new(ArgDef::new("domain", ArgKind::Text, "").values(&["length", "delay"]).default("\"length\""), "Tune", "Target").choices(&["Length", "Delay"]).help("The length radio button or the delay radio button of KiCad. It needs Override custom rules."),
    Control::new(ArgDef::new("target_length", ArgKind::Integer, LENGTH), "Target length", "Target").help("The length that the pattern tunes to. It needs Override custom rules."),
    Control::new(ArgDef::new("target_delay", ArgKind::Integer, "The delay in picoseconds, 0 to 2,147."), "Target delay (ps)", "Target").help("The delay that the pattern tunes to. It needs Override custom rules and the Delay choice."),
    Control::new(ArgDef::new("min_amplitude", ArgKind::Integer, LENGTH), "Minimum amplitude (A)", "Pattern").help(KEEP),
    Control::new(ArgDef::new("max_amplitude", ArgKind::Integer, LENGTH), "Maximum amplitude (A)", "Pattern").help(KEEP),
    Control::new(ArgDef::new("spacing", ArgKind::Integer, LENGTH), "Spacing (s)", "Pattern").help(KEEP),
    Control::new(ArgDef::new("corner_style", ArgKind::Text, "").values(&["chamfer", "round"]), "Corner style", "Pattern").choices(&["Chamfer", "Fillet"]).help(KEEP),
    Control::new(ArgDef::new("corner_radius_percentage", ArgKind::Integer, "A percentage."), "Radius (r)", "Pattern").help(KEEP),
    Control::new(ArgDef::new("single_sided", ArgKind::Bool, "").default("false"), "Single-sided", "Pattern"),
];

pub static TUNING_SETTINGS: Dialog = Dialog {
    title: "Tuning Pattern Properties",
    command: "board.place_tuning_pattern",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save tuning changes",
    ..Dialog::PLAIN
};

fn overriding(values: &Values) -> bool {
    values.get("override_custom_rules").and_then(Value::as_bool).unwrap_or(false)
}

fn delay_domain(values: &Values) -> bool {
    text(values, "domain") == "delay"
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "domain" => overriding(values),
        "target_length" => overriding(values) && !delay_domain(values),
        "target_delay" => overriding(values) && delay_domain(values),
        _ => true,
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let overriding = overriding(values);
    let delay = overriding && delay_domain(values);
    let mut args: Values = CONTROLS
        .iter()
        .filter(|control| control.def.name != "domain")
        .filter(|control| overriding || !matches!(control.def.name, "target_length" | "target_delay"))
        .filter(|control| (control.def.name != "target_length" || !delay) && (control.def.name != "target_delay" || delay))
        .filter_map(|control| Some((control.def.name.to_owned(), values.get(control.def.name).filter(|value| !value.is_null() && **value != Value::String(String::new()))?.clone())))
        .collect();
    args.insert("time_domain".to_owned(), Value::Bool(delay));
    args
}

pub fn fill(form: &mut Form, current: &Value) {
    for name in ["target_length", "min_amplitude", "max_amplitude", "spacing"] {
        if let Some(nm) = current[name].as_i64() {
            form.fill_length(name, nm);
        }
    }
    if let Some(percent) = current["corner_radius_percentage"].as_i64() {
        form.fill("corner_radius_percentage", &percent.to_string());
    }
    if let Some(ps) = current["target_delay"].as_i64() {
        form.fill("target_delay", &ps.to_string());
    }
    form.choose("domain", if current["time_domain"].as_bool().unwrap_or(false) { "delay" } else { "length" });
    for name in ["override_custom_rules", "single_sided"] {
        if let Some(on) = current[name].as_bool() {
            form.toggle(name, on);
        }
    }
    if let Some(style) = current["corner_style"].as_str() {
        form.choose("corner_style", style);
    }
}
