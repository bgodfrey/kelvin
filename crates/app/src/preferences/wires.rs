use std::path::Path;

use serde_json::{Value, json};

use crate::dialogs::session_only;

pub const LABEL: &str = "Move (M) keeps wires attached";

pub fn load(dir: &Path) -> bool {
    crate::kelvin_json::read(dir).pointer("/schematic/move_keeps_wires").and_then(Value::as_bool).unwrap_or(true)
}

pub fn save(dir: &Path, keeps: bool) -> std::io::Result<()> {
    crate::kelvin_json::update(dir, |settings| settings["schematic"]["move_keeps_wires"] = json!(keeps)).map_err(std::io::Error::other)
}

pub fn at_start() -> bool {
    if session_only() {
        return true;
    }
    kelvin_engine::project::user_settings_dir().is_none_or(|dir| load(&dir))
}
