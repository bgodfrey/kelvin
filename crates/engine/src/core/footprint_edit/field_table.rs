// Port of KiCad 10.0.8 pcbnew/pcb_fields_grid_table.cpp (the columns of a field row),
// pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp (Validate and TransferDataFromWindow for the fields, OnAddField, OnDeleteField) and
// common/validators.cpp (GetFieldValidationErrorMessage for the cells of every field).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::font::text::clamp_text_pen_size;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::text::{Field, FieldId, Text};
use crate::pcb::trigo::{EdaAngle, rotate_point};
use crate::pcb::units::mm_to_iu;
use crate::sch::common::{TEXT_MAX_SIZE_MM, TEXT_MIN_SIZE_MM};
use crate::sch::connectivity::design::ref_des_prefix;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine, bad_rows};
use super::{footprint_document, modify_footprint};

pub(in super::super) const FIELD_TABLE: QueryDef = QueryDef {
    name: "footprint.field_table",
    effects: &[],
    scope: ReadScope::Board,
    title: "Field table",
    description: "Returns one row for each field of a library footprint, in the order of the footprint, as the Fields \
                  tab of Footprint Properties shows them: the id, the name, the text, whether the field is mandatory, \
                  shown, the text width, height and thickness, italic, the layer name, the orientation in degrees \
                  relative to the footprint, keep upright, the offset from the footprint anchor, knockout and \
                  mirrored. Lengths are nanometres.",
    args: &[ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required()],
    run: field_table,
};

pub(in super::super) const EDIT_FIELDS: CommandDef = CommandDef {
    name: "footprint.edit_fields",
    effects: &[],
    title: "Edit Fields",
    description: "Replaces the fields of a library footprint by the rows of the Fields tab of Footprint Properties, as \
                  its OK button does: a row with the `id` of a field keeps that field, a row without an id adds a new \
                  user field, a field without a row is removed. The first rows must be the mandatory fields in their \
                  order. Each row holds `name`, `text`, `shown`, `width`, `height`, `thickness` (nanometres), \
                  `italic`, `layer` (a layer name), `orientation` (degrees, relative to the footprint), `upright`, `x` \
                  and `y` (nanometres from the footprint anchor), `knockout` and `mirrored`.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required(),
        ArgDef::new("rows", ArgKind::Json, "An array with one object for each field, in order.").required(),
    ],
    kicad_actions: &[],
    run: edit_fields,
};

fn relative(footprint: &Footprint, at: V2) -> V2 {
    rotate_point(at - footprint.pos, EdaAngle(-footprint.orient.0))
}

pub(in super::super) fn row(footprint: &Footprint, field: &Field) -> Value {
    let base = &field.text.base;
    let offset = relative(footprint, base.pos);
    json!({
        "id": field.text.uuid,
        "name": field.name(),
        "text": base.text,
        "mandatory": field.is_mandatory(),
        "shown": base.visible,
        "width": base.size.x,
        "height": base.size.y,
        "thickness": base.stroke_width,
        "italic": base.italic,
        "layer": field.text.layer.name(),
        "orientation": base.angle.0 - footprint.orient.0,
        "upright": base.keep_upright,
        "x": offset.x,
        "y": offset.y,
        "knockout": field.text.knockout,
        "mirrored": base.mirrored,
    })
}

fn field_table(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let doc = footprint_document(design, args.text("document"))?;
    let footprint = design.footprint(doc);
    Ok(json!({ "document": design.library_footprint(doc).lib_id(), "fields": footprint.fields.iter().map(|field| row(footprint, field)).collect::<Vec<_>>() }))
}

fn length(row: &Value, key: &str) -> Result<i32, CommandError> {
    row[key].as_i64().and_then(|value| i32::try_from(value).ok()).ok_or_else(|| bad_rows(format!("`{key}` is not a length in nanometres")))
}

fn flag(row: &Value, key: &str) -> Result<bool, CommandError> {
    row[key].as_bool().ok_or_else(|| bad_rows(format!("`{key}` is not true or false")))
}

fn bad_characters(found: &[&str]) -> String {
    let mut joined = String::new();
    for (index, name) in found.iter().enumerate() {
        if !joined.is_empty() {
            joined.push_str(if found.len() == 2 {
                " or "
            } else if index + 2 < found.len() {
                ", or "
            } else {
                ", "
            });
        }
        joined.push_str(name);
    }
    joined
}

