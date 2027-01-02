// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_properties.cpp (the board editor's Footprint Properties: position, side, attributes, clearances and zone connection).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::properties::CoordType;
use kelvin_engine::pcb::footprint::{FP_BOARD_ONLY, FP_SMD, FP_THROUGH_HOLE, Footprint};
use kelvin_engine::pcb::layer::B_CU;
use serde_json::{Value, json};

use super::{ANGLE, LENGTH};
use crate::dialogs::{Button, Control, Dialog, Values, filled, subject_line};
use crate::shell::State;
use crate::shell::keymap::Action;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_report::Details;

const OVERRIDE: &str = "Empty: the value of the board setup.";

static CONTROLS: [Control; 16] = [
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH), "Position X", "Footprint").coord(CoordType::AbsX),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH), "Position Y", "Footprint").coord(CoordType::AbsY),
    Control::new(ArgDef::new("orientation", ArgKind::Number, ANGLE), "Orientation", "Footprint"),
    Control::new(ArgDef::new("side", ArgKind::Text, "").values(&["front", "back"]), "Side", "Footprint").choices(&["Front", "Back"]),
    Control::new(ArgDef::new("locked", ArgKind::Bool, "").default("false"), "Locked", "Footprint").help("A locked footprint cannot be moved or oriented on the canvas, and is selected only when the selection filter allows locked items."),
    Control::new(ArgDef::new("type", ArgKind::Text, "").values(&["through_hole", "smd", "unspecified"]), "Footprint type", "Fabrication Attributes").choices(&["Through hole", "SMD", "Unspecified"]),
    Control::new(ArgDef::new("board_only", ArgKind::Bool, "").default("false"), "Not in schematic", "Fabrication Attributes"),
    Control::new(ArgDef::new("exclude_from_position_files", ArgKind::Bool, "").default("false"), "Exclude from position files", "Fabrication Attributes"),
    Control::new(ArgDef::new("exclude_from_bom", ArgKind::Bool, "").default("false"), "Exclude from bill of materials", "Fabrication Attributes"),
    Control::new(ArgDef::new("dnp", ArgKind::Bool, "").default("false"), "Do not populate", "Fabrication Attributes"),
    Control::new(ArgDef::new("clearance", ArgKind::Integer, LENGTH), "Pad clearance", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("solder_mask_margin", ArgKind::Integer, LENGTH), "Solder mask expansion", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("solder_paste_margin", ArgKind::Integer, LENGTH), "Solder paste clearance", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("solder_paste_margin_ratio", ArgKind::Number, "A percentage."), "Solder paste relative clearance", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("allow_solder_mask_bridges", ArgKind::Bool, "").default("false"), "Allow bridged solder mask apertures between pads", "Clearances"),
    Control::new(ArgDef::new("zone_connection", ArgKind::Text, "").values(&["inherited", "full", "thermal", "none"]), "Pad connection to zones", "Pad Connections").choices(&["Use zone setting", "Solid", "Thermal relief", "None"]),
];

static BUTTONS: [Button; 7] = [
    Button { label: "Fields", press: edit_fields },
    Button { label: "Edit Footprint", press: edit_footprint },
    Button { label: "Edit Library Footprint", press: edit_library_footprint },
    Button { label: "3D Models", press: edit_3d_models },
    Button { label: "Embedded Files", press: edit_embedded_files },
    Button { label: "Update Footprint from Library…", press: update_footprint },
    Button { label: "Change Footprint…", press: change_footprint },
];

