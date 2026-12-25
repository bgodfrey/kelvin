// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_text_and_graphics.cpp (TransferDataFromWindow),
// pcbnew/dialogs/panel_setup_dimensions.cpp and the `defaults` parameters of pcbnew/board_design_settings.cpp.

use serde_json::{Map, Value, json};

use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::project::project_file::ProjectFile;
use crate::properties::units::string_from_value;
use crate::settings::params::{Param, ParamEnum, ParamScaled, Spec};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;
use super::{DESIGN_SETTINGS, mm};

#[derive(Clone, Copy)]
enum Stored {
    Scaled(i32, i32, i32),
    Flag(bool),
    Choice(i32, i32, i32),
    Raw(i32),
    Bounded(f64, f64, f64),
    Real(f64, Option<(f64, f64)>),
}

const fn stroke(default: i32) -> Stored {
    Stored::Scaled(default, 1, 100_000_000)
}

const INVISIBLE_BORDER: i64 = 3;

const fn size(default: i32) -> Stored {
    Stored::Scaled(default, 1_000, 250_000_000)
}

const PARAMS: [(&str, &str, Stored); 51] = [
    ("silk_line_width", "silk_line_width", stroke(100_000)),
    ("silk_text_size_v", "silk_text_size_v", size(1_000_000)),
    ("silk_text_size_h", "silk_text_size_h", size(1_000_000)),
    ("silk_text_thickness", "silk_text_thickness", stroke(100_000)),
    ("silk_text_italic", "silk_text_italic", Stored::Flag(false)),
    ("silk_text_upright", "silk_text_upright", Stored::Flag(true)),
    ("copper_line_width", "copper_line_width", stroke(200_000)),
    ("copper_text_size_v", "copper_text_size_v", size(1_500_000)),
    ("copper_text_size_h", "copper_text_size_h", size(1_500_000)),
    ("copper_text_thickness", "copper_text_thickness", stroke(300_000)),
    ("copper_text_italic", "copper_text_italic", Stored::Flag(false)),
    ("copper_text_upright", "copper_text_upright", Stored::Flag(true)),
    ("board_outline_line_width", "board_outline_line_width", stroke(50_000)),
    ("courtyard_line_width", "courtyard_line_width", stroke(50_000)),
    ("fab_line_width", "fab_line_width", stroke(100_000)),
    ("fab_text_size_v", "fab_text_size_v", size(1_000_000)),
    ("fab_text_size_h", "fab_text_size_h", size(1_000_000)),
    ("fab_text_thickness", "fab_text_thickness", stroke(150_000)),
    ("fab_text_italic", "fab_text_italic", Stored::Flag(false)),
    ("fab_text_upright", "fab_text_upright", Stored::Flag(true)),
    ("other_line_width", "other_line_width", stroke(100_000)),
    ("other_text_size_v", "other_text_size_v", size(1_000_000)),
    ("other_text_size_h", "other_text_size_h", size(1_000_000)),
    ("other_text_thickness", "other_text_thickness", stroke(150_000)),
    ("other_text_italic", "other_text_italic", Stored::Flag(false)),
    ("other_text_upright", "other_text_upright", Stored::Flag(true)),
    ("dimension_units", "dimension_units", Stored::Choice(3, 0, 3)),
    ("dimension_precision", "dimension_precision", Stored::Choice(4, 0, 9)),
    ("dimension_units_format", "dimensions.units_format", Stored::Choice(0, 0, 2)),
    ("dimension_suppress_zeroes", "dimensions.suppress_zeroes", Stored::Flag(true)),
    ("dimension_text_position", "dimensions.text_position", Stored::Choice(0, 0, 1)),
    ("dimension_keep_text_aligned", "dimensions.keep_text_aligned", Stored::Flag(true)),
    ("dimension_arrow_length", "dimensions.arrow_length", Stored::Raw(1_270_000)),
    ("dimension_extension_offset", "dimensions.extension_offset", Stored::Raw(500_000)),
    ("zone_fill_mode", "zones.fill_mode", Stored::Choice(0, 0, 1)),
    ("zone_min_clearance", "zones.min_clearance", Stored::Scaled(500_000, 0, 25_000_000)),
    ("zone_min_thickness", "zones.min_thickness", Stored::Scaled(250_000, 25_000, 25_000_000)),
    ("zone_hatch_thickness", "zones.hatch_thickness", Stored::Scaled(1_000_000, 0, 25_000_000)),
    ("zone_hatch_gap", "zones.hatch_gap", Stored::Scaled(1_500_000, 0, 25_000_000)),
    ("zone_hatch_orientation", "zones.hatch_orientation", Stored::Real(0.0, None)),
    ("zone_hatch_smoothing_level", "zones.hatch_smoothing_level", Stored::Choice(0, 0, 2)),
    ("zone_hatch_smoothing_value", "zones.hatch_smoothing_value", Stored::Bounded(0.1, 0.0, 1.0)),
    ("zone_thermal_relief_gap", "zones.thermal_relief_gap", Stored::Scaled(500_000, 0, 25_000_000)),
    ("zone_thermal_relief_spoke_width", "zones.thermal_relief_spoke_width", Stored::Scaled(500_000, 0, 25_000_000)),
    ("zone_pad_connection", "zones.pad_connection", Stored::Choice(1, 0, 3)),
    ("zone_corner_smoothing", "zones.corner_smoothing", Stored::Choice(0, 0, 2)),
    ("zone_corner_radius", "zones.corner_radius", Stored::Scaled(0, 0, 100_000_000)),
    ("zone_remove_islands", "zones.remove_islands", Stored::Choice(0, 0, 2)),
    ("zone_min_island_area", "zones.min_island_area", Stored::Real(10.0, Some((0.0, 1_000_000.0)))),
    ("zone_border_display_style", "zones.border_display_style", Stored::Choice(2, 0, 3)),
    ("zone_border_hatch_pitch", "zones.border_hatch_pitch", Stored::Scaled(500_000, 100_000, 2_000_000)),
];

