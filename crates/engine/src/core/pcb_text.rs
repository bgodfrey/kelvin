// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (PlaceText, DrawRectangle and drawShape for a text box),
// pcbnew/dialogs/dialog_text_properties.cpp and dialog_textbox_properties.cpp
// (TransferDataFromWindow for a new board text and a new text box), pcbnew/board.cpp (ConvertCrossReferencesToKIIDs, IsBackLayer),
// pcbnew/board_design_settings.cpp (GetTextSize, GetTextThickness, GetTextItalic, GetTextUpright and their
// `defaults` parameters) and include/gr_text.h (InferBold).

use serde_json::Value;

use crate::font::strings::{EscapeContext, escape_string};
use crate::font::text::{clamp_text_pen_size, pen_size_for_bold, pen_size_for_normal};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::text_cross_refs::convert_cross_references_to_kiids;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CRTYD, B_FAB, B_SILKS, DWGS_USER, EDGE_CUTS, F_CRTYD, F_CU, F_FAB, F_SILKS, LayerType, PcbLayerId};
use crate::pcb::text::{EdaText, HAlign, Text, VAlign};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::textbox::TextBox;
use crate::pcb::units::mm_to_iu;
use crate::project::Project;
use crate::settings::params::{ParamScaled, Spec};

use crate::core::pcb_edit::set_given;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_style::style_text;
use super::pcb_draw::{DOCUMENT, add_drawing, drawing_layer, line_thickness, point, target_board};
use super::CommandError;

const SIZE: ArgDef = ArgDef::new("size", ArgKind::Point, "The character width and height in nanometres; the layer's default when it is not given.");
const THICKNESS: ArgDef = ArgDef::new("thickness", ArgKind::Integer, "The pen width in nanometres; the layer's default when it is not given.");
const BOLD: ArgDef = ArgDef::new("bold", ArgKind::Bool, "Bold; derived from the thickness when it is not given.");
const ITALIC: ArgDef = ArgDef::new("italic", ArgKind::Bool, "Italic; the layer's default when it is not given.");
const ANGLE: ArgDef = ArgDef::new("angle", ArgKind::Number, "The text angle in degrees; 0 when it is not given.");
const CENTERED: ArgDef = ArgDef::new("centered", ArgKind::Bool, "The position is the centre of the text. Without it the position is the lower left corner, as in KiCad.");
const LOCKED: ArgDef = ArgDef::new("locked", ArgKind::Bool, "Locked; false when it is not given.");
const BORDER: ArgDef = ArgDef::new("border", ArgKind::Bool, "Draw the border of the box; omit for true.");

pub(super) const ADD_TEXT: CommandDef = CommandDef {
    name: "board.add_text",
    effects: &[],
    title: "Place a text",
    description: "Places a board text as KiCad's Draw Text tool does after its dialog closes with OK: the text size, \
                  thickness, italic and keep-upright defaults of the layer's class in the board setup, bold when the \
                  thickness is nearer to a bold pen than to a normal one, mirrored on a back layer, aligned left and \
                  bottom, at angle 0. A cross-reference such as ${R1:VALUE} is stored with the footprint's id, as the \
                  dialog stores it. A text with no printable character is refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "The layer of the text: a layer name of the board, such as F.SilkS.").required(),
        ArgDef::new("at", ArgKind::Point, "The text position, [x, y] in nanometres.").required(),
        ArgDef::new("text", ArgKind::Text, "The text; a line break starts a new line.").required(),
        SIZE,
        THICKNESS,
        BOLD,
        ITALIC,
        ANGLE,
        CENTERED,
        LOCKED,
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.text"],
    run: add_text,
};

pub(super) const ADD_TEXT_BOX: CommandDef = CommandDef {
    name: "board.add_text_box",
    effects: &[],
    title: "Place a text box",
    description: "Places a text box as KiCad's Draw Text Boxes tool does after its dialog closes with OK: a rectangle                   from one corner to the opposite one, normalized, with the line width of the layer, the text size,                   thickness, italic and keep-upright defaults of the layer's class in the board setup, bold when the                   thickness is nearer to a bold pen than to a normal one, mirrored on a back layer, aligned left and                   top. A cross-reference such as ${R1:VALUE} is stored with the footprint's id, as the dialog stores                   it. Equal corners are refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "Layer the text and its border go on: a layer name such as F.SilkS, enabled on the board.").required(),
        ArgDef::new("start", ArgKind::Point, "One corner, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The opposite corner, [x, y] in nanometres.").required(),
        ArgDef::new("text", ArgKind::Text, "The text; a line break starts a new line.").default("\"\""),
        SIZE,
        THICKNESS,
        BOLD,
        ITALIC,
        ANGLE,
        LOCKED,
        BORDER,
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.textbox"],
    run: add_text_box,
};

pub(super) struct TextDefaults {
    pub(super) size: V2,
    pub(super) thickness: i32,
    pub(super) italic: bool,
    pub(super) upright: bool,
}

