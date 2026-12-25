// Port of KiCad 10.0.8 eeschema/dialogs/panel_template_fieldnames.cpp (TransferDataFromWindow) for the project
// templates, with the `drawing.field_names` parameter of eeschema/schematic_settings.cpp.

use serde_json::{Value, json};

use crate::project::project_file::ProjectFile;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::refuse_unknown;
use crate::sch::field::{TemplateField, add_template_field_name, template_fields};

const FIELD_NAMES: &str = "schematic.drawing.field_names";

fn to_json(field: &TemplateField) -> Value {
    json!({ "name": field.name, "visible": field.visible, "url": field.url })
}

pub fn read_field_name_templates(file: &ProjectFile) -> Value {
    json!({ "templates": template_fields(file.get(FIELD_NAMES)).iter().map(to_json).collect::<Vec<_>>() })
}

pub const FIELD_NAME_TEMPLATES: CommandDef = CommandDef {
    name: "field_name_templates.set",
    effects: &[],
    title: "Set field name templates",
    description: "Replaces the project's field name templates, as the Field Name Templates page of Schematic Setup \
                  does. Each entry has a name, visible and url. An entry with an empty name is dropped, a name of a \
                  mandatory field (Reference, Value, Footprint, Datasheet, Description) is refused without a message, \
                  and a repeated name replaces the earlier entry. The setup query with page field_name_templates \
                  returns them.",
    args: &[ArgDef::new("templates", ArgKind::Json, "The templates in order: [{name, visible, url}].").required()],
    kicad_actions: &[],
    run: field_name_templates_set,
};

fn template(entry: &Value) -> Result<TemplateField, CommandError> {
    let flag = |key: &str| match entry.get(key) {
        None => Ok(false),
        Some(value) => value.as_bool().ok_or_else(|| CommandError::argument("templates", format!("{key} is true or false"))),
    };
    let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| CommandError::bad_argument("templates", "each entry has a name"))?;
    Ok(TemplateField { name: name.to_string(), visible: flag("visible")?, url: flag("url")? })
}

fn field_name_templates_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let entries = args.json("templates").as_array().ok_or_else(|| CommandError::bad_argument("templates", "the templates are a list"))?;
    let mut templates = Vec::new();
    for (row, entry) in entries.iter().enumerate() {
        refuse_unknown(entry, &["name", "visible", "url"], &format!("templates[{row}]"))?;
        let field = template(entry)?;
        if !field.name.is_empty() {
            add_template_field_name(&mut templates, field);
        }
    }
    let written = Value::Array(templates.iter().map(to_json).collect());
    commit.edit_project(|file| {
        file.set(FIELD_NAMES, written);
        Ok(())
    })
}