pub static BOARD_FOOTPRINT_PROPERTIES: Dialog = Dialog {
    title: "Footprint Properties",
    command: "board.set_footprint_properties",
    controls: &CONTROLS,
    args,
    key: key_of,
    apply: "Save footprint changes",
    buttons: &BUTTONS,
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn key_of(_: &Form) -> String {
    "Board Footprint Properties".to_owned()
}

fn edit_footprint(s: &mut State) {
    s.palette.form = None;
    s.ui.palette_open = false;
    s.run(Action::Command("pcbnew.EditorControl.EditFpInFpEditor"));
}

fn edit_library_footprint(s: &mut State) {
    s.palette.form = None;
    s.ui.palette_open = false;
    s.run(Action::EditLibFpInFpEditor);
}

fn exchange(s: &mut State, action: Action) {
    let ids: std::collections::HashSet<_> = s.palette.form.as_ref().map(|form| form.ids.iter().filter_map(|id| kelvin_engine::kiid::Kiid::parse(id)).collect()).unwrap_or_default();
    s.palette.form = None;
    s.ui.palette_open = false;
    s.set_selection(ids);
    s.run(action);
}

fn update_footprint(s: &mut State) {
    exchange(s, Action::UpdateFootprints);
}

fn change_footprint(s: &mut State) {
    exchange(s, Action::ChangeFootprints);
}

fn edit_fields(s: &mut State) {
    let ids = s.palette.form.as_ref().map(|form| form.ids.clone()).unwrap_or_default();
    s.open_board_fp_fields(&ids);
}

fn edit_embedded_files(s: &mut State) {
    let ids = s.palette.form.as_ref().map(|form| form.ids.clone()).unwrap_or_default();
    s.open_footprint_embedded_files(&ids);
}

fn edit_3d_models(s: &mut State) {
    let ids = s.palette.form.as_ref().map(|form| form.ids.clone()).unwrap_or_default();
    s.open_footprint_models(&ids);
}

fn selected<'a>(s: &'a State, ids: &[String]) -> Option<&'a Footprint> {
    let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
    board.footprints.iter().find(|footprint| ids.iter().any(|id| *id == footprint.uuid.to_string())).map(|footprint| &**footprint)
}

fn load(s: &State, form: &mut Form) {
    let Some(footprint) = selected(s, &form.ids) else { return };
    form.subject = subject_line([footprint.reference(), footprint.value(), &footprint.layer.name()]);
    form.fill_length("x", i64::from(footprint.pos.x));
    form.fill_length("y", i64::from(footprint.pos.y));
    form.fill_angle("orientation", { let mut angle = footprint.orient; angle.normalize180().degrees() });
    form.choose("side", if footprint.layer == B_CU { "back" } else { "front" });
    form.toggle("locked", footprint.locked);
    let kind = if footprint.attributes & FP_THROUGH_HOLE != 0 {
        "through_hole"
    } else if footprint.attributes & FP_SMD != 0 {
        "smd"
    } else {
        "unspecified"
    };
    form.choose("type", kind);
    let variant = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref().map(|(_, board)| board.current_variant.clone())).unwrap_or_default();
    form.toggle("board_only", footprint.attributes & FP_BOARD_ONLY != 0);
    form.toggle("exclude_from_position_files", footprint.excluded_from_pos_files_for_variant(&variant));
    form.toggle("exclude_from_bom", footprint.excluded_from_bom_for_variant(&variant));
    form.toggle("dnp", footprint.dnp_for_variant(&variant));
    for (name, value) in [("clearance", footprint.clearance), ("solder_mask_margin", footprint.solder_mask_margin), ("solder_paste_margin", footprint.solder_paste_margin)] {
        match value {
            Some(nm) => form.fill_length(name, i64::from(nm)),
            None => {
                form.fill(name, "");
            }
        }
    }
    match footprint.solder_paste_margin_ratio {
        Some(ratio) => form.fill_number("solder_paste_margin_ratio", ratio * 100.0),
        None => {
            form.fill("solder_paste_margin_ratio", "");
        }
    }
    form.toggle("allow_solder_mask_bridges", footprint.allow_solder_mask_bridges);
    form.choose("zone_connection", ["inherited", "none", "thermal", "full"][usize::try_from(footprint.zone_connection + 1).unwrap_or(0).min(3)]);
    form.details = Some(Details::list("Jumper groups", jumper_groups_text(footprint), Vec::new()));
}

pub(crate) fn jumper_groups_text(footprint: &Footprint) -> String {
    let mut text = if footprint.duplicate_pad_numbers_are_jumpers { "all pads with duplicate numbers".to_owned() } else { String::new() };
    for group in &footprint.jumper_pad_groups {
        if !text.is_empty() {
            text.push_str(";  ");
        }
        text.push_str(&format!("({})", group.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    if text.is_empty() { "none".to_owned() } else { text }
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("selection".into(), json!(form.ids));
    args.extend(filled(values, ["x", "y", "orientation", "side", "locked", "type", "board_only", "exclude_from_position_files", "exclude_from_bom", "dnp", "allow_solder_mask_bridges", "zone_connection"]));
    for name in ["clearance", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio"] {
        args.insert(name.into(), values.get(name).filter(|value| value.as_str() != Some("")).cloned().unwrap_or(Value::Null));
    }
    args
}
