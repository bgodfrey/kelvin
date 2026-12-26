// Port of KiCad 10.0.8 pcbnew/tools/convert_tool.cpp (OutsetItems), pcbnew/tools/item_modification_routine.cpp
// (OUTSET_ROUTINE) and pcbnew/tools/pcb_tool_utils.cpp (GetBoardItemWidth) as a command.

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::{ANGLE_90, ANGLE_180};
use crate::geom::oval::convert_to_chain;
use crate::geom::roundrect::RoundRect;
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::trigo::get_rotated;
use crate::geom::vector2d::V2L;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{EDGE_CUTS, F_CU, PcbLayerId};
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::shape_geom::geom_angle;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::footprint_edit::{children_document, modify_footprint as modify_library_footprint};
use super::pcb_draw::{board_holding, drawing_layer_in, line_thickness};
use super::pcb_item::BoardItem;
use super::pcb_polygon_boolean::file_poly;
use super::CommandError;

pub(super) const OUTSET: CommandDef = CommandDef {
    name: "board_item.outset",
    effects: &[],
    title: "Create outsets",
    description: "Adds new graphics around pads and graphic rectangles, circles, segments and arcs at an exact \
                  distance, as KiCad's Create Outsets from Selection in the board editor. A rectangle or a rectangular, \
                  rounded or oval pad gives a rectangle or a rounded polygon, a circle gives a circle (or a square \
                  without round corners), a segment gives its stadium or box, and an arc gives its band with end caps \
                  when its radius is at least the distance. Other items among the ids are left out. The arguments are \
                  the dialog's fields with its first values.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The pads and graphic shapes.").required(),
        ArgDef::new("outset", ArgKind::Integer, "The distance from the item to the outset in nanometres, such as 1000000 (1 mm).").default("1000000"),
        ArgDef::new("round_corners", ArgKind::Bool, "Round the corners of the outsets.").default("true"),
        ArgDef::new("use_source_layers", ArgKind::Bool, "Put a shape's outset on the shape's layer and a pad's on F.Cu; false puts all on `layer`.").default("true"),
        ArgDef::new("use_source_widths", ArgKind::Bool, "Give each outset the line width of its item, where it has one.")
            .default("true"),
        ArgDef::new("layer", ArgKind::Text, "A layer name of the board, used when use_source_layers is false.")
            .default("\"Edge.Cuts\""),
        ArgDef::new("width", ArgKind::Integer, "The line width of the outsets in nanometres. Omit to use the Edge.Cuts line width of the board setup. use_source_widths takes precedence for shapes."),
        ArgDef::new("grid_rounding", ArgKind::Integer, "Round rectangular outsets outwards to a grid of this size in nanometres, positive. Omit for no rounding."),
        ArgDef::new("delete_source_items", ArgKind::Bool, "Delete each board item after its outset, while no item failed.")
            .default("false"),
    ],
    kicad_actions: &["pcbnew.Convert.outsetItems"],
    run: outset,
};

struct Parameters {
    outset_distance: i32,
    round_corners: bool,
    use_source_layers: bool,
    use_source_widths: bool,
    layer: PcbLayerId,
    line_width: i32,
    grid_rounding: Option<i32>,
    delete_source_items: bool,
}

enum Source {
    Pad(Pad),
    Shape(Shape),
}

struct Routine<'a> {
    params: &'a Parameters,
    max_error: i32,
    successes: usize,
    failures: usize,
    added: Vec<Shape>,
}

struct Output<'a> {
    params: &'a Parameters,
    layer: PcbLayerId,
    width: i32,
}

fn round_down(x: i32, g: i32) -> i32 {
    (if x < 0 { x - g + 1 } else { x }) / g * g
}

fn round_up(x: i32, g: i32) -> i32 {
    (if x < 0 { x } else { x + g - 1 }) / g * g
}

fn rect_rounded_to_grid_outwards(rect: &ShapeRect, grid_size: i32) -> ShapeRect {
    let (position, opposite) = (rect.get_position(), rect.get_position() + rect.get_size());
    let new_pos = V2::new(round_down(position.x, grid_size), round_down(position.y, grid_size));
    let new_opposite = V2::new(round_up(opposite.x, grid_size), round_up(opposite.y, grid_size));
    ShapeRect::from_corners(new_pos, new_opposite)
}

