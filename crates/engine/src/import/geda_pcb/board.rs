// Port of KiCad 10.0.8 pcbnew/pcb_io/geda/pcb_io_geda.cpp: LoadBoard, mapLayer, parseVia, parseElement, parseLayer and
// parseNetList.

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::drawing_sheet::{PageInfo, PageSizeType};
use crate::core::pcb_item::BoardItem;
use crate::core::pcb_transform::{flip_item, FlipContext};
use crate::geom::shape::FlipDirection;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::text::{FieldId, Text};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_180, ANGLE_360};
use crate::pcb::units::{ki_round, IU_PER_MILS};
use crate::pcb::zone::Zone;
use crate::pcb::board_connected_item::ORPHANED;

use super::parameters::{parse_int, parse_parameters, test_flags, LineReader, NEW_GPCB_UNIT_CONV, OLD_GPCB_UNIT_CONV};

const TEXT_DEFAULT_SIZE: f64 = 40.0 * IU_PER_MILS;

type R<T> = Result<T, IoError>;

pub(super) fn is_keyword(token: &str, keyword: &str) -> bool {
    token.eq_ignore_ascii_case(keyword)
}

pub(super) fn unit_for(parameters: &[String], current: f64) -> f64 {
    match parameters {
        [_, bracket, _, _, ..] => if bracket == "(" { OLD_GPCB_UNIT_CONV } else { NEW_GPCB_UNIT_CONV },
        _ => current,
    }
}

fn parse_point(x: &str, y: &str, conv_unit: f64) -> R<V2> {
    Ok(V2::new(parse_int(x, conv_unit)?, parse_int(y, conv_unit)?))
}

fn to_long(text: &str) -> Option<i64> {
    crate::import::geda::wx::to_long(text)
}

fn map_layer(geda_layer: i32, layer_name: &str) -> PcbLayerId {
    let name = layer_name.to_lowercase();
    let bottom = name.contains("solder") || name.contains("bottom");
    if name.contains("outline") || name.contains("route") {
        return EDGE_CUTS;
    }
    if name.contains("silk") {
        return if bottom { B_SILKS } else { F_SILKS };
    }
    if name.contains("mask") {
        return if bottom { B_MASK } else { F_MASK };
    }
    if name.contains("paste") {
        return if bottom { B_PASTE } else { F_PASTE };
    }
    if name.contains("fab") {
        return F_FAB;
    }
    if name.contains("component") || name.contains("top") || (geda_layer == 1 && !name.contains("solder")) {
        return F_CU;
    }
    if bottom || geda_layer == 2 {
        return B_CU;
    }
    if (3..=16).contains(&geda_layer) {
        let inner = geda_layer - 3;
        if inner < 14 {
            return PcbLayerId(IN1_CU.0 + 2 * inner);
        }
    }
    F_CU
}

pub(super) fn set_field_text(footprint: &mut Footprint, id: FieldId, text: &str) {
    let field = footprint.fields.iter_mut().find(|field| field.id == id).expect("mandatory fields exist");
    field.text.base.text = text.to_string();
}

pub(super) fn field_is_empty(footprint: &Footprint, id: FieldId) -> bool {
    footprint.field(id).text.base.text.is_empty()
}

fn parse_via(board: &mut Board, parameters: &[String], conv_unit: f64) -> R<()> {
    let [_, _, x, y, thickness, _, _, drill, _, _, ..] = parameters else {
        return Err(IoError::new(format!("Via token contains {} parameters, expected at least 10.", parameters.len())));
    };
    let mut via = Via::new();
    via.pos = parse_point(x, y, conv_unit)?;
    let thickness = parse_int(thickness, conv_unit)?;
    let drill = parse_int(drill, conv_unit)?;
    via.padstack.set_size(V2::new(thickness, thickness), F_CU);
    via.padstack.drill.size = V2::new(drill, drill);
    via.via_type = ViaType::Through;
    via.padstack.drill.start = F_CU;
    via.padstack.drill.end = B_CU;
    via.sanitize_layers(board.copper_layer_count);
    via.net = ORPHANED;
    board.tracks.push(BoardTrack::Via(via));
    Ok(())
}

