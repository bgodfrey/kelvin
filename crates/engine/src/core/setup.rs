// Port of KiCad 10.0.8 common/dialogs/panel_text_variables.cpp, common/dialogs/panel_setup_severities.cpp,
// pcbnew/dialogs/panel_setup_constraints.cpp and pcbnew/dialogs/panel_setup_tracks_and_vias.cpp (TransferDataFromWindow
// and the checks of each), with the writers of pcbnew/board_design_settings.cpp and eeschema/erc/erc_settings.cpp.

mod board_rules;
mod component_classes;
mod defaults;
mod enabled_layers;
mod hatch;
mod layers;
mod millimetres;
use crate::core::ReadScope;
pub use layers::{RemovedItem, items_on_removed_layers};
pub(super) mod net_classes;
mod plot_settings;
mod bom_presets;
mod net_color;
mod viewports_3d;
mod layer_presets;
mod viewports_2d;
mod buses;
mod field_names;
pub(crate) mod pin_map;
mod rules;
mod sch_annotation;
mod sch_formatting;
mod stackup;
pub(super) use stackup::stackup_facts;
pub(crate) mod tuning;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE, from_user_unit};
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::units::mm_to_iu;
use crate::project::project_file::ProjectFile;
use crate::properties::units::string_from_value;
use crate::sch::erc::item::{ErcCode, RPT_SEVERITY_IGNORE};
use crate::sch::erc::settings::ErcSettings;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::{CommandError, Engine};
use millimetres::{first_of_each_name, fold_millimetres, from_millimetres, refuse_unknown};

pub use board_rules::{global_targets, load_teardrops, pad_defaults, set_global_targets, store_teardrops, GlobalTargets, Teardrop, FORMATTING, MASK_PASTE, STYLE_FLAGS, TEARDROPS, TEARDROP_TARGETS, TUNING_KINDS, TUNING_PATTERNS};
pub use component_classes::COMPONENT_CLASSES;
pub use enabled_layers::SET_ENABLED_LAYERS;
pub use defaults::{DEFAULTS, LAYER_CLASSES, LINE_WIDTH_RANGE, TEXT_SIZE_RANGE, check_layer_class};
pub use hatch::HATCH_OFFSETS;
pub use layers::LAYERS;
pub use stackup::{EDGE_CONNECTORS, FINISH, FINISHES, REPORT, STACKUP};
pub use tuning::{CALCULATE as TUNING_CALCULATE, TUNING_PROFILES};
pub use rules::{CHECK_RULES, CUSTOM_RULES};
pub use field_names::FIELD_NAME_TEMPLATES;
pub use bom_presets::BOM_PRESETS;
pub use net_color::NET_COLOR;
pub use viewports_3d::VIEWPORTS_3D;
pub use layer_presets::LAYER_PRESETS;
pub use viewports_2d::VIEWPORTS_2D;
pub use buses::{BUS_ALIASES_SET, check_bus_aliases};
pub use pin_map::PIN_MAP_SET;
pub use plot_settings::{LAST_PLOT_PATH, PLOT_SETTINGS};
pub use sch_annotation::{SCHEMATIC_ANNOTATION, UNIT_NOTATIONS};
pub use sch_formatting::{CURRENT_RANGES, HOP_OVER_SIZES, JUNCTION_SIZES, SCHEMATIC_FORMATTING, VOLTAGE_RANGES};
pub use net_classes::{LINE_STYLES, NetClassRow, check_net_classes};

const DESIGN_SETTINGS: &str = "board.design_settings";
const GEOMETRY_MIN_SIZE: i64 = 1000;
const ERROR_SIZE_MM: (f64, f64) = (0.001, 0.1);

pub const TEXT_VARIABLES: CommandDef = CommandDef {
    name: "text_variables.set",
    effects: &[],
    title: "Set text variables",
    description: "Replaces the project's text variables, as the Text Variables page of Board Setup and Schematic Setup \
                  does. The setup query with page text_variables returns them.",
    args: &[
        ArgDef::new("variables", ArgKind::Json, "An object of variable name to value text.").required(),
        ArgDef::new("validate", ArgKind::Bool, "Refuse an empty name or a name with a character that the page refuses. The IPC API turns this off.").default("true"),
    ],
    kicad_actions: &[],
    run: text_variables_set,
};

