// Port of KiCad 10.0.8 the Move and GetPosition methods of pcbnew/footprint.cpp, pcbnew/pcb_track.h,
// pcbnew/pcb_shape.cpp, pcbnew/pcb_text.h, pcbnew/pcb_textbox.cpp, pcbnew/pcb_dimension.cpp, pcbnew/pcb_target.h,
// pcbnew/pcb_reference_image.cpp, pcbnew/pcb_table.cpp, pcbnew/pcb_barcode.cpp, pcbnew/pcb_point.h, pcbnew/zone.cpp,
// pcbnew/pcb_generator.cpp and pcbnew/generators/pcb_tuning_pattern.h, with common/eda_text.cpp (Offset).

use std::collections::HashMap;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::generator::Generator;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::out::{CTL_FOR_BOARD, Out};
use crate::pcb::point::Point;
use crate::pcb::shape::{EdaShape, ShapeType, poly_set_move};
use crate::pcb::text::{EdaText, FieldId};
use crate::pcb::textbox::TextBox;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;
use crate::sexpr::FormatMode;

pub const KINDS: &[&str] = &[
    "footprint",
    "gr_line",
    "gr_rect",
    "gr_arc",
    "gr_circle",
    "gr_poly",
    "gr_curve",
    "gr_ellipse",
    "gr_ellipse_arc",
    "gr_text",
    "gr_text_box",
    "dimension",
    "target",
    "image",
    "table",
    "barcode",
    "point",
    "segment",
    "arc",
    "via",
    "zone",
    "group",
    "generated",
];