fn set_local_solder_mask_margin(pad: &mut Pad, margin: i32) {
    pad.padstack.solder_mask_margin = Some(margin);
    pad.padstack.back_solder_mask_margin = Some(margin);
}

pub(super) fn element_line([_, _, x1, y1, x2, y2, width, _]: &[String; 8], conv_unit: f64, footprint: &Footprint) -> R<Shape> {
    let mut shape = Shape::new(ShapeType::Segment);
    shape.set_layer(F_SILKS);
    shape.base.start = parse_point(x1, y1, conv_unit)?;
    shape.base.end = parse_point(x2, y2, conv_unit)?;
    shape.base.stroke = Stroke::new(parse_int(width, conv_unit)?, LineStyle::Solid);
    shape.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
    shape.base.move_by(footprint.pos);
    Ok(shape)
}

fn arc_geometry(shape: &mut Shape, centre: V2, radius: i32, start_tenths: i32, sweep_tenths: i32) {
    let start_angle = EdaAngle(f64::from(start_tenths) / 10.0) + ANGLE_180;
    let sweep_angle = EdaAngle(f64::from(sweep_tenths) / 10.0);
    if sweep_angle == -ANGLE_360 {
        shape.base.shape = ShapeType::Circle;
        shape.base.start = centre;
        shape.base.end = centre + V2::new(radius, 0);
    } else {
        let arc_start = rotate_point(V2::new(radius, 0), -start_angle);
        shape.base.arc_center = centre;
        shape.base.start = arc_start + centre;
        shape.base.set_arc_angle_and_end(sweep_angle, true);
    }
}

pub(super) fn element_arc([_, _, x, y, width, height, start, sweep, thickness, _]: &[String; 10], conv_unit: f64, footprint: &Footprint) -> R<Shape> {
    let mut shape = Shape::new(ShapeType::Arc);
    shape.set_layer(F_SILKS);
    let width = parse_int(width, conv_unit)?;
    let height = parse_int(height, conv_unit)?;
    let radius = width.wrapping_add(height) / 2;
    let centre = parse_point(x, y, conv_unit)?;
    let start = parse_int(start, -10.0)?;
    let sweep = parse_int(sweep, -10.0)?;
    arc_geometry(&mut shape, centre, radius, start, sweep);
    shape.base.stroke = Stroke::new(parse_int(thickness, conv_unit)?, LineStyle::Solid);
    shape.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
    shape.base.move_by(footprint.pos);
    Ok(shape)
}

pub(super) fn element_pad(board: &Board, parameters: &[String], conv_unit: f64, footprint: &Footprint) -> R<Option<Pad>> {
    let [_, _, x1, y1, x2, y2, width, optional @ .., number, flags, _] = parameters else { return Ok(None) };
    let mut pad = Pad::new(footprint.pos, board.copper_layer_count);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
    pad.set_attribute(PadAttrib::Smd);
    pad.padstack.layer_set = Lset::of(&[F_CU, F_MASK, F_PASTE]);
    if test_flags(flags, 0x0080, "onsolder") {
        pad.padstack.layer_set = Lset::of(&[B_CU, B_MASK, B_PASTE]);
    }
    pad.number = number.clone();
    let x1 = parse_int(x1, conv_unit)?;
    let x2 = parse_int(x2, conv_unit)?;
    let y1 = parse_int(y1, conv_unit)?;
    let y2 = parse_int(y2, conv_unit)?;
    let width = parse_int(width, conv_unit)?;
    let delta = V2::new(x2.wrapping_sub(x1), y2.wrapping_sub(y1));
    let angle = f64::from(delta.y).atan2(f64::from(delta.x));
    if let [clearance, mask_margin, _] = optional {
        let clearance = parse_int(clearance, conv_unit)?;
        pad.padstack.copper_layer_mut(F_CU).clearance = Some(clearance / 2);
        let mask_margin = parse_int(mask_margin, conv_unit)?;
        set_local_solder_mask_margin(&mut pad, mask_margin.wrapping_sub(width) / 2);
    }
    pad.set_orientation(EdaAngle::from_radians(-angle));
    let mut pad_pos = V2::new(x1.wrapping_add(x2) / 2, y1.wrapping_add(y2) / 2);
    pad.padstack.set_size(V2::new(delta.euclidean_norm().wrapping_add(width), width), F_CU);
    pad_pos += footprint.pos;
    pad.pos = pad_pos;
    if !test_flags(flags, 0x0100, "square") {
        let size = pad.padstack.copper_layer(F_CU).shape.size;
        pad.padstack.copper_layer_mut(F_CU).shape.shape = if size.x == size.y { PadShape::Circle } else { PadShape::Oval };
    }
    let size = pad.padstack.copper_layer(F_CU).shape.size;
    Ok((size.x > 0 && size.y > 0).then_some(pad))
}