pub(super) fn board_item_width(shape: &Shape) -> Option<i32> {
    let width = shape.base.width();
    (shape.base.shape == ShapeType::Segment || (width != 0 && !shape.base.is_solid_fill())).then_some(width)
}

impl Output<'_> {
    fn new_shape(&self, kind: ShapeType) -> Shape {
        let mut shape = Shape::new(kind);
        shape.set_layer(self.layer);
        shape.base.stroke.width = self.width;
        shape
    }

    fn add_polygonal_chain(&self, added: &mut Vec<Shape>, chain: &ShapeLineChain) {
        let mut shape = self.new_shape(ShapeType::Poly);
        shape.base.poly = file_poly(&ShapePolySet::from_outline(chain));
        added.push(shape);
    }

    fn add_chain(&self, added: &mut Vec<Shape>, chain: &ShapeLineChain) {
        if chain.arc_count() == 0 {
            self.add_polygonal_chain(added, chain);
            return;
        }
        for index in 0..chain.segment_count() {
            let seg = chain.segment(index);
            if seg.length() == 0 || chain.is_arc_segment(index as usize) {
                continue;
            }
            let mut shape = self.new_shape(ShapeType::Segment);
            (shape.base.start, shape.base.end) = (seg.a, seg.b);
            added.push(shape);
        }
        for index in 0..chain.arc_count() {
            let arc = chain.arc(index);
            if arc.radius() == 0.0 || arc.p0() == arc.p1() {
                continue;
            }
            let mut shape = self.new_shape(ShapeType::Arc);
            shape.base.set_arc_geometry(arc.p0(), arc.arc_mid(), arc.p1());
            added.push(shape);
        }
    }

    fn add_poly(&self, added: &mut Vec<Shape>, poly: &ShapePolySet) {
        for outline in 0..poly.outline_count() {
            self.add_chain(added, poly.coutline(outline as i32));
        }
    }

    fn add_rect(&self, added: &mut Vec<Shape>, rect: &ShapeRect) {
        let rect = match self.params.grid_rounding {
            Some(grid_size) => rect_rounded_to_grid_outwards(rect, grid_size),
            None => *rect,
        };
        let mut shape = self.new_shape(ShapeType::Rectangle);
        shape.base.start = rect.get_position();
        shape.base.end = rect.get_position() + rect.get_size();
        added.push(shape);
    }

    fn add_circle(&self, added: &mut Vec<Shape>, center: V2, radius: i32) {
        let mut shape = self.new_shape(ShapeType::Circle);
        shape.base.start = center;
        shape.base.end = center + V2::new(radius, 0);
        added.push(shape);
    }

    fn add_circle_or_rect(&self, added: &mut Vec<Shape>, center: V2, radius: i32) {
        if self.params.round_corners {
            self.add_circle(added, center, radius);
        } else {
            let r_vec = V2::new(radius, radius);
            self.add_rect(added, &ShapeRect::from_corners(center - r_vec, center + r_vec));
        }
    }
}