#[derive(Debug, Clone, PartialEq)]
pub enum BoardItem {
    Footprint(Footprint),
    Drawing(Drawing),
    Track(BoardTrack),
    Zone(Zone),
    Point(Point),
    Group(Group),
    Generator(Generator),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoardRef<'a> {
    Footprint(&'a Footprint),
    Drawing(&'a Drawing),
    Track(&'a BoardTrack),
    Zone(&'a Zone),
    Point(&'a Point),
    Group(&'a Group),
    Generator(&'a Generator),
}

impl BoardItem {
    pub fn as_ref(&self) -> BoardRef<'_> {
        match self {
            BoardItem::Footprint(item) => BoardRef::Footprint(item),
            BoardItem::Drawing(item) => BoardRef::Drawing(item),
            BoardItem::Track(item) => BoardRef::Track(item),
            BoardItem::Zone(item) => BoardRef::Zone(item),
            BoardItem::Point(item) => BoardRef::Point(item),
            BoardItem::Group(item) => BoardRef::Group(item),
            BoardItem::Generator(item) => BoardRef::Generator(item),
        }
    }

    pub fn members(&self) -> Option<&Vec<Kiid>> {
        match self {
            BoardItem::Group(group) => Some(&group.members),
            BoardItem::Generator(generator) => Some(&generator.members),
            _ => None,
        }
    }

    pub fn members_mut(&mut self) -> Option<&mut Vec<Kiid>> {
        match self {
            BoardItem::Group(group) => Some(&mut group.members),
            BoardItem::Generator(generator) => Some(&mut generator.members),
            _ => None,
        }
    }
}

impl BoardRef<'_> {
    pub fn uuid(self) -> Kiid {
        match self {
            BoardRef::Footprint(footprint) => footprint.uuid,
            BoardRef::Drawing(drawing) => drawing.uuid(),
            BoardRef::Track(track) => track.uuid(),
            BoardRef::Zone(zone) => zone.uuid,
            BoardRef::Point(point) => point.uuid,
            BoardRef::Group(group) => group.uuid,
            BoardRef::Generator(generator) => generator.uuid,
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            BoardRef::Footprint(_) => "footprint",
            BoardRef::Drawing(drawing) => match drawing {
                Drawing::Shape(shape) => match shape.base.shape {
                    ShapeType::Segment => "gr_line",
                    ShapeType::Rectangle => "gr_rect",
                    ShapeType::Arc => "gr_arc",
                    ShapeType::Circle => "gr_circle",
                    ShapeType::Poly => "gr_poly",
                    ShapeType::Bezier => "gr_curve",
                    ShapeType::Ellipse => "gr_ellipse",
                    ShapeType::EllipseArc => "gr_ellipse_arc",
                },
                Drawing::Text(_) => "gr_text",
                Drawing::Dimension(_) => "dimension",
                Drawing::Target(_) => "target",
                Drawing::TextBox(_) => "gr_text_box",
                Drawing::ReferenceImage(_) => "image",
                Drawing::Table(_) => "table",
                Drawing::Barcode(_) => "barcode",
            },
            BoardRef::Track(BoardTrack::Track(track)) if track.mid.is_some() => "arc",
            BoardRef::Track(BoardTrack::Track(_)) => "segment",
            BoardRef::Track(BoardTrack::Via(_)) => "via",
            BoardRef::Zone(_) => "zone",
            BoardRef::Point(_) => "point",
            BoardRef::Group(_) => "group",
            BoardRef::Generator(_) => "generated",
        }
    }
}

pub fn move_item(item: &mut BoardItem, delta: V2) {
    match item {
        BoardItem::Footprint(footprint) => move_footprint(footprint, delta),
        BoardItem::Drawing(drawing) => move_drawing(drawing, delta),
        BoardItem::Track(BoardTrack::Track(track)) => {
            track.start += delta;
            if let Some(mid) = &mut track.mid {
                *mid += delta;
            }
            track.end += delta;
        }
        BoardItem::Track(BoardTrack::Via(via)) => via.pos += delta,
        BoardItem::Zone(zone) => move_zone(zone, delta),
        BoardItem::Point(point) => point.pos += delta,
        BoardItem::Group(_) => {}
        BoardItem::Generator(generator) => {
            let pattern = &mut generator.pattern;
            pattern.origin += delta;
            pattern.end += delta;
            for chain in [&mut pattern.base_line, &mut pattern.base_line_coupled].into_iter().flatten() {
                chain.translate(delta);
            }
        }
    }
}

pub(crate) fn pad_owner(design: &super::design::Design, id: Kiid) -> Option<Kiid> {
    design.board.as_ref()?;
    design.holders_of(id).find_map(|item| match item {
        BoardRef::Footprint(footprint) if footprint.pads.iter().any(|pad| pad.uuid == id) => Some(footprint.uuid),
        _ => None,
    })
}

pub(crate) fn move_pad(footprint: &mut Footprint, id: Kiid, delta: V2) {
    if let Some(pad) = footprint.pads.iter_mut().find(|pad| pad.uuid == id) {
        pad.pos += delta;
    }
}

pub(crate) fn move_footprint(footprint: &mut Footprint, delta: V2) {
    if delta == V2::ZERO {
        return;
    }
    footprint.pos += delta;
    for field in &mut footprint.fields {
        offset(&mut field.text.base, delta);
    }
    for pad in &mut footprint.pads {
        pad.pos += delta;
    }
    for zone in &mut footprint.zones {
        move_zone(zone, delta);
    }
    for drawing in &mut footprint.drawings {
        move_drawing(drawing, delta);
    }
    for point in &mut footprint.points {
        point.pos += delta;
    }
}

pub(crate) fn move_drawing(drawing: &mut Drawing, delta: V2) {
    match drawing {
        Drawing::Shape(shape) => shape.base.move_by(delta),
        Drawing::Text(text) => offset(&mut text.base, delta),
        Drawing::Dimension(dimension) => {
            offset(&mut dimension.text.base, delta);
            dimension.start += delta;
            dimension.end += delta;
            dimension.update();
        }
        Drawing::Target(target) => target.pos += delta,
        Drawing::TextBox(text_box) => move_text_box(text_box, delta),
        Drawing::ReferenceImage(image) => image.pos += delta,
        Drawing::Table(table) => {
            for cell in &mut table.cells {
                move_text_box(&mut cell.textbox, delta);
            }
        }
        Drawing::Barcode(barcode) => barcode.pos += delta,
    }
}

pub(crate) fn move_text_box(text_box: &mut TextBox, delta: V2) {
    text_box.shape.move_by(delta);
    offset(&mut text_box.text, delta);
}

pub(crate) fn move_zone(zone: &mut Zone, delta: V2) {
    for chain in &mut zone.outline {
        chain.translate(delta);
    }
    for fill in zone.fills.values_mut() {
        for chain in &mut fill.outlines {
            chain.translate(delta);
        }
    }
}

pub(super) fn offset(text: &mut EdaText, delta: V2) {
    if delta == V2::ZERO {
        return;
    }
    text.pos += delta;
    if let Some(cache) = &mut text.render_cache {
        for glyph in &mut cache.glyphs {
            poly_set_move(glyph, delta);
        }
    }
}

pub fn position(item: BoardRef) -> Option<V2> {
    match item {
        BoardRef::Footprint(footprint) => Some(footprint.pos),
        BoardRef::Drawing(drawing) => match drawing {
            Drawing::Shape(shape) => shape_position(&shape.base),
            Drawing::Text(text) => Some(text.base.pos),
            Drawing::Dimension(dimension) => Some(dimension.start),
            Drawing::Target(target) => Some(target.pos),
            Drawing::TextBox(text_box) => shape_position(&text_box.shape),
            Drawing::ReferenceImage(image) => Some(image.pos),
            Drawing::Table(table) => table.cells.first().and_then(|cell| shape_position(&cell.textbox.shape)),
            Drawing::Barcode(barcode) => Some(barcode.pos),
        },
        BoardRef::Track(BoardTrack::Track(track)) => Some(track.start),
        BoardRef::Track(BoardTrack::Via(via)) => Some(via.pos),
        BoardRef::Zone(zone) => zone.outline.first().and_then(|chain| chain.points.first().copied()),
        BoardRef::Point(point) => Some(point.pos),
        BoardRef::Group(_) => None,
        BoardRef::Generator(generator) => Some(generator.pattern.origin),
    }
}

pub(super) fn shape_position(shape: &EdaShape) -> Option<V2> {
    match shape.shape {
        ShapeType::Arc | ShapeType::EllipseArc => Some(shape.arc_center),
        ShapeType::Poly => shape.poly.iter().flatten().find_map(|chain| chain.points.first().copied()),
        _ => Some(shape.start),
    }
}

pub fn label(item: BoardRef, board: &Board) -> String {
    let text = match item {
        BoardRef::Footprint(footprint) => {
            let field = |id| footprint.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.base.text.as_str());
            format!("{} {}", field(FieldId::Reference), field(FieldId::Value))
        }
        BoardRef::Drawing(Drawing::Text(text)) => text.base.text.clone(),
        BoardRef::Drawing(Drawing::TextBox(text_box)) => text_box.text.text.clone(),
        BoardRef::Drawing(Drawing::Dimension(dimension)) => dimension.text.base.text.clone(),
        BoardRef::Drawing(Drawing::Barcode(barcode)) => barcode.text.clone(),
        BoardRef::Track(BoardTrack::Track(track)) => board.net_name(track.net).to_string(),
        BoardRef::Track(BoardTrack::Via(via)) => board.net_name(via.net).to_string(),
        BoardRef::Zone(zone) if !zone.name.is_empty() => zone.name.clone(),
        BoardRef::Zone(zone) => board.net_name(zone.net).to_string(),
        BoardRef::Group(group) => group.name.clone(),
        _ => String::new(),
    };
    match text.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

pub fn ids(item: BoardRef) -> Vec<Kiid> {
    let mut ids = vec![item.uuid()];
    each_child_id(item, |id| ids.push(id));
    ids
}

pub fn each_child_id(item: BoardRef, mut child: impl FnMut(Kiid)) {
    match item {
        BoardRef::Footprint(footprint) => {
            footprint.fields.iter().for_each(|field| child(field.text.uuid));
            footprint.pads.iter().for_each(|pad| child(pad.uuid));
            for drawing in &footprint.drawings {
                child(drawing.uuid());
                if let Drawing::Table(table) = drawing {
                    table.cells.iter().for_each(|cell| child(cell.textbox.uuid));
                }
            }
            footprint.zones.iter().for_each(|zone| child(zone.uuid));
            footprint.points.iter().for_each(|point| child(point.uuid));
            footprint.groups.iter().for_each(|group| child(group.uuid));
        }
        BoardRef::Drawing(Drawing::Table(table)) => table.cells.iter().for_each(|cell| child(cell.textbox.uuid)),
        _ => {}
    }
}

pub fn parse_text(board: &Board, text: &str) -> Result<(Vec<BoardItem>, Vec<String>), String> {
    let source = format!("(items\n{text}\n)");
    let tree = crate::sexpr::parse(&source).map_err(|error| error.to_string())?;
    for node in tree.args() {
        let Some(list) = node.as_list() else {
            return Err("the text holds an atom outside an item".to_string());
        };
        if !KINDS.contains(&list.name()) {
            return Err(format!("`{}` is not a board item", list.name()));
        }
    }
    let parsed = crate::pcb::parse_board_items(board, text).map_err(|error| error.to_string())?;
    let mut items: Vec<BoardItem> = Vec::new();
    items.extend(parsed.footprints.into_iter().map(|footprint| BoardItem::Footprint(footprint.into_inner())));
    items.extend(parsed.drawings.into_inner().into_iter().map(BoardItem::Drawing));
    items.extend(parsed.tracks.into_inner().into_iter().map(BoardItem::Track));
    items.extend(parsed.zones.into_iter().map(|zone| BoardItem::Zone(zone.into_inner())));
    items.extend(parsed.points.into_iter().map(BoardItem::Point));
    items.extend(parsed.groups.into_iter().map(BoardItem::Group));
    items.extend(parsed.generators.into_iter().map(BoardItem::Generator));
    Ok((items, parsed.nets))
}

pub fn write_item(board: &Board, item: BoardRef) -> String {
    write_item_with_nets(board, &board.nets, item)
}

pub fn write_item_with_nets(board: &Board, nets: &[String], item: BoardRef) -> String {
    let mut out = Out::new(CTL_FOR_BOARD, Some(board.copper_layer_count), nets);
    out.board_layers = Some(board.enabled_layers);
    out.board = Some(board);
    out.print("(kicad_pcb");
    format_ref(&mut out, board, item);
    out.print(")");
    let written = out.w.finish(FormatMode::Normal);
    let lines: Vec<&str> = written.lines().collect();
    let inner = &lines[1..lines.len().saturating_sub(1).max(1)];
    inner.iter().map(|line| format!("{}\n", line.strip_prefix('\t').unwrap_or(line))).collect()
}

pub(super) fn format_ref(out: &mut Out, board: &Board, item: BoardRef) {
    let cu_stack = board.enabled_layers.cu_stack();
    match item {
        BoardRef::Footprint(footprint) => out.format_footprint(footprint, Some(&cu_stack)),
        BoardRef::Drawing(drawing) => match drawing {
            Drawing::Shape(shape) => out.format_shape(shape, None),
            Drawing::Text(text) => out.format_text(text, None, None, false),
            Drawing::Dimension(dimension) => out.format_dimension(dimension),
            Drawing::Target(target) => out.format_target(target),
            Drawing::TextBox(text_box) => out.format_text_box(text_box, None),
            Drawing::ReferenceImage(image) => out.format_reference_image(image),
            Drawing::Table(table) => out.format_table(table, None),
            Drawing::Barcode(barcode) => out.format_barcode(barcode),
        },
        BoardRef::Track(track) => out.format_track(track, &cu_stack),
        BoardRef::Zone(zone) => out.format_zone(zone),
        BoardRef::Point(point) => out.format_point(point),
        BoardRef::Group(group) => out.format_groups(std::slice::from_ref(group), &HashMap::new()),
        BoardRef::Generator(generator) => out.format_generators(std::slice::from_ref(generator), &HashMap::new()),
    }
}
