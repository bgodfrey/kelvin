// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_drawing_tools.cpp (TwoClickPlace for pins and texts, doDrawShape,
// RepeatDrawItem), eeschema/tools/symbol_editor_pin_tool.cpp (CreatePin, PlacePin, EditPinProperties, RepeatPin) and
// DIALOG_PIN_PROPERTIES::TransferDataFromWindow (eeschema/dialogs/dialog_pin_properties.cpp).

use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{EdaText, Stroke};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, Pin, PinAlt, PinOrientation, PinShape, PinType};
use crate::sch::shape::ShapeKind;
use crate::sch::symbol_editor::pins;
use crate::sch::text::{Text, TextBox, TextBoxLayer};
use crate::sch::{pin_shape_token, pin_type_token};

use super::super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::sch_create::{point_iu, to_iu};
use super::super::sch_draw::{fill_type, format_text, line_style, line_width, shape_through, text_size};
use super::super::CommandError;
use super::{Edit, LIBRARY, SYMBOL, item_index};

const PIN_TYPE_NAMES: &[&str] = &[
    "input", "output", "bidirectional", "tri_state", "passive", "free", "unspecified", "power_in", "power_out", "open_collector",
    "open_emitter", "no_connect",
];
const PIN_SHAPE_NAMES: &[&str] =
    &["line", "inverted", "clock", "inverted_clock", "input_low", "clock_low", "output_low", "edge_clock_high", "non_logic"];
const ORIENTATIONS: &[&str] = &["right", "left", "up", "down"];

pub(super) fn pin_type_name(kind: PinType) -> &'static str {
    pin_type_token(kind)
}

pub(super) fn pin_shape_name(shape: PinShape) -> &'static str {
    pin_shape_token(shape)
}

pub fn orientation_name(orientation: PinOrientation) -> &'static str {
    match orientation {
        PinOrientation::Right => "right",
        PinOrientation::Left => "left",
        PinOrientation::Up => "up",
        PinOrientation::Down => "down",
    }
}

pub(super) fn pin_type(name: &str) -> PinType {
    PinType::ALL.into_iter().find(|&kind| pin_type_token(kind) == name).unwrap_or(PinType::Unspecified)
}

pub(super) fn pin_shape(name: &str) -> PinShape {
    PinShape::ALL.into_iter().find(|&shape| pin_shape_token(shape) == name).unwrap_or(PinShape::Line)
}

pub(super) fn orientation(name: &str) -> PinOrientation {
    match name {
        "left" => PinOrientation::Left,
        "up" => PinOrientation::Up,
        "down" => PinOrientation::Down,
        _ => PinOrientation::Right,
    }
}

const SYNCHRONIZED: ArgDef = ArgDef::new(
    "synchronized",
    ArgKind::Bool,
    "Synchronized pins mode; without it, on for a symbol with more than one interchangeable unit.",
);

pub(in crate::core) const LIB_PIN_ADD: CommandDef = CommandDef {
    name: "lib_pin.add",
    effects: &[],
    title: "Add pin",
    description: "Adds a pin to a library symbol with the values of the pin dialog, as Draw Pins places one. With \
                  synchronized pins, a pin of one unit gets a copy in every other unit, numbered <number>-U<letter>. \
                  A pin on a place that another pin holds is placed anyway, as the dialog's Place Pin Anyway does.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("at", ArgKind::Point, "Connection point [x, y] in nanometres, multiples of 100, of a pin 100 mils long; with another length the body end stays put and this point moves.").required(),
        ArgDef::new("number", ArgKind::Text, "The pin number; a space becomes an underscore.").default("\"\""),
        ArgDef::new("name", ArgKind::Text, "The pin name; a space becomes an underscore, ~ hides it.").default("\"\""),
        ArgDef::new("type", ArgKind::Text, "The electrical type.").values(PIN_TYPE_NAMES).default("\"input\""),
        ArgDef::new("shape", ArgKind::Text, "The graphic style.").values(PIN_SHAPE_NAMES).default("\"line\""),
        ArgDef::new("orientation", ArgKind::Text, "The direction from the connection point to the body.").values(ORIENTATIONS).default("\"right\""),
        ArgDef::new("length", ArgKind::Integer, "Pin length in nanometres, a multiple of 100.").default("2540000"),
        ArgDef::new("name_size", ArgKind::Integer, "The name text size in nanometres.").default("1270000"),
        ArgDef::new("number_size", ArgKind::Integer, "The number text size in nanometres.").default("1270000"),
        ArgDef::new("unit", ArgKind::Integer, "The unit, from 1; 0 is common to all units.").default("1"),
        ArgDef::new("body_style", ArgKind::Integer, "The body style, from 1; 0 is common to all body styles.").default("1"),
        ArgDef::new("visible", ArgKind::Bool, "Shows the pin.").default("true"),
        ArgDef::new("alternates", ArgKind::Json, "Array of alternate pin functions, e.g. [{\"name\":\"SDA\",\"type\":\"bidirectional\",\"shape\":\"line\"}]; name is required, type defaults to unspecified and shape to line, and unknown words fall back to those.").default("[]"),
        SYNCHRONIZED,
        ArgDef::new("id", ArgKind::Id, "The identifier of the new pin; without it, a new one."),
    ],
    kicad_actions: &["eeschema.SymbolDrawing.placeSymbolPin"],
    run: lib_pin_add,
};

