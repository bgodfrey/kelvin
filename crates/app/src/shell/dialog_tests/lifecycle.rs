use serde_json::Value;

use crate::test_ref::installed_pic as board;
use crate::shell::View;

fn stamp_companion(form: &mut crate::shell::palette::form::Form, name: &str) {
    if name != "footprint" {
        return;
    }
    let picked = form.values().get("footprint").and_then(Value::as_str).unwrap_or_default().to_owned();
    form.fill("companion", &format!("picked:{picked}"));
}

fn no_args(_: &crate::dialogs::Values, _: &crate::shell::palette::form::Form) -> crate::dialogs::Values {
    crate::dialogs::Values::new()
}

static PICK_CONTROLS: [crate::dialogs::Control; 2] = [
    crate::dialogs::Control::new(kelvin_engine::core::ArgDef::new("footprint", kelvin_engine::core::ArgKind::Text, ""), "Footprint", ""),
    crate::dialogs::Control::new(kelvin_engine::core::ArgDef::new("companion", kelvin_engine::core::ArgKind::Text, ""), "Companion", ""),
];

static PICK_DIALOG: crate::dialogs::Dialog = crate::dialogs::Dialog {
    report: "",
    idle: "",
    title: "Pick Test",
    command: "board.add_text",
    controls: &PICK_CONTROLS,
    args: no_args,
    renamed: &[],
    shown: |_, _| true,
    changed: stamp_companion,
    key: crate::dialogs::title_key,
    check: crate::dialogs::no_check,
    apply: "OK",
    buttons: &[],
    default: None,
    modeless: false,
    selection: false,
    load: crate::dialogs::no_load,
    closed: crate::dialogs::no_close,
};