pub const NETCLASS_ASSIGN: CommandDef = CommandDef {
    name: "netclass.assign",
    effects: &[],
    title: "Assign net class",
    description: "Assigns a net class to net name patterns, as the Assign Netclass dialog of the schematic editor does                   (NET_SETTINGS::SetNetclassPatternAssignment): a bus vector or bus group pattern becomes one pattern                   for each member, and a pattern already assigned to that class is not added again.",
    args: &[
        ArgDef::new("patterns", ArgKind::Texts, "The net name patterns.").required(),
        ArgDef::new("netclass", ArgKind::Text, "The name of a net class of the project.").required(),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.assignNetclass", "pcbnew.EditorControl.assignNetclass"],
    run: net_classes::netclass_assign,
};

pub const NET_CLASSES: CommandDef = CommandDef {
    name: "net_classes.set",
    effects: &[],
    title: "Set net classes",
    description: "Replaces the project's net classes and pattern assignments, as the Net Classes page of Board \
                  Setup and Schematic Setup does. The class named Default is the default class; the order of the \
                  others is their priority. Lengths are in nanometres; an absent or null value leaves the class \
                  without it. The setup query with page net_classes returns them in this form; written back \
                  unchanged it changes nothing. The names track_mm, clearance_mm, via_mm, via_drill_mm, \
                  diff_width_mm and diff_gap_mm of kelvin.rules() are accepted too, in millimetres; two units that \
                  disagree are refused. wire_width and bus_width round to whole mils. The class named Default is \
                  required once and keeps its colours. An omitted patterns list removes every assignment unless preserve is true.",
    args: &[
        ArgDef::new(
            "classes",
            ArgKind::Json,
            "All classes, as a list of objects: name (required, unique ignoring case); clearance (at most 500000000), track_width, via_diameter, via_drill, microvia_diameter, microvia_drill, diff_pair_width, diff_pair_gap, wire_width, bus_width (integer nm or null); tuning_profile (name); pcb_color, schematic_color (CSS colour text, empty for unset); line_style (0 solid, 1 dashed, 2 dotted, 3 dash-dot, 4 dash-dot-dot, or null). Unknown fields are refused. Example: [{\"name\":\"Default\",\"clearance\":200000},{\"name\":\"Power\",\"track_width\":500000}].",
        )
        .required(),
        ArgDef::new("preserve", ArgKind::Bool, "true keeps existing priorities, field precision and class order; a class left out of classes stays as it is, and new ones go after them; omitted patterns stay too. Default false.").default("false"),
        ArgDef::new("patterns", ArgKind::Json, "All pattern assignments, as a list of {\"pattern\": net name pattern, \"netclass\": class name}, both required; a bus pattern expands to one per member. Class names are not checked. Omitted removes every assignment, or keeps them with preserve; [] removes every assignment. Example: [{\"pattern\":\"/VCC*\",\"netclass\":\"Power\"}]."),
    ],
    kicad_actions: &[],
    run: net_classes::net_classes_set,
};

pub const NET_CLASSES_MERGE: CommandDef = CommandDef {
    name: "net_classes.merge",
    effects: &[],
    title: "Merge net classes",
    description: "Sets the given values of net classes of the project, as the IPC API command SetNetClasses does: a class                   that the project lacks is made, a value that an entry omits stays as it is, and with replace the classes                   other than Default are removed first. Lengths of the board are in nanometres, wire_width and bus_width                   are in schematic units (100 nm), colours are CSS texts. An entry without a priority keeps the priority of its class; a new class gets 0. The names track_mm, clearance_mm, via_mm, via_drill_mm, diff_width_mm and diff_gap_mm are accepted too, in millimetres; two units that disagree are refused, as is a field that the command does not know.",
    args: &[
        ArgDef::new(
            "classes",
            ArgKind::Json,
            "The entries: objects with name, priority, clearance, track_width, diff_pair_width, diff_pair_gap,              diff_pair_via_gap, via_diameter, via_drill, tuning_profile, pcb_color, wire_width, bus_width, schematic_color.",
        )
        .required(),
        ArgDef::new("replace", ArgKind::Bool, "Remove the classes other than Default first."),
    ],
    kicad_actions: &[],
    run: net_classes::net_classes_merge,
};

pub const BOARD_SEVERITIES: CommandDef = CommandDef {
    name: "drc_severities.set",
    effects: &[],
    title: "Set DRC severities",
    description: "Sets the severity of design rule violations, as the Violation Severity page of Board Setup does. \
                  The setup query with page board_severities lists every rule with its key and severity.",
    args: &[ArgDef::new("severities", ArgKind::Json, "An object of rule key to error, warning, or ignore.").required()],
    kicad_actions: &[],
    run: board_severities_set,
};

pub const SCHEMATIC_SEVERITIES: CommandDef = CommandDef {
    name: "erc_severities.set",
    effects: &[],
    title: "Set ERC severities",
    description: "Sets the severity of electrical rule violations, as the Violation Severity page of Schematic Setup \
                  does. The setup query with page schematic_severities lists every rule with its key and severity.",
    args: &[ArgDef::new("severities", ArgKind::Json, "An object of rule key to error, warning, or ignore.").required()],
    kicad_actions: &[],
    run: schematic_severities_set,
};

pub struct Constraint {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: ConstraintKind,
    pub range: Option<(f64, f64, EdaUnits)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    Length,
    Count,
    Flag,
}

pub struct ConstraintGroup {
    pub title: &'static str,
    pub fields: &'static [Constraint],
}

const fn length(key: &'static str, label: &'static str, help: &'static str, range: Option<(f64, f64, EdaUnits)>) -> Constraint {
    Constraint { key, label, help, kind: ConstraintKind::Length, range }
}

const INCHES: Option<(f64, f64, EdaUnits)> = Some((0.0, 10.0, EdaUnits::Inch));

pub static CONSTRAINTS: &[ConstraintGroup] = &[
    ConstraintGroup {
        title: "Copper",
        fields: &[
            length("rules.min_clearance", "Minimum clearance:", "The minimum clearance between copper items which do not belong to the same net. If set, this can only be reduced by custom rules.", INCHES),
            length("rules.min_track_width", "Minimum track width:", "The minimum track width. If set, this can only be reduced by custom rules.", INCHES),
            length("rules.min_connection", "Minimum connection width:", "The minimum copper width of connected copper items.", INCHES),
            length("rules.min_via_annular_width", "Minimum annular width:", "The minimum annular ring width. If set, this can only be reduced by custom rules.", INCHES),
            length("rules.min_via_diameter", "Minimum via diameter:", "The minimum via diameter. If set, this can only be reduced by custom rules.", INCHES),
            length("rules.min_hole_clearance", "Copper to hole clearance:", "The minimum clearance between a hole and an unassociated copper item. If set, this can only be reduced by custom rules.", INCHES),
            length("rules.min_copper_edge_clearance", "Copper to edge clearance:", "The minimum clearance between the board edge and any copper item. If set, this can only be reduced by custom rules.", INCHES),
            length("rules.min_groove_width", "Minimum groove for creepage:", "The minimum slot width from DRC creepage checks", INCHES),
        ],
    },
    ConstraintGroup {
        title: "Holes",
        fields: &[
            length("rules.min_through_hole_diameter", "Minimum drill size:", "The minimum drill size. If set, this can only be reduced by custom rules.", Some((2.0, 1000.0, EdaUnits::Mils))),
            length("rules.min_hole_to_hole", "Hole to hole clearance:", "The minimum clearance between two drilled holes. If set, this can only be reduced by custom rules. (Note: does not apply to milled holes.)", INCHES),
        ],
    },
    ConstraintGroup {
        title: "uVias",
        fields: &[
            length("rules.min_microvia_diameter", "Minimum uVia diameter:", "The minimum diameter for micro-vias. If set, this can only be reduced by custom rules.", None),
            length("rules.min_microvia_drill", "Minimum uVia hole:", "The minimum micro-via hole size. If set, this can only be reduced by custom rules.", None),
        ],
    },
    ConstraintGroup {
        title: "Silk",
        fields: &[
            length("rules.min_silk_clearance", "Minimum item clearance:", "Minimum clearance between two items on the same silkscreen layer. If set this can improve legibility.  (Note: does not apply to multiple shapes within a single footprint.)", None),
            length("rules.min_text_height", "Minimum text height:", "", None),
            length("rules.min_text_thickness", "Minimum text thickness:", "", None),
        ],
    },
    ConstraintGroup {
        title: "Arc/Circle Approximations",
        fields: &[length("rules.max_error", "Maximum allowed deviation:", "The maximum allowed deviation between a true arc or circle and segments used to approximate it.  Smaller values produce smoother graphics at the expense of performance.", None)],
    },
    ConstraintGroup {
        title: "Zone Fill Strategy",
        fields: &[
            Constraint { key: "zones_allow_external_fillets", label: "Allow fillets/chamfers outside zone outline", help: "", kind: ConstraintKind::Flag, range: None },
            Constraint { key: "rules.min_resolved_spokes", label: "Minimum thermal relief spoke count:", help: "", kind: ConstraintKind::Count, range: None },
        ],
    },
    ConstraintGroup {
        title: "Length Tuning",
        fields: &[Constraint {
            key: "rules.use_height_for_length_calcs",
            label: "Include stackup height in track length calculations",
            help: "When enabled, the distance between copper layers will be included in track length calculations for tracks with vias.  When disabled, via stackup height is ignored.",
            kind: ConstraintKind::Flag,
            range: None,
        }],
    },
];

pub fn constraint_arg(key: &str) -> &str {
    key.strip_prefix("rules.").unwrap_or(key)
}

pub const CONSTRAINTS_SET: CommandDef = CommandDef {
    name: "constraints.set",
    effects: &[],
    title: "Set design constraints",
    description: "Sets the board's minimum constraints, as the Constraints page of Board Setup does. Lengths are in \
                  nanometres; an absent argument keeps its value. The setup query with page constraints returns them. \
                  The minima of kelvin.rules() are accepted too, under their _mm names, in millimetres. A value equal to \
                  the present one is not written.",
    args: &[
        ArgDef::new("min_clearance", ArgKind::Integer, "Minimum copper clearance between nets, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_track_width", ArgKind::Integer, "Minimum track width, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_connection", ArgKind::Integer, "Minimum connected copper width, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_via_annular_width", ArgKind::Integer, "Minimum via annular ring width, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_via_diameter", ArgKind::Integer, "Minimum via diameter, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_hole_clearance", ArgKind::Integer, "Minimum copper to hole clearance, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_copper_edge_clearance", ArgKind::Integer, "Minimum copper to board edge clearance, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_groove_width", ArgKind::Integer, "Minimum groove width for creepage checks, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_through_hole_diameter", ArgKind::Integer, "Minimum drill size, integer nm, 50800 to 25400000. Omit to keep."),
        ArgDef::new("min_hole_to_hole", ArgKind::Integer, "Minimum clearance between drilled holes, integer nm, 0 to 254000000. Omit to keep."),
        ArgDef::new("min_microvia_diameter", ArgKind::Integer, "Minimum microvia diameter, integer nm. Omit to keep."),
        ArgDef::new("min_microvia_drill", ArgKind::Integer, "Minimum microvia hole, integer nm. Omit to keep."),
        ArgDef::new("min_silk_clearance", ArgKind::Integer, "Minimum silkscreen item clearance, integer nm. Omit to keep."),
        ArgDef::new("min_text_height", ArgKind::Integer, "Minimum silkscreen text height, integer nm. Omit to keep."),
        ArgDef::new("min_text_thickness", ArgKind::Integer, "Minimum silkscreen text thickness, integer nm. Omit to keep."),
        ArgDef::new("max_error", ArgKind::Integer, "Maximum deviation of segments from a true arc, integer nm, clamped to 1000 to 100000. Omit to keep."),
        ArgDef::new("zones_allow_external_fillets", ArgKind::Json, "JSON true or false: allow zone fillets and chamfers outside the outline. Omitted or null keeps it."),
        ArgDef::new("min_resolved_spokes", ArgKind::Integer, "Minimum thermal relief spoke count. Omit to keep."),
        ArgDef::new("use_height_for_length_calcs", ArgKind::Json, "JSON true or false: include stackup height in track length calculations. Omitted or null keeps it."),
        ArgDef::new("min_clearance_mm", ArgKind::Number, "min_clearance in millimetres. Omit to keep. Must match min_clearance when both are given."),
        ArgDef::new("min_track_mm", ArgKind::Number, "min_track_width in millimetres. Omit to keep. Must match min_track_width when both are given."),
        ArgDef::new("min_annular_mm", ArgKind::Number, "min_via_annular_width in millimetres. Omit to keep. Must match min_via_annular_width when both are given."),
        ArgDef::new("min_via_diameter_mm", ArgKind::Number, "min_via_diameter in millimetres. Omit to keep. Must match min_via_diameter when both are given."),
        ArgDef::new("min_copper_edge_mm", ArgKind::Number, "min_copper_edge_clearance in millimetres. Omit to keep. Must match min_copper_edge_clearance when both are given."),
        ArgDef::new("min_via_drill_mm", ArgKind::Number, "min_through_hole_diameter in millimetres. Omit to keep. Must match min_through_hole_diameter when both are given."),
        ArgDef::new("min_hole_to_hole_mm", ArgKind::Number, "min_hole_to_hole in millimetres. Omit to keep. Must match min_hole_to_hole when both are given."),
        ArgDef::new("min_silk_clearance_mm", ArgKind::Number, "min_silk_clearance in millimetres. Omit to keep. Must match min_silk_clearance when both are given."),
        ArgDef::new("min_track_width_mm", ArgKind::Number, "The same as min_track_mm."),
        ArgDef::new("min_via_annular_width_mm", ArgKind::Number, "The same as min_annular_mm."),
        ArgDef::new("min_copper_edge_clearance_mm", ArgKind::Number, "The same as min_copper_edge_mm."),
        ArgDef::new("min_through_hole_diameter_mm", ArgKind::Number, "The same as min_via_drill_mm."),
        ArgDef::new("fit_parts", ArgKind::Bool, "Lower the minimum drill and the copper to hole clearance, where they still have the usual 0.3 mm and 0.25 mm, to what the pads inside the placed footprints need, not below 0.2 mm and 0.15 mm. The output lists each rule and its parts.").default("false"),
    ],
    kicad_actions: &[],
    run: constraints_set,
};

pub const PREDEFINED_SIZES: CommandDef = CommandDef {
    name: "predefined_sizes.set",
    effects: &[],
    title: "Set pre-defined sizes",
    description: "Replaces the board's pre-defined track widths, via sizes, and differential pairs, as the \
                  Pre-defined Sizes page of Board Setup does. Lengths are in nanometres; diameter_mm, drill_mm, \
                  width_mm, gap_mm and via_gap_mm take millimetres. Each list is sorted, as KiCad sorts it. The \
                  page written back unchanged changes nothing. A list that is omitted is emptied, so send every \
                  list to keep.",
    args: &[
        ArgDef::new("track_widths", ArgKind::Json, "List of track widths as integer nm. Omitted or [] empties the list. Example: [150000,250000].").default("[]"),
        ArgDef::new("via_dimensions", ArgKind::Json, "List of {\"diameter\", \"drill\"} in nm, both at least 1000 with diameter larger than drill; or diameter_mm, drill_mm. Omitted or [] empties the list. Example: [{\"diameter\":600000,\"drill\":300000}].").default("[]"),
        ArgDef::new("diff_pair_dimensions", ArgKind::Json, "List of {\"width\", \"gap\", \"via_gap\"} in nm, or width_mm, gap_mm, via_gap_mm; gap is required with width, via_gap may be null. Omitted or [] empties the list. Example: [{\"width\":150000,\"gap\":150000,\"via_gap\":null}].")
            .default("[]"),
    ],
    kicad_actions: &[],
    run: predefined_sizes_set,
};

pub const PAGES: &[&str] = &[
    "text_variables",
    "net_classes",
    "board_severities",
    "schematic_severities",
    "constraints",
    "predefined_sizes",
    "teardrops",
    "tuning_patterns",
    "mask_paste",
    "board_formatting",
    "component_classes",
    "custom_rules",
    "board_layers",
    "board_defaults",
    "board_stackup",
    "board_finish",
    "zone_hatch_offsets",
    "tuning_profiles",
    "schematic_formatting",
    "schematic_annotation",
    "field_name_templates",
    "pin_map",
    "bus_aliases",
    "bom_presets",
    "plot_settings",
    "layer_presets",
    "viewports",
    "title_block",
];

pub const SETUP_QUERY: QueryDef = QueryDef {
    name: "setup",
    effects: &[],
    scope: ReadScope::Any,
    title: "Setup page",
    description: "Returns the values of one page of Board Setup or Schematic Setup in the form that its command takes: \
                  text_variables, net_classes, constraints, and predefined_sizes as the arguments of their set commands; \
                  board_severities and schematic_severities as a list of rules with heading, key, title, and severity. \
                  title_block reads the board's title block and needs no project file.",
    args: &[ArgDef::new("page", ArgKind::Text, "Omit to list available page names.").values(PAGES)],
    run: setup_query,
};

fn setup_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    if args.opt_text("page").is_none() {
        return Ok(json!({ "pages": PAGES }));
    }
    let design = engine.design();
    let board = design.board.as_ref().map(|(path, board)| (path.as_path(), &**board));
    if args.text("page") == "title_block" {
        return Ok(super::pcb_origin::read_title_block(board.map(|(_, board)| board)));
    }
    let project = engine.project.as_ref().map(|project| &project.file).ok_or_else(no_project)?;
    if args.text("page") == "custom_rules" && board.is_some() {
        return Ok(rules::custom_rules_page(design.drc_rules.as_deref()));
    }
    read_page(args.text("page"), project, board).ok_or_else(|| CommandError::bad_argument("page", "no such page"))
}

