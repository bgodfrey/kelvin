// Port of KiCad 10.0.8 eeschema/dialogs/panel_setup_formatting.cpp (TransferDataFromWindow) with the parameters of
// eeschema/schematic_settings.cpp that the page shows.

use serde_json::{Value, json};

use crate::libeval::units::{EdaDataType, EdaUnits, SCH_IU_SCALE};
use crate::project::project_file::ProjectFile;
use crate::properties::units::string_from_value;
use crate::settings::params::{Param, ParamScaled, Spec};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;

const SCHEMATIC: &str = "schematic";
const MILS: f64 = 254.0;
const CONNECTION_GRID_MILS: (f64, f64) = (25.0, 10_000.0);
const TEXT_RATIO_LIMITS: (f64, f64) = (0.0, 2.0);
pub const JUNCTION_SIZES: [&str; 6] = ["None", "Smallest", "Small", "Default", "Large", "Largest"];
pub const HOP_OVER_SIZES: [&str; 6] = ["None", "Smallest", "Small", "Medium", "Large", "Largest"];
pub const VOLTAGE_RANGES: [&str; 12] = ["~V", "fV", "pV", "nV", "uV", "mV", "V", "KV", "MV", "GV", "TV", "PV"];
pub const CURRENT_RANGES: [&str; 12] = ["~A", "fA", "pA", "nA", "uA", "mA", "A", "KA", "MA", "GA", "TA", "PA"];

fn scaled(key: &str, default_mils: i32, min_mils: i32, max_mils: i32) -> ParamScaled {
    let iu = |mils: i32| mils * MILS as i32;
    ParamScaled::new(key, iu(default_mils), 1.0 / MILS).limits(iu(min_mils), iu(max_mils))
}

const LENGTH_LIMITS_MILS: [(&str, i32, i32, i32); 4] = [
    ("default_text_size", 50, 5, 1000),
    ("default_line_thickness", 6, 5, 1000),
    ("pin_symbol_size", 25, 0, 1000),
    ("connection_grid_size", 50, 25, 10_000),
];

