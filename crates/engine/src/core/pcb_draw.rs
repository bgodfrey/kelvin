// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawLine, DrawRectangle, DrawCircle, DrawArc, drawShape,
// drawArc, updateSegmentFromGeometryMgr, updateArcFromConstructionMgr, getClampedDifferenceEnd,
// getClampedRadiusEnd), common/preview_items/arc_geom_manager.cpp and pcbnew/board_design_settings.cpp
// (GetLayerClass, GetLineThickness and the `defaults` line widths).

use std::borrow::Cow;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::footprint_editor::holder_board;
use crate::pcb::layer::{B_CRTYD, B_FAB, B_SILKS, EDGE_CUTS, F_CRTYD, F_FAB, F_SILKS, PcbLayerId};
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::trigo::{ANGLE_0, ANGLE_360, EdaAngle, rotate_point};
use crate::pcb::units::mm_to_iu;
use crate::project::Project;
use crate::settings::params::{ParamScaled, Spec};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::footprint_edit::{footprint_document, modify_footprint};
use super::pcb_item::BoardItem;
use super::pcb_property::layer_by_name;
use super::CommandError;

const LAYER_DOC: &str = "The layer to draw on, KiCad's active layer: a layer name of the board, such as F.SilkS.";
const WIDTH_DOC: &str = "The line width in nanometres; without it, the default line width of the layer's class \
                         in the board setup.";

pub(super) const ADD_LINE: CommandDef = CommandDef {
    name: "board.add_line",
    effects: &[],
    title: "Draw a line",
    description: "Draws one graphic line, as one segment of KiCad's Draw Line tool: not filled, solid by default, \
                  with the default line width of the layer. A line of length 0 is refused, as KiCad drops it.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("start", ArgKind::Point, "The first end, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The second end, [x, y] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.line"],
    run: add_line,
};

pub(super) const ADD_RECTANGLE: CommandDef = CommandDef {
    name: "board.add_rectangle",
    effects: &[],
    title: "Draw a rectangle",
    description: "Draws a graphic rectangle from two opposite corners, as KiCad's Draw Rectangle tool: not filled, \
                  normalized so that start is the top left corner. Two equal corners are refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("start", ArgKind::Point, "One corner, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The opposite corner, [x, y] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.rectangle"],
    run: add_rectangle,
};

pub(super) const ADD_CIRCLE: CommandDef = CommandDef {
    name: "board.add_circle",
    effects: &[],
    title: "Draw a circle",
    description: "Draws a graphic circle from its centre and a point on it, as KiCad's Draw Circle tool: not filled. \
                  A radius of 0 is refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("center", ArgKind::Point, "The centre, [x, y] in nanometres.").required(),
        ArgDef::new("point", ArgKind::Point, "A point on the circle, [x, y] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.circle"],
    run: add_circle,
};