fn no_project() -> CommandError {
    CommandError::Refused("the design has no project file (.kicad_pro), so it has no project settings".to_string())
}

pub fn read_page(page: &str, file: &ProjectFile, board_file: Option<(&Path, &Board)>) -> Option<Value> {
    let board = board_file.map(|(_, board)| board);
    Some(match page {
        "text_variables" => json!({ "variables": file.text_variables() }),
        "net_classes" => net_classes::read(file),
        "board_severities" => json!({ "rules": board_severities(file, board) }),
        "schematic_severities" => json!({ "rules": schematic_severities(file) }),
        "constraints" => read_constraints(file, board),
        "predefined_sizes" => read_sizes(file),
        "teardrops" => board_rules::read_teardrops(file),
        "tuning_patterns" => board_rules::read_tuning(file),
        "mask_paste" => board_rules::read_mask_paste(file, board),
        "board_formatting" => board_rules::read_formatting(file, board),
        "component_classes" => component_classes::read_component_classes(file),
        "board_layers" => layers::read_layers(board),
        "board_defaults" => defaults::read_defaults(file),
        "board_stackup" => stackup::read_stackup(board),
        "board_finish" => stackup::read_finish(board),
        "zone_hatch_offsets" => hatch::read_hatch_offsets(board),
        "tuning_profiles" => tuning::read_tuning_profiles(file, board),
        "schematic_formatting" => sch_formatting::read_schematic_formatting(file),
        "schematic_annotation" => sch_annotation::read_schematic_annotation(file),
        "field_name_templates" => field_names::read_field_name_templates(file),
        "pin_map" => pin_map::read_pin_map(file),
        "bus_aliases" => buses::read_bus_aliases(file),
        "bom_presets" => bom_presets::read_bom_presets(file),
        "plot_settings" => plot_settings::read_plot_settings(board),
        "layer_presets" => layer_presets::read_layer_presets(file),
        "viewports" => json!({ "viewports_2d": viewports_2d::read_viewports(file), "viewports_3d": viewports_3d::read_viewports(file) }),
        "title_block" => super::pcb_origin::read_title_block(board),
        "custom_rules" => rules::read_custom_rules(board_file.map(|(path, _)| path.with_extension("kicad_dru")).as_deref()),
        _ => return None,
    })
}

