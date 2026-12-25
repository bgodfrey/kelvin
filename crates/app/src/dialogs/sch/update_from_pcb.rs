// Port of KiCad 10.0.8 eeschema/dialogs/dialog_update_from_pcb.cpp (DIALOG_UPDATE_FROM_PCB: the options, the dry run, the update, the report).

use kelvin_engine::core::{ArgDef, ArgKind};

use crate::dialogs::{Button, Control, Dialog, dry_run};
use crate::shell::State;
use crate::shell::palette::form::{self, Form};

static CONTROLS: [Control; 10] = [
    Control::new(ArgDef::new("relink_footprints", ArgKind::Bool, "").default("false"), "Re-link footprints to schematic symbols based on their reference designators", "Options"),
    Control::new(ArgDef::new("references", ArgKind::Bool, "").default("true"), "Reference designators", "Update Symbols"),
    Control::new(ArgDef::new("footprints", ArgKind::Bool, "").default("true"), "Footprint assignments", "Update Symbols"),
    Control::new(ArgDef::new("values", ArgKind::Bool, "").default("true"), "Values", "Update Symbols"),
    Control::new(ArgDef::new("net_names", ArgKind::Bool, "").default("true"), "Net names", "Update Symbols"),
    Control::new(ArgDef::new("attributes", ArgKind::Bool, "").default("true"), "Attributes", "Update Symbols"),
    Control::new(ArgDef::new("prefer_unit_swaps", ArgKind::Bool, "").default("true"), "Prefer symbol unit swaps over label swaps", "Update Symbols")
        .help("When possible, detect footprint gate swaps and apply corresponding symbol unit swaps instead of changing net labels."),
    Control::new(ArgDef::new("other_fields", ArgKind::Bool, "").default("true"), "Other fields", "Update Symbols"),
    Control::new(ArgDef::new("prefer_pin_swaps", ArgKind::Bool, "").default("true"), "Prefer symbol pin swaps over label swaps", "Update Symbols")
        .help("When possible, swap symbol pins to match footprint pad net swaps instead of changing net labels."),
    Control::new(ArgDef::new("allow_unconstrained_pin_swaps", ArgKind::Bool, "").default("false"), "Allow unconstrained pin swaps", ""),
];

static BUTTONS: [Button; 1] = [Button { label: "Perform dry run", press: report_dry_run }];

pub static UPDATE_FROM_PCB: Dialog = Dialog {
    report: "Changes to Be Applied",
    idle: "Perform dry run reports what Update Schematic would do. Update Schematic makes the changes.",
    title: "Update Schematic from PCB",
    command: "schematic.update_from_board",
    controls: &CONTROLS,
    shown: |_, name| name != "allow_unconstrained_pin_swaps",
    apply: "Update Schematic",
    buttons: &BUTTONS,
    modeless: true,
    load,
    ..Dialog::PLAIN
};

fn load(s: &State, form: &mut Form) {
    form.toggle("allow_unconstrained_pin_swaps", s.ui.eeschema.input_allow_unconstrained_pin_swaps);
}

fn report_dry_run(s: &mut State) {
    if dry_run(s) {
        form::record_messages(s);
        form::check(s);
    }
}