pub(super) fn text_defaults(project: Option<&Project>, layer: PcbLayerId) -> TextDefaults {
    let class = if layer == F_SILKS || layer == B_SILKS {
        Some(("silk", 1.0, 0.1))
    } else if layer.is_copper() {
        Some(("copper", 1.5, 0.3))
    } else if layer == EDGE_CUTS || layer == F_CRTYD || layer == B_CRTYD {
        None
    } else if layer == F_FAB || layer == B_FAB {
        Some(("fab", 1.0, 0.15))
    } else {
        Some(("other", 1.0, 0.15))
    };
    let Some((class, size_mm, thickness_mm)) = class else {
        let size = mm_to_iu(1.0);
        return TextDefaults { size: V2::new(size, size), thickness: mm_to_iu(0.15), italic: false, upright: false };
    };
    let settings = project.and_then(|project| project.file.get("board.design_settings"));
    let scaled = |key: &str, default_mm: f64, min: i32, max: i32| {
        let param = ParamScaled::new(format!("defaults.{class}_{key}"), mm_to_iu(default_mm), 1e-6).limits(min, max);
        let mut value = param.default_value();
        if let Some(settings) = settings {
            param.load(&mut value, settings, true);
        }
        value
    };
    let flag = |key: &str, default: bool| {
        let path = format!("defaults.{class}_{key}");
        settings.and_then(|settings| crate::project::json::at(settings, &path)).and_then(Value::as_bool).unwrap_or(default)
    };
    let (min_size, max_size) = (mm_to_iu(0.001), mm_to_iu(250.0));
    let max_stroke = mm_to_iu(100.0);
    TextDefaults {
        size: V2::new(scaled("text_size_h", size_mm, min_size, max_size), scaled("text_size_v", size_mm, min_size, max_size)),
        thickness: scaled("text_thickness", thickness_mm, 1, max_stroke),
        italic: flag("text_italic", false),
        upright: flag("text_upright", true),
    }
}

pub struct GraphicsDefault {
    pub line_thickness: i32,
    pub text_size: V2,
    pub text_thickness: i32,
    pub text_italic: bool,
    pub text_upright: bool,
}

pub fn graphics_defaults(project: Option<&Project>) -> [GraphicsDefault; 6] {
    [F_SILKS, F_CU, EDGE_CUTS, F_CRTYD, F_FAB, DWGS_USER].map(|layer| {
        let text = text_defaults(project, layer);
        GraphicsDefault { line_thickness: line_thickness(project, layer), text_size: text.size, text_thickness: text.thickness, text_italic: text.italic, text_upright: text.upright }
    })
}

pub(super) fn is_back_layer(board: &Board, layer: PcbLayerId) -> bool {
    layer.is_back() || board.layer_type(layer) == LayerType::Back
}

fn no_printable_chars(text: &str) -> bool {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{b}', '\u{c}']).is_empty()
}

fn text_options(base: &mut EdaText, args: &Args) -> Result<(), CommandError> {
    if let Some([x, y]) = args.opt_point("size") {
        if x <= 0 || y <= 0 {
            return Err(CommandError::bad_argument("size", "a text size is positive"));
        }
        base.set_text_size(V2::new(x.min(i64::from(i32::MAX)) as i32, y.min(i64::from(i32::MAX)) as i32));
    }
    if let Some(thickness) = args.opt_int("thickness") {
        if thickness < 0 {
            return Err(CommandError::bad_argument("thickness", "a pen width is not negative"));
        }
        base.stroke_width = thickness.min(i64::from(i32::MAX)) as i32;
    }
    set_given(&mut base.bold, args.opt_bool("bold"));
    set_given(&mut base.italic, args.opt_bool("italic"));
    if let Some(angle) = args.opt_number("angle") {
        base.set_text_angle(EdaAngle(angle).normalize());
    }
    base.stroke_width = clamp_text_pen_size(base.stroke_width, base.size);
    Ok(())
}

fn new_text(base: &mut EdaText, layer: PcbLayerId, board: &Board, project: Option<&Project>) {
    style_text(base, layer, board, project);
    let min_size = base.size.x.min(base.size.y);
    base.bold = (base.stroke_width - pen_size_for_bold(min_size)).abs() < (base.stroke_width - pen_size_for_normal(min_size)).abs();
    base.h_align = HAlign::Left;
}

fn add_text(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let layer = drawing_layer(commit, args)?;
    let at = point(args, "at")?;
    let input = args.text("text").replace('\r', "");
    if no_printable_chars(&input) {
        return Err(CommandError::bad_argument("text", "a text with no printable character is not placed"));
    }
    let board = &*target_board(commit.design(), args)?;
    let mut text = Text::new_on_board();
    text.layer = layer;
    let base = &mut text.base;
    new_text(base, layer, board, commit.project());
    base.v_align = VAlign::Bottom;
    if args.opt_bool("centered") == Some(true) {
        (base.h_align, base.v_align) = (HAlign::Center, VAlign::Center);
    }
    base.pos = at;
    base.text = escape_string(&convert_cross_references_to_kiids(board, &input), EscapeContext::QuotedStr);
    text_options(base, args)?;
    text.locked = args.opt_bool("locked").unwrap_or(false);
    add_drawing(commit, args, Drawing::Text(Box::new(text)))
}

fn add_text_box(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let layer = drawing_layer(commit, args)?;
    let (start, end) = (point(args, "start")?, point(args, "end")?);
    if start == end {
        return Err(CommandError::bad_argument("end", "a text box with equal corners is not drawn"));
    }
    let board = &*target_board(commit.design(), args)?;
    let mut text_box = TextBox::default();
    text_box.layer = layer;
    text_box.shape.stroke.width = line_thickness(commit.project(), layer);
    (text_box.shape.start, text_box.shape.end) = (V2::new(start.x.min(end.x), start.y.min(end.y)), V2::new(start.x.max(end.x), start.y.max(end.y)));
    let base = &mut text_box.text;
    new_text(base, layer, board, commit.project());
    base.v_align = VAlign::Top;
    let input = args.text("text").replace(char::from(13), "");
    base.text = escape_string(&convert_cross_references_to_kiids(board, &input), EscapeContext::QuotedStr);
    text_options(base, args)?;
    text_box.locked = args.opt_bool("locked").unwrap_or(false);
    set_given(&mut text_box.border_enabled, args.opt_bool("border"));
    add_drawing(commit, args, Drawing::TextBox(Box::new(text_box)))
}