pub fn check_range(label: &str, value: i64, (min, max, bounds): (f64, f64, EdaUnits), units: EdaUnits) -> Result<(), String> {
    let description = label.strip_suffix(':').unwrap_or(label);
    let min = from_user_unit(&PCB_IU_SCALE, bounds, min);
    let max = from_user_unit(&PCB_IU_SCALE, bounds, max);
    let bound = |iu: f64| string_from_value(&PCB_IU_SCALE, units, iu, true, EdaDataType::Distance);
    if (value as f64) < min {
        return Err(format!("{description} must be at least {}.", bound(min)));
    }
    if (value as f64) > max {
        return Err(format!("{description} must be less than {}.", bound(max)));
    }
    Ok(())
}

fn mm(iu: i64) -> Value {
    json!(iu as f64 / 1e6)
}

const NAME_EXCLUDES: &str = "{}[]()%~<>\"='`;:.,&?/\\|$";

fn text_variables_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Object(given) = args.json("variables") else {
        return Err(CommandError::bad_argument("variables", "the variables are an object of name to value"));
    };
    let validate = args.bool("validate");
    let mut variables = BTreeMap::new();
    for (name, value) in given {
        if validate && name.is_empty() {
            return Err(CommandError::Refused("Variable name cannot be empty.".to_string()));
        }
        if validate && name.chars().any(|c| NAME_EXCLUDES.contains(c)) {
            return Err(CommandError::Refused(format!("'{name}' contains invalid character(s)")));
        }
        let Some(value) = value.as_str() else {
            return Err(CommandError::argument("variables", format!("the value of {name:?} is not text")));
        };
        variables.insert(name.clone(), value.to_string());
    }
    commit.edit_project(|file| {
        file.set_text_variables(&variables);
        Ok(())
    })
}

