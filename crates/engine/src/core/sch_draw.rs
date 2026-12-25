// Port of KiCad 10.0.8 eeschema/tools/sch_drawing_tools.cpp (SingleClickPlace for a wire-to-bus entry, createNewText,
// DrawShape for a text box, rectangle, circle, arc, or Bezier curve) with DIALOG_TEXT_PROPERTIES::TransferDataFromWindow
// and TransferDataToWindow for a text and a text box (eeschema/dialogs/dialog_text_properties.cpp),
// SCH_TEXTBOX::GetMinSize and GetShownText (eeschema/sch_textbox.cpp), the drawing steps of EDA_SHAPE
// (common/eda_shape.cpp: beginEdit, calcEdit, continueEdit, SetArcGeometry), EDA_TEXT::SetBold (common/eda_text.cpp),
// and SCH_BUS_ENTRY_BASE::HitTest (eeschema/sch_bus_entry.cpp).

use crate::font::get_font;
use crate::font::text::pen_size_for_bold;
use crate::geom::V2;
use crate::geom::trigo::test_segment_hit;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{bus_entry_bbox, text_box as text_box_extent, text_pen_width};
use crate::sch::common::{EdaText, FillType, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::format::mils_to_iu;
use crate::sch::items::BusEntry;
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::{Text, TextBox, TextBoxLayer};

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args, schematic_document_for_commit};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_create::{DOCUMENT, NEW_ID, new_id, point_iu, to_iu};
use super::sch_edit::Work;
use super::sch_properties::convert_refs_to_kiids;