fn field_validation_error(id: FieldId, value: &str) -> Option<String> {
    let reference = id == FieldId::Reference;
    if reference && value.is_empty() {
        return Some("The value of the field cannot be empty.".to_string());
    }
    let mut excluded = vec![('\r', "carriage return"), ('\n', "line feed"), ('\t', "tab")];
    if reference {
        excluded.push((' ', "space"));
    }
    let found: Vec<&str> = excluded.iter().filter(|(character, _)| value.contains(*character)).map(|(_, name)| *name).collect();
    if !found.is_empty() {
        let characters = bad_characters(&found);
        return Some(match id {
            FieldId::Reference => format!("The reference designator cannot contain {characters} character(s)."),
            FieldId::Value => format!("The value field cannot contain {characters} character(s)."),
            FieldId::Footprint => format!("The footprint field cannot contain {characters} character(s)."),
            FieldId::Datasheet => format!("The datasheet field cannot contain {characters} character(s)."),
            _ => format!("The field cannot contain {characters} character(s)."),
        });
    }
    if reference && value.contains("${") {
        return Some("The reference designator cannot contain text variable references.".to_string());
    }
    if reference && ref_des_prefix(value).is_empty() {
        return Some("References must start with a letter.".to_string());
    }
    None
}

pub(in super::super) fn set_row(footprint: &Footprint, field: &mut Field, row: &Value) -> Result<(), CommandError> {
    let name = row["name"].as_str().unwrap_or_default().trim();
    if name.is_empty() {
        return Err(CommandError::Refused("Fields must have a name.".to_string()));
    }
    if !field.is_mandatory() {
        field.name = name.to_string();
    }
    let layer = row["layer"].as_str().and_then(PcbLayerId::name_to_layer).ok_or_else(|| bad_rows("`layer` is not a layer name"))?;
    let base = &mut field.text.base;
    let text = row["text"].as_str().unwrap_or_default();
    if text != base.text
        && let Some(message) = field_validation_error(field.id, text)
    {
        return Err(CommandError::Refused(message));
    }
    base.text = text.to_string();
    base.visible = flag(row, "shown")?;
    base.size = V2 { x: length(row, "width")?, y: length(row, "height")? };
    base.stroke_width = length(row, "thickness")?;
    base.italic = flag(row, "italic")?;
    base.keep_upright = flag(row, "upright")?;
    base.mirrored = flag(row, "mirrored")?;
    base.angle = EdaAngle(row["orientation"].as_f64().ok_or_else(|| bad_rows("`orientation` is not a number"))? + footprint.orient.0);
    base.pos = rotate_point(V2 { x: length(row, "x")?, y: length(row, "y")? }, footprint.orient) + footprint.pos;
    field.text.layer = layer;
    field.text.knockout = flag(row, "knockout")?;
    check_size(base.size, base.stroke_width)
}

fn check_size(size: V2, thickness: i32) -> Result<(), CommandError> {
    let (min, max) = (mm_to_iu(TEXT_MIN_SIZE_MM), mm_to_iu(TEXT_MAX_SIZE_MM));
    let range = format!("{} mm and {} mm", TEXT_MIN_SIZE_MM, TEXT_MAX_SIZE_MM);
    if size.x < min || size.x > max {
        return Err(CommandError::Refused(format!("The text width must be between {range}.")));
    }
    if size.y < min || size.y > max {
        return Err(CommandError::Refused(format!("The text height must be between {range}.")));
    }
    if thickness > clamp_text_pen_size(thickness, size) {
        return Err(CommandError::Refused("The text thickness is too large for the text size.\nIt will be clamped.".to_string()));
    }
    Ok(())
}

fn edit_fields(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    let rows = args.json("rows").as_array().ok_or_else(|| bad_rows("expected an array of rows"))?;
    let held = commit.design().footprint(doc).clone();
    let mandatory = held.fields.iter().filter(|field| field.is_mandatory()).count();
    for (index, field) in held.fields.iter().take(mandatory).enumerate() {
        let id = rows.get(index).and_then(|row| row["id"].as_str()).and_then(Kiid::parse);
        if id != Some(field.text.uuid) {
            return Err(CommandError::Refused(format!("The first {mandatory} fields are mandatory.")));
        }
    }
    let mut fields = Vec::new();
    for row in rows {
        let existing = row["id"].as_str().and_then(Kiid::parse).and_then(|id| held.fields.iter().find(|field| field.text.uuid == id));
        let mut field = match existing {
            Some(field) => field.clone(),
            None => {
                let mut text = Text::new_in_footprint(held.pos, held.layer);
                text.layer = held.fields.last().map_or(text.layer, |last| last.text.layer);
                Field { text, id: FieldId::User, ordinal: i32::try_from(fields.len()).unwrap_or(i32::MAX), name: String::new() }
            }
        };
        set_row(&held, &mut field, row)?;
        fields.push(field);
    }
    if fields == held.fields {
        return Ok(());
    }
    modify_footprint(commit, doc, |footprint| {
        footprint.fields = fields;
        Ok(())
    })
}