pub(super) fn element_pin(board: &Board, parameters: &[String], conv_unit: f64, footprint: &Footprint) -> R<Option<Pad>> {
    let [_, _, x, y, pad_size, optional @ .., number, flags, _] = parameters else { return Ok(None) };
    let mut pad = Pad::new(footprint.pos, board.copper_layer_count);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
    pad.padstack.layer_set = Lset::all_cu().or(Lset::of(&[F_SILKS, F_MASK, B_MASK]));
    if test_flags(flags, 0x0100, "square") {
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
    }
    pad.number = number.clone();
    let mut pad_pos = parse_point(x, y, conv_unit)?;
    let pad_size = parse_int(pad_size, conv_unit)?;
    pad.padstack.set_size(V2::new(pad_size, pad_size), F_CU);
    let drill_size = if let [clearance, mask_margin, drill_size, _] = optional {
        let clearance = parse_int(clearance, conv_unit)?;
        pad.padstack.copper_layer_mut(F_CU).clearance = Some(clearance / 2);
        let mask_margin = parse_int(mask_margin, conv_unit)?;
        set_local_solder_mask_margin(&mut pad, mask_margin.wrapping_sub(pad_size) / 2);
        parse_int(drill_size, conv_unit)?
    } else {
        parse_int(optional.first().unwrap_or(number), conv_unit)?
    };
    pad.padstack.drill.size = V2::new(drill_size, drill_size);
    pad_pos += footprint.pos;
    pad.pos = pad_pos;
    let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
    if props.shape == PadShape::Circle && props.size.x != props.size.y {
        props.shape = PadShape::Oval;
    }
    Ok(Some(pad))
}

pub(super) fn set_element_texts(footprint: &mut Footprint, parameters: &[String]) {
    let (description, reference, value) = match parameters {
        [_, _, _, description, reference, value, _, _, _, _, _, ..] => (description, reference, Some(value)),
        [_, _, description, reference, ..] => (description, reference, None),
        _ => return,
    };
    footprint.lib_description.clone_from(description);
    set_field_text(footprint, FieldId::Reference, reference);
    if let Some(value) = value {
        set_field_text(footprint, FieldId::Value, value);
    }
}