pub fn board_severities(file: &ProjectFile, board: Option<&Board>) -> Vec<Value> {
    let fallback = Board::default();
    let settings = BoardDesignSettings::load(Some(file), board.unwrap_or(&fallback));
    DrcCode::with_severities()
        .iter()
        .map(|&code| {
            let heading = DRC_HEADINGS.iter().find(|(first, _)| *first == code).map(|(_, title)| *title);
            let severity = match settings.severity(code) {
                crate::libeval::drc_rule::Severity::Ignore => "ignore",
                crate::libeval::drc_rule::Severity::Warning => "warning",
                _ => "error",
            };
            json!({ "heading": heading, "key": code.settings_key(), "title": code.title(), "severity": severity })
        })
        .collect()
}

const DRC_HEADINGS: &[(DrcCode, &str)] = &[
    (DrcCode::ShortingItems, "Electrical"),
    (DrcCode::EdgeClearance, "Design for Manufacturing"),
    (DrcCode::DuplicateFootprint, "Schematic Parity"),
    (DrcCode::LengthOutOfRange, "Signal Integrity"),
    (DrcCode::SilkClearance, "Readability"),
    (DrcCode::AllowedItems, "Miscellaneous"),
];

const ERC_HEADINGS: &[(ErcCode, &str)] =
    &[(ErcCode::PinNotConnected, "Connections"), (ErcCode::DuplicateReference, "Conflicts"), (ErcCode::StackedPinSyntax, "Miscellaneous")];