pub(super) const BUS_ENTRY_ADD: CommandDef = CommandDef {
    name: "bus_entry.add",
    effects: &[],
    title: "Add wire to bus entry",
    description: "Adds a wire-to-bus entry: a 100 mil diagonal from the point to the given side, as KiCad's entry tool \
                  places one after its rotations. Refused when an entry already passes through the point.",
    args: &[
        DOCUMENT,
        ArgDef::new("at", ArgKind::Point, "One end of the entry, in nanometres.").required(),
        ArgDef::new("direction", ArgKind::Text, "The direction from `at` to the other end.")
            .values(&["down_right", "up_right", "down_left", "up_left"])
            .default("\"down_right\""),
        NEW_ID,
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeBusWireEntry"],
    run: bus_entry_add,
};

pub(super) const TEXT_ADD: CommandDef = CommandDef {
    name: "text.add",
    effects: &[],
    title: "Add text",
    description: "Adds a graphic text, which no net reads, as KiCad's text tool and its dialog do: centred on the \
                  point unless justified otherwise, in the project's default text size unless a size is given. \
                  ${REF:FIELD} references become references by symbol identifier.",
    args: &[
        DOCUMENT,
        ArgDef::new("text", ArgKind::Text, "The text; a line break starts a new line.").required(),
        ArgDef::new("at", ArgKind::Point, "The anchor in nanometres.").required(),
        ArgDef::new("size", ArgKind::Integer, "Text height and width in nanometres, a multiple of 100, from 0.01 mm to 1000 mm. Omitted: the project's default text size (50 mils unless the project sets another)."),
        ArgDef::new("h_justify", ArgKind::Text, "The horizontal justification.").values(&["left", "center", "right"]).default("\"center\""),
        ArgDef::new("v_justify", ArgKind::Text, "The vertical justification.").values(&["top", "center", "bottom"]).default("\"center\""),
        ArgDef::new("vertical", ArgKind::Bool, "Turns the text by 90 degrees counterclockwise.").default("false"),
        ArgDef::new("bold", ArgKind::Bool, "Bold text.").default("false"),
        ArgDef::new("italic", ArgKind::Bool, "Italic text.").default("false"),
        NEW_ID,
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeSchematicText"],
    run: text_add,
};

pub(super) const TEXT_BOX_ADD: CommandDef = CommandDef {
    name: "text_box.add",
    effects: &[],
    title: "Add text box",
    description: "Adds a text box, which no net reads, as KiCad's text box tool and its dialog do: the text wraps to \
                  the width of the box, a box lower than its text grows to fit it, and the border is a solid line of \
                  the project's default width unless a style or width is given.",
    args: &[
        DOCUMENT,
        ArgDef::new("text", ArgKind::Text, "The text; a line break starts a new line.").required(),
        ArgDef::new("start", ArgKind::Point, "The first corner in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The opposite corner in nanometres.").required(),
        ArgDef::new("size", ArgKind::Integer, "Text height and width in nanometres, a multiple of 100, from 0.01 mm to 1000 mm. Omitted: the project's default text size (50 mils unless the project sets another)."),
        ArgDef::new("h_justify", ArgKind::Text, "The horizontal justification.").values(&["left", "center", "right"]).default("\"left\""),
        ArgDef::new("v_justify", ArgKind::Text, "The vertical justification.").values(&["top", "center", "bottom"]).default("\"top\""),
        ArgDef::new("vertical", ArgKind::Bool, "Turns the text by 90 degrees counterclockwise.").default("false"),
        ArgDef::new("bold", ArgKind::Bool, "Bold text.").default("false"),
        ArgDef::new("italic", ArgKind::Bool, "Italic text.").default("false"),
        ArgDef::new("border", ArgKind::Bool, "Draws the border.").default("true"),
        ArgDef::new("border_width", ArgKind::Integer, "The border width in nanometres; 0 is the project's default line width.")
            .default("0"),
        ArgDef::new("line_style", ArgKind::Text, "The border style.")
            .values(&["solid", "dash", "dot", "dash_dot", "dash_dot_dot"])
            .default("\"solid\""),
        ArgDef::new("filled", ArgKind::Bool, "Fills the box.").default("false"),
        NEW_ID,
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.drawTextBox"],
    run: text_box_add,
};

pub(super) const SHAPE_ADD: CommandDef = CommandDef {
    name: "shape.add",
    effects: &[],
    title: "Add graphic shape",
    description: "Draws a rectangle (two corners), a circle (the centre, then a point on the circle), an arc (start, \
                  a point on the arc, end), or a Bezier curve (start, first control point, second control point, end), \
                  as KiCad's shape tools draw them, with the stroke and fill given.",
    args: &[
        DOCUMENT,
        ArgDef::new("kind", ArgKind::Text, "The shape.").values(&["rectangle", "circle", "arc", "bezier"]).required(),
        ArgDef::new("points", ArgKind::Points, "The points in nanometres, multiples of 100, as the kind takes them.").required(),
        ArgDef::new("stroke_width", ArgKind::Integer, "The line width in nanometres; 0 is the project's default line width.")
            .default("0"),
        ArgDef::new("line_style", ArgKind::Text, "The line style.")
            .values(&["default", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"])
            .default("\"default\""),
        ArgDef::new("fill", ArgKind::Text, "The fill: none, the line colour, or the background colour.")
            .values(&["none", "outline", "background"])
            .default("\"none\""),
        NEW_ID,
    ],
    kicad_actions: &[
        "eeschema.InteractiveDrawing.drawRectangle",
        "eeschema.InteractiveDrawing.drawCircle",
        "eeschema.InteractiveDrawing.drawArc",
        "eeschema.InteractiveDrawing.drawBezier",
    ],
    run: shape_add,
};

fn bus_entry_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let design = commit.design();
    let position = point_iu("at", args.point("at"))?;
    let covered = design.screen(doc).items.iter().any(|item| match item {
        SchItem::BusEntry(entry) => {
            let pen = if entry.stroke.width > 0 { entry.stroke.width } else { design.drawing.wire_width };
            bus_entry_bbox(entry, &design.drawing).contains(position)
                && test_segment_hit(position, entry.position, entry.position + entry.size, pen / 2 + 4)
        }
        _ => false,
    });
    if covered {
        return Err(CommandError::Refused("a bus entry already passes through the point".to_string()));
    }
    let reach = mils_to_iu(100.0);
    let (x, y) = match args.text("direction") {
        "up_right" => (1, -1),
        "down_left" => (-1, 1),
        "up_left" => (-1, -1),
        _ => (1, 1),
    };
    let mut entry = BusEntry::new();
    entry.position = position;
    entry.size = V2::new(x * reach, y * reach);
    entry.uuid = new_id(args);
    commit.add(doc, Item::Sch(SchItem::BusEntry(entry)))
}

fn transfer_text(design: &Design, args: &Args, item: &mut EdaText) -> Result<(), CommandError> {
    let size = args.opt_int("size").map(text_size).transpose()?.unwrap_or(design.drawing.default_text_size);
    item.text = convert_refs_to_kiids(design, args.text("text"));
    format_text(args, item, size);
    Ok(())
}

pub(super) fn text_size(nm: i64) -> Result<i32, CommandError> {
    if !(10_000..=1_000_000_000).contains(&nm) {
        return Err(CommandError::argument("size", format!("{nm} nm is outside 0.01 mm to 1000 mm")));
    }
    to_iu("size", nm)
}

pub(super) fn format_text(args: &Args, item: &mut EdaText, size: i32) {
    item.size = V2::new(size, size);
    if args.bool("bold") {
        item.thickness = pen_size_for_bold(size);
        item.bold = true;
    }
    item.italic = args.bool("italic");
    item.h_align = h_align(args.text("h_justify"));
    item.v_align = v_align(args.text("v_justify"));
    item.angle = if args.bool("vertical") { 90.0 } else { 0.0 };
}

pub(super) fn h_align(name: &str) -> HAlign {
    match name {
        "left" => HAlign::Left,
        "right" => HAlign::Right,
        _ => HAlign::Center,
    }
}

pub(super) fn v_align(name: &str) -> VAlign {
    match name {
        "top" => VAlign::Top,
        "bottom" => VAlign::Bottom,
        _ => VAlign::Center,
    }
}

pub(crate) fn line_style(name: &str) -> LineStyle {
    LineStyle::from_token(name).unwrap_or(LineStyle::Default)
}

pub(super) fn line_width(args: &Args, name: &str) -> Result<i32, CommandError> {
    match args.int(name) {
        width if width < 0 => Err(CommandError::argument(name, "the width is negative".to_string())),
        width => to_iu(name, width),
    }
}

fn text_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let design = commit.design();
    let mut text = Text::new(new_id(args));
    text.text.pos = point_iu("at", args.point("at"))?;
    transfer_text(design, args, &mut text.text)?;
    commit.add(doc, Item::Sch(SchItem::Text(text)))
}

pub(super) fn text_box_min_size(design: &Design, doc: DocId, text_box: &TextBox) -> V2 {
    if text_box.text.text.is_empty() {
        return V2::ZERO;
    }
    text_box_min_size_shown(text_box, &Work::new(design, doc).text(&text_box.text.text))
}

pub(super) fn text_box_min_size_shown(text_box: &TextBox, shown: &str) -> V2 {
    let [left, top, right, bottom] = text_box.margins;
    let size = text_box.end - text_box.start;
    let vertical = text_box.text.angle == 90.0;
    let column_width = if vertical { size.y.abs() - (top + bottom) } else { size.x.abs() - (left + right) };
    let text = &text_box.text;
    let font = get_font(&text.font, text.bold, text.italic, &[]);
    let wrapped = font.linebreak_text(shown, column_width, text.size, text_pen_width(text, 0), text.bold, text.italic);
    let height = text_box_extent(text, &wrapped).height().abs() as i32;
    if vertical { V2::new(height + left + right, 0) } else { V2::new(0, height + top + bottom) }
}

fn text_box_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let design = commit.design();
    let mut text_box = TextBox::new(TextBoxLayer::Notes, new_id(args));
    text_box.start = point_iu("start", args.point("start"))?;
    text_box.end = point_iu("end", args.point("end"))?;
    transfer_text(design, args, &mut text_box.text)?;
    let width = if args.bool("border") { line_width(args, "border_width")? } else { -1 };
    text_box.stroke = Stroke::new(width, line_style(args.text("line_style")));
    if args.bool("filled") {
        text_box.fill.kind = FillType::Color;
    }
    let min = text_box_min_size(design, doc, &text_box);
    let (start, end) = (text_box.start, &mut text_box.end);
    if min.x > 0 && (end.x - start.x).abs() < min.x {
        end.x = if end.x >= start.x { start.x + min.x } else { start.x - min.x };
    }
    if min.y > 0 && (end.y - start.y).abs() < min.y {
        end.y = if end.y >= start.y { start.y + min.y } else { start.y - min.y };
    }
    commit.add(doc, Item::Sch(SchItem::TextBox(text_box)))
}

pub(super) fn shape_through(kind: ShapeKind, id: Kiid, points: Vec<V2>) -> Result<Shape, CommandError> {
    let mut shape = Shape::new(kind, id);
    match kind {
        ShapeKind::Arc => {
            let (start, mid, end) = (points[0], points[1], points[2]);
            if (mid - start).cross(end - start) == 0 {
                return Err(CommandError::argument("points", "the three points of an arc lie on one line".to_string()));
            }
            shape.set_arc_geometry(start, mid, end);
        }
        ShapeKind::Bezier => {
            shape.start = points[0];
            shape.bezier_c1 = points[1];
            shape.bezier_c2 = points[2];
            shape.end = points[3];
        }
        ShapeKind::Poly => shape.points = points,
        _ => {
            shape.start = points[0];
            shape.end = points[1];
        }
    }
    Ok(shape)
}

pub(super) fn fill_type(name: &str) -> FillType {
    match name {
        "outline" => FillType::Outline,
        "background" => FillType::Background,
        "color" => FillType::Color,
        _ => FillType::None,
    }
}

fn shape_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let points: Vec<V2> = args.points("points").iter().map(|&point| point_iu("points", point)).collect::<Result<_, _>>()?;
    let (kind, count) = match args.text("kind") {
        "circle" => (ShapeKind::Circle, 2),
        "arc" => (ShapeKind::Arc, 3),
        "bezier" => (ShapeKind::Bezier, 4),
        _ => (ShapeKind::Rectangle, 2),
    };
    if points.len() != count {
        return Err(CommandError::argument("points", format!("a {} takes {count} points, not {}", args.text("kind"), points.len())));
    }
    let width = line_width(args, "stroke_width")?;
    let mut shape = shape_through(kind, new_id(args), points)?;
    shape.stroke = Stroke::new(width, line_style(args.text("line_style")));
    shape.fill.kind = fill_type(args.text("fill"));
    commit.add(doc, Item::Sch(SchItem::Shape(shape)))
}