fn parse_element(board: &Board, parameters: &[String], reader: &mut LineReader, conv_unit: f64) -> R<Footprint> {
    let mut conv_unit = conv_unit;
    let count = parameters.len();
    let mut footprint = Footprint::new();
    if !(10..=14).contains(&count) {
        return Err(IoError::new(format!("Element token contains {count} parameters.")));
    }
    set_element_texts(&mut footprint, parameters);
    if field_is_empty(&footprint, FieldId::Value) {
        set_field_text(&mut footprint, FieldId::Value, "VAL**");
    }
    if field_is_empty(&footprint, FieldId::Reference) {
        set_field_text(&mut footprint, FieldId::Reference, "REF**");
    }
    if let [_, _, _, _, _, _, mx, my, _, _, _, _, _, ..] = parameters {
        footprint.set_position(parse_point(mx, my, conv_unit)?);
    }
    while reader.read_line() {
        let parameters_here = parse_parameters(reader);
        let keyword = match parameters_here.first().map(String::as_str) {
            None | Some("(") => continue,
            Some(")") => break,
            Some(keyword) => keyword,
        };
        let here = parameters_here.len();
        conv_unit = unit_for(&parameters_here, conv_unit);
        if is_keyword(keyword, "ElementLine") {
            let Ok(line) = parameters_here.as_slice().try_into() else { continue };
            footprint.drawings.insert(0, Drawing::Shape(element_line(line, conv_unit, &footprint)?));
        } else if is_keyword(keyword, "ElementArc") {
            let Ok(arc) = parameters_here.as_slice().try_into() else { continue };
            footprint.drawings.insert(0, Drawing::Shape(element_arc(arc, conv_unit, &footprint)?));
        } else if is_keyword(keyword, "Pad") {
            if !(10..=13).contains(&here) {
                continue;
            }
            if let Some(pad) = element_pad(board, &parameters_here, conv_unit, &footprint)? {
                footprint.pads.insert(0, pad);
            }
        } else if is_keyword(keyword, "Pin") {
            if !(8..=12).contains(&here) {
                continue;
            }
            if let Some(pad) = element_pin(board, &parameters_here, conv_unit, &footprint)? {
                footprint.pads.insert(0, pad);
            }
        }
    }
    if parameters.get(2).is_some_and(|flags| flags.contains("onsolder")) {
        let centre = footprint.pos;
        let mut item = BoardItem::Footprint(footprint);
        flip_item(&mut item, centre, FlipDirection::TopBottom, &FlipContext::new(board));
        let BoardItem::Footprint(flipped) = item else { unreachable!("a flip keeps the item kind") };
        footprint = flipped;
    }
    crate::import::easyedapro::pcb_board::auto_position_fields(board, &mut footprint);
    Ok(footprint)
}

fn layer_line(board: &mut Board, parameters: &[String], conv_unit: f64, layer: PcbLayerId, is_copper: bool) -> R<()> {
    let [_, _, x1, y1, x2, y2, thickness, _, _, ..] = parameters else { return Ok(()) };
    let thickness = parse_int(thickness, conv_unit)?;
    let start = parse_point(x1, y1, conv_unit)?;
    let end = parse_point(x2, y2, conv_unit)?;
    if is_copper {
        board.tracks.push(BoardTrack::Track(Track {
            start,
            mid: None,
            end,
            width: thickness,
            layer,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: ORPHANED,
            locked: false,
            uuid: Kiid::random(),
        }));
    } else {
        let mut shape = Shape::new(ShapeType::Segment);
        shape.base.start = start;
        shape.base.end = end;
        shape.base.stroke = Stroke::new(thickness, LineStyle::Solid);
        shape.set_layer(layer);
        board.drawings.push(Drawing::Shape(shape));
    }
    Ok(())
}