impl Routine<'_> {
    fn process_item(&mut self, source: &Source) {
        let params = self.params;
        let layer = match source {
            _ if !params.use_source_layers => params.layer,
            Source::Pad(_) => F_CU,
            Source::Shape(shape) => shape.layer,
        };
        let width = match source {
            Source::Shape(shape) if params.use_source_widths => board_item_width(shape).unwrap_or(params.line_width),
            _ => params.line_width,
        };
        let output = Output { params, layer, width };
        match source {
            Source::Pad(pad) => self.process_pad(&output, pad),
            Source::Shape(shape) => self.process_shape(&output, shape),
        }
    }

    fn process_pad(&mut self, output: &Output, pad: &Pad) {
        let outset = self.params.outset_distance;
        for layer in pad.padstack.for_each_unique_layer() {
            let pad_shape = pad.shape(layer);
            match pad_shape {
                PadShape::Rectangle | PadShape::RoundRect | PadShape::Oval => {
                    let pad_size = pad.size(layer);
                    let mut bbox = Box2I::new(pad.pos - pad_size / 2.0, V2L::from(pad_size));
                    bbox.inflate_by(outset);
                    if bbox.width() <= 0 || bbox.height() <= 0 {
                        self.failures += 1;
                        continue;
                    }
                    let mut radius = outset;
                    if pad_shape == PadShape::RoundRect {
                        radius += pad.padstack.round_rect_radius(layer);
                    } else if pad_shape == PadShape::Oval {
                        radius += pad_size.x.min(pad_size.y) / 2;
                    }
                    let radius = if self.params.round_corners { radius.max(0) } else { 0 };
                    let rrect = RoundRect::new(ShapeRect::from_box(&bbox), radius, false);
                    let mut poly = ShapePolySet::new();
                    rrect.transform_to_polygon(&mut poly, self.max_error);
                    poly.rotate(geom_angle(pad.padstack.orientation), pad.pos);
                    output.add_poly(&mut self.added, &poly);
                    self.successes += 1;
                }
                PadShape::Circle => {
                    let radius = pad.size(layer).x / 2 + outset;
                    if radius <= 0 {
                        self.failures += 1;
                        continue;
                    }
                    output.add_circle_or_rect(&mut self.added, pad.pos, radius);
                    self.successes += 1;
                }
                _ => {}
            }
        }
    }

    fn process_shape(&mut self, output: &Output, shape: &Shape) {
        let outset = self.params.outset_distance;
        let base = &shape.base;
        match base.shape {
            ShapeType::Rectangle => {
                let size = V2L::new(i64::from(base.end.x) - i64::from(base.start.x), i64::from(base.end.y) - i64::from(base.start.y));
                let mut bbox = Box2I::new(base.start, size);
                bbox.inflate_by(outset);
                if bbox.width() <= 0 || bbox.height() <= 0 {
                    self.failures += 1;
                    return;
                }
                bbox.normalize();
                let mut rect = ShapeRect::from_box(&bbox);
                let mut corner_radius = base.corner_radius;
                if self.params.round_corners {
                    corner_radius = (corner_radius + outset).max(0);
                }
                if let Some(grid_size) = self.params.grid_rounding {
                    rect = rect_rounded_to_grid_outwards(&rect, grid_size);
                }
                if corner_radius > 0 {
                    let mut poly = ShapePolySet::new();
                    RoundRect::new(rect, corner_radius, false).transform_to_polygon(&mut poly, self.max_error);
                    output.add_chain(&mut self.added, poly.coutline(0));
                } else {
                    output.add_rect(&mut self.added, &rect);
                }
                self.successes += 1;
            }
            ShapeType::Circle => {
                let new_radius = base.radius() + outset;
                if new_radius <= 0 {
                    self.failures += 1;
                    return;
                }
                output.add_circle_or_rect(&mut self.added, base.start, new_radius);
                self.successes += 1;
            }
            ShapeType::Segment => {
                if outset <= 0 {
                    self.failures += 1;
                    return;
                }
                let seg = Seg::new(base.start, base.end);
                if self.params.round_corners {
                    output.add_chain(&mut self.added, &convert_to_chain(&ShapeSegment::from_seg(seg, outset * 2)));
                } else {
                    let ext = (seg.b - seg.a).resize(outset);
                    let perp = get_rotated(ext, ANGLE_90);
                    let mut chain = ShapeLineChain::new();
                    chain.append(seg.a - ext + perp, false);
                    chain.append(seg.a - ext - perp, false);
                    chain.append(seg.b + ext - perp, false);
                    chain.append(seg.b + ext + perp, false);
                    chain.set_closed(true);
                    output.add_chain(&mut self.added, &chain);
                }
                self.successes += 1;
            }
            ShapeType::Arc if base.radius() >= outset => {
                let arc = ShapeArc::from_center(base.arc_center, base.start, geom_angle(base.arc_angle()), 0);
                let start_norm = (arc.p0() - arc.center()).resize(outset);
                let inner = ShapeArc::from_center(arc.center(), arc.p0() - start_norm, arc.central_angle(), 0);
                let outer = ShapeArc::from_center(arc.center(), arc.p0() + start_norm, arc.central_angle(), 0);
                let mut chain = ShapeLineChain::new();
                chain.append_arc(&outer);
                chain.append_arc(&ShapeArc::from_center(arc.p1(), outer.p1(), ANGLE_180, 0));
                if inner.radius() > 0.0 {
                    chain.append_arc(&inner.reversed());
                }
                chain.append_arc(&ShapeArc::from_center(arc.p0(), inner.p0(), ANGLE_180, 0));
                output.add_chain(&mut self.added, &chain);
                self.successes += 1;
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => self.failures += 1,
            _ => {}
        }
    }
}

