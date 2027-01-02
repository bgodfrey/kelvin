// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp (parseImage, parseJunction,
// parseNoConnect, parseBusEntry, the schematic shapes, parseLine, parseSchRuleArea, parseSchText,
// parseSchTextBoxContent, parseSchTable, parseBusAlias, parseGroup and resolveGroups).

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sexpr::List;

use super::line_ending::parse_line_ending;
use super::common::{FillType, LibId, LineStyle, Stroke, default_line_width};
use super::field::{FieldId, FieldParent};
use super::items::{Bitmap, BusAlias, BusEntry, Group, Junction, Line, LineLayer, NoConnect, RuleArea, Table, base64_decode, png_ppi};
use super::label::{Label, LabelKind, LabelShape, SpinStyle, keep_upright, set_spin_style};
use super::lib_read::{move_rectangle_to, place_text_box};
use super::read::{
    R, bool_arg, child_lists, lists_named, color_args, convert_to_new_overbar_notation, expect_list, f64_arg, int_arg, iu_arg,
    maybe_absent_bool, parse_err, parse_fill, parse_stroke, string_arg, token, xy_arg,
};
use super::sch_read::{SchReader, child_lists_from};
use super::screen::{SchItem, Screen};
use super::shape::{Shape, ShapeKind};
use super::text::{Text, TextBox, TextBoxLayer};

pub struct GroupInfo {
    name: String,
    uuid: Kiid,
    lib_id: Option<LibId>,
    members: Vec<Kiid>,
}

fn fixup_sch_fill_mode(shape_fill: &mut super::common::Fill, stroke: &Stroke) {
    if shape_fill.kind == FillType::Outline {
        shape_fill.color = stroke.color;
        shape_fill.kind = FillType::Color;
    }
}

fn default_stroke() -> Stroke {
    Stroke::new(default_line_width(), LineStyle::Default)
}

const IMAGE_DATA_ERROR: &str = "Failed to read image data.";

