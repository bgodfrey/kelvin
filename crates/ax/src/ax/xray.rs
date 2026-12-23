use std::path::PathBuf;

use kelvin_engine::ax::{AxError, Fault};
use serde_json::{Map, Value};

use super::shell::{Command, Flag, Operand, find_project};
use super::{Format, Out};

pub(super) const COMMAND: Command = Command {
    name: "xray",
    tool: "xray",
    operand: Operand::None,
    flags: &[("setup", Flag::Text), ("power", Flag::Text), ("no-heat", Flag::Switch)],
    what: "voltage lost in the copper, crowded copper and heat of the saved board, with the worst drop, the hottest spot and why; every guessed input is marked",
};

pub(super) fn answer(args: &Map<String, Value>, project: Option<&str>, out: Out) -> Result<String, AxError> {
    let path = match project {
        Some(path) => PathBuf::from(path),
        None => {
            let cwd = std::env::current_dir().map_err(|error| AxError::new(Fault::Refused, None, format!("the current folder: {error}"), "run in a folder that can be read"))?;
            find_project(&cwd)?
        }
    };
    let setup = args.get("setup").and_then(Value::as_str).map(PathBuf::from);
    let heat = !args.contains_key("no_heat");
    let power = args.get("power").and_then(Value::as_str);
    crate::xray::answer(path.with_extension("kicad_pcb"), setup, power, heat, out.format == Format::Json)
        .map(|text| text.trim_end().to_owned())
        .map_err(|message| AxError::new(Fault::Refused, None, message, "pass --project with a board, or --setup with a file written by kelvin pcb xray --save-setup"))
}
