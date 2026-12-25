// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_update_pcb.cpp (DIALOG_UPDATE_PCB: the options, PerformUpdate with and without the dry run, the report).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::Value;

use crate::dialogs::{Button, Control, Dialog, Values, dry_run};
use crate::shell::State;
use crate::shell::palette::form;

static CONTROLS: [Control; 7] = [
    Control::new(ArgDef::new("relink_footprints", ArgKind::Bool, "").default("false"), "Re-link footprints to schematic symbols based on their reference designators", "Options"),
    Control::new(ArgDef::new("transfer_groups", ArgKind::Bool, "").default("false"), "Group footprints based on symbol group", "Options"),
    Control::new(ArgDef::new("replace_footprints", ArgKind::Bool, "").default("true"), "Replace footprints with those specified by symbols", "Update Footprints"),
    Control::new(ArgDef::new("delete_extra_footprints", ArgKind::Bool, "").default("false"), "Delete footprints with no symbols", "Update Footprints"),
    Control::new(ArgDef::new("override_locks", ArgKind::Bool, "").default("false"), "Override locks", "Update Footprints"),
    Control::new(ArgDef::new("update_fields", ArgKind::Bool, "").default("true"), "Update footprint fields from symbols", "Update Fields"),
    Control::new(ArgDef::new("remove_extra_fields", ArgKind::Bool, "").default("false"), "Remove footprint fields not found in symbols", "Update Fields"),
];

static BUTTONS: [Button; 1] = [Button { label: "Perform dry run", press: report_dry_run }];

pub static UPDATE_PCB: Dialog = Dialog {
    report: "Changes to apply:",
    idle: "Perform dry run reports what Update PCB would do. Update PCB makes the changes.",
    title: "Update PCB from Schematic",
    command: "board.update_from_schematic",
    controls: &CONTROLS,
    apply: "Update PCB",
    buttons: &BUTTONS,
    modeless: true,
    closed: place_new_footprints,
    ..Dialog::PLAIN
};

fn place_new_footprints(s: &mut State, _: &Values) {
    s.place_updated_footprints();
}

pub fn changed_options(values: &Values) -> Vec<String> {
    CONTROLS
        .iter()
        .filter_map(|control| {
            let first: Option<Value> = control.def.default.and_then(|default| serde_json::from_str(default).ok());
            let now = values.get(control.def.name)?;
            (Some(now) != first.as_ref()).then(|| format!("{} {}", control.label, if now.as_bool() == Some(true) { "on" } else { "off" }))
        })
        .collect()
}

fn report_dry_run(s: &mut State) {
    if dry_run(s) {
        form::record_report(s, "board.update_from_schematic", true);
        form::check(s);
    }
}