pub(in crate::core) const LIB_PIN_SET: CommandDef = CommandDef {
    name: "lib_pin.set",
    effects: &[],
    title: "Edit pin",
    description: "Changes a pin with the values of the pin properties dialog; an argument left out keeps its value. A \
                  new length keeps the end at the body where it is. With synchronized pins, one matching pin of each \
                  other unit (same place, orientation, type, visibility, and name before the edit) takes the edit, and a \
                  matching pin that the edited pin now covers goes.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("id", ArgKind::Id, "Pin id, as lib_symbol.pin_table lists it.").required(),
        ArgDef::new("at", ArgKind::Point, "Connection point [x, y] in nanometres, multiples of 100, before a new length moves it. Omitted: unchanged."),
        ArgDef::new("number", ArgKind::Text, "Pin number; a space becomes an underscore. Omitted: unchanged."),
        ArgDef::new("name", ArgKind::Text, "Pin name; a space becomes an underscore, ~ hides it. Omitted: unchanged."),
        ArgDef::new("type", ArgKind::Text, "Electrical type. Omitted: unchanged.").values(PIN_TYPE_NAMES),
        ArgDef::new("shape", ArgKind::Text, "Graphic style. Omitted: unchanged.").values(PIN_SHAPE_NAMES),
        ArgDef::new("orientation", ArgKind::Text, "Direction from the connection point to the body. Omitted: unchanged.").values(ORIENTATIONS),
        ArgDef::new("length", ArgKind::Integer, "Pin length in nanometres, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("name_size", ArgKind::Integer, "Name text size in nanometres, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("number_size", ArgKind::Integer, "Number text size in nanometres, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("unit", ArgKind::Integer, "Unit, from 1; 0 is common to all units. Omitted: unchanged."),
        ArgDef::new("body_style", ArgKind::Integer, "Body style, from 1; 0 is common to all body styles. Omitted: unchanged."),
        ArgDef::new("visible", ArgKind::Bool, "Show the pin. Omitted: unchanged."),
        ArgDef::new("alternates", ArgKind::Json, "Array of alternate pin functions that replaces the list, e.g. [{\"name\":\"SDA\",\"type\":\"bidirectional\",\"shape\":\"line\"}]; name is required, type defaults to unspecified and shape to line, and unknown words fall back to those. Omitted: unchanged."),
        SYNCHRONIZED,
    ],
    kicad_actions: &["eeschema.InteractiveEdit.properties"],
    run: lib_pin_set,
};

pub(in crate::core) const LIB_PIN_REPEAT: CommandDef = CommandDef {
    name: "lib_pin.repeat",
    effects: &[],
    title: "Repeat pin",
    description: "Adds a copy of a pin one pin step (100 mils by default) further along its side, with its name and \
                  number incremented by one (or by the label increment), as Repeat Last Item does after a pin.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("id", ArgKind::Id, "The pin to repeat.").required(),
        ArgDef::new("copy_id", ArgKind::Id, "The identifier of the new pin; left out, a new one is made."),
        ArgDef::new("step", ArgKind::Integer, "The pitch of the repeated pins in nanometres, a multiple of 100.").default("2540000"),
        ArgDef::new("increment", ArgKind::Integer, "The step of the last number of the name and of the number.").default("1"),
        SYNCHRONIZED,
    ],
    kicad_actions: &["eeschema.InteractiveEdit.repeatDrawItem"],
    run: lib_pin_repeat,
};