pub const LAYER_CLASSES: [(&str, &str, bool); 6] = [
    ("Silk Layers", "silk", true),
    ("Copper Layers", "copper", true),
    ("Edge Cuts", "board_outline", false),
    ("Courtyards", "courtyard", false),
    ("Fab Layers", "fab", true),
    ("Other Layers", "other", true),
];

pub const LINE_WIDTH_RANGE: (i64, i64) = (5_000, 100_000_000);
pub const TEXT_SIZE_RANGE: (i64, i64) = (1_000, 250_000_000);

pub fn read_defaults(file: &ProjectFile) -> Value {
    let settings = file.get(DESIGN_SETTINGS).cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    for (arg, key, stored) in PARAMS {
        let path = format!("defaults.{key}");
        let value = match stored {
            Stored::Scaled(default, min, max) => {
                let mut value = default;
                ParamScaled::new(path, default, 1e-6).limits(min, max).load(&mut value, &settings, true);
                json!(value)
            }
            Stored::Flag(default) => {
                let mut value = default;
                Param::new(path, default).load(&mut value, &settings, true);
                json!(value)
            }
            Stored::Choice(default, min, max) => {
                let mut value = default;
                ParamEnum::new(path, default, min, max).load(&mut value, &settings, true);
                json!(value)
            }
            Stored::Raw(default) => {
                let mut value = default;
                Param::new(path, default).load(&mut value, &settings, true);
                json!(value)
            }
            Stored::Bounded(default, min, max) => {
                let mut value = default;
                Param::new(path, default).limits(min, max).load(&mut value, &settings, true);
                json!(value)
            }
            Stored::Real(default, _) => {
                let mut value = default;
                Param::new(path, default).load(&mut value, &settings, true);
                json!(value)
            }
        };
        out.insert(arg.to_owned(), value);
    }
    Value::Object(out)
}