fn layer_arc(board: &mut Board, parameters: &[String], conv_unit: f64, layer: PcbLayerId, is_copper: bool) -> R<()> {
    let [_, _, x, y, arc_width, arc_height, thickness, _, start_tenths, sweep_tenths, _, ..] = parameters else { return Ok(()) };
    let centre = parse_point(x, y, conv_unit)?;
    let arc_width = parse_int(arc_width, conv_unit)?;
    let arc_height = parse_int(arc_height, conv_unit)?;
    let thickness = parse_int(thickness, conv_unit)?;
    let radius = arc_width.wrapping_add(arc_height) / 2;
    let start_tenths = parse_int(start_tenths, -10.0)?;
    let sweep_tenths = parse_int(sweep_tenths, -10.0)?;
    if is_copper {
        let start_angle = EdaAngle(f64::from(start_tenths) / 10.0) + ANGLE_180;
        let sweep_angle = EdaAngle(f64::from(sweep_tenths) / 10.0);
        let at = |angle: EdaAngle| rotate_point(V2::new(radius, 0), angle) + centre;
        board.tracks.push(BoardTrack::Track(Track {
            start: at(-start_angle),
            mid: Some(at(-start_angle - EdaAngle(sweep_angle.0 / 2.0))),
            end: at(-start_angle - sweep_angle),
            width: thickness,
            layer,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: ORPHANED,
            locked: false,
            uuid: Kiid::random(),
        }));
    } else {
        let mut shape = Shape::new(ShapeType::Arc);
        shape.set_layer(layer);
        arc_geometry(&mut shape, centre, radius, start_tenths, sweep_tenths);
        shape.base.stroke = Stroke::new(thickness, LineStyle::Solid);
        board.drawings.push(Drawing::Shape(shape));
    }
    Ok(())
}

fn layer_polygon(board: &mut Board, reader: &mut LineReader, conv_unit: f64, layer: PcbLayerId) -> R<()> {
    let mut zone = Zone::new();
    zone.set_layer_set(Lset::of(&[layer]));
    zone.net = 0;
    zone.clearance = 0;
    zone.priority = 0;
    let mut chain = LineChain { closed: true, ..LineChain::default() };
    let mut parsing_points = false;
    while reader.read_line() {
        let parameters = parse_parameters(reader);
        match parameters.first().map(String::as_str) {
            Some(")") => break,
            Some("(") => {
                parsing_points = true;
                continue;
            }
            _ if !parsing_points => continue,
            _ => {}
        }
        let mut rest = parameters.as_slice();
        while let [first, after @ ..] = rest {
            rest = after;
            if first == "[" && let [x, y, after @ ..] = after {
                chain.append(parse_point(x, y, conv_unit)?);
                rest = after.get(1..).unwrap_or_default();
            }
        }
    }
    if chain.point_count() >= 3 {
        zone.outline = vec![chain];
        zone.is_filled = false;
        board.zones.push(zone.into());
    }
    Ok(())
}

fn layer_text(board: &mut Board, parameters: &[String], conv_unit: f64, layer: PcbLayerId) -> R<()> {
    let [_, _, x, y, direction, scale, content, _, ..] = parameters else { return Ok(()) };
    let mut text = Text::new_on_board();
    text.layer = layer;
    text.base.pos = parse_point(x, y, conv_unit)?;
    let direction = to_long(direction).unwrap_or(0);
    text.base.set_text_angle(EdaAngle(direction as f64 * 90.0));
    let scale = to_long(scale).unwrap_or(100);
    let size = ki_round(TEXT_DEFAULT_SIZE * scale as f64 / 100.0);
    text.base.set_text_size(V2::new(size, size));
    text.base.text.clone_from(content);
    board.drawings.push(Drawing::Text(Box::new(text)));
    Ok(())
}

fn parse_layer(board: &mut Board, parameters: &[String], reader: &mut LineReader, conv_unit: f64, copper_layers: &mut i32) -> R<()> {
    let [_, _, layer_number, layer_name, rest @ ..] = parameters else { return Ok(()) };
    let layer_number = to_long(layer_number).unwrap_or(0) as i32;
    let layer_name = if rest.is_empty() { "" } else { layer_name };
    let layer = map_layer(layer_number, layer_name);
    let is_copper = layer.is_copper();
    if is_copper && layer_number > *copper_layers {
        *copper_layers = layer_number;
    }
    let mut conv_unit = conv_unit;
    while reader.read_line() {
        let parameters = parse_parameters(reader);
        let keyword = match parameters.first().map(String::as_str) {
            None | Some("(") => continue,
            Some(")") => break,
            Some(keyword) => keyword,
        };
        conv_unit = unit_for(&parameters, conv_unit);
        if is_keyword(keyword, "Line") {
            layer_line(board, &parameters, conv_unit, layer, is_copper)?;
        } else if is_keyword(keyword, "Arc") {
            layer_arc(board, &parameters, conv_unit, layer, is_copper)?;
        } else if is_keyword(keyword, "Polygon") {
            layer_polygon(board, reader, conv_unit, layer)?;
        } else if is_keyword(keyword, "Text") {
            layer_text(board, &parameters, conv_unit, layer)?;
        }
    }
    Ok(())
}

