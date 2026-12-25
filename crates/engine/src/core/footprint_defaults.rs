use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::project::project_file::ProjectFile;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::CommandError;

pub(super) const KEY: &str = "kelvin.footprint_defaults";

pub fn lookup(file: &ProjectFile, lib_id: &str) -> Option<String> {
    file.get(KEY)?.as_object()?.get(lib_id)?.as_str().map(str::to_string)
}

pub fn defaults(file: &ProjectFile) -> BTreeMap<String, String> {
    file.get(KEY)
        .and_then(Value::as_object)
        .map(|object| object.iter().filter_map(|(lib_id, value)| value.as_str().map(|footprint| (lib_id.clone(), footprint.to_string()))).collect())
        .unwrap_or_default()
}

pub fn placement_default(file: &ProjectFile, lib_id: &str, lib_footprint: &str) -> Option<String> {
    lib_footprint.is_empty().then(|| lookup(file, lib_id)).flatten()
}

pub(super) const SET_DEFAULTS: CommandDef = CommandDef {
    name: "symbol.set_footprint_defaults",
    effects: &[],
    title: "Set footprint defaults",
    description: "Replaces the project's footprint defaults: the footprint each named symbol (such as Device:R) starts \
                  with when it is placed from the symbol chooser, as LIBRARY:FOOTPRINT text. An empty object clears \
                  them. The defaults live in the project file under kelvin.footprint_defaults and change no placed \
                  symbol.",
    args: &[ArgDef::new("defaults", ArgKind::Json, "An object of lib_id to LIBRARY:FOOTPRINT text; {} clears.").required()],
    kicad_actions: &[],
    run: set_defaults,
};

fn set_defaults(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let value = args.json("defaults");
    let Some(object) = value.as_object() else {
        return Err(CommandError::bad_argument("defaults", "an object of lib_id to footprint text"));
    };
    for (lib_id, footprint) in object {
        if !crate::sch::common::LibId::parse(lib_id).is_ok_and(|id| !id.lib_nickname.is_empty() && id.is_valid()) {
            return Err(CommandError::argument("defaults", format!("Expected a library:symbol name, found {lib_id:?}.")));
        }
        if !footprint.as_str().is_some_and(|text| crate::sch::cvpcb::LibId::parse(text, false).is_ok_and(|id| id.is_valid())) {
            return Err(CommandError::argument("defaults", format!("{lib_id} needs a LIBRARY:FOOTPRINT name.")));
        }
    }
    commit.edit_project(|file| {
        file.set(KEY, value.clone());
        Ok(())
    })?;
    commit.output(json!({ "defaults": value, "count": object.len() }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    

    #[test]
    fn a_default_is_used_only_when_the_library_has_none() {
        let mut file = ProjectFile::parse("{}").unwrap();
        file.set(KEY, json!({ "Device:R": "Resistor_SMD:R_0402_1005Metric" }));
        assert_eq!(placement_default(&file, "Device:R", "").as_deref(), Some("Resistor_SMD:R_0402_1005Metric"));
        assert_eq!(placement_default(&file, "Device:R", "Resistor_SMD:R_0603_1608Metric"), None);
        assert_eq!(placement_default(&file, "Device:C", ""), None);
    }
}
