// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_exchange_footprints.cpp (the Update Footprints from Library and Change Footprints dialogs of the board editor).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::footprint::Footprint;
use serde_json::json;

use crate::dialogs::{Button, Control, Dialog, Values, text as text_of};
use crate::shell::State;
use crate::shell::palette::form::Form;

const SCOPE: &str = "Footprints";
const OPTIONS: &str = "Options";
const LIBRARY_ID: &str = "A library footprint, library:name.";

const OPTION_NAMES: [&str; 8] = [
    "remove_extra_texts",
    "reset_text_layers",
    "reset_text_effects",
    "reset_text_positions",
    "reset_text_content",
    "reset_fabrication_attributes",
    "reset_clearance_overrides",
    "reset_3d_models",
];

static BUTTONS: [Button; 2] = [Button { label: "Check all update options", press: check_all }, Button { label: "Uncheck all update options", press: uncheck_all }];

fn choose_library_id(s: &mut State) {
    crate::shell::chooser::open_for_field(s, "library_id");
}

fn choose_new_footprint(s: &mut State) {
    crate::shell::chooser::open_for_field(s, "footprint");
}

fn set_options(s: &mut State, on: bool) {
    if let Some(form) = s.palette.form.as_mut() {
        for name in OPTION_NAMES {
            form.toggle(name, on);
        }
    }
    crate::shell::palette::form::check(s);
}

fn check_all(s: &mut State) {
    set_options(s, true);
}

fn uncheck_all(s: &mut State) {
    set_options(s, false);
}

const fn matching(values: &'static [&'static str], choices: &'static [&'static str]) -> Control {
    Control::new(ArgDef::new("match", ArgKind::Text, "").values(values), "Match", SCOPE).choices(choices)
}

const fn text(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, ""), label, SCOPE)
}

const fn option(name: &'static str, label: &'static str, on: bool) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default(if on { "true" } else { "false" }), label, OPTIONS)
}

static UPDATE_CONTROLS: [Control; 12] = [
    matching(
        &["all", "selected", "reference", "value", "library_id"],
        &["All footprints on board", "Selected footprints", "Reference designator matches", "Value matches", "Library id"],
    ),
    text("reference", "Reference designator").help("Wildcards * and ?; not case sensitive."),
    text("value", "Value").help("Wildcards * and ?; not case sensitive."),
    text("library_id", "Library id").help(LIBRARY_ID).browse(choose_library_id),
    option("remove_extra_texts", "Remove text items if not in library footprint", false),
    option("reset_text_layers", "Update/reset text layers and visibilities", false),
    option("reset_text_effects", "Update/reset text sizes and styles", false),
    option("reset_text_positions", "Update/reset text positions", false),
    option("reset_text_content", "Update/reset text content", false),
    option("reset_fabrication_attributes", "Update/reset fabrication attributes", false),
    option("reset_clearance_overrides", "Update/reset clearance overrides", true),
    option("reset_3d_models", "Update/reset 3D models", true),
];

static CHANGE_CONTROLS: [Control; 13] = [
    matching(&["selected", "reference", "value", "library_id"], &["Selected footprints", "Reference designator matches", "Value matches", "Library id"]),
    text("reference", "Reference designator").help("Wildcards * and ?; not case sensitive."),
    text("value", "Value").help("Wildcards * and ?; not case sensitive."),
    text("library_id", "Library id").help(LIBRARY_ID).browse(choose_library_id),
    Control::new(ArgDef::new("footprint", ArgKind::Text, ""), "New footprint library id", "New Footprint").help(LIBRARY_ID).browse(choose_new_footprint),
    option("remove_extra_texts", "Remove text items if not in library footprint", false),
    option("reset_text_layers", "Update text layers and visibilities", true),
    option("reset_text_effects", "Update text sizes and styles", true),
    option("reset_text_positions", "Update text positions", true),
    option("reset_text_content", "Update text content", true),
    option("reset_fabrication_attributes", "Update fabrication attributes", true),
    option("reset_clearance_overrides", "Update clearance overrides", true),
    option("reset_3d_models", "Update 3D models", true),
];

pub static UPDATE_FOOTPRINTS: Dialog = Dialog {
    report: "Report",
    idle: "Update replaces the matching footprints by their library footprints.",
    title: "Update Footprints from Library",
    command: "board.exchange_footprints",
    controls: &UPDATE_CONTROLS,
    args: update_args,
    shown,
    apply: "Update",
    buttons: &BUTTONS,
    modeless: true,
    load,
    ..Dialog::PLAIN
};

pub static CHANGE_FOOTPRINTS: Dialog = Dialog {
    report: "Report",
    idle: "Change replaces the matching footprints by the new footprint.",
    title: "Change Footprints",
    command: "board.exchange_footprints",
    controls: &CHANGE_CONTROLS,
    args: change_args,
    shown,
    apply: "Change",
    buttons: &BUTTONS,
    modeless: true,
    load,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "reference" | "value" | "library_id" => text_of(values, "match") == name,
        _ => true,
    }
}

fn selected<'a>(s: &'a State, ids: &[String]) -> Option<&'a Footprint> {
    let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
    board.footprints.iter().find(|footprint| ids.iter().any(|id| *id == footprint.uuid.to_string())).map(|footprint| &**footprint)
}

fn load(s: &State, form: &mut Form) {
    let update = form.fields.iter().all(|field| field.def.name != "footprint");
    let Some(footprint) = selected(s, &form.ids) else {
        form.choose("match", if update { "all" } else { "reference" });
        return;
    };
    form.fill("reference", footprint.reference());
    form.fill("value", footprint.value());
    form.fill("library_id", &footprint.fpid.format());
    form.choose("match", "selected");
}

fn args_of(mode: &str, values: &Values, form: &Form) -> Values {
    let mut args = values.clone();
    args.insert("mode".into(), json!(mode));
    args.insert("selection".into(), json!(form.ids));
    let pattern = match text_of(values, "match") {
        "reference" | "value" | "library_id" => text_of(values, text_of(values, "match")).to_owned(),
        _ => String::new(),
    };
    for name in ["reference", "value", "library_id"] {
        args.remove(name);
    }
    args.insert("pattern".into(), json!(pattern));
    args
}

fn update_args(values: &Values, form: &Form) -> Values {
    args_of("update", values, form)
}

fn change_args(values: &Values, form: &Form) -> Values {
    args_of("change", values, form)
}
