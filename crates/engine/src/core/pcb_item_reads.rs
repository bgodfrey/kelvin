// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleGetBoardOrigin, handleGetBoundingBox,
// handleGetPadShapeAsPolygon) and common/api/api_handler_common.cpp (handleGetTextExtents).

use serde_json::{Value, json};

use crate::font::fontconfig::{FindResult, find_font};
use crate::font::strings::unescape_string;
use crate::font::{KICAD_FONT_NAME, Metrics, TextItem, get_font};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2L;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::ItemId;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::Pad;
use crate::pcb::polyline::{LineChain, file_poly};
use crate::pcb::text::{EdaText, HAlign, VAlign};
use crate::pcb::text_polygons::attributes;
use crate::pcb::trigo::{ANGLE_0, EdaAngle};
use crate::pcb::units::mm_to_iu;
use crate::properties::ItemRef;
use crate::sch::common::TEXT_MIN_SIZE_MM;

use super::args::{ArgDef, ArgKind, Args};
use super::design::no_board;
use super::pcb_property::layer_by_name;
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope};

pub fn with_expr_board<R>(engine: &Engine, look: impl FnOnce(&ExprBoard, &BoardDesignSettings) -> R) -> Option<R> {
    let board: &Board = &engine.design().board.as_ref()?.1;
    let file = engine.project.as_ref().map(|project| &project.file);
    let settings = BoardDesignSettings::load(file, board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let connectivity = engine.design().connectivity()?;
    Some(look(&ExprBoard::new(board, &settings, &net_settings, connectivity), &settings))
}

pub fn item_bounding_box(expr: &ExprBoard, item: ItemId, include_text: bool) -> Box2I {
    match item {
        ItemId::Footprint(index) => expr.footprint_bbox(index as usize, include_text),
        other => expr.bounding_box(other),
    }
}

pub fn pad_outline(pad: &Pad, layer: PcbLayerId, max_error: i32) -> LineChain {
    first_outline(pad, layer, max_error).0
}

fn first_outline(pad: &Pad, layer: PcbLayerId, max_error: i32) -> (LineChain, usize) {
    let mut poly = ShapePolySet::default();
    pad.transform_shape_to_polygon(&mut poly, pad.padstack.effective_layer_for(layer), 0, max_error, ErrorLoc::Inside, max_error);
    let polygons = file_poly(&poly);
    let count = polygons.len();
    (polygons.into_iter().next().and_then(|polygon| polygon.into_iter().next()).unwrap_or_default(), count)
}

fn own_side(pad: &Pad) -> PcbLayerId {
    [F_CU, B_CU].into_iter().find(|&layer| pad.is_on_layer(layer)).or_else(|| pad.padstack.layer_set.seq().into_iter().next()).unwrap_or(F_CU)
}

pub fn text_extents(base: &EdaText) -> Box2I {
    let item = TextItem { shown_text: unescape_string(&base.text), draw_pos: base.pos, attributes: attributes(base, base.angle) };
    let font_box = item.text_box(-1, &Metrics::DEFAULT);
    let bbox = Box2I::new(font_box.pos, V2L::new(font_box.width, font_box.height));
    if base.angle == ANGLE_0 { bbox } else { bbox.bounding_box_rotated(base.pos, geom_angle(base.angle)) }
}

pub(super) const ORIGIN: QueryDef = QueryDef {
    name: "board.origin",
    effects: &[],
    scope: ReadScope::Board,
    title: "Show the grid origin or the drill origin",
    description: "With type, returns that origin as point, [x, y] in nanometres; board.set_origin takes this reply. \
                  Without type, grid and drill (the drill and place file origin) give both, and point is the grid origin.",
    args: &[ArgDef::new("type", ArgKind::Text, "Which origin: grid or drill. Leave it out to get both.").values(&["grid", "drill"])],
    run: origin,
};

fn origin(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = &engine.design().open_board()?.design;
    let grid = [design.grid_origin.x, design.grid_origin.y];
    let drill = [design.aux_origin.x, design.aux_origin.y];
    Ok(match args.opt_text("type") {
        Some("drill") => json!({ "type": "drill", "point": drill }),
        Some(_) => json!({ "type": "grid", "point": grid }),
        None => json!({ "type": "grid", "point": grid, "grid": grid, "drill": drill }),
    })
}

pub(super) const BOUNDING_BOX: QueryDef = QueryDef {
    name: "item.bounding_box",
    effects: &[],
    scope: ReadScope::Board,
    title: "Bounding box of board items",
    description: "Returns the axis-aligned rectangle around each board item: x and y of the top left corner, width and \
                  height, in nanometres. The box of a rotated footprint or item is larger than its body. missing lists \
                  the ids that name no board item. Board items only, not schematic items.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The board items.").required(),
        ArgDef::new("include_text", ArgKind::Bool, "For a footprint, take its texts into the box.").default("false"),
    ],
    run: bounding_box,
};

