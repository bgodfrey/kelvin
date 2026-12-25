// Port of KiCad 10.0.8 eeschema/dialogs/panel_setup_pinmap.cpp with the `pin_map` parameter of
// eeschema/erc/erc_settings.cpp.

use serde_json::{Value, json};

use crate::project::project_file::ProjectFile;
use crate::sch::erc::settings::{ErcSettings, PinError};

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;

const PIN_MAP: &str = "erc.pin_map";
const PIN_TYPES: usize = 12;

pub(crate) fn level(error: PinError) -> i64 {
    match error {
        PinError::Ok => 0,
        PinError::Warning => 1,
        PinError::Error => 2,
        PinError::Unconnected => 3,
    }
}

pub fn read_pin_map(file: &ProjectFile) -> Value {
    let settings = ErcSettings::from_project(Some(file));
    json!({ "pin_map": settings.pin_map.iter().map(|row| row.iter().map(|&e| level(e)).collect::<Vec<_>>()).collect::<Vec<_>>() })
}

pub const PIN_MAP_SET: CommandDef = CommandDef {
    name: "pin_map.set",
    effects: &[],
    title: "Set the pin conflicts map",
    description: "Sets the ERC pin conflicts map of the project, as the Pin Conflicts Map page of Schematic Setup \
                  does. pin_map is 12 rows of 12 levels (0 no error, 1 warning, 2 error, 3 unconnected), indexed \
                  by pin type in the order input, output, bidirectional, tri-state, passive, free, unspecified, \
                  power input, power output, open collector, open emitter, no connection. The page sets a cell and \
                  its mirror together; this command does not, so set both. The setup query with page pin_map \
                  returns the map.",
    args: &[ArgDef::new("pin_map", ArgKind::Json, "The whole matrix: an array of 12 rows, each an array of 12 integers 0 to 3, such as the row [0,0,0,0,0,0,1,0,0,0,0,2]. Read it from the setup query, edit cells and mirrors, and send all of it.").required()],
    kicad_actions: &[],
    run: pin_map_set,
};

fn levels(value: &Value) -> Option<Vec<Vec<i64>>> {
    let rows = value.as_array().filter(|rows| rows.len() == PIN_TYPES)?;
    rows.iter()
        .map(|row| {
            let row = row.as_array().filter(|row| row.len() == PIN_TYPES)?;
            row.iter().map(|cell| cell.as_i64().filter(|level| (0..=3).contains(level))).collect()
        })
        .collect()
}

fn pin_map_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let map = levels(args.json("pin_map")).ok_or_else(|| CommandError::bad_argument("pin_map", "the map is 12 rows of 12 levels from 0 to 3"))?;
    commit.edit_project(|file| {
        file.set(PIN_MAP, json!(map));
        Ok(())
    })
}
