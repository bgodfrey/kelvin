// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_associations.cpp (the library link and the schematic link of one footprint).

use serde_json::json;

use crate::dialogs::{Button, Dialog, Values};
use crate::shell::palette::form::{self, Form};

static BUTTONS: [Button; 1] = [Button { label: "Close", press: form::close }];

pub static FOOTPRINT_ASSOCIATIONS: Dialog = Dialog {
    report: "Associations",
    title: "Footprint Associations",
    command: "board.footprint_associations",
    args,
    apply: "",
    buttons: &BUTTONS,
    default: Some(0),
    modeless: true,
    selection: true,
    ..Dialog::PLAIN
};

fn args(_: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("ids".into(), json!(form.ids.iter().take(1).collect::<Vec<_>>()));
    args
}