pub fn schematic_severities(file: &ProjectFile) -> Vec<Value> {
    let settings = ErcSettings::from_project(Some(file));
    let mut rows: Vec<Value> = ErcCode::WITH_SEVERITIES
        .iter()
        .filter(|&&code| code != ErcCode::PinToPinWarning)
        .map(|&code| {
            let heading = ERC_HEADINGS.iter().find(|(first, _)| *first == code).map(|(_, title)| *title);
            json!({ "heading": heading, "key": code.key(), "title": code.title(), "severity": severity_name(settings.severity(code)) })
        })
        .collect();
    let pin = ErcCode::PinToPinWarning;
    rows.push(json!({ "heading": null, "key": pin.key(), "title": pin.title(), "severity": severity_name(settings.severity(pin)), "pin_map": true }));
    rows
}

pub(crate) fn severity_name(severity: i32) -> &'static str {
    match severity {
        RPT_SEVERITY_IGNORE => "ignore",
        crate::jobs::RPT_SEVERITY_WARNING => "warning",
        _ => "error",
    }
}

fn given_severities(args: &Args, keys: &[&str]) -> Result<BTreeMap<String, &'static str>, CommandError> {
    let Value::Object(given) = args.json("severities") else {
        return Err(CommandError::bad_argument("severities", "the severities are an object of rule key to severity"));
    };
    let mut out = BTreeMap::new();
    for (key, value) in given {
        if !keys.contains(&key.as_str()) {
            return Err(CommandError::argument("severities", format!("no rule has the key {key:?}; the setup query lists them")));
        }
        let severity = match value.as_str() {
            Some("error") => "error",
            Some("warning") => "warning",
            Some("ignore") => "ignore",
            _ => return Err(CommandError::argument("severities", format!("the severity of {key:?} is error, warning, or ignore"))),
        };
        out.insert(key.clone(), severity);
    }
    Ok(out)
}

fn write_severities(commit: &mut Commit, path: &str, rows: Vec<Value>, changes: BTreeMap<String, &'static str>) -> Result<(), CommandError> {
    let mut map = Map::new();
    for row in rows {
        let key = row["key"].as_str().expect("a rule has a key").to_string();
        let severity = changes.get(&key).copied().map_or_else(|| row["severity"].clone(), |s| json!(s));
        map.insert(key, severity);
    }
    commit.edit_project(|file| {
        file.set(path, Value::Object(map));
        Ok(())
    })
}

fn board_severities_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let keys: Vec<&str> = DrcCode::with_severities().iter().map(|code| code.settings_key()).collect();
    let changes = given_severities(args, &keys)?;
    let rows = board_severities(commit.project_file()?, commit.design().board.as_ref().map(|(_, board)| &**board));
    write_severities(commit, &format!("{DESIGN_SETTINGS}.rule_severities"), rows, changes)
}

fn schematic_severities_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let keys: Vec<&str> = ErcCode::WITH_SEVERITIES.iter().map(|code| code.key()).collect();
    let changes = given_severities(args, &keys)?;
    let rows = schematic_severities(commit.project_file()?);
    write_severities(commit, "erc.rule_severities", rows, changes)
}

fn read_constraints(file: &ProjectFile, board: Option<&Board>) -> Value {
    let fallback = Board::default();
    let settings = BoardDesignSettings::load(Some(file), board.unwrap_or(&fallback));
    let lengths: [(&str, i32); 16] = [
        ("min_clearance", settings.min_clearance),
        ("min_track_width", settings.track_min_width),
        ("min_connection", settings.min_conn),
        ("min_via_annular_width", settings.vias_min_annular_width),
        ("min_via_diameter", settings.vias_min_size),
        ("min_hole_clearance", settings.hole_clearance),
        ("min_copper_edge_clearance", settings.copper_edge_clearance),
        ("min_groove_width", settings.min_groove_width),
        ("min_through_hole_diameter", settings.min_through_drill),
        ("min_hole_to_hole", settings.hole_to_hole_min),
        ("min_microvia_diameter", settings.micro_vias_min_size),
        ("min_microvia_drill", settings.micro_vias_min_drill),
        ("min_silk_clearance", settings.silk_clearance),
        ("min_text_height", settings.min_silk_text_height),
        ("min_text_thickness", settings.min_silk_text_thickness),
        ("max_error", settings.max_error),
    ];
    let mut out: Map<String, Value> = lengths.into_iter().map(|(key, iu)| (key.to_string(), json!(iu))).collect();
    out.insert("zones_allow_external_fillets".into(), json!(settings.zone_keep_external_fillets));
    out.insert("min_resolved_spokes".into(), json!(settings.min_resolved_spokes));
    out.insert("use_height_for_length_calcs".into(), json!(settings.use_height_for_length_calcs));
    Value::Object(out)
}