pub(super) const ADD_ARC: CommandDef = CommandDef {
    name: "board.add_arc",
    effects: &[],
    title: "Draw an arc",
    description: "Draws a graphic arc as KiCad's Draw Arc tool does from its three clicks: the centre, the start \
                  point (which sets the radius), and a point on the ray of the end. The end of the arc lies on that \
                  ray at the radius. clockwise sets the arc posture. A start at the centre, or an end ray through the \
                  start, is refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("center", ArgKind::Point, "The centre, [x, y] in nanometres.").required(),
        ArgDef::new("start", ArgKind::Point, "The start point, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "A point on the ray from the centre to the end, [x, y] in nanometres.")
            .required(),
        ArgDef::new(
            "clockwise",
            ArgKind::Bool,
            "True for an arc that runs clockwise on the screen (y pointing down) from the start to the end.",
        )
        .required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.arc"],
    run: add_arc,
};

pub(super) const ADD_BEZIER: CommandDef = CommandDef {
    name: "board.add_bezier",
    effects: &[],
    title: "Draw a Bezier curve",
    description: "Draws one cubic Bezier curve, as KiCad's Draw Bezier tool commits it: from the start, pulled by the \
                  two control points, to the end; not filled, with the default line width of the layer. An end equal \
                  to the start is refused, as the tool does not take it.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("start", ArgKind::Point, "The start, [x, y] in nanometres.").required(),
        ArgDef::new("c1", ArgKind::Point, "The control point of the start, [x, y] in nanometres.").required(),
        ArgDef::new("c2", ArgKind::Point, "The control point of the end, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The end, [x, y] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.bezier"],
    run: add_bezier,
};

pub(super) const DOCUMENT: ArgDef = ArgDef::new(
    "document",
    ArgKind::Text,
    "A library footprint document, as Nickname:Name: the graphic goes into that footprint, in its own frame, as the footprint editor draws it; without it, onto the board.",
);

pub(super) fn add_drawing(commit: &mut Commit, args: &Args, drawing: Drawing) -> Result<(), CommandError> {
    let Some(name) = args.declares("document").then(|| args.opt_text("document")).flatten() else { return commit.add(DocId::Board, Item::Board(BoardItem::Drawing(drawing))) };
    let doc = footprint_document(commit.design(), name)?;
    modify_footprint(commit, doc, |footprint| {
        footprint.drawings.push(drawing);
        Ok(())
    })
}

const COORDS_PADDING: i64 = 20_000_000;

pub(super) fn checked_point(name: &str, [x, y]: [i64; 2]) -> Result<V2, CommandError> {
    let limit = i64::from(i32::MAX) - COORDS_PADDING;
    if x.abs() > limit || y.abs() > limit {
        return Err(CommandError::argument(name, format!("[{x}, {y}] is outside the board's coordinate range")));
    }
    Ok(V2::new(x as i32, y as i32))
}

pub(super) fn point(args: &Args, name: &str) -> Result<V2, CommandError> {
    checked_point(name, args.point(name))
}

fn clamped_difference_end(origin: V2, end: V2) -> V2 {
    let max_diff = i64::from(i32::MAX) - 1;
    let x_diff = (i64::from(end.x) - i64::from(origin.x)).clamp(-max_diff, max_diff);
    let y_diff = (i64::from(end.y) - i64::from(origin.y)).clamp(-max_diff, max_diff);
    origin + V2::new(x_diff as i32, y_diff as i32)
}

fn clamped_radius_end(origin: V2, end: V2) -> V2 {
    let (mut x_diff, mut y_diff) = (i64::from(end.x) - i64::from(origin.x), i64::from(end.y) - i64::from(origin.y));
    let max_radius = f64::from(i32::MAX / 2 - 10);
    let radius = (x_diff as f64).hypot(y_diff as f64);
    if radius > max_radius {
        let scale_factor = max_radius / radius;
        x_diff = i64::from(ki_round(x_diff as f64 * scale_factor));
        y_diff = i64::from(ki_round(y_diff as f64 * scale_factor));
    }
    origin + V2::new(x_diff as i32, y_diff as i32)
}

use crate::ctext::ki_round;

pub fn line_thickness(project: Option<&Project>, layer: PcbLayerId) -> i32 {
    let (key, default_mm) = if layer == F_SILKS || layer == B_SILKS {
        ("silk_line_width", 0.1)
    } else if layer.is_copper() {
        ("copper_line_width", 0.2)
    } else if layer == EDGE_CUTS {
        ("board_outline_line_width", 0.05)
    } else if layer == F_CRTYD || layer == B_CRTYD {
        ("courtyard_line_width", 0.05)
    } else if layer == F_FAB || layer == B_FAB {
        ("fab_line_width", 0.1)
    } else {
        ("other_line_width", 0.1)
    };
    let param = ParamScaled::new(format!("defaults.{key}"), mm_to_iu(default_mm), 1e-6).limits(1, mm_to_iu(100.0));
    let mut value = param.default_value();
    if let Some(settings) = project.and_then(|project| project.file.get("board.design_settings")) {
        param.load(&mut value, settings, true);
    }
    value
}

pub(super) fn board_holding(design: &Design, footprint: Option<DocId>) -> Cow<'_, Board> {
    match footprint {
        Some(doc) => Cow::Owned(holder_board(design.footprint(doc), None, &design.footprint_editor.settings)),
        None => Cow::Borrowed(design.pcb()),
    }
}

fn target_footprint(design: &Design, args: &Args) -> Result<Option<DocId>, CommandError> {
    args.declares("document").then(|| args.opt_text("document")).flatten().map(|document| footprint_document(design, document)).transpose()
}

pub(super) fn target_board<'a>(design: &'a Design, args: &Args) -> Result<Cow<'a, Board>, CommandError> {
    Ok(board_holding(design, target_footprint(design, args)?))
}

pub(super) fn drawing_layer(commit: &Commit, args: &Args) -> Result<PcbLayerId, CommandError> {
    drawing_layer_of(commit.design(), args)
}

pub(super) fn drawing_layer_of(design: &Design, args: &Args) -> Result<PcbLayerId, CommandError> {
    drawing_layer_in(design, target_footprint(design, args)?, args)
}

pub(super) fn drawing_layer_in(design: &Design, doc: Option<DocId>, args: &Args) -> Result<PcbLayerId, CommandError> {
    let board = board_holding(design, doc);
    let name = args.text("layer");
    layer_by_name(&board, name)
        .filter(|&layer| board.enabled_layers.contains(layer))
        .ok_or_else(|| CommandError::argument("layer", format!("{name:?} is not an enabled layer of the board")))
}