fn bounding_box(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let include_text = args.bool("include_text");
    with_expr_board(engine, |expr, _| {
        let (mut items, mut missing) = (Vec::new(), Vec::new());
        for &id in args.ids("ids") {
            let Some(item) = expr.item_by_uuid(&id) else {
                missing.push(id.to_string());
                continue;
            };
            let bbox = item_bounding_box(expr, item, include_text);
            items.push(json!({ "id": id.to_string(), "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height() }));
        }
        json!({ "items": items, "missing": missing })
    })
    .ok_or_else(no_board)
}

pub(super) const PAD_POLYGON: QueryDef = QueryDef {
    name: "pad.polygon",
    effects: &[],
    scope: ReadScope::Board,
    title: "Pad shape as a polygon",
    description: "Returns the shape of each pad on one layer as a closed polygon, without solder mask or paste margins: \
                  a mask or paste layer does not give the size of the opening. outline is a list of [x, y] board \
                  positions in nanometres, the first of outline_count separate outlines, without holes. on_layer is \
                  false when the pad is not on the layer; it still gets an outline. Without layer, each pad answers on \
                  its own side, front first, and layer names it.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The pads.").required(),
        ArgDef::new("layer", ArgKind::Text, "The layer, a layer name of the board. Leave it out for each pad's own side."),
    ],
    run: pad_polygon,
};

fn pad_polygon(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().open_board()?;
    let asked = args
        .opt_text("layer")
        .map(|name| layer_by_name(board, name).ok_or_else(|| CommandError::argument("layer", format!("the board has no layer {name:?}"))))
        .transpose()?;
    let pads = with_expr_board(engine, |expr, settings| {
        args.ids("ids")
            .iter()
            .map(|&id| -> Result<Value, CommandError> {
                let item = expr.item_by_uuid(&id).ok_or(CommandError::UnknownItem(id))?;
                let ItemRef::Pad(pad) = item.view(expr.board) else {
                    return Err(CommandError::argument("ids", format!("{id} is not a pad")));
                };
                let layer = asked.unwrap_or_else(|| own_side(pad));
                let (outline, outline_count) = first_outline(pad, layer, settings.max_error);
                let outline: Vec<[i32; 2]> = outline.points.iter().map(|point| [point.x, point.y]).collect();
                Ok(json!({
                    "id": id.to_string(),
                    "layer": expr.board.layer_name(layer),
                    "on_layer": pad.is_on_layer(layer),
                    "outline_count": outline_count,
                    "outline": outline,
                }))
            })
            .collect::<Result<Vec<_>, CommandError>>()
    })
    .ok_or_else(no_board)??;
    Ok(json!({ "pads": pads }))
}

pub(super) const TEXT_EXTENTS: QueryDef = QueryDef {
    name: "text.extents",
    effects: &[],
    scope: ReadScope::Any,
    title: "Size of a text",
    description: "Returns the rectangle that a text with these attributes takes, before it is placed: x, y, width and \
                  height in nanometres. position, size and thickness are nanometres too (1 mm is 1000000), not \
                  millimetres. A rotated text gives the box around the rotated rectangle. font names the face that was \
                  measured; font_substituted is true when the asked font was not found. For a text that is already on \
                  the board, use item.bounding_box.",
    args: &[
        ArgDef::new("text", ArgKind::Text, "The text; a line break starts a new line.").required(),
        ArgDef::new("position", ArgKind::Point, "The text position, [x, y] in nanometres.").default("[0, 0]"),
        ArgDef::new("size", ArgKind::Point, "The character width and height in nanometres.").default("[1270000, 1270000]"),
        ArgDef::new("thickness", ArgKind::Integer, "The pen width in nanometres; 0 uses KiCad's automatic width.").default("0"),
        ArgDef::new("angle", ArgKind::Number, "The text angle in degrees.").default("0"),
        ArgDef::new("line_spacing", ArgKind::Number, "The line spacing as a factor of the normal spacing.").default("1"),
        ArgDef::new("font", ArgKind::Text, "The font name; empty uses KiCad's stroke font.").default("\"\""),
        ArgDef::new("h_align", ArgKind::Text, "The horizontal alignment at the position.").default("\"center\"").values(&["left", "center", "right"]),
        ArgDef::new("v_align", ArgKind::Text, "The vertical alignment at the position.").default("\"center\"").values(&["top", "center", "bottom"]),
        ArgDef::new("bold", ArgKind::Bool, "Bold.").default("false"),
        ArgDef::new("italic", ArgKind::Bool, "Italic.").default("false"),
        ArgDef::new("mirrored", ArgKind::Bool, "Mirrored.").default("false"),
        ArgDef::new("multiline", ArgKind::Bool, "A line break starts a new line.").default("true"),
    ],
    run: extents,
};

fn internal(name: &'static str, value: i64) -> Result<i32, CommandError> {
    i32::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} nm is out of range")))
}