fn parse_net_list(board: &mut Board, reader: &mut LineReader) {
    let by_reference: BTreeMap<String, usize> = board.footprints.iter().enumerate().map(|(index, footprint)| (footprint.reference().to_owned(), index)).collect();
    while reader.read_line() {
        let parameters = parse_parameters(reader);
        match parameters.first() {
            Some(keyword) if keyword == ")" => break,
            Some(keyword) if is_keyword(keyword, "Net") => {}
            _ => continue,
        }
        let net_name = if let [_, _, name, _, ..] = parameters.as_slice() { name.clone() } else { String::new() };
        let code = board.find_net_by_name(&net_name).unwrap_or_else(|| {
            board.nets.push(net_name);
            board.nets.len() as i32 - 1
        });
        while reader.read_line() {
            let net_parameters = parse_parameters(reader);
            let connect = match net_parameters.as_slice() {
                [keyword, ..] if keyword == ")" => break,
                [keyword, _, connect, _, ..] if is_keyword(keyword, "Connect") => connect,
                _ => continue,
            };
            if let Some((reference, pin_number)) = connect.rsplit_once('-')
                && let Some(&index) = by_reference.get(reference)
                && let Some(pad) = board.footprints[index].pads.iter_mut().find(|pad| pad.number == pin_number)
            {
                pad.net = code;
            }
        }
    }
}

pub(super) fn load_board(bytes: &[u8]) -> R<Board> {
    let mut board = Board::default();
    let mut reader = LineReader::new(bytes);
    let mut conv_unit = NEW_GPCB_UNIT_CONV;
    let mut copper_layers = 2;
    while reader.read_line() {
        let parameters = parse_parameters(&mut reader);
        let Some(keyword) = parameters.first() else { continue };
        conv_unit = unit_for(&parameters, conv_unit);
        if is_keyword(keyword, "PCB") {
            if let [_, _, _, width, height, ..] = parameters.as_slice() {
                let width = parse_int(width, conv_unit)?;
                let height = parse_int(height, conv_unit)?;
                let mut page = PageInfo::standard(PageSizeType::A3, false);
                page.set_width_mils(f64::from(width) / IU_PER_MILS);
                page.set_height_mils(f64::from(height) / IU_PER_MILS);
                board.page = page;
            }
        } else if is_keyword(keyword, "Via") {
            parse_via(&mut board, &parameters, conv_unit)?;
        } else if is_keyword(keyword, "Element") {
            let footprint = parse_element(&board, &parameters, &mut reader, conv_unit)?;
            board.footprints.push(footprint.into());
        } else if is_keyword(keyword, "Layer") {
            parse_layer(&mut board, &parameters, &mut reader, conv_unit, &mut copper_layers)?;
        } else if is_keyword(keyword, "NetList") {
            parse_net_list(&mut board, &mut reader);
        }
    }
    board.set_copper_layer_count(copper_layers.max(2));
    let mut enabled = board.enabled_layers;
    for layer in [F_CU, B_CU, F_SILKS, B_SILKS, F_MASK, B_MASK, EDGE_CUTS] {
        enabled.set(layer);
    }
    board.set_enabled_layers(enabled);
    board.legacy.design_settings_loaded = true;
    board.legacy.loaded_net_settings = Some(NetSettings::default().loaded());
    Ok(board)
}