const UNIT_ALL: ArgDef = ArgDef::new("unit", ArgKind::Integer, "The unit, from 1; 0 is common to all units.").default("0");
const BODY_STYLE: ArgDef = ArgDef::new("body_style", ArgKind::Integer, "The body style, from 1; 0 is common to all.").default("1");
const STROKE_WIDTH: ArgDef = ArgDef::new("stroke_width", ArgKind::Integer, "The line width in nanometres; 0 takes the schematic's default.").default("0");
const LINE_STYLE: ArgDef = ArgDef::new("line_style", ArgKind::Text, "The line style.")
    .values(&["default", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"])
    .default("\"default\"");
const FILL: ArgDef = ArgDef::new("fill", ArgKind::Text, "The fill: none, the line colour, or the body background colour.")
    .values(&["none", "outline", "background"])
    .default("\"none\"");

pub(in crate::core) const LIB_SHAPE_ADD: CommandDef = CommandDef {
    name: "lib_shape.add",
    effects: &[],
    title: "Draw symbol shape",
    description: "Draws a rectangle, circle, arc, Bézier curve, or polyline in a library symbol, as the symbol \
                  editor's drawing tools end. A rectangle and a circle take two points (corner and corner, centre and a \
                  point on the circle), an arc three (start, a point on the arc, end), a Bézier four (start, first \
                  control, second control, end), and a polyline two or more.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("kind", ArgKind::Text, "The shape.").values(&["rectangle", "circle", "arc", "bezier", "polyline"]).required(),
        ArgDef::new("points", ArgKind::Points, "The points in nanometres, multiples of 100.").required(),
        STROKE_WIDTH,
        LINE_STYLE,
        FILL,
        UNIT_ALL,
        BODY_STYLE,
        ArgDef::new("id", ArgKind::Id, "The identifier of the new shape; without it, a new one."),
    ],
    kicad_actions: &[
        "eeschema.InteractiveDrawing.drawRectangle",
        "eeschema.InteractiveDrawing.drawCircle",
        "eeschema.InteractiveDrawing.drawArc",
        "eeschema.InteractiveDrawing.drawBezier",
        "eeschema.SymbolDrawing.drawSymbolLines",
        "eeschema.SymbolDrawing.drawSymbolPolygon",
    ],
    run: lib_shape_add,
};

pub(in crate::core) const LIB_SHAPE_SET: CommandDef = CommandDef {
    name: "lib_shape.set",
    effects: &[],
    title: "Edit symbol shape",
    description: "Changes a rectangle, circle, arc, Bézier curve, or polyline of a library symbol with the values of the Shape Properties dialog of the symbol editor: the line width, style and colour, the fill and its colour, private, and the unit and body style that hold the shape (0 is common to all). An argument left out keeps its value.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("id", ArgKind::Id, "Shape id, as lib_symbol.items lists it.").required(),
        ArgDef::new("stroke_width", ArgKind::Integer, "Line width in nanometres, a non-negative multiple of 100; 0 takes the schematic default. Omitted: unchanged."),
        ArgDef::new("line_style", ArgKind::Text, "Line style. Omitted: unchanged.").values(&["default", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"]),
        ArgDef::new("line_color", ArgKind::Text, "Line color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("fill", ArgKind::Text, "Fill: none, the line color, the body background color, or a color. Omitted: unchanged.").values(&["none", "outline", "background", "color"]),
        ArgDef::new("fill_color", ArgKind::Text, "Fill color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("private", ArgKind::Bool, "Draw the shape in the symbol editor only. Omitted: unchanged."),
        ArgDef::new("unit", ArgKind::Integer, "Unit, from 1; 0 is common to all units. Omitted: unchanged."),
        ArgDef::new("body_style", ArgKind::Integer, "Body style, from 1; 0 is common to all body styles. Omitted: unchanged."),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.properties"],
    run: lib_shape_set,
};

const TEXT_ARGS_SIZE: ArgDef = ArgDef::new("size", ArgKind::Integer, "The text height and width in nanometres, from 0.01 mm to 1000 mm.").default("1270000");

pub(in crate::core) const LIB_TEXT_ADD: CommandDef = CommandDef {
    name: "lib_text.add",
    effects: &[],
    title: "Draw symbol text",
    description: "Adds a graphic text to a library symbol, as Draw Text does with the text dialog's values. A text \
                  without a printable character is refused.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("text", ArgKind::Text, "The text.").required(),
        ArgDef::new("at", ArgKind::Point, "The anchor in nanometres.").required(),
        TEXT_ARGS_SIZE,
        ArgDef::new("h_justify", ArgKind::Text, "The horizontal justification.").values(&["left", "center", "right"]).default("\"left\""),
        ArgDef::new("v_justify", ArgKind::Text, "The vertical justification.").values(&["top", "center", "bottom"]).default("\"center\""),
        ArgDef::new("vertical", ArgKind::Bool, "Turns the text by 90 degrees counterclockwise.").default("false"),
        ArgDef::new("bold", ArgKind::Bool, "Bold text.").default("false"),
        ArgDef::new("italic", ArgKind::Bool, "Italic text.").default("false"),
        UNIT_ALL,
        BODY_STYLE,
        ArgDef::new("id", ArgKind::Id, "The identifier of the new text; without it, a new one."),
    ],
    kicad_actions: &["eeschema.SymbolDrawing.placeSymbolText"],
    run: lib_text_add,
};

pub(in crate::core) const LIB_TEXT_BOX_ADD: CommandDef = CommandDef {
    name: "lib_text_box.add",
    effects: &[],
    title: "Draw symbol text box",
    description: "Adds a text box to a library symbol between two corners, as Draw Text Boxes does with the text \
                  dialog's values.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("text", ArgKind::Text, "The text; a line break starts a new line.").required(),
        ArgDef::new("start", ArgKind::Point, "The first corner in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The opposite corner in nanometres.").required(),
        TEXT_ARGS_SIZE,
        ArgDef::new("h_justify", ArgKind::Text, "The horizontal justification.").values(&["left", "center", "right"]).default("\"left\""),
        ArgDef::new("v_justify", ArgKind::Text, "The vertical justification.").values(&["top", "center", "bottom"]).default("\"top\""),
        ArgDef::new("vertical", ArgKind::Bool, "Turns the text by 90 degrees counterclockwise.").default("false"),
        ArgDef::new("bold", ArgKind::Bool, "Bold text.").default("false"),
        ArgDef::new("italic", ArgKind::Bool, "Italic text.").default("false"),
        STROKE_WIDTH,
        LINE_STYLE,
        FILL,
        UNIT_ALL,
        BODY_STYLE,
        ArgDef::new("id", ArgKind::Id, "UUID of the added item. Omitted: a random one."),
    ],
    kicad_actions: &["eeschema.SymbolDrawing.drawSymbolTextBox"],
    run: lib_text_box_add,
};

fn new_id(args: &Args) -> Kiid {
    args.opt_id("id").unwrap_or_else(Kiid::random)
}

fn unit_arg(args: &Args, name: &str, count: i32) -> Result<i32, CommandError> {
    match i32::try_from(args.int(name)) {
        Ok(value) if (0..=count).contains(&value) => Ok(value),
        _ => Err(CommandError::argument(name, format!("{} is outside 0 to {count}", args.int(name)))),
    }
}

fn size_arg(args: &Args, name: &str) -> Result<i32, CommandError> {
    match args.int(name) {
        value if value <= 0 => Err(CommandError::argument(name, "the size is not positive".to_string())),
        value => to_iu(name, value),
    }
}

fn alternates(args: &Args) -> Result<Option<BTreeMap<String, PinAlt>>, CommandError> {
    let Some(value) = args.opt_json("alternates") else { return Ok(None) };
    let list = value.as_array().ok_or_else(|| CommandError::argument("alternates", "a list of {name, type, shape}".to_string()))?;
    let mut map = BTreeMap::new();
    for entry in list {
        let name = entry.get("name").and_then(|name| name.as_str()).unwrap_or_default();
        if name.is_empty() {
            return Err(CommandError::Refused("Alternate pin definitions must have a name.".to_string()));
        }
        let kind = pin_type(entry.get("type").and_then(|kind| kind.as_str()).unwrap_or("unspecified"));
        let shape = pin_shape(entry.get("shape").and_then(|shape| shape.as_str()).unwrap_or("line"));
        map.insert(name.to_string(), PinAlt { name: name.to_string(), kind, shape });
    }
    Ok(Some(map))
}

fn transfer_pin(args: &Args, pin: &mut Pin, unit_count: i32, body_style_count: i32) -> Result<(), CommandError> {
    set_if_given(&mut pin.alternates, alternates(args)?);
    if let Some(name) = args.opt_text("name") {
        pin.set_name(name);
    }
    if let Some(number) = args.opt_text("number") {
        pin.set_number(number);
    }
    if args.opt_int("name_size").is_some() {
        pin.name_text_size = size_arg(args, "name_size")?;
    }
    if args.opt_int("number_size").is_some() {
        pin.number_text_size = size_arg(args, "number_size")?;
    }
    if let Some(name) = args.opt_text("orientation") {
        pin.orientation = orientation(name);
    }
    if let Some(at) = args.opt_point("at") {
        pin.position = point_iu("at", at)?;
    }
    if args.opt_int("length").is_some() {
        let length = to_iu("length", args.int("length"))?;
        pins::change_length(pin, length);
    }
    if let Some(name) = args.opt_text("type") {
        pin.kind = pin_type(name);
    }
    if let Some(name) = args.opt_text("shape") {
        pin.shape = pin_shape(name);
    }
    if args.opt_int("body_style").is_some() {
        pin.body_style = unit_arg(args, "body_style", body_style_count)?;
    }
    if args.opt_int("unit").is_some() {
        pin.unit = unit_arg(args, "unit", unit_count)?;
    }
    set_if_given(&mut pin.visible, args.opt_bool("visible"));
    Ok(())
}

fn store_new_pin(commit: &mut Commit, mut edit: Edit, pin: Pin, synchronized: bool) {
    if synchronized {
        let images = pins::image_pins(&edit.symbol, &pin);
        edit.symbol.items.extend(images.into_iter().map(LibItem::Pin));
    }
    edit.symbol.items.push(LibItem::Pin(pin));
    edit.store(commit);
}

fn lib_pin_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let edit = Edit::open_drawing(commit, args)?;
    let synchronized = args.opt_bool("synchronized").unwrap_or_else(|| pins::synchronized_by_default(&edit.symbol));
    let mut pin = Pin::new();
    pin.uuid = new_id(args);
    pin.length = mils_to_iu(100.0);
    pin.kind = PinType::Input;
    transfer_pin(args, &mut pin, edit.symbol.unit_count, edit.symbol.body_style_count())?;
    if edit.symbol.items.iter().any(|item| item.uuid() == pin.uuid) {
        return Err(CommandError::DuplicateItem(pin.uuid));
    }
    store_new_pin(commit, edit, pin, synchronized);
    Ok(())
}

fn lib_pin_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let id = args.id("id");
    let index = item_index(&edit.symbol, id, "id")?;
    let LibItem::Pin(original) = edit.symbol.items[index].clone() else {
        return Err(CommandError::argument("id", format!("{id} is not a pin")));
    };
    let synchronized = args.opt_bool("synchronized").unwrap_or_else(|| pins::synchronized_by_default(&edit.symbol));
    let (unit_count, body_style_count) = (edit.symbol.unit_count, edit.symbol.body_style_count());
    if let LibItem::Pin(pin) = &mut edit.symbol.items[index] {
        transfer_pin(args, pin, unit_count, body_style_count)?;
    }
    if synchronized {
        pins::synchronize_other_units(&mut edit.symbol, id, &original);
    }
    edit.store(commit);
    Ok(())
}

fn lib_pin_repeat(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let edit = Edit::open_drawing(commit, args)?;
    let id = args.id("id");
    let index = item_index(&edit.symbol, id, "id")?;
    let LibItem::Pin(source) = &edit.symbol.items[index] else {
        return Err(CommandError::argument("id", format!("{id} is not a pin")));
    };
    let synchronized = args.opt_bool("synchronized").unwrap_or_else(|| pins::synchronized_by_default(&edit.symbol));
    let mut pin = source.clone();
    pin.uuid = args.opt_id("copy_id").unwrap_or_else(Kiid::random);
    let step = to_iu("step", args.int("step"))?;
    let increment = args.int("increment");
    pin.position += match pin.orientation {
        PinOrientation::Right | PinOrientation::Left => V2::new(0, step),
        PinOrientation::Up | PinOrientation::Down => V2::new(step, 0),
    };
    if let Some(name) = super::super::sch_repeat::increment_string(&pin.name, increment) {
        pin.set_name(&name);
    }
    if let Some(number) = super::super::sch_repeat::increment_string(&pin.number, increment) {
        pin.set_number(&number);
    }
    store_new_pin(commit, edit, pin, synchronized);
    Ok(())
}

fn stroke(args: &Args) -> Result<Stroke, CommandError> {
    Ok(Stroke::new(line_width(args, "stroke_width")?, line_style(args.text("line_style"))))
}

pub(super) fn placement(args: &Args, unit_count: i32, body_style_count: i32) -> Result<(i32, i32), CommandError> {
    Ok((unit_arg(args, "unit", unit_count)?, unit_arg(args, "body_style", body_style_count)?))
}

fn lib_shape_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let points: Vec<V2> = args.points("points").iter().map(|&point| point_iu("points", point)).collect::<Result<_, _>>()?;
    let kind_name = args.text("kind");
    let (kind, count) = match kind_name {
        "circle" => (ShapeKind::Circle, Some(2)),
        "arc" => (ShapeKind::Arc, Some(3)),
        "bezier" => (ShapeKind::Bezier, Some(4)),
        "polyline" => (ShapeKind::Poly, None),
        _ => (ShapeKind::Rectangle, Some(2)),
    };
    if count.is_some_and(|count| points.len() != count) {
        return Err(CommandError::argument("points", format!("a {kind_name} takes {} points, not {}", count.unwrap_or(0), points.len())));
    }
    let mut shape = shape_through(kind, new_id(args), points)?;
    shape.stroke = stroke(args)?;
    shape.fill.kind = fill_type(args.text("fill"));
    (shape.unit, shape.body_style) = placement(args, edit.symbol.unit_count, edit.symbol.body_style_count())?;
    edit.symbol.items.push(LibItem::Shape(shape));
    edit.store(commit);
    Ok(())
}

