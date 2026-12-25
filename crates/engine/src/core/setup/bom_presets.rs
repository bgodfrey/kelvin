// Port of KiCad 10.0.8 eeschema/dialogs/panel_bom_presets.cpp with the `bom_presets` and `bom_fmt_presets` parameters
// of eeschema/schematic_settings.cpp.

use serde_json::{Value, json};

use crate::project::project_file::ProjectFile;
use crate::settings::bom_settings::{BomFmtPreset, BomPreset};
use crate::settings::params::ParamValue;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::refuse_unknown;

const PRESETS: &str = "schematic.bom_presets";
const FORMATS: &str = "schematic.bom_fmt_presets";
const SETTINGS: &str = "schematic.bom_settings";
const FORMAT_SETTINGS: &str = "schematic.bom_fmt_settings";
const EXPORT_FILENAME: &str = "schematic.bom_export_filename";
const PRESET_FIELDS: [&str; 8] = ["name", "fields_ordered", "sort_field", "sort_asc", "filter_string", "group_symbols", "exclude_dnp", "include_excluded_from_bom"];
const COLUMN_FIELDS: [&str; 4] = ["name", "label", "show", "group_by"];
const FORMAT_FIELDS: [&str; 7] = ["name", "field_delimiter", "string_delimiter", "ref_delimiter", "ref_range_delimiter", "keep_tabs", "keep_line_breaks"];

fn listed<T: ParamValue>(file: &ProjectFile, path: &str) -> Vec<T> {
    file.get(path).and_then(Vec::<T>::from_json).unwrap_or_default()
}

pub fn read_bom_presets(file: &ProjectFile) -> Value {
    json!({
        "bom_presets": listed::<BomPreset>(file, PRESETS).to_json(),
        "bom_fmt_presets": listed::<BomFmtPreset>(file, FORMATS).to_json(),
        "bom_fmt_settings": file.get(FORMAT_SETTINGS).and_then(BomFmtPreset::from_json).unwrap_or_else(BomFmtPreset::csv).to_json(),
        "bom_export_filename": file.get(EXPORT_FILENAME).and_then(Value::as_str).unwrap_or("${PROJECTNAME}.csv"),
    })
}

pub const BOM_PRESETS: CommandDef = CommandDef {
    name: "bom_presets.set",
    effects: &[],
    title: "Set the BOM presets",
    description: "Replaces the project's Bill of Materials presets and Bill of Materials formatting presets, as \
                  the BOM Presets page of Schematic Setup does: the page deletes presets, and its import takes \
                  them from another project. The two preset arguments are lists in the form that the setup query \
                  with page bom_presets returns. An absent argument keeps its value. `bom_settings` sets the \
                  current settings of the Symbol Fields Table, `bom_fmt_settings` the current format of its Export \
                  tab and `bom_export_filename` the file that the tab writes. The setup query does not return \
                  bom_settings.",
    args: &[
        ArgDef::new("bom_presets", ArgKind::Json, "All view presets: a list of {name, fields_ordered: [{name, label, show, group_by}] (at least one), sort_field, sort_asc, filter_string, group_symbols, exclude_dnp, include_excluded_from_bom (optional, false)}; all others required, unknown fields refused. [] removes all. Omit to keep."),
        ArgDef::new("bom_fmt_presets", ArgKind::Json, "All format presets: a list of {name, field_delimiter, string_delimiter, ref_delimiter, ref_range_delimiter, keep_tabs, keep_line_breaks}, all required. [] removes all. Omit to keep."),
        ArgDef::new("bom_settings", ArgKind::Json, "Current BOM view: one object shaped like a bom_presets entry, e.g. {\"name\":\"\",\"fields_ordered\":[{\"name\":\"Value\",\"label\":\"Value\",\"show\":true,\"group_by\":true}],\"sort_field\":\"Value\",\"sort_asc\":true,\"filter_string\":\"\",\"group_symbols\":true,\"exclude_dnp\":false}. Omit to keep."),
        ArgDef::new("bom_fmt_settings", ArgKind::Json, "Current export format: one object shaped like a bom_fmt_presets entry, e.g. {\"name\":\"CSV\",\"field_delimiter\":\",\",\"string_delimiter\":\"\\\"\",\"ref_delimiter\":\",\",\"ref_range_delimiter\":\"\",\"keep_tabs\":false,\"keep_line_breaks\":false}. Omit to keep."),
        ArgDef::new("bom_export_filename", ArgKind::Text, "BOM export file name, e.g. ${PROJECTNAME}.csv. Omit to keep."),
    ],
    kicad_actions: &[],
    run: bom_presets_set,
};