fn extents(_engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let [x, y] = args.point("position");
    let [width, height] = args.point("size");
    let smallest = i64::from(mm_to_iu(TEXT_MIN_SIZE_MM));
    if width < smallest || height < smallest {
        return Err(CommandError::argument(
            "size",
            format!("a text size is at least {smallest} nanometres ({TEXT_MIN_SIZE_MM} mm, KiCad's smallest); 1 mm is 1000000"),
        ));
    }
    let thickness = args.int("thickness");
    if thickness < 0 {
        return Err(CommandError::argument("thickness", "a pen width is not negative".to_string()));
    }
    let font = args.text("font");
    let base = EdaText {
        text: args.text("text").to_string(),
        pos: V2::new(internal("position", x)?, internal("position", y)?),
        size: V2::new(internal("size", width)?, internal("size", height)?),
        stroke_width: internal("thickness", thickness)?,
        angle: EdaAngle(args.number("angle")),
        line_spacing: args.number("line_spacing"),
        font_name: if font.starts_with("KiCad Font") { String::new() } else { font.to_string() },
        h_align: match args.text("h_align") {
            "left" => HAlign::Left,
            "right" => HAlign::Right,
            _ => HAlign::Center,
        },
        v_align: match args.text("v_align") {
            "top" => VAlign::Top,
            "bottom" => VAlign::Bottom,
            _ => VAlign::Center,
        },
        bold: args.bool("bold"),
        italic: args.bool("italic"),
        mirrored: args.bool("mirrored"),
        multiline: args.bool("multiline"),
        ..EdaText::default()
    };
    let bbox = text_extents(&base);
    let (font, substituted) = measured_font(&base.font_name, base.bold, base.italic);
    Ok(json!({ "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height(), "font": font, "font_substituted": substituted }))
}

fn measured_font(name: &str, bold: bool, italic: bool) -> (String, bool) {
    if get_font(name, bold, italic, &[]).is_outline()
        && let Some(found) = find_font(name, bold, italic, &[])
    {
        (found.name, found.result == FindResult::Substitute)
    } else {
        (KICAD_FONT_NAME.to_string(), !name.is_empty())
    }
}

#[cfg(test)]
#[path = "pcb_item_reads_tests.rs"]
mod tests;