fn lib_shape_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let id = args.id("id");
    let index = item_index(&edit.symbol, id, "id")?;
    let (unit_count, body_style_count) = (edit.symbol.unit_count, edit.symbol.body_style_count());
    let LibItem::Shape(shape) = &mut edit.symbol.items[index] else {
        return Err(CommandError::argument("id", format!("{id} is not a shape")));
    };
    if args.opt_int("stroke_width").is_some() {
        shape.stroke.width = line_width(args, "stroke_width")?;
    }
    if let Some(style) = args.opt_text("line_style") {
        shape.stroke.style = line_style(style);
    }
    set_if_given(&mut shape.stroke.color, crate::core::sch_global_edit::parse_color(args, "line_color")?);
    if let Some(kind) = args.opt_text("fill") {
        shape.fill.kind = fill_type(kind);
    }
    set_if_given(&mut shape.fill.color, crate::core::sch_global_edit::parse_color(args, "fill_color")?);
    set_if_given(&mut shape.private, args.opt_bool("private"));
    for (name, count, slot) in [("unit", unit_count, &mut shape.unit), ("body_style", body_style_count, &mut shape.body_style)] {
        if let Some(value) = args.opt_int(name) {
            match i32::try_from(value) {
                Ok(value) if (0..=count).contains(&value) => *slot = value,
                _ => return Err(CommandError::argument(name, format!("{value} is outside 0 to {count}"))),
            }
        }
    }
    edit.store(commit);
    Ok(())
}

