// Port of KiCad 10.0.8 eeschema/dialogs/panel_setup_buses.cpp (loadAliases, TransferDataFromWindow,
// updateAliasMembers, OnAliasesGridCellChanging) with SCHEMATIC::SetBusAliases of eeschema/schematic.cpp.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::project::project_file::ProjectFile;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::refuse_unknown;

const BUS_ALIASES: &str = "schematic.bus_aliases";

pub fn read_bus_aliases(file: &ProjectFile) -> Value {
    let mut aliases: Vec<(String, Vec<String>)> = file.bus_aliases().into_iter().collect();
    aliases.sort_by_key(|(name, _)| name.to_lowercase());
    json!({ "aliases": aliases.iter().map(|(name, members)| json!({ "name": name, "members": members })).collect::<Vec<_>>() })
}

pub fn check_bus_aliases(names: &[&str]) -> Result<(), (usize, String)> {
    match names.iter().enumerate().find(|(row, name)| !name.is_empty() && names[..*row].contains(name)) {
        Some((row, name)) => Err((row, format!("Alias name '{name}' already in use."))),
        None => Ok(()),
    }
}

fn split_members(cell: &str) -> impl Iterator<Item = &str> {
    cell.split(' ').filter(|token| !token.is_empty())
}

pub const BUS_ALIASES_SET: CommandDef = CommandDef {
    name: "bus_aliases.set",
    effects: &[],
    title: "Set bus alias definitions",
    description: "Replaces the project's bus aliases, as the Bus Alias Definitions page of Schematic Setup does. Each \
                  alias has a name and a list of members (nets or nested buses); a member entry with spaces gives one \
                  member per word, and an empty entry gives none. A name that an earlier alias has is refused. The \
                  setup query with page bus_aliases returns them.",
    args: &[ArgDef::new("aliases", ArgKind::Json, "The aliases: [{name, members: [names]}].").required()],
    kicad_actions: &[],
    run: bus_aliases_set,
};

fn alias(entry: &Value) -> Result<(String, Vec<String>), CommandError> {
    let invalid = |reason: &str| CommandError::argument("aliases", reason.to_string());
    let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| invalid("each alias has a name"))?;
    let cells = entry.get("members").and_then(Value::as_array).ok_or_else(|| invalid("each alias has a list of members"))?;
    let mut members = Vec::new();
    for cell in cells {
        let cell = cell.as_str().ok_or_else(|| invalid("each member is text"))?;
        members.extend(split_members(cell).map(str::to_string));
    }
    Ok((name.to_string(), members))
}

fn bus_aliases_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let entries = args.json("aliases").as_array().ok_or_else(|| CommandError::bad_argument("aliases", "the aliases are a list"))?;
    for (row, entry) in entries.iter().enumerate() {
        refuse_unknown(entry, &["name", "members"], &format!("aliases[{row}]"))?;
    }
    let aliases = entries.iter().map(alias).collect::<Result<Vec<_>, _>>()?;
    let names: Vec<&str> = aliases.iter().map(|(name, _)| name.as_str()).collect();
    check_bus_aliases(&names).map_err(|(row, message)| CommandError::argument(&format!("aliases[{row}].name"), message))?;
    let mut written: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, members) in aliases {
        written.entry(name).or_insert(members);
    }
    commit.edit_project(|file| {
        file.set(BUS_ALIASES, json!(written));
        Ok(())
    })
}