fn lengths() -> [(&'static str, ParamScaled); 4] {
    let key = |arg: &str| if arg == "connection_grid_size" { arg.to_owned() } else { format!("drawing.{arg}") };
    LENGTH_LIMITS_MILS.map(|(arg, default, min, max)| (arg, scaled(&key(arg), default, min, max)))
}

fn check_length(arg: &str, value: i64) -> Result<(), CommandError> {
    let Some(&(_, _, min, max)) = LENGTH_LIMITS_MILS.iter().find(|(name, ..)| *name == arg) else { return Ok(()) };
    let iu = |mils: i32| i64::from(mils) * MILS as i64;
    match (iu(min)..=iu(max)).contains(&value) {
        true => Ok(()),
        false => Err(CommandError::argument(arg, format!("the value is {min} mil to {max} mil ({} mm to {} mm); KiCad drops a value outside it when the project loads", iu(min) as f64 / 10_000.0, iu(max) as f64 / 10_000.0))),
    }
}

fn ratios() -> [(&'static str, Param<f64>); 5] {
    let drawing = |key: &str, default: f64| Param::new(format!("drawing.{key}"), default);
    [
        ("text_offset_ratio", drawing("text_offset_ratio", 0.15).limits(TEXT_RATIO_LIMITS.0, TEXT_RATIO_LIMITS.1)),
        ("label_size_ratio", drawing("label_size_ratio", 0.375).limits(TEXT_RATIO_LIMITS.0, TEXT_RATIO_LIMITS.1)),
        ("overbar_offset_ratio", drawing("overbar_offset_ratio", 1.23)),
        ("dashed_lines_dash_length_ratio", drawing("dashed_lines_dash_length_ratio", 12.0)),
        ("dashed_lines_gap_length_ratio", drawing("dashed_lines_gap_length_ratio", 3.0)),
    ]
}

fn check_ratio(arg: &str, value: f64) -> Result<f64, CommandError> {
    let (min, max) = TEXT_RATIO_LIMITS;
    match !matches!(arg, "text_offset_ratio" | "label_size_ratio") || (min..=max).contains(&value) {
        true => Ok(value),
        false => Err(CommandError::argument(arg, format!("the ratio is {min} to {max}; KiCad drops a value outside it when the project loads"))),
    }
}

fn integers() -> [(&'static str, Param<i32>); 4] {
    let drawing = |key: &str, default: i32| Param::new(format!("drawing.{key}"), default);
    [
        ("junction_size_choice", drawing("junction_size_choice", 3)),
        ("hop_over_size_choice", drawing("hop_over_size_choice", 0)),
        ("operating_point_overlay_v_precision", drawing("operating_point_overlay_v_precision", 3)),
        ("operating_point_overlay_i_precision", drawing("operating_point_overlay_i_precision", 3)),
    ]
}

fn flags() -> [(&'static str, Param<bool>); 3] {
    let drawing = |key: &str, default: bool| Param::new(format!("drawing.{key}"), default);
    [
        ("intersheets_ref_show", drawing("intersheets_ref_show", false)),
        ("intersheets_ref_own_page", drawing("intersheets_ref_own_page", true)),
        ("intersheets_ref_short", drawing("intersheets_ref_short", false)),
    ]
}

fn texts() -> [(&'static str, Param<String>); 4] {
    let drawing = |key: &str, default: &str| Param::new(format!("drawing.{key}"), default.to_owned());
    [
        ("intersheets_ref_prefix", drawing("intersheets_ref_prefix", "[")),
        ("intersheets_ref_suffix", drawing("intersheets_ref_suffix", "]")),
        ("operating_point_overlay_v_range", drawing("operating_point_overlay_v_range", "~V")),
        ("operating_point_overlay_i_range", drawing("operating_point_overlay_i_range", "~A")),
    ]
}

pub(super) fn loaded<S: Spec>(spec: &S, document: &Value) -> S::Value {
    let mut value = spec.default_value();
    spec.load(&mut value, document, true);
    value
}

pub fn read_schematic_formatting(file: &ProjectFile) -> Value {
    let schematic = file.get(SCHEMATIC).cloned().unwrap_or(Value::Null);
    let document = &schematic;
    let mut out = json!({});
    for (arg, spec) in lengths() {
        out[arg] = json!(loaded(&spec, document));
    }
    for (arg, spec) in ratios() {
        out[arg] = json!(loaded(&spec, document));
    }
    for (arg, spec) in integers() {
        out[arg] = json!(loaded(&spec, document));
    }
    for (arg, spec) in flags() {
        out[arg] = json!(loaded(&spec, document));
    }
    for (arg, spec) in texts() {
        out[arg] = json!(loaded(&spec, document));
    }
    out
}

pub const SCHEMATIC_FORMATTING: CommandDef = CommandDef {
    name: "schematic_formatting.set",
    effects: &[],
    title: "Set schematic formatting",
    description: "Sets the formatting of the schematic, as the Formatting page of Schematic Setup does: default text \
                  size, line width and pin symbol size and the connection grid in schematic units (100 nm), the \
                  overbar, label offset and global label margin ratios as fractions, the junction dot and hop-over \
                  size choices (0 None to 5 Largest), inter-sheet reference options, the dash and gap ratios of \
                  dashed lines, and the operating-point overlay digits (1 to 10) and ranges (~V or ~A for Auto, or a \
                  unit such as mV). An absent argument keeps its value. The setup query with page \
                  schematic_formatting returns them.",
    args: &[
        ArgDef::new("default_text_size", ArgKind::Integer, "Default text size in schematic units (100 nm), 5 to 1000 mils. Omit to keep."),
        ArgDef::new("default_line_thickness", ArgKind::Integer, "Default line width in schematic units (100 nm), 5 to 1000 mils. Omit to keep."),
        ArgDef::new("pin_symbol_size", ArgKind::Integer, "Pin symbol size in schematic units (100 nm), 0 to 1000 mils. Omit to keep."),
        ArgDef::new("connection_grid_size", ArgKind::Integer, "Connection grid in schematic units (100 nm), 25 to 10000 mils. Omit to keep."),
        ArgDef::new("text_offset_ratio", ArgKind::Json, "Label offset as a fraction of text size: a JSON number 0 to 2, e.g. 0.15. Omitted or null keeps it."),
        ArgDef::new("label_size_ratio", ArgKind::Json, "Global label margin as a fraction of text size: a JSON number 0 to 2, e.g. 0.375. Omitted or null keeps it."),
        ArgDef::new("overbar_offset_ratio", ArgKind::Json, "Overbar offset ratio: a JSON number, e.g. 1.23. Omitted or null keeps it."),
        ArgDef::new("dashed_lines_dash_length_ratio", ArgKind::Json, "Dash length as a multiple of line width: a JSON number, e.g. 12. Omitted or null keeps it."),
        ArgDef::new("dashed_lines_gap_length_ratio", ArgKind::Json, "Gap length as a multiple of line width: a JSON number, e.g. 3. Omitted or null keeps it."),
        ArgDef::new("junction_size_choice", ArgKind::Integer, "Junction dot size: 0 none, 1 smallest, 2 small, 3 default, 4 large, 5 largest. Omit to keep."),
        ArgDef::new("hop_over_size_choice", ArgKind::Integer, "Hop-over size: 0 none, 1 smallest, 2 small, 3 medium, 4 large, 5 largest. Omit to keep."),
        ArgDef::new("operating_point_overlay_v_precision", ArgKind::Integer, "Significant digits of displayed voltages, 1 to 10. Omit to keep."),
        ArgDef::new("operating_point_overlay_i_precision", ArgKind::Integer, "Significant digits of displayed currents, 1 to 10. Omit to keep."),
        ArgDef::new("intersheets_ref_show", ArgKind::Bool, "Show inter-sheet references. Omit to keep."),
        ArgDef::new("intersheets_ref_own_page", ArgKind::Bool, "Include the label's own page in references. Omit to keep."),
        ArgDef::new("intersheets_ref_short", ArgKind::Bool, "Abbreviate reference lists (1..3 rather than 1,2,3). Omit to keep."),
        ArgDef::new("intersheets_ref_prefix", ArgKind::Text, "Text before inter-sheet references. Omit to keep."),
        ArgDef::new("intersheets_ref_suffix", ArgKind::Text, "Text after inter-sheet references. Omit to keep."),
        ArgDef::new("operating_point_overlay_v_range", ArgKind::Text, "Voltage display unit; ~V selects automatically. Omit to keep.").values(&VOLTAGE_RANGES),
        ArgDef::new("operating_point_overlay_i_range", ArgKind::Text, "Current display unit; ~A selects automatically. Omit to keep.").values(&CURRENT_RANGES),
    ],
    kicad_actions: &[],
    run: schematic_formatting_set,
};

fn check_connection_grid(value: i64) -> Result<(), CommandError> {
    let bound = |mils: f64| string_from_value(&SCH_IU_SCALE, EdaUnits::Mils, mils * MILS, true, EdaDataType::Distance);
    let (min, max) = CONNECTION_GRID_MILS;
    if (value as f64) < min * MILS {
        return Err(CommandError::Refused(format!("Connection grid must be at least {}.", bound(min))));
    }
    if (value as f64) > max * MILS {
        return Err(CommandError::Refused(format!("Connection grid must be less than {}.", bound(max))));
    }
    Ok(())
}

fn schematic_formatting_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if let Some(grid) = args.opt_int("connection_grid_size") {
        check_connection_grid(grid)?;
    }
    let choice = |arg: &str, range: std::ops::RangeInclusive<i64>| -> Result<Option<i32>, CommandError> {
        match args.opt_int(arg) {
            Some(value) if !range.contains(&value) => Err(CommandError::argument(arg, format!("the value is {} to {}", range.start(), range.end()))),
            other => Ok(other.map(|value| value as i32)),
        }
    };
    let mut integers_given = Vec::new();
    for (arg, spec) in integers() {
        let range = if arg.ends_with("precision") { 1..=10 } else { 0..=5 };
        if let Some(value) = choice(arg, range)? {
            integers_given.push((spec, value));
        }
    }
    let mut lengths_given = Vec::new();
    for (arg, spec) in lengths() {
        if let Some(value) = args.opt_int(arg) {
            check_length(arg, value)?;
            let value = i32::try_from(value).map_err(|_| CommandError::argument(arg, "the length is out of range".to_string()))?;
            lengths_given.push((spec, value));
        }
    }
    let mut ratios_given = Vec::new();
    for (arg, spec) in ratios() {
        match args.opt_json(arg) {
            None | Some(Value::Null) => {}
            Some(value) => ratios_given.push((spec, check_ratio(arg, value.as_f64().ok_or_else(|| CommandError::argument(arg, "the ratio is a number".to_string()))?)?)),
        }
    }
    let flags_given: Vec<(Param<bool>, bool)> = flags().into_iter().filter_map(|(arg, spec)| args.opt_bool(arg).map(|value| (spec, value))).collect();
    let texts_given: Vec<(Param<String>, String)> = texts().into_iter().filter_map(|(arg, spec)| args.opt_text(arg).map(|value| (spec, value.to_owned()))).collect();
    commit.edit_project(|file| {
        let mut schematic = file.get(SCHEMATIC).cloned().unwrap_or_else(|| json!({}));
        let document = &mut schematic;
        for (spec, value) in &lengths_given {
            spec.store(value, document);
        }
        for (spec, value) in &ratios_given {
            spec.store(value, document);
        }
        for (spec, value) in &integers_given {
            spec.store(value, document);
        }
        for (spec, value) in &flags_given {
            spec.store(value, document);
        }
        for (spec, value) in &texts_given {
            spec.store(value, document);
        }
        file.set(SCHEMATIC, schematic);
        Ok(())
    })
}