fn transfer_text(args: &Args, text: &mut EdaText) -> Result<(), CommandError> {
    let size = text_size(args.int("size"))?;
    text.text = args.text("text").to_string();
    format_text(args, text, size);
    Ok(())
}

fn no_printable_chars(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c.is_control())
}

fn lib_text_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    if no_printable_chars(args.text("text")) {
        return Err(CommandError::argument("text", "the text has no printable character".to_string()));
    }
    let mut text = Text::new(new_id(args));
    text.text.pos = point_iu("at", args.point("at"))?;
    transfer_text(args, &mut text.text)?;
    (text.unit, text.body_style) = placement(args, edit.symbol.unit_count, edit.symbol.body_style_count())?;
    edit.symbol.items.push(LibItem::Text(text));
    edit.store(commit);
    Ok(())
}

fn lib_text_box_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let mut text_box = TextBox::new(TextBoxLayer::Device, new_id(args));
    text_box.start = point_iu("start", args.point("start"))?;
    text_box.end = point_iu("end", args.point("end"))?;
    transfer_text(args, &mut text_box.text)?;
    text_box.stroke = stroke(args)?;
    text_box.fill.kind = fill_type(args.text("fill"));
    (text_box.unit, text_box.body_style) = placement(args, edit.symbol.unit_count, edit.symbol.body_style_count())?;
    edit.symbol.items.push(LibItem::TextBox(text_box));
    edit.store(commit);
    Ok(())
}