fn selection(commit: &Commit, ids: &[Kiid], library: Option<DocId>) -> Vec<(Kiid, Source, bool)> {
    let mut found: Vec<(Kiid, Source, bool)> = Vec::new();
    if let Some(doc) = library {
        let footprint = commit.design().footprint(doc);
        for &id in ids {
            if found.iter().any(|(seen, _, _)| *seen == id) {
                continue;
            }
            let pad = footprint.pads.iter().find(|pad| pad.uuid == id).map(|pad| Source::Pad(pad.clone()));
            let shape = || {
                footprint.drawings.iter().find_map(|drawing| match drawing {
                    Drawing::Shape(shape) if shape.uuid == id => Some(Source::Shape(shape.clone())),
                    _ => None,
                })
            };
            if let Some(source) = pad.or_else(shape) {
                found.push((id, source, true));
            }
        }
        return found;
    }
    let board = commit.design().pcb();
    let board_shape = |id: Kiid| {
        board.drawings.iter().find_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.uuid == id => Some(shape.clone()),
            _ => None,
        })
    };
    let footprint_child = |id: Kiid| {
        board.footprints.iter().find_map(|footprint| {
            let pad = footprint.pads.iter().find(|pad| pad.uuid == id).map(|pad| Source::Pad(pad.clone()));
            pad.or_else(|| {
                footprint.drawings.iter().find_map(|drawing| match drawing {
                    Drawing::Shape(shape) if shape.uuid == id => Some(Source::Shape(shape.clone())),
                    _ => None,
                })
            })
        })
    };
    for &id in ids {
        if found.iter().any(|(seen, _, _)| *seen == id) {
            continue;
        }
        if let Some(shape) = board_shape(id) {
            found.push((id, Source::Shape(shape), false));
        } else if let Some(source) = footprint_child(id) {
            found.push((id, source, true));
        }
    }
    found
}

fn outset(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let library = children_document(commit.design(), args.ids("ids")).ok();
    let found = selection(commit, args.ids("ids"), library);
    let ids: Vec<Kiid> = found.iter().map(|(id, _, _)| *id).collect();
    match library {
        Some(_) => {
            if let Some((id, _, _)) = found.iter().find(|(_, source, _)| matches!(source, Source::Shape(shape) if shape.locked)) {
                return Err(CommandError::Refused(format!("{id} is locked. Unlock it to outset it.")));
            }
        }
        None => refuse_locked(commit, &ids)?,
    }
    let coordinate = |name: &str, value: i64| {
        i32::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} does not fit a coordinate")))
    };
    let line_width = match args.opt_int("width") {
        Some(width) => coordinate("width", width)?,
        None => line_thickness(commit.project(), EDGE_CUTS),
    };
    let grid_rounding = match args.opt_int("grid_rounding") {
        Some(grid) if grid > 0 => Some(coordinate("grid_rounding", grid)?),
        Some(_) => return Err(CommandError::bad_argument("grid_rounding", "a grid size is positive")),
        None => None,
    };
    let params = Parameters {
        outset_distance: coordinate("outset", args.int("outset"))?,
        round_corners: args.bool("round_corners"),
        use_source_layers: args.bool("use_source_layers"),
        use_source_widths: args.bool("use_source_widths"),
        layer: drawing_layer_in(commit.design(), library, args)?,
        line_width,
        grid_rounding,
        delete_source_items: args.bool("delete_source_items"),
    };
    let max_error = board_holding(commit.design(), library).design.max_error;
    let mut routine = Routine { params: &params, max_error, successes: 0, failures: 0, added: Vec::new() };
    let mut deleted = Vec::new();
    for (id, source, in_footprint) in &found {
        routine.process_item(source);
        if params.delete_source_items && routine.successes > 0 && routine.failures == 0 && !in_footprint {
            deleted.push(*id);
        }
    }
    if routine.added.is_empty() && deleted.is_empty() {
        let reason = if found.is_empty() {
            "No pad or shape that can be outset is selected. Select pads, rectangles, circles, lines or arcs."
        } else {
            "The selected pads and shapes cannot be outset by this distance."
        };
        return Err(CommandError::Refused(reason.to_string()));
    }
    if let Some(doc) = library {
        return modify_library_footprint(commit, doc, |footprint| {
            footprint.drawings.extend(routine.added.into_iter().map(Drawing::Shape));
            Ok(())
        });
    }
    for shape in routine.added {
        commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(shape))))?;
    }
    for id in deleted {
        commit.remove(DocId::Board, id)?;
    }
    Ok(())
}