pub fn check_layer_class(label: &str, line: i64, text: Option<(i64, i64, i64)>, units: EdaUnits) -> Result<(), String> {
    let shown = |iu: i64| string_from_value(&PCB_IU_SCALE, units, iu as f64, true, EdaDataType::Distance);
    let (min_width, max_width) = LINE_WIDTH_RANGE;
    let mut errors = Vec::new();
    if line < min_width || line > max_width {
        errors.push(format!("{label}: Incorrect line width.\nIt must be between {} and {}", shown(min_width), shown(max_width)));
    }
    if let Some((width, height, thickness)) = text {
        let (min_size, max_size) = TEXT_SIZE_RANGE;
        let max_thickness = max_width.min(width.min(height) / 4);
        if width < min_size || height < min_size || width > max_size || height > max_size {
            errors.push(format!("{label}: Text size is incorrect.\nSize must be between {} and {}", shown(min_size), shown(max_size)));
        } else if thickness > max_thickness {
            errors.push(format!("{label}: Text thickness is too large.\nIt will be truncated to {}", shown(max_thickness)));
        } else if thickness < min_width {
            errors.push(format!("{label}: Text thickness is too small.\nIt will be truncated to {}", shown(min_width)));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n\n")) }
}

pub const DEFAULTS: CommandDef = CommandDef {
    name: "board_defaults.set",
    effects: &[],
    title: "Set board defaults",
    description: "Sets the default properties of new graphics, text and dimensions, as the Defaults page of Board \
                  Setup does. Per layer class (silk, copper, fab, other) the line width, text width (text_size_h), \
                  text height (text_size_v), text thickness, italic and keep-upright flags; the line width of \
                  board_outline and courtyard; and the dimension units (0 inches, 1 mils, 2 millimetres, 3 \
                  automatic), precision (0 to 5 fixed digits, 6 to 9 unit-dependent), units format (0 1234, 1 1234 \
                  mm, 2 1234 (mm)), zero suppression, text position (0 outside, 1 inline), text alignment, arrow \
                  length and extension offset. Lengths are in nanometres. An absent argument keeps its value. The \
                  setup query with page board_defaults returns them. The zone_ arguments set the defaults for new \
                  zones.",
    args: &[
        ArgDef::new("silk_line_width", ArgKind::Integer, "Silk layer line width, integer nm, 5000 to 100000000. Omit to keep."),
        ArgDef::new("silk_text_size_v", ArgKind::Integer, "Silk layer text height, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("silk_text_size_h", ArgKind::Integer, "Silk layer text width, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("silk_text_thickness", ArgKind::Integer, "Silk layer text stroke, integer nm, 5000 up to a quarter of the smaller text size. Omit to keep."),
        ArgDef::new("silk_text_italic", ArgKind::Bool, "Silk layer text is italic. Omit to keep."),
        ArgDef::new("silk_text_upright", ArgKind::Bool, "Silk layer text stays upright. Omit to keep."),
        ArgDef::new("copper_line_width", ArgKind::Integer, "Copper layer line width, integer nm, 5000 to 100000000. Omit to keep."),
        ArgDef::new("copper_text_size_v", ArgKind::Integer, "Copper layer text height, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("copper_text_size_h", ArgKind::Integer, "Copper layer text width, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("copper_text_thickness", ArgKind::Integer, "Copper layer text stroke, integer nm, 5000 up to a quarter of the smaller text size. Omit to keep."),
        ArgDef::new("copper_text_italic", ArgKind::Bool, "Copper layer text is italic. Omit to keep."),
        ArgDef::new("copper_text_upright", ArgKind::Bool, "Copper layer text stays upright. Omit to keep."),
        ArgDef::new("board_outline_line_width", ArgKind::Integer, "Edge.Cuts line width, integer nm, 5000 to 100000000. Omit to keep."),
        ArgDef::new("courtyard_line_width", ArgKind::Integer, "Courtyard line width, integer nm, 5000 to 100000000. Omit to keep."),
        ArgDef::new("fab_line_width", ArgKind::Integer, "Fab layer line width, integer nm, 5000 to 100000000. Omit to keep."),
        ArgDef::new("fab_text_size_v", ArgKind::Integer, "Fab layer text height, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("fab_text_size_h", ArgKind::Integer, "Fab layer text width, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("fab_text_thickness", ArgKind::Integer, "Fab layer text stroke, integer nm, 5000 up to a quarter of the smaller text size. Omit to keep."),
        ArgDef::new("fab_text_italic", ArgKind::Bool, "Fab layer text is italic. Omit to keep."),
        ArgDef::new("fab_text_upright", ArgKind::Bool, "Fab layer text stays upright. Omit to keep."),
        ArgDef::new("other_line_width", ArgKind::Integer, "Other layer line width, integer nm, 5000 to 100000000. Omit to keep."),
        ArgDef::new("other_text_size_v", ArgKind::Integer, "Other layer text height, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("other_text_size_h", ArgKind::Integer, "Other layer text width, integer nm, 1000 to 250000000. Omit to keep."),
        ArgDef::new("other_text_thickness", ArgKind::Integer, "Other layer text stroke, integer nm, 5000 up to a quarter of the smaller text size. Omit to keep."),
        ArgDef::new("other_text_italic", ArgKind::Bool, "Other layer text is italic. Omit to keep."),
        ArgDef::new("other_text_upright", ArgKind::Bool, "Other layer text stays upright. Omit to keep."),
        ArgDef::new("dimension_units", ArgKind::Integer, "Dimension units: 0 inches, 1 mils, 2 millimetres, 3 automatic. Omit to keep."),
        ArgDef::new("dimension_precision", ArgKind::Integer, "Dimension decimal places: 0 to 5 fixed; 6 to 9 vary by unit (inch/mils/mm: 6 is 2/0/1, 7 is 3/0/2, 8 is 4/1/3, 9 is 5/2/4). Omit to keep."),
        ArgDef::new("dimension_units_format", ArgKind::Integer, "Dimension unit suffix: 0 1234, 1 1234 mm, 2 1234 (mm). Omit to keep."),
        ArgDef::new("dimension_suppress_zeroes", ArgKind::Bool, "Suppress trailing zeroes in dimension text. Omit to keep."),
        ArgDef::new("dimension_text_position", ArgKind::Integer, "Dimension text position: 0 outside, 1 inline. Omit to keep."),
        ArgDef::new("dimension_keep_text_aligned", ArgKind::Bool, "Keep dimension text aligned with the dimension line. Omit to keep."),
        ArgDef::new("dimension_arrow_length", ArgKind::Integer, "Dimension arrow length, integer nm. Omit to keep."),
        ArgDef::new("dimension_extension_offset", ArgKind::Integer, "Dimension extension line offset, integer nm. Omit to keep."),
        ArgDef::new("zone_fill_mode", ArgKind::Integer, "New zone fill: 0 solid, 1 hatched. Omit to keep."),
        ArgDef::new("zone_min_clearance", ArgKind::Integer, "New zone clearance, integer nm, 0 to 25000000. Omit to keep."),
        ArgDef::new("zone_min_thickness", ArgKind::Integer, "New zone minimum width, integer nm, 25000 to 25000000. Omit to keep."),
        ArgDef::new("zone_hatch_thickness", ArgKind::Integer, "New zone hatch line width, integer nm, 0 to 25000000. Omit to keep."),
        ArgDef::new("zone_hatch_gap", ArgKind::Integer, "New zone hatch gap, integer nm, 0 to 25000000. Omit to keep."),
        ArgDef::new("zone_hatch_orientation", ArgKind::Number, "New zone hatch angle in degrees. Omit to keep."),
        ArgDef::new("zone_hatch_smoothing_level", ArgKind::Integer, "New zone hatch hole smoothing: 0 none, 1 chamfer, 2 rounded. Omit to keep."),
        ArgDef::new("zone_hatch_smoothing_value", ArgKind::Number, "New zone hatch smoothing amount, a fraction from 0 to 1. Omit to keep."),
        ArgDef::new("zone_thermal_relief_gap", ArgKind::Integer, "New zone thermal relief gap, integer nm, 0 to 25000000. Omit to keep."),
        ArgDef::new("zone_thermal_relief_spoke_width", ArgKind::Integer, "New zone thermal spoke width, integer nm, 0 to 25000000. Omit to keep."),
        ArgDef::new("zone_pad_connection", ArgKind::Integer, "New zone pad connection: 0 none, 1 thermal relief, 2 solid, 3 thermal relief for through-hole pads only. Omit to keep."),
        ArgDef::new("zone_corner_smoothing", ArgKind::Integer, "New zone corner smoothing: 0 none, 1 chamfer, 2 fillet. Omit to keep."),
        ArgDef::new("zone_corner_radius", ArgKind::Integer, "New zone corner smoothing radius, integer nm, 0 to 100000000. Omit to keep."),
        ArgDef::new("zone_remove_islands", ArgKind::Integer, "New zone unconnected islands: 0 always remove, 1 never remove, 2 remove below zone_min_island_area. Omit to keep."),
        ArgDef::new("zone_min_island_area", ArgKind::Number, "New zone island area limit in square millimetres, 0 to 1000000. Omit to keep."),
        ArgDef::new("zone_border_display_style", ArgKind::Integer, "New zone outline hatching: 0 none, 1 diagonal full, 2 diagonal edge. 3 (invisible) is only kept where the project already has it. Omit to keep."),
        ArgDef::new("zone_border_hatch_pitch", ArgKind::Integer, "New zone outline hatch pitch, integer nm, 100000 to 2000000. Omit to keep."),
    ],
    kicad_actions: &[],
    run: defaults_set,
};

fn defaults_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let current = read_defaults(commit.project_file()?);
    let int = |arg: &str| args.opt_int(arg).or_else(|| current[arg].as_i64()).unwrap_or(0);
    for (label, prefix, text) in LAYER_CLASSES {
        let field = |suffix: &str| format!("{prefix}_{suffix}");
        let touched = PARAMS.iter().any(|&(arg, _, stored)| {
            arg.starts_with(prefix)
                && match stored {
                    Stored::Flag(_) => args.opt_bool(arg).is_some(),
                    Stored::Scaled(..) | Stored::Choice(..) | Stored::Raw(_) => args.opt_int(arg).is_some(),
                    Stored::Bounded(..) | Stored::Real(..) => args.opt_number(arg).is_some(),
                }
        });
        if !touched {
            continue;
        }
        let sizes = text.then(|| (int(&field("text_size_h")), int(&field("text_size_v")), int(&field("text_thickness"))));
        check_layer_class(label, int(&field("line_width")), sizes, EdaUnits::Mm).map_err(CommandError::Refused)?;
    }
    for (arg, _, stored) in PARAMS {
        if let Stored::Choice(_, min, max) = stored
            && let Some(value) = args.opt_int(arg)
            && (value < i64::from(min) || value > i64::from(max))
        {
            return Err(CommandError::argument(arg, format!("the value is between {min} and {max}")));
        }
    }
    for (arg, _, stored) in PARAMS {
        if let Stored::Scaled(_, min, max) = stored
            && arg.starts_with("zone_")
            && let Some(value) = args.opt_int(arg)
            && (value < i64::from(min) || value > i64::from(max))
        {
            return Err(CommandError::argument(arg, format!("the value is between {min} and {max} nanometres")));
        }
    }
    for (arg, _, stored) in PARAMS {
        if let Stored::Bounded(_, min, max) | Stored::Real(_, Some((min, max))) = stored
            && let Some(value) = args.opt_number(arg)
            && current[arg].as_f64() != Some(value)
            && !(min..=max).contains(&value)
        {
            return Err(CommandError::argument(arg, format!("the value is between {min} and {max}")));
        }
        if let Stored::Raw(_) = stored
            && let Some(value) = args.opt_int(arg)
            && i32::try_from(value).is_err()
        {
            return Err(CommandError::bad_argument(arg, "the length does not fit a board length"));
        }
    }
    let border = "zone_border_display_style";
    if args.opt_int(border) == Some(INVISIBLE_BORDER) && current[border].as_i64() != Some(INVISIBLE_BORDER) {
        return Err(CommandError::bad_argument(border, "a zone cannot keep the invisible border (3): KiCad saves it as none; use 0, 1 or 2"));
    }
    let changes: Vec<(String, Value)> = PARAMS
        .iter()
        .filter_map(|&(arg, key, stored)| {
            let (value, same) = match stored {
                Stored::Scaled(..) => (mm(args.opt_int(arg)?), args.opt_int(arg) == current[arg].as_i64()),
                Stored::Flag(_) => (json!(args.opt_bool(arg)?), args.opt_bool(arg) == current[arg].as_bool()),
                Stored::Choice(..) | Stored::Raw(_) => (json!(args.opt_int(arg)?), args.opt_int(arg) == current[arg].as_i64()),
                Stored::Bounded(..) | Stored::Real(..) => (json!(args.opt_number(arg)?), args.opt_number(arg) == current[arg].as_f64()),
            };
            (!same).then(|| (format!("{DESIGN_SETTINGS}.defaults.{key}"), value))
        })
        .collect();
    if changes.is_empty() {
        return Ok(());
    }
    commit.edit_project(|file| {
        for (path, value) in changes {
            file.set(&path, value);
        }
        Ok(())
    })
}