const RULES_MM: [(&str, &str); 12] = [
    ("min_clearance", "min_clearance_mm"),
    ("min_track_width", "min_track_mm"),
    ("min_via_annular_width", "min_annular_mm"),
    ("min_via_diameter", "min_via_diameter_mm"),
    ("min_copper_edge_clearance", "min_copper_edge_mm"),
    ("min_through_hole_diameter", "min_via_drill_mm"),
    ("min_hole_to_hole", "min_hole_to_hole_mm"),
    ("min_silk_clearance", "min_silk_clearance_mm"),
    ("min_track_width", "min_track_width_mm"),
    ("min_via_annular_width", "min_via_annular_width_mm"),
    ("min_copper_edge_clearance", "min_copper_edge_clearance_mm"),
    ("min_through_hole_diameter", "min_through_hole_diameter_mm"),
];

fn constraint_length(args: &Args, name: &str) -> Result<Option<i64>, CommandError> {
    let mut nm = args.opt_int(name);
    let mut said = name;
    for &(_, alias) in RULES_MM.iter().filter(|(canonical, _)| *canonical == name) {
        if let Some(mm) = args.opt_number(alias) {
            nm = Some(from_millimetres(nm, mm, said, alias)?);
            said = alias;
        }
    }
    Ok(nm)
}

fn constraints_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().board.as_ref().map(|(_, board)| &**board);
    let current = read_constraints(commit.project_file()?, board);
    let mut writes: Vec<(String, Value)> = Vec::new();
    for field in CONSTRAINTS.iter().flat_map(|group| group.fields) {
        let name = constraint_arg(field.key);
        let key = if crate::backplane::compatible() && name == "min_text_thickness" { "rules.min_silk_line_width" } else { field.key };
        let path = format!("{DESIGN_SETTINGS}.{key}");
        match field.kind {
            ConstraintKind::Length => {
                if let Some(mut value) = constraint_length(args, name)?.filter(|&value| current[name] != json!(value)) {
                    if let Some(range) = field.range {
                        check_range(field.label, value, range, EdaUnits::Mm).map_err(CommandError::Refused)?;
                    }
                    if name == "max_error" {
                        value = (value as f64).clamp(1e6 * ERROR_SIZE_MM.0, 1e6 * ERROR_SIZE_MM.1).round() as i64;
                    }
                    writes.push((path, mm(value)));
                }
            }
            ConstraintKind::Count => {
                if let Some(value) = args.opt_int(name).filter(|&value| current[name] != json!(value)) {
                    writes.push((path, json!(value)));
                }
            }
            ConstraintKind::Flag => match args.opt_json(name) {
                None | Some(Value::Null) => {}
                Some(Value::Bool(flag)) if current[name] == json!(flag) => {}
                Some(Value::Bool(flag)) => writes.push((path, json!(flag))),
                Some(_) => return Err(CommandError::bad_argument(name, "the value is true or false")),
            },
        }
    }
    if args.bool("fit_parts")
        && let Some(board) = board
    {
        let settings = BoardDesignSettings::load(Some(commit.project_file()?), board);
        let fitted = super::part_limits::fitted(board, &settings);
        for (key, least, _) in &fitted {
            writes.push((format!("{DESIGN_SETTINGS}.rules.{key}"), mm(i64::from(*least))));
        }
        commit.output(Value::Array(fitted.into_iter().map(|(.., row)| row).collect()));
    }
    commit.edit_project(|file| {
        for (path, value) in writes {
            file.set(&path, value);
        }
        Ok(())
    })
}

fn read_sizes(file: &ProjectFile) -> Value {
    let list = |key: &str| match file.get(&format!("{DESIGN_SETTINGS}.{key}")) {
        Some(Value::Array(entries)) => entries.clone(),
        _ => Vec::new(),
    };
    let iu = |value: &Value| value.as_f64().map(|mm| i64::from(mm_to_iu(mm)));
    let positive = |value: Option<i64>| value.filter(|&v| v > 0);
    let tracks: Vec<Value> = list("track_widths").iter().skip(1).filter_map(|entry| iu(entry).map(|w| json!(w))).collect();
    let vias: Vec<Value> = list("via_dimensions")
        .iter()
        .skip(1)
        .filter_map(|entry| Some(json!({ "diameter": iu(entry.get("diameter")?)?, "drill": positive(iu(entry.get("drill")?)) })))
        .collect();
    let pairs: Vec<Value> = list("diff_pair_dimensions")
        .iter()
        .skip(1)
        .filter_map(|entry| {
            Some(json!({
                "width": iu(entry.get("width")?)?,
                "gap": positive(iu(entry.get("gap")?)),
                "via_gap": positive(iu(entry.get("via_gap")?)),
            }))
        })
        .collect();
    json!({ "track_widths": tracks, "via_dimensions": vias, "diff_pair_dimensions": pairs })
}