pub(super) fn new_shape(commit: &Commit, args: &Args, shape: ShapeType) -> Result<Shape, CommandError> {
    let layer = drawing_layer(commit, args)?;
    let width = match args.opt_int("width") {
        Some(width) => i32::try_from(width)
            .ok()
            .filter(|&width| width >= 0)
            .ok_or_else(|| CommandError::argument("width", format!("{width} is not a line width")))?,
        None => line_thickness(commit.project(), layer),
    };
    let mut graphic = Shape::new(shape);
    graphic.set_layer(layer);
    graphic.base.stroke.width = width;
    Ok(graphic)
}

fn add_graphic(commit: &mut Commit, args: &Args, shape: Shape) -> Result<(), CommandError> {
    add_drawing(commit, args, Drawing::Shape(shape))
}

fn add_line(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let start = point(args, "start")?;
    let end = clamped_difference_end(start, point(args, "end")?);
    if start == end {
        return Err(CommandError::argument("end", "a line of length 0 is not drawn".to_string()));
    }
    let mut line = new_shape(commit, args, ShapeType::Segment)?;
    (line.base.start, line.base.end) = (start, end);
    add_graphic(commit, args, line)
}

fn add_rectangle(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let start = point(args, "start")?;
    let end = clamped_difference_end(start, point(args, "end")?);
    if start == end {
        return Err(CommandError::argument("end", "a rectangle with equal corners is not drawn".to_string()));
    }
    let mut rect = new_shape(commit, args, ShapeType::Rectangle)?;
    (rect.base.start, rect.base.end) = (start, end);
    rect.base.normalize();
    add_graphic(commit, args, rect)
}

fn add_circle(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let center = point(args, "center")?;
    let end = clamped_radius_end(center, point(args, "point")?);
    if center == end {
        return Err(CommandError::argument("point", "a circle of radius 0 is not drawn".to_string()));
    }
    let mut circle = new_shape(commit, args, ShapeType::Circle)?;
    (circle.base.start, circle.base.end) = (center, end);
    add_graphic(commit, args, circle)
}

fn positive(mut angle: EdaAngle) -> EdaAngle {
    while angle < ANGLE_0 {
        angle = angle + ANGLE_360;
    }
    angle
}

pub fn arc_geometry(origin: V2, start: V2, end: V2, manager_clockwise: bool) -> Result<(V2, V2), CommandError> {
    let rad_vec = start - origin;
    let radius = f64::from(rad_vec.euclidean_norm());
    if radius == 0.0 {
        return Err(CommandError::argument("start", "the start is the centre".to_string()));
    }
    let start_angle = positive(EdaAngle::from_vector(f64::from(rad_vec.x), f64::from(rad_vec.y)));
    let end_vec = end - origin;
    let end_angle = positive(EdaAngle::from_vector(f64::from(end_vec.x), f64::from(end_vec.y)));
    if end_angle == start_angle {
        return Err(CommandError::argument("end", "the end ray passes through the start".to_string()));
    }
    let mut angle = end_angle - start_angle;
    if end_angle <= start_angle {
        angle = angle + ANGLE_360;
    }
    if manager_clockwise {
        angle = angle - ANGLE_360;
    }
    let subtended = -angle;
    let radius_end = |angle: EdaAngle| origin + rotate_point(V2::new(radius as i32, 0), -angle);
    let (start_radius_end, end_radius_end) = (radius_end(start_angle), radius_end(end_angle));
    Ok(if subtended < ANGLE_0 { (start_radius_end, end_radius_end) } else { (end_radius_end, start_radius_end) })
}

fn add_arc(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let center = point(args, "center")?;
    let (start, end) = (point(args, "start")?, point(args, "end")?);
    let (arc_start, arc_end) = arc_geometry(center, start, end, !args.bool("clockwise"))?;
    let mut arc = new_shape(commit, args, ShapeType::Arc)?;
    (arc.base.arc_center, arc.base.start, arc.base.end) = (center, arc_start, arc_end);
    add_graphic(commit, args, arc)
}

fn add_bezier(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (start, c1, c2, end) = (point(args, "start")?, point(args, "c1")?, point(args, "c2")?, point(args, "end")?);
    if end == start {
        return Err(CommandError::argument("end", "a Bezier curve that ends at its start is not drawn".to_string()));
    }
    let mut bezier = new_shape(commit, args, ShapeType::Bezier)?;
    (bezier.base.start, bezier.base.bezier_c1, bezier.base.bezier_c2, bezier.base.end) = (start, c1, c2, end);
    add_graphic(commit, args, bezier)
}
