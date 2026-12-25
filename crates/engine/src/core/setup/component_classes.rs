// Port of KiCad 10.0.8 pcbnew/dialogs/panel_assign_component_classes.cpp (TransferDataFromWindow, Validate) with the
// writer of common/project/component_class_settings.cpp.

use serde_json::{Value, json};

use crate::pcb::component_class::{ComponentClassAssignment, ComponentClassSettings, Condition, ConditionType};
use crate::project::project_file::ProjectFile;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;
use super::refuse_unknown;

const SETTINGS: &str = "component_class_settings";

pub fn read_component_classes(file: &ProjectFile) -> Value {
    let settings = ComponentClassSettings::load(Some(file));
    let assignments: Vec<Value> = settings
        .assignments
        .iter()
        .map(|assignment| {
            let conditions: Vec<Value> = assignment
                .conditions
                .iter()
                .map(|condition| json!({ "type": condition.ty.name(), "primary": condition.primary, "secondary": condition.secondary }))
                .collect();
            json!({ "component_class": assignment.component_class, "match_all": assignment.match_all, "conditions": conditions })
        })
        .collect();
    json!({ "sheet_component_classes": settings.enable_sheet_component_classes, "assignments": assignments })
}

pub const COMPONENT_CLASSES: CommandDef = CommandDef {
    name: "component_classes.set",
    effects: &[],
    title: "Set component classes",
    description: "Replaces the project's component class assignments, as the Component Classes page of Board Setup \
                  does. Each assignment names a class, whether all or any of its conditions must match, and its \
                  conditions. A condition type is REFERENCE, FOOTPRINT, SIDE, ROTATION, FOOTPRINT_FIELD, CUSTOM, \
                  or SHEET_NAME; FOOTPRINT_FIELD takes the field name as primary and the value as secondary. The \
                  setup query with page component_classes returns them in this form. An omitted assignments list \
                  removes every assignment; an omitted sheet_component_classes turns it off. Unknown fields are refused.",
    args: &[
        ArgDef::new("sheet_component_classes", ArgKind::Bool, "true assigns a component class per schematic sheet. Omitted means false.").default("false"),
        ArgDef::new("assignments", ArgKind::Json, "List of {\"component_class\": name (required), \"match_all\": true for all conditions (default) or false for any, \"conditions\": [{\"type\", \"primary\", \"secondary\"}]}. type: REFERENCE (primary is comma-separated references), FOOTPRINT (library id), SIDE (Front, Back or Any), ROTATION (whole degrees or Any), FOOTPRINT_FIELD (primary field name, secondary value), CUSTOM (rule expression), SHEET_NAME. Omitted or [] removes all. Example: [{\"component_class\":\"HV\",\"conditions\":[{\"type\":\"REFERENCE\",\"primary\":\"R1,R2\"}]}].")
            .default("[]"),
    ],
    kicad_actions: &[],
    run: component_classes_set,
};

fn text<'a>(value: &'a Value, key: &str, arg: &str) -> Result<&'a str, CommandError> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(""),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(CommandError::argument(arg, format!("{key} is text"))),
    }
}

fn component_classes_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Array(given) = args.json("assignments") else {
        return Err(CommandError::bad_argument("assignments", "the value is a list"));
    };
    let mut assignments = Vec::new();
    for (index, entry) in given.iter().enumerate() {
        let arg = format!("assignments[{index}]");
        refuse_unknown(entry, &["component_class", "match_all", "conditions"], &arg)?;
        let match_all = match entry.get("match_all") {
            None | Some(Value::Null) => true,
            Some(value) => value.as_bool().ok_or_else(|| CommandError::bad_argument(&arg, "match_all is true or false"))?,
        };
        let mut conditions = Vec::new();
        if let Some(list) = entry.get("conditions").filter(|list| !list.is_null()) {
            let Value::Array(list) = list else { return Err(CommandError::bad_argument(&arg, "conditions is a list")) };
            for (row, condition) in list.iter().enumerate() {
                refuse_unknown(condition, &["type", "primary", "secondary"], &format!("{arg}.conditions[{row}]"))?;
                let name = text(condition, "type", &arg)?;
                let ty = ConditionType::from_known_name(name)
                    .ok_or_else(|| CommandError::argument(&arg, format!("no condition type is named {name:?}")))?;
                conditions.push(Condition { ty, primary: text(condition, "primary", &arg)?.to_string(), secondary: text(condition, "secondary", &arg)?.to_string() });
            }
        }
        let assignment = ComponentClassAssignment {
            component_class: text(entry, "component_class", &arg)?.to_string(),
            match_all,
            conditions,
        };
        if !assignment.compiles() {
            return Err(CommandError::argument(&arg, format!("Error with conditions for component class assignment {}", assignment.component_class)));
        }
        assignments.push(assignment.save());
    }
    let sheets = args.opt_bool("sheet_component_classes").unwrap_or(false);
    commit.edit_project(|file| {
        if file.get(&format!("{SETTINGS}.meta")).is_none() {
            file.set(&format!("{SETTINGS}.meta"), json!({ "version": 0 }));
        }
        file.set(&format!("{SETTINGS}.assignments"), Value::Array(assignments));
        file.set(&format!("{SETTINGS}.sheet_component_classes"), json!({ "enabled": sheets }));
        Ok(())
    })
}
