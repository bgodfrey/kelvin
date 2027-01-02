// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (ROUTER_TOOL::RouterOptions) and the dialog of
// pcbnew/router/dialog_pns_settings.cpp: the mode and the switches of the interactive router.

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::Value;

use crate::dialogs::{Control, Dialog, Values};
use crate::shell::palette::form::Form;

const OPTIONS: [&str; 12] = [
    "mode",
    "shove_vias",
    "jump_over_obstacles",
    "remove_loops",
    "smart_pads",
    "smooth_dragged_segments",
    "optimize_entire_dragged_track",
    "auto_posture",
    "fix_all_segments",
    "orthogonal_pad_entry",
    "allow_drc_violations",
    "free_angle_mode",
];

const fn switch(name: &'static str, on: bool, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default(if on { "true" } else { "false" }), label, section)
}

static CONTROLS: [Control; 12] = [
    Control::new(ArgDef::new("mode", ArgKind::Text, "").values(&["mark_obstacles", "shove", "hug", "walkaround"]).default("\"walkaround\""), "Mode", "")
        .choices(&["Highlight collisions", "Shove", "Hug and push", "Walk around"])
        .help("Shove pushes the tracks that are in the way. Walk around routes past them. Highlight collisions routes through them and marks the conflicts. Hug and push slides a track along what is in the way and pushes only when it does not fit."),
    switch("shove_vias", true, "Shove vias", "Shove"),
    switch("jump_over_obstacles", false, "Jump over obstacles", "Shove"),
    switch("allow_drc_violations", false, "Allow DRC violations", "Highlight collisions"),
    switch("free_angle_mode", false, "Free angle mode", "Highlight collisions"),
    switch("remove_loops", true, "Remove redundant tracks", "Routing"),
    switch("smart_pads", true, "Optimize pad connections", "Routing"),
    switch("smooth_dragged_segments", true, "Smooth dragged segments", "Routing"),
    switch("optimize_entire_dragged_track", false, "Optimize entire track being dragged", "Routing"),
    switch("auto_posture", true, "Pick the corner posture from the mouse", "Routing"),
    switch("fix_all_segments", true, "Fix all segments when routing", "Routing"),
    switch("orthogonal_pad_entry", true, "Leave and enter pads straight", "Routing")
        .help("A track leaves a pad along one of the pad's axes and runs a track width past its edge before it bends. The same holds for the pad it ends on. An exit that would collide is not taken."),
];

pub static ROUTER_SETTINGS: Dialog = Dialog {
    title: "Interactive Router Settings",
    command: "route.set_settings",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save router settings",
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    let mode = values.get("mode").and_then(Value::as_str).unwrap_or("walkaround");
    match name {
        "shove_vias" | "jump_over_obstacles" => mode != "mark_obstacles",
        "allow_drc_violations" | "free_angle_mode" => mode == "mark_obstacles",
        _ => true,
    }
}

fn args(values: &Values, _: &Form) -> Values {
    CONTROLS.iter().filter_map(|control| Some((control.def.name.to_owned(), values.get(control.def.name)?.clone()))).collect()
}

pub fn fill(form: &mut Form, current: &Value) {
    for name in OPTIONS {
        match &current[name] {
            Value::Bool(on) => form.toggle(name, *on),
            Value::String(value) => form.choose(name, value),
            _ => {}
        }
    }
}
