// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_import_netlist.cpp (DIALOG_IMPORT_NETLIST: the netlist file, the way footprints match symbols, the options, Load and Test Netlist as the dry run, Update PCB as the import, the report).

use kelvin_engine::core::{ArgDef, ArgKind};

use crate::dialogs::{Button, Control, Dialog, Values, dry_run};
use crate::shell::State;
use crate::shell::palette::form::{self, Form};
use crate::shell::palette::form_import::ImportDraft;

const MATCHES: [&str; 2] = ["timestamp", "reference"];

static CONTROLS: [Control; 7] = [
    Control::new(ArgDef::new("netlist", ArgKind::Text, "The path of the netlist file.").required(), "Netlist file", "")
        .help("A netlist in the KiCad or the legacy format."),
    Control::new(ArgDef::new("match", ArgKind::Text, "How footprints match symbols.").values(&MATCHES).default("\"timestamp\""), "Match footprints by", "Options")
        .choices(&["Symbol unique IDs", "Reference designators"])
        .help("A footprint keeps its symbol through the unique ID. Use the reference designator to link footprints that have no symbol link."),
    Control::new(ArgDef::new("replace_footprints", ArgKind::Bool, "").default("true"), "Replace footprints with those specified by symbols", "Options"),
    Control::new(ArgDef::new("delete_extra_footprints", ArgKind::Bool, "").default("false"), "Delete footprints with no symbols", "Options"),
    Control::new(ArgDef::new("transfer_groups", ArgKind::Bool, "").default("false"), "Group footprints based on symbol group", "Options"),
    Control::new(ArgDef::new("override_locks", ArgKind::Bool, "").default("false"), "Override locks", "Options"),
    Control::new(ArgDef::new("recent", ArgKind::Text, "The netlists that were imported last."), "Recent files", ""),
];

static BUTTONS: [Button; 1] = [Button { label: "Load and Test Netlist", press: test_netlist }];

pub static IMPORT_NETLIST: Dialog = Dialog {
    report: "Changes to apply:",
    idle: "Load and Test Netlist reports what the import would do. Update PCB makes the changes.",
    title: "Import Netlist",
    command: "board.import_netlist",
    controls: &CONTROLS,
    args,
    shown: |_, name| name != "recent",
    apply: "Update PCB",
    buttons: &BUTTONS,
    modeless: true,
    load,
    ..Dialog::PLAIN
};

fn load(s: &State, form: &mut Form) {
    let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    form.import = Some(Box::new(ImportDraft::for_netlist(dir)));
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = values.clone();
    args.remove("recent");
    args
}

fn test_netlist(s: &mut State) {
    if dry_run(s) {
        form::record_messages(s);
        form::check(s);
    }
}