impl SchReader {
    pub(super) fn parse_image(&mut self, list: &List<'_>) -> R<Bitmap> {
        let mut bitmap = Bitmap { position: V2::ZERO, scale: 1.0, uuid: Kiid::random(), data: Vec::new(), ppi: 300, transform_origin_offset: V2::ZERO, rotation: 0.0, opacity: 1.0 };
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "at" => bitmap.position = xy_arg(child, 0)?,
                "scale" => {
                    let scale = f64_arg(child, 0)?;
                    bitmap.set_image_scale(if scale.is_normal() { scale } else { 1.0 });
                }
                "rotate" => bitmap.rotation = f64_arg(child, 0)?.rem_euclid(360.0),
                "opacity" => bitmap.opacity = f64_arg(child, 0)?.clamp(0.0, 1.0),
                "uuid" => bitmap.uuid = self.r.kiid(child, 0)?,
                "data" => {
                    let mut text = String::new();
                    for node in child.args() {
                        let atom = node.as_atom().ok_or_else(|| parse_err(node.span().start, "Expecting base64 image data"))?;
                        text.push_str(&atom.text());
                    }
                    bitmap.data = base64_decode(&text).filter(|data| crate::sch::bitmap_base::loads_in_kicad(data)).ok_or_else(|| parse_err(child.span.start, IMAGE_DATA_ERROR))?;
                    bitmap.ppi = png_ppi(&bitmap.data);
                }
                _ => return Err(parse_err(child.span.start, "Expecting at, rotate, opacity, scale, uuid or data")),
            }
        }
        if self.r.version <= 20230121 {
            let scale = bitmap.scale * f64::from(bitmap.ppi) / 300.0;
            bitmap.set_image_scale(scale);
        } else {
            bitmap.set_image_scale(crate::backplane::migrated_image_scale(self.r.version, bitmap.scale, &bitmap.data));
        }
        Ok(bitmap)
    }

    pub(super) fn parse_junction(&mut self, list: &List<'_>) -> R<Junction> {
        let mut junction = Junction { position: V2::ZERO, diameter: 0, color: super::common::Color::UNSPECIFIED, uuid: Kiid::random() };
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "at" => junction.position = xy_arg(child, 0)?,
                "diameter" => junction.diameter = iu_arg(child, 0)?,
                "color" => junction.color = color_args(child, 0)?,
                "uuid" => junction.uuid = self.r.kiid(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting at, diameter, color or uuid")),
            }
        }
        Ok(junction)
    }

    pub(super) fn parse_no_connect(&mut self, list: &List<'_>) -> R<NoConnect> {
        let mut no_connect = NoConnect { position: V2::ZERO, uuid: Kiid::random() };
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "at" => no_connect.position = xy_arg(child, 0)?,
                "uuid" => no_connect.uuid = self.r.kiid(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting at or uuid")),
            }
        }
        Ok(no_connect)
    }

    pub(super) fn parse_bus_entry(&mut self, list: &List<'_>) -> R<BusEntry> {
        let mut stroke = default_stroke();
        let mut entry = BusEntry::new();
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "at" => entry.position = xy_arg(child, 0)?,
                "size" => entry.size = V2::new(iu_arg(child, 0)?, iu_arg(child, 1)?),
                "stroke" => {
                    parse_stroke(child, &mut stroke)?;
                    entry.stroke = stroke;
                }
                "uuid" => entry.uuid = self.r.kiid(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting at, size, uuid or stroke")),
            }
        }
        Ok(entry)
    }

    fn parse_sch_poly_line(&mut self, list: &List<'_>) -> R<Shape> {
        let mut stroke = default_stroke();
        let mut polyline = Shape::new(ShapeKind::Poly, Kiid::random());
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "pts" => {
                    for point in lists_named(child, 0, "xy") {
                        let point = point?;
                        polyline.points.push(xy_arg(point, 0)?);
                    }
                }
                "stroke" => {
                    parse_stroke(child, &mut stroke)?;
                    if self.r.version <= 20211123 && stroke.style == LineStyle::Default {
                        stroke.style = LineStyle::Dash;
                    }
                    polyline.stroke = stroke;
                }
                "fill" => {
                    polyline.fill = parse_fill(child)?;
                    fixup_sch_fill_mode(&mut polyline.fill, &polyline.stroke);
                }
                "uuid" => polyline.uuid = self.r.kiid(child, 0)?,
                _ if parse_line_ending(child, &mut polyline.endings)? => {}
                _ => return Err(parse_err(child.span.start, "Expecting pts, uuid, stroke, or fill")),
            }
        }
        Ok(polyline)
    }

    pub(super) fn parse_polyline_item(&mut self, list: &List<'_>) -> R<SchItem> {
        let poly = self.parse_sch_poly_line(list)?;
        match poly.points.len() {
            0 | 1 => Err(parse_err(list.span.start, "Schematic polyline has too few points")),
            2 => Ok(SchItem::Line(Line {
                layer: LineLayer::Notes,
                start: poly.points[0],
                end: poly.points[1],
                stroke: poly.stroke,
                uuid: poly.uuid,
                endings: poly.endings,
            })),
            _ => Ok(SchItem::Shape(poly)),
        }
    }

    pub(super) fn parse_line(&mut self, list: &List<'_>) -> R<Line> {
        let layer = if list.name() == "bus" { LineLayer::Bus } else { LineLayer::Wire };
        let mut stroke = default_stroke();
        let mut line = Line { endings: Default::default(), layer, start: V2::ZERO, end: V2::ZERO, stroke: Stroke::new(0, LineStyle::Default), uuid: Kiid::random() };
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "pts" => {
                    let points: Vec<&List<'_>> = child_lists(child).collect::<R<_>>()?;
                    if points.len() != 2 || points.iter().any(|p| p.name() != "xy") {
                        return Err(parse_err(child.span.start, "Expecting xy"));
                    }
                    line.start = xy_arg(points[0], 0)?;
                    line.end = xy_arg(points[1], 0)?;
                }
                "stroke" => {
                    parse_stroke(child, &mut stroke)?;
                    line.stroke = stroke;
                }
                "uuid" => line.uuid = self.r.kiid(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting at, uuid or stroke")),
            }
        }
        Ok(line)
    }

    pub(super) fn parse_sch_shape(&mut self, list: &List<'_>) -> R<Shape> {
        let kind = match list.name() {
            "arc" => ShapeKind::Arc,
            "circle" => ShapeKind::Circle,
            "rectangle" => ShapeKind::Rectangle,
            "ellipse" => ShapeKind::Ellipse,
            "ellipse_arc" => ShapeKind::EllipseArc,
            _ => ShapeKind::Bezier,
        };
        let mut shape = Shape::new(kind, Kiid::random());
        let mut stroke = default_stroke();
        let (mut start, mut mid, mut end, mut center) = (V2::ZERO, V2::ZERO, V2::ZERO, V2::ZERO);
        let mut radius = 0;
        shape.ellipse.end = 360.0;
        for child in child_lists(list) {
            let child = child?;
            match (kind, child.name()) {
                (ShapeKind::Ellipse | ShapeKind::EllipseArc, "center") => shape.ellipse.center = xy_arg(child, 0)?,
                (ShapeKind::Ellipse | ShapeKind::EllipseArc, "major_radius") => shape.ellipse.major = iu_arg(child, 0)?,
                (ShapeKind::Ellipse | ShapeKind::EllipseArc, "minor_radius") => shape.ellipse.minor = iu_arg(child, 0)?,
                (ShapeKind::Ellipse | ShapeKind::EllipseArc, "rotation_angle") => shape.ellipse.rotation = f64_arg(child, 0)?,
                (ShapeKind::EllipseArc, "start_angle") => shape.ellipse.start = f64_arg(child, 0)?,
                (ShapeKind::EllipseArc, "end_angle") => shape.ellipse.end = f64_arg(child, 0)?,
                (ShapeKind::Arc, "start") => start = xy_arg(child, 0)?,
                (ShapeKind::Arc, "mid") => mid = xy_arg(child, 0)?,
                (ShapeKind::Arc, "end") => end = xy_arg(child, 0)?,
                (ShapeKind::Circle, "center") => center = xy_arg(child, 0)?,
                (ShapeKind::Circle, "radius") => radius = iu_arg(child, 0)?,
                (ShapeKind::Rectangle, "start") => move_rectangle_to(&mut shape, xy_arg(child, 0)?),
                (ShapeKind::Rectangle, "end") => shape.end = xy_arg(child, 0)?,
                (ShapeKind::Rectangle, "radius") => shape.set_corner_radius((f64_arg(child, 0)? * super::format::IU_PER_MM) as i32),
                (ShapeKind::Bezier, "pts") => {
                    for (ii, point) in child_lists(child).enumerate() {
                        let point = point?;
                        if point.name() != "xy" {
                            return Err(parse_err(point.span.start, "Expecting xy"));
                        }
                        let xy = xy_arg(point, 0)?;
                        match ii {
                            0 => shape.start = xy,
                            1 => shape.bezier_c1 = xy,
                            2 => shape.bezier_c2 = xy,
                            3 => shape.end = xy,
                            _ => return Err(parse_err(point.span.start, "Unexpected control point")),
                        }
                    }
                }
                (_, "stroke") => {
                    parse_stroke(child, &mut stroke)?;
                    shape.stroke = stroke;
                }
                (_, "fill") => {
                    shape.fill = parse_fill(child)?;
                    fixup_sch_fill_mode(&mut shape.fill, &shape.stroke);
                }
                (_, "uuid") => shape.uuid = self.r.plain_kiid(child, 0)?,
                (ShapeKind::Arc | ShapeKind::Bezier | ShapeKind::EllipseArc, _) if parse_line_ending(child, &mut shape.endings)? => {}
                _ => return Err(parse_err(child.span.start, format!("Unexpected {} in {}", child.name(), list.name()))),
            }
        }
        match kind {
            ShapeKind::Arc => shape.set_arc_geometry(start, mid, end),
            ShapeKind::Circle => {
                shape.start = center;
                shape.end = V2::new(center.x + radius, center.y);
            }
            ShapeKind::Ellipse | ShapeKind::EllipseArc => shape.update_ellipse_ends(),
            _ => {}
        }
        Ok(shape)
    }

    pub(super) fn parse_rule_area(&mut self, list: &List<'_>) -> R<RuleArea> {
        let mut area = RuleArea {
            polyline: Shape::new(ShapeKind::Poly, Kiid::random()),
            excluded_from_sim: false,
            excluded_from_bom: false,
            excluded_from_board: false,
            dnp: false,
        };
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "polyline" => area.polyline = self.parse_sch_poly_line(child)?,
                "exclude_from_sim" => area.excluded_from_sim = bool_arg(child, 0)?,
                "in_bom" => area.excluded_from_bom = !bool_arg(child, 0)?,
                "on_board" => area.excluded_from_board = !bool_arg(child, 0)?,
                "dnp" => area.dnp = bool_arg(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting exclude_from_sim, on_board, in_bom, dnp, or polyline")),
            }
        }
        Ok(area)
    }

    pub(super) fn parse_sch_text(&mut self, list: &List<'_>) -> R<SchItem> {
        let kind = match list.name() {
            "text" => None,
            "label" => Some(LabelKind::Local),
            "global_label" => Some(LabelKind::Global),
            "hierarchical_label" => Some(LabelKind::Hierarchical),
            _ => Some(LabelKind::Directive),
        };
        let mut text = Text::new(Kiid::random());
        let mut label = kind.map(Label::new);
        let value = string_arg(list, 0)?;
        match &mut label {
            Some(label) => label.text.text = value,
            None => text.text.text = value,
        }
        for node in &list.args()[1..] {
            let child = expect_list(node)?;
            match child.name() {
                "exclude_from_sim" => {
                    let excluded = bool_arg(child, 0)?;
                    if label.is_none() {
                        text.excluded_from_sim = excluded;
                    }
                }
                "at" => {
                    let position = xy_arg(child, 0)?;
                    let angle = keep_upright(f64_arg(child, 2)?);
                    match &mut label {
                        Some(label) => {
                            let delta = position - label.text.pos;
                            label.text.pos = position;
                            for field in &mut label.fields {
                                field.text.pos += delta;
                            }
                            let spin = if angle == 90.0 { SpinStyle::Up } else { SpinStyle::Right };
                            let center = label.centers_vertically();
                            set_spin_style(&mut label.text, spin, center);
                        }
                        None => {
                            text.text.pos = position;
                            text.text.angle = angle;
                        }
                    }
                }
                "shape" => {
                    let Some(label) = label.as_mut().filter(|l| l.kind != LabelKind::Local) else {
                        return Err(parse_err(child.span.start, "Unexpected shape"));
                    };
                    label.shape = match child.args().first().and_then(token) {
                        Some("input") => LabelShape::Input,
                        Some("output") => LabelShape::Output,
                        Some("bidirectional") => LabelShape::Bidi,
                        Some("tri_state") => LabelShape::TriState,
                        Some("passive") => LabelShape::Unspecified,
                        Some("dot") => LabelShape::Dot,
                        Some("round") => LabelShape::Round,
                        Some("diamond") => LabelShape::Diamond,
                        Some("rectangle") => LabelShape::Rectangle,
                        _ => {
                            return Err(parse_err(
                                child.span.start,
                                "Expecting input, output, bidirectional, tri_state, passive, dot, round, diamondor rectangle",
                            ));
                        }
                    };
                }
                "length" => {
                    let Some(label) = label.as_mut().filter(|l| l.kind == LabelKind::Directive) else {
                        return Err(parse_err(child.span.start, "Unexpected length"));
                    };
                    label.pin_length = iu_arg(child, 0)?;
                }
                "fields_autoplaced" => {
                    if maybe_absent_bool(node, true)?
                        && let Some(label) = &mut label
                    {
                        label.fields_autoplaced = true;
                    }
                }
                "effects" => {
                    let target = match &mut label {
                        Some(label) => &mut label.text,
                        None => &mut text.text,
                    };
                    self.r.parse_eda_text(child, target, true, true)?;
                    target.visible = true;
                }
                "iref" => {
                    if let Some(label) = label.as_mut().filter(|l| l.kind == LabelKind::Global) {
                        let position = xy_arg(child, 0)?;
                        if let Some(field) = label.fields.iter_mut().find(|f| f.id == FieldId::IntersheetRefs) {
                            field.text.pos = position;
                            field.text.visible = true;
                        }
                    }
                }
                "uuid" => {
                    let uuid = self.r.kiid(child, 0)?;
                    match &mut label {
                        Some(label) => label.uuid = uuid,
                        None => text.uuid = uuid,
                    }
                }
                "property" => {
                    let Some(label) = &mut label else {
                        return Err(parse_err(child.span.start, "Unexpected property"));
                    };
                    let parent = if label.kind == LabelKind::Global { FieldParent::GlobalLabel } else { FieldParent::Label };
                    let field = self.parse_sch_field(child, parent, label.next_field_ordinal(), None)?;
                    let existing = (label.kind == LabelKind::Global && field.id.is_mandatory())
                        .then(|| label.fields.iter().position(|f| f.id == field.id))
                        .flatten();
                    match existing {
                        Some(at) => label.fields[at] = field,
                        None => label.fields.push(field),
                    }
                }
                _ => return Err(parse_err(child.span.start, "Expecting at, shape, iref, uuid or effects")),
            }
        }
        Ok(match label {
            Some(mut label) => {
                if label.fields.is_empty() {
                    label.fields_autoplaced = true;
                }
                SchItem::Label(label)
            }
            None => SchItem::Text(text),
        })
    }

    pub(super) fn parse_text_box(&mut self, list: &List<'_>, cell: bool) -> R<TextBox> {
        let mut text_box = if cell { TextBox::new_cell(Kiid::random()) } else { TextBox::new(TextBoxLayer::Notes, Kiid::random()) };
        text_box.text.text = string_arg(list, 0)?;
        let (mut pos, mut end, mut size, mut found_margins) = (V2::ZERO, None, None, false);
        let mut stroke = default_stroke();
        for child in child_lists_from(list, 1) {
            let child = child?;
            match child.name() {
                "exclude_from_sim" => text_box.excluded_from_sim = bool_arg(child, 0)?,
                "start" => pos = xy_arg(child, 0)?,
                "end" => end = Some(xy_arg(child, 0)?),
                "at" => {
                    pos = xy_arg(child, 0)?;
                    text_box.text.angle = f64_arg(child, 2)?;
                }
                "size" => size = Some(xy_arg(child, 0)?),
                "span" if cell => text_box.span = Some((int_arg(child, 0)?, int_arg(child, 1)?)),
                "stroke" => {
                    parse_stroke(child, &mut stroke)?;
                    text_box.stroke = stroke;
                }
                "fill" => {
                    text_box.fill = parse_fill(child)?;
                    fixup_sch_fill_mode(&mut text_box.fill, &text_box.stroke);
                }
                "margins" => {
                    text_box.margins = [iu_arg(child, 0)?, iu_arg(child, 1)?, iu_arg(child, 2)?, iu_arg(child, 3)?];
                    found_margins = true;
                }
                "effects" => self.r.parse_eda_text(child, &mut text_box.text, false, true)?,
                "uuid" => text_box.uuid = self.r.plain_kiid(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting at, size, stroke, fill, effects or uuid")),
            }
        }
        place_text_box(list, &mut text_box, pos, end, size, found_margins)?;
        Ok(text_box)
    }

    pub(super) fn parse_table(&mut self, list: &List<'_>) -> R<Table> {
        let line_width = default_line_width();
        let mut border_stroke = Stroke::new(line_width, LineStyle::Default);
        let mut separators_stroke = Stroke::new(line_width, LineStyle::Default);
        let mut table = Table::new(line_width);
        for child in child_lists(list) {
            let child = child?;
            match child.name() {
                "column_count" => table.column_count = int_arg(child, 0)?,
                "column_widths" => {
                    for col in 0..child.args().len() {
                        table.column_widths.insert(col as i32, iu_arg(child, col)?);
                    }
                }
                "row_heights" => {
                    for row in 0..child.args().len() {
                        table.row_heights.insert(row as i32, iu_arg(child, row)?);
                    }
                }
                "cells" => {
                    for cell in lists_named(child, 0, "table_cell") {
                        let cell = cell?;
                        table.cells.push(self.parse_text_box(cell, true)?);
                    }
                }
                "border" => {
                    for entry in child_lists(child) {
                        let entry = entry?;
                        match entry.name() {
                            "external" => table.stroke_external = bool_arg(entry, 0)?,
                            "header" => table.stroke_header_separator = bool_arg(entry, 0)?,
                            "stroke" => {
                                parse_stroke(entry, &mut border_stroke)?;
                                table.border_stroke = border_stroke;
                            }
                            _ => return Err(parse_err(entry.span.start, "Expecting external, header or stroke")),
                        }
                    }
                }
                "separators" => {
                    for entry in child_lists(child) {
                        let entry = entry?;
                        match entry.name() {
                            "rows" => table.stroke_rows = bool_arg(entry, 0)?,
                            "cols" => table.stroke_columns = bool_arg(entry, 0)?,
                            "stroke" => {
                                parse_stroke(entry, &mut separators_stroke)?;
                                table.separators_stroke = separators_stroke;
                            }
                            _ => return Err(parse_err(entry.span.start, "Expecting rows, cols, or stroke")),
                        }
                    }
                }
                "uuid" => table.uuid = self.r.kiid(child, 0)?,
                _ => {
                    return Err(parse_err(
                        child.span.start,
                        "Expecting columns, col_widths, row_heights, border, separators, uuid, header or cells",
                    ));
                }
            }
        }
        if table.cells.is_empty() {
            return Err(parse_err(list.span.start, "Invalid table: no cells defined"));
        }
        Ok(table)
    }

    pub(super) fn parse_bus_alias(&mut self, list: &List<'_>) -> R<BusAlias> {
        let convert = |text: String| if self.r.version < 20210621 { convert_to_new_overbar_notation(&text) } else { text };
        let name = convert(string_arg(list, 0)?);
        let members_list = list.args().get(1).map(expect_list).transpose()?.filter(|m| m.name() == "members");
        let members_list = members_list.ok_or_else(|| parse_err(list.span.start, "Expecting members"))?;
        let mut members = Vec::new();
        for index in 0..members_list.args().len() {
            members.push(convert(string_arg(members_list, index)?));
        }
        Ok(BusAlias { name, members })
    }

    pub(super) fn parse_group(&mut self, list: &List<'_>) -> R<()> {
        let mut info = GroupInfo { name: String::new(), uuid: Kiid::random(), lib_id: None, members: Vec::new() };
        let args = list.args();
        let mut first_list = args.len();
        for (index, node) in args.iter().enumerate() {
            match node.as_atom() {
                Some(atom) if atom.quoted => info.name = atom.text().into_owned(),
                Some(_) => return Err(parse_err(node.span().start, "Expecting group name or locked")),
                None => {
                    first_list = index;
                    break;
                }
            }
        }
        for node in &args[first_list..] {
            let child = expect_list(node)?;
            match child.name() {
                "uuid" => info.uuid = self.r.kiid(child, 0)?,
                "lib_id" => {
                    let name = string_arg(child, 0)?.replace("{slash}", "/");
                    let lib_id = LibId::parse(&name).map_err(|at| {
                        let bad = name[at..].chars().next().unwrap_or(' ');
                        parse_err(child.span.start, format!("Group library link {name} contains invalid character '{bad}'"))
                    })?;
                    info.lib_id = Some(lib_id);
                }
                "members" => {
                    for member in child.args() {
                        let atom = member.as_atom().ok_or_else(|| parse_err(member.span().start, "Expecting member uuid"))?;
                        info.members.push(super::common::kiid_from_string(atom.raw));
                    }
                }
                _ => return Err(parse_err(child.span.start, "Expecting uuid, lib_id, members")),
            }
        }
        self.groups.push(info);
        Ok(())
    }

    pub(super) fn resolve_groups(&mut self, screen: &mut Screen) {
        let first_group = screen.items.len();
        for info in &self.groups {
            screen.items.push(SchItem::Group(Group {
                name: info.name.clone(),
                uuid: info.uuid,
                design_block: info.lib_id.clone().filter(LibId::is_valid),
                members: Vec::new(),
            }));
        }
        let find = |items: &[SchItem], uuid: Kiid| items.iter().position(|item| item.uuid() == uuid);
        let mut parent: Vec<Option<usize>> = vec![None; screen.items.len()];
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); screen.items.len()];
        for info in &self.groups {
            let Some(group) = find(&screen.items, info.uuid).filter(|&at| matches!(screen.items[at], SchItem::Group(_))) else {
                continue;
            };
            for &member_uuid in &info.members {
                let Some(member) = find(&screen.items, member_uuid) else { continue };
                if member == group || members[member].contains(&group) {
                    continue;
                }
                if let Some(old) = parent[member] {
                    members[old].retain(|&m| m != member);
                }
                if !members[group].contains(&member) {
                    members[group].push(member);
                }
                parent[member] = Some(group);
            }
        }
        let uuids: Vec<Kiid> = screen.items.iter().map(SchItem::uuid).collect();
        for (index, item) in screen.items.iter_mut().enumerate().skip(first_group) {
            if let SchItem::Group(group) = item {
                group.members = members[index].iter().map(|&m| uuids[m]).collect();
            }
        }
    }
}
