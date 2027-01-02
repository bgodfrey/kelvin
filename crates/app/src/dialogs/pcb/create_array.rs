// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_create_array.cpp, as the board editor shows it: the pad numbering
// panels belong to the footprint editor.

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::properties::CoordType;
use serde_json::{Value, json};

use super::{ANGLE, LENGTH};
use crate::dialogs::{Button, Control, Dialog, Values, given, on, text};
use crate::shell::palette::form::Form;

const GRID: &str = "Grid Array Size";
const SPACING: &str = "Items Spacing";
const STAGGER: &str = "Stagger Settings";
const POSITION: &str = "Grid Position";
const CENTRE: &str = "Center position";
const DUPLICATION: &str = "Duplication Settings";
const CONFLICT: &str = "This can conflict with reference designators in the schematic that have not yet been synchronized with the board.";

static CONTROLS: [Control; 20] = [
    Control::new(ArgDef::new("kind", ArgKind::Text, "").values(&["grid", "circular"]).default("\"grid\""), "Array", "")
        .choices(&["Grid Array", "Circular Array"]),
    Control::new(ArgDef::new("nx", ArgKind::Integer, "").default("5"), "Horizontal count", GRID).help("Number of columns"),
    Control::new(ArgDef::new("ny", ArgKind::Integer, "").default("5"), "Vertical count", GRID).help("Number of rows"),
    Control::new(ArgDef::new("dx", ArgKind::Integer, LENGTH).default("2540000"), "Horizontal spacing", SPACING).help("Distance between columns").coord(CoordType::RelX),
    Control::new(ArgDef::new("dy", ArgKind::Integer, LENGTH).default("2540000"), "Vertical spacing", SPACING).help("Distance between rows").coord(CoordType::RelY),
    Control::new(ArgDef::new("offset_x", ArgKind::Integer, LENGTH).default("0"), "Horizontal offset", SPACING)
        .help("Offset added to the next row position.")
        .coord(CoordType::RelX),
    Control::new(ArgDef::new("offset_y", ArgKind::Integer, LENGTH).default("0"), "Vertical offset", SPACING)
        .help("Offset added to the next column position")
        .coord(CoordType::RelY),
    Control::new(ArgDef::new("stagger", ArgKind::Integer, "").default("1"), "Stagger", STAGGER).help("Value -1, 0 or 1 disables this option."),
    Control::new(ArgDef::new("stagger_along", ArgKind::Text, "").values(&["rows", "columns"]).default("\"rows\""), "Stagger along", STAGGER)
        .choices(&["Rows", "Columns"]),
    Control::new(ArgDef::new("position", ArgKind::Text, "").values(&["in_place", "centred"]).default("\"centred\""), "Position", POSITION)
        .choices(&["Source items remain in place", "Center on source items"]),
    Control::new(ArgDef::new("centre_x", ArgKind::Integer, LENGTH).default("0"), "Center pos X", CENTRE).coord(CoordType::AbsX),
    Control::new(ArgDef::new("centre_y", ArgKind::Integer, LENGTH).default("0"), "Center pos Y", CENTRE).coord(CoordType::AbsY),
    Control::new(ArgDef::new("full_circle", ArgKind::Bool, "").default("false"), "Full circle", DUPLICATION),
    Control::new(ArgDef::new("direction", ArgKind::Text, "").values(&["clockwise", "anticlockwise"]).default("\"clockwise\""), "Direction", DUPLICATION)
        .choices(&["Clockwise", "Anti-clockwise"]),
    Control::new(ArgDef::new("angle", ArgKind::Number, ANGLE).default("90"), "Angle between items", DUPLICATION).help(
        "Positive angles represent an anti-clockwise rotation. An angle of 0 will produce a full circle divided evenly into \"Count\" portions.",
    ),
    Control::new(ArgDef::new("count", ArgKind::Integer, "").default("4"), "Item count", DUPLICATION).help("How many items in the array."),
    Control::new(ArgDef::new("angle_offset", ArgKind::Number, ANGLE).default("0"), "First item angle", DUPLICATION)
        .help("Angle offset of the first item in the array"),
    Control::new(ArgDef::new("rotate_items", ArgKind::Bool, "").default("false"), "Rotate items", DUPLICATION)
        .help("Rotate the item as well as move it - multi-selections will be rotated together"),
    Control::new(ArgDef::new("source", ArgKind::Text, "").values(&["duplicate", "arrange"]).default("\"duplicate\""), "Items", "Item Source")
        .choices(&["Duplicate selection", "Arrange selection"])
        .help(CONFLICT),
    Control::new(ArgDef::new("references", ArgKind::Text, "").values(&["keep", "unique"]).default("\"unique\""), "References", "Footprint Annotation")
        .choices(&["Keep existing reference designators", "Assign unique reference designators"])
        .help(CONFLICT),
];

static BUTTONS: [Button; 2] = [
    Button { label: "Select Point…", press: |s| s.start_pick(false, "centre_x", "centre_y", None) },
    Button { label: "Select Item…", press: |s| s.start_pick(true, "centre_x", "centre_y", None) },
];

pub static CREATE_ARRAY: Dialog = Dialog {
    title: "Create Array",
    command: "board_item.create_array",
    controls: &CONTROLS,
    args,
    renamed: &[("stagger_rows", "stagger_along"), ("centred", "position"), ("centre", "centre_x"), ("clockwise", "direction"), ("arrange", "source"), ("reannotate", "references")],
    shown,
    apply: "Create array",
    buttons: &BUTTONS,
    selection: true,
    beside: true,
    ..Dialog::PLAIN
};

fn circular(values: &Values) -> bool {
    text(values, "kind") == "circular"
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "nx" | "ny" | "dx" | "dy" | "offset_x" | "offset_y" | "stagger" | "stagger_along" | "position" => !circular(values),
        "angle" => circular(values) && values.get("full_circle") != Some(&Value::Bool(true)),
        "centre_x" | "centre_y" | "full_circle" | "direction" | "count" | "angle_offset" | "rotate_items" => circular(values),
        _ => true,
    }
}

pub(crate) fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("ids".into(), json!(form.ids));
    args.insert("kind".into(), json!(text(values, "kind")));
    if circular(values) {
        let centre = [values.get("centre_x"), values.get("centre_y")].map(|v| v.cloned().unwrap_or(json!(0)));
        args.insert("centre".into(), json!(centre));
        args.extend(given(values, ["count", "angle_offset", "rotate_items"]));
        let full = on(values, "full_circle");
        args.insert("angle".into(), if full { json!(0) } else { values.get("angle").cloned().unwrap_or(json!(90)) });
        args.insert("clockwise".into(), json!(text(values, "direction") == "clockwise"));
    } else {
        args.extend(given(values, ["nx", "ny", "dx", "dy", "offset_x", "offset_y", "stagger"]));
        args.insert("stagger_rows".into(), json!(text(values, "stagger_along") == "rows"));
        args.insert("centred".into(), json!(text(values, "position") == "centred"));
    }
    args.insert("arrange".into(), json!(text(values, "source") == "arrange"));
    args.insert("reannotate".into(), json!(text(values, "references") == "unique"));
    args
}