fn optional_length(value: Option<&Value>, what: &str) -> Result<Option<i64>, CommandError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_i64().map(Some).ok_or_else(|| CommandError::bad_argument(what, "a length is an integer in nanometres")),
    }
}

pub fn check_via(diameter: Option<i64>, drill: Option<i64>) -> Result<(), (bool, &'static str)> {
    if diameter.is_some_and(|d| d < GEOMETRY_MIN_SIZE) {
        return Err((false, "Via diameter is too small."));
    }
    if drill.is_some_and(|d| d < GEOMETRY_MIN_SIZE) {
        return Err((true, "Via drill is too small."));
    }
    match (diameter, drill) {
        (Some(_), None) => Err((true, "No via hole size defined.")),
        (None, Some(_)) => Err((false, "No via diameter defined.")),
        (Some(diameter), Some(drill)) if diameter <= drill => Err((true, "Via hole size must be smaller than via diameter.")),
        _ => Ok(()),
    }
}

const VIA_MM: [(&str, &str); 2] = [("diameter", "diameter_mm"), ("drill", "drill_mm")];
const PAIR_MM: [(&str, &str); 3] = [("width", "width_mm"), ("gap", "gap_mm"), ("via_gap", "via_gap_mm")];

fn size_entries(args: &Args, name: &str, fields: &[(&str, &str)]) -> Result<Vec<Value>, CommandError> {
    let Value::Array(entries) = args.json(name) else { return Err(CommandError::bad_argument(name, "the value is a list")) };
    let mut entries = entries.clone();
    if fields.is_empty() {
        return Ok(entries);
    }
    let known: Vec<&str> = fields.iter().map(|(field, _)| *field).collect();
    for (row, entry) in entries.iter_mut().enumerate() {
        let at = format!("{name}[{row}]");
        fold_millimetres(entry, fields, &at)?;
        refuse_unknown(entry, &known, &at)?;
    }
    Ok(entries)
}

fn predefined_sizes_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut tracks = Vec::new();
    for entry in size_entries(args, "track_widths", &[])? {
        tracks.push(optional_length(Some(&entry), "track_widths")?.unwrap_or(0));
    }
    let mut vias = Vec::new();
    for (row, entry) in size_entries(args, "via_dimensions", &VIA_MM)?.iter().enumerate() {
        let diameter = optional_length(entry.get("diameter"), "via_dimensions")?;
        let drill = optional_length(entry.get("drill"), "via_dimensions")?;
        check_via(diameter, drill).map_err(|(_, message)| CommandError::argument(&format!("via_dimensions[{row}]"), message.to_string()))?;
        vias.push((diameter.unwrap_or(0), drill.unwrap_or(0)));
    }
    let mut pairs = Vec::new();
    for (row, entry) in size_entries(args, "diff_pair_dimensions", &PAIR_MM)?.iter().enumerate() {
        let width = optional_length(entry.get("width"), "diff_pair_dimensions")?;
        let gap = optional_length(entry.get("gap"), "diff_pair_dimensions")?;
        let via_gap = optional_length(entry.get("via_gap"), "diff_pair_dimensions")?;
        if width.is_some() && gap.is_none() {
            return Err(CommandError::bad_argument(&format!("diff_pair_dimensions[{row}]"), "No differential pair gap defined."));
        }
        pairs.push((width.unwrap_or(0), gap.unwrap_or(0), via_gap.unwrap_or(0)));
    }
    let positive = |value: i64| (value > 0).then_some(value);
    let shown = json!({
        "track_widths": tracks,
        "via_dimensions": vias.iter().map(|&(diameter, drill)| json!({ "diameter": diameter, "drill": positive(drill) })).collect::<Vec<_>>(),
        "diff_pair_dimensions": pairs.iter().map(|&(width, gap, via_gap)| json!({ "width": width, "gap": positive(gap), "via_gap": positive(via_gap) })).collect::<Vec<_>>(),
    });
    if shown == read_sizes(commit.project_file()?) {
        return Ok(());
    }
    tracks.sort();
    vias.sort();
    pairs.sort();
    let tracks: Vec<Value> = std::iter::once(0).chain(tracks).map(mm).collect();
    let vias: Vec<Value> =
        std::iter::once((0, 0)).chain(vias).map(|(diameter, drill)| json!({ "diameter": mm(diameter), "drill": mm(drill) })).collect();
    let pairs: Vec<Value> = std::iter::once((0, 0, 0))
        .chain(pairs)
        .map(|(width, gap, via_gap)| json!({ "width": mm(width), "gap": mm(gap), "via_gap": mm(via_gap) }))
        .collect();
    commit.edit_project(|file| {
        file.set(&format!("{DESIGN_SETTINGS}.track_widths"), Value::Array(tracks));
        file.set(&format!("{DESIGN_SETTINGS}.via_dimensions"), Value::Array(vias));
        file.set(&format!("{DESIGN_SETTINGS}.diff_pair_dimensions"), Value::Array(pairs));
        Ok(())
    })
}

#[cfg(test)]
mod integrity_tests;
#[cfg(test)]
mod projection_tests;
#[cfg(test)]
mod teardrop_tests;
#[cfg(test)]
mod tests;