fn check_preset(entry: &Value, at: &str) -> Result<(), CommandError> {
    refuse_unknown(entry, &PRESET_FIELDS, at)?;
    if entry.get("include_excluded_from_bom").is_some_and(|value| !value.is_boolean()) {
        return Err(CommandError::bad_argument(at, "include_excluded_from_bom is true or false"));
    }
    let Some(columns) = entry.get("fields_ordered").and_then(Value::as_array).filter(|columns| !columns.is_empty()) else {
        return Err(CommandError::bad_argument(&format!("{at}.fields_ordered"), "the list holds at least one column; KiCad cannot load a preset that it saved without columns"));
    };
    columns.iter().enumerate().try_for_each(|(row, column)| refuse_unknown(column, &COLUMN_FIELDS, &format!("{at}.fields_ordered[{row}]")))
}

fn check_format(entry: &Value, at: &str) -> Result<(), CommandError> {
    refuse_unknown(entry, &FORMAT_FIELDS, at)
}

type Check = fn(&Value, &str) -> Result<(), CommandError>;

fn given_list<T: ParamValue>(args: &Args, arg: &str, check: Check) -> Result<Option<Value>, CommandError> {
    let Some(value) = args.opt_json(arg) else { return Ok(None) };
    let refused = || CommandError::bad_argument(arg, "the list holds presets in the form that the setup query returns");
    let entries = value.as_array().ok_or_else(refused)?;
    let presets = Vec::<T>::from_json(value).ok_or_else(refused)?;
    for (row, entry) in entries.iter().enumerate() {
        check(entry, &format!("{arg}[{row}]"))?;
    }
    Ok(Some(presets.to_json()))
}

fn given_one<T: ParamValue>(args: &Args, arg: &str, what: &str, check: Check) -> Result<Option<Value>, CommandError> {
    let Some(value) = args.opt_json(arg) else { return Ok(None) };
    let preset = T::from_json(value).ok_or_else(|| CommandError::argument(arg, what.to_string()))?;
    check(value, arg)?;
    Ok(Some(preset.to_json()))
}

fn replacement<T: ParamValue>(file: &ProjectFile, path: &str, arg: &str, list: Option<Value>) -> Result<Option<Value>, CommandError> {
    let Some(list) = list.filter(|list| *list != listed::<T>(file, path).to_json()) else { return Ok(None) };
    if let Some(stored @ Value::Array(entries)) = file.get(path)
        && Vec::<T>::from_json(stored).is_none()
    {
        let kept: Vec<&Value> = list.as_array().into_iter().flatten().map(|entry| &entry["name"]).collect();
        if !entries.iter().all(|entry| entry.get("name").is_some_and(|name| kept.contains(&name))) {
            let names: Vec<String> = entries.iter().map(|entry| entry.get("name").map_or_else(|| "(unnamed)".to_string(), Value::to_string)).collect();
            return Err(CommandError::argument(arg, format!("the project holds a preset that cannot be read, so the setup query shows none of {}; a list without all of these names would delete them", names.join(", "))));
        }
    }
    Ok(Some(list))
}

fn bom_presets_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let presets = given_list::<BomPreset>(args, "bom_presets", check_preset)?;
    let formats = given_list::<BomFmtPreset>(args, "bom_fmt_presets", check_format)?;
    let settings = given_one::<BomPreset>(args, "bom_settings", "is not a preset in the form that the setup query returns", check_preset)?;
    let format = given_one::<BomFmtPreset>(args, "bom_fmt_settings", "is not a format preset in the form that the setup query returns", check_format)?;
    let filename = args.opt_text("bom_export_filename").map(str::to_owned);
    let file = commit.project_file()?;
    let presets = replacement::<BomPreset>(file, PRESETS, "bom_presets", presets)?;
    let formats = replacement::<BomFmtPreset>(file, FORMATS, "bom_fmt_presets", formats)?;
    commit.edit_project(|file| {
        if let Some(value) = settings {
            file.set(SETTINGS, value);
        }
        if let Some(value) = format {
            file.set(FORMAT_SETTINGS, value);
        }
        if let Some(value) = filename {
            file.set(EXPORT_FILENAME, json!(value));
        }
        if let Some(value) = presets {
            file.set(PRESETS, value);
        }
        if let Some(value) = formats {
            file.set(FORMATS, value);
        }
        Ok(())
    })
}
