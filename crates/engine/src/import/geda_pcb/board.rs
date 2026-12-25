// Port of KiCad 10.0.8 pcbnew/pcb_io/geda/pcb_io_geda.cpp: LoadBoard, mapLayer, parseVia, parseElement, parseLayer and
// parseNetList.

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

type R<T> = Result<T, String>;

pub(super) fn is_keyword(token: &str, keyword: &str) -> bool {
    token.eq_ignore_ascii_case(keyword)
}

pub(super) fn unit_for(parameters: &[String], current: f64) -> f64 {
    if parameters.len() > 3 {
        if parameters[1] == "(" { OLD_GPCB_UNIT_CONV } else { NEW_GPCB_UNIT_CONV }
    } else {
        current
    }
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
    if parameters.len() < 10 {
        return Err(format!("Via token contains {} parameters, expected at least 10.", parameters.len()));
    }
    let x = parse_int(&parameters[2], conv_unit)?;
    let y = parse_int(&parameters[3], conv_unit)?;
    let thickness = parse_int(&parameters[4], conv_unit)?;
    let drill = parse_int(&parameters[7], conv_unit)?;
    let mut via = Via::new();
    via.pos = V2::new(x, y);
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

pub(super) fn element_line(parameters: &[String], conv_unit: f64, footprint: &Footprint) -> R<Shape> {
    let mut shape = Shape::new(ShapeType::Segment);
    shape.set_layer(F_SILKS);
    shape.base.start = V2::new(parse_int(&parameters[2], conv_unit)?, parse_int(&parameters[3], conv_unit)?);
    shape.base.end = V2::new(parse_int(&parameters[4], conv_unit)?, parse_int(&parameters[5], conv_unit)?);
    shape.base.stroke = Stroke::new(parse_int(&parameters[6], conv_unit)?, LineStyle::Solid);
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

pub(super) fn element_arc(parameters: &[String], conv_unit: f64, footprint: &Footprint) -> R<Shape> {
    let mut shape = Shape::new(ShapeType::Arc);
    shape.set_layer(F_SILKS);
    let width = parse_int(&parameters[4], conv_unit)?;
    let height = parse_int(&parameters[5], conv_unit)?;
    let radius = width.wrapping_add(height) / 2;
    let centre = V2::new(parse_int(&parameters[2], conv_unit)?, parse_int(&parameters[3], conv_unit)?);
    let start = parse_int(&parameters[6], -10.0)?;
    let sweep = parse_int(&parameters[7], -10.0)?;
    arc_geometry(&mut shape, centre, radius, start, sweep);
    shape.base.stroke = Stroke::new(parse_int(&parameters[8], conv_unit)?, LineStyle::Solid);
    shape.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
    shape.base.move_by(footprint.pos);
    Ok(shape)
}

pub(super) fn element_pad(board: &Board, parameters: &[String], conv_unit: f64, footprint: &Footprint) -> R<Option<Pad>> {
    let count = parameters.len();
    let mut pad = Pad::new(footprint.pos, board.copper_layer_count);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
    pad.set_attribute(PadAttrib::Smd);
    pad.padstack.layer_set = Lset::of(&[F_CU, F_MASK, F_PASTE]);
    if test_flags(&parameters[count - 2], 0x0080, "onsolder") {
        pad.padstack.layer_set = Lset::of(&[B_CU, B_MASK, B_PASTE]);
    }
    pad.number = parameters[count - 3].clone();
    let x1 = parse_int(&parameters[2], conv_unit)?;
    let x2 = parse_int(&parameters[4], conv_unit)?;
    let y1 = parse_int(&parameters[3], conv_unit)?;
    let y2 = parse_int(&parameters[5], conv_unit)?;
    let width = parse_int(&parameters[6], conv_unit)?;
    let delta = V2::new(x2.wrapping_sub(x1), y2.wrapping_sub(y1));
    let angle = f64::from(delta.y).atan2(f64::from(delta.x));
    if count == 13 {
        let clearance = parse_int(&parameters[7], conv_unit)?;
        pad.padstack.copper_layer_mut(F_CU).clearance = Some(clearance / 2);
        let mask_margin = parse_int(&parameters[8], conv_unit)?;
        set_local_solder_mask_margin(&mut pad, mask_margin.wrapping_sub(width) / 2);
    }
    pad.set_orientation(EdaAngle::from_radians(-angle));
    let mut pad_pos = V2::new(x1.wrapping_add(x2) / 2, y1.wrapping_add(y2) / 2);
    pad.padstack.set_size(V2::new(delta.euclidean_norm().wrapping_add(width), width), F_CU);
    pad_pos = pad_pos + footprint.pos;
    pad.pos = pad_pos;
    if !test_flags(&parameters[count - 2], 0x0100, "square") {
        let size = pad.padstack.copper_layer(F_CU).shape.size;
        pad.padstack.copper_layer_mut(F_CU).shape.shape = if size.x == size.y { PadShape::Circle } else { PadShape::Oval };
    }
    let size = pad.padstack.copper_layer(F_CU).shape.size;
    Ok((size.x > 0 && size.y > 0).then_some(pad))
}

pub(super) fn element_pin(board: &Board, parameters: &[String], conv_unit: f64, footprint: &Footprint) -> R<Pad> {
    let count = parameters.len();
    let mut pad = Pad::new(footprint.pos, board.copper_layer_count);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
    pad.padstack.layer_set = Lset::all_cu().or(Lset::of(&[F_SILKS, F_MASK, B_MASK]));
    if test_flags(&parameters[count - 2], 0x0100, "square") {
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
    }
    pad.number = parameters[count - 3].clone();
    let mut pad_pos = V2::new(parse_int(&parameters[2], conv_unit)?, parse_int(&parameters[3], conv_unit)?);
    let pad_size = parse_int(&parameters[4], conv_unit)?;
    pad.padstack.set_size(V2::new(pad_size, pad_size), F_CU);
    let drill_size;
    if count == 12 {
        let clearance = parse_int(&parameters[5], conv_unit)?;
        pad.padstack.copper_layer_mut(F_CU).clearance = Some(clearance / 2);
        let mask_margin = parse_int(&parameters[6], conv_unit)?;
        set_local_solder_mask_margin(&mut pad, mask_margin.wrapping_sub(pad_size) / 2);
        drill_size = parse_int(&parameters[7], conv_unit)?;
    } else {
        drill_size = parse_int(&parameters[5], conv_unit)?;
    }
    pad.padstack.drill.size = V2::new(drill_size, drill_size);
    pad_pos = pad_pos + footprint.pos;
    pad.pos = pad_pos;
    let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
    if props.shape == PadShape::Circle && props.size.x != props.size.y {
        props.shape = PadShape::Oval;
    }
    Ok(pad)
}

fn parse_element(board: &Board, parameters: &[String], reader: &mut LineReader, conv_unit: f64) -> R<Footprint> {
    let mut conv_unit = conv_unit;
    let count = parameters.len();
    let mut footprint = Footprint::new();
    if !(10..=14).contains(&count) {
        return Err(format!("Element token contains {count} parameters."));
    }
    let (desc_index, name_index, value_index, mx_index) = if count > 10 { (3, 4, Some(5), Some(6)) } else { (2, 3, None, None) };
    footprint.lib_description = parameters[desc_index].clone();
    set_field_text(&mut footprint, FieldId::Reference, &parameters[name_index]);
    if let Some(index) = value_index {
        set_field_text(&mut footprint, FieldId::Value, &parameters[index]);
    }
    if field_is_empty(&footprint, FieldId::Value) {
        set_field_text(&mut footprint, FieldId::Value, "VAL**");
    }
    if field_is_empty(&footprint, FieldId::Reference) {
        set_field_text(&mut footprint, FieldId::Reference, "REF**");
    }
    if let Some(index) = mx_index.filter(|_| count > 12) {
        let mx = parse_int(&parameters[index], conv_unit)?;
        let my = parse_int(&parameters[index + 1], conv_unit)?;
        footprint.set_position(V2::new(mx, my));
    }
    while reader.read_line() {
        let parameters_here = parse_parameters(reader);
        if parameters_here.is_empty() || parameters_here[0] == "(" {
            continue;
        }
        if parameters_here[0] == ")" {
            break;
        }
        let here = parameters_here.len();
        conv_unit = unit_for(&parameters_here, conv_unit);
        let keyword = parameters_here[0].as_str();
        if is_keyword(keyword, "ElementLine") {
            if here != 8 {
                continue;
            }
            footprint.drawings.insert(0, Drawing::Shape(element_line(&parameters_here, conv_unit, &footprint)?));
        } else if is_keyword(keyword, "ElementArc") {
            if here != 10 {
                continue;
            }
            footprint.drawings.insert(0, Drawing::Shape(element_arc(&parameters_here, conv_unit, &footprint)?));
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
            footprint.pads.insert(0, element_pin(board, &parameters_here, conv_unit, &footprint)?);
        }
    }
    if parameters[2].contains("onsolder") {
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
    let thickness = parse_int(&parameters[6], conv_unit)?;
    let start = V2::new(parse_int(&parameters[2], conv_unit)?, parse_int(&parameters[3], conv_unit)?);
    let end = V2::new(parse_int(&parameters[4], conv_unit)?, parse_int(&parameters[5], conv_unit)?);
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
    let centre = V2::new(parse_int(&parameters[2], conv_unit)?, parse_int(&parameters[3], conv_unit)?);
    let arc_width = parse_int(&parameters[4], conv_unit)?;
    let arc_height = parse_int(&parameters[5], conv_unit)?;
    let thickness = parse_int(&parameters[6], conv_unit)?;
    let radius = arc_width.wrapping_add(arc_height) / 2;
    let start_tenths = parse_int(&parameters[8], -10.0)?;
    let sweep_tenths = parse_int(&parameters[9], -10.0)?;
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
        if parameters.is_empty() {
            continue;
        }
        if parameters[0] == ")" {
            break;
        }
        if parameters[0] == "(" {
            parsing_points = true;
            continue;
        }
        if !parsing_points {
            continue;
        }
        let mut i = 0;
        while i < parameters.len() {
            if parameters[i] == "[" && i + 2 < parameters.len() {
                let x = parse_int(&parameters[i + 1], conv_unit)?;
                let y = parse_int(&parameters[i + 2], conv_unit)?;
                chain.append(V2::new(x, y));
                i += 3;
            }
            i += 1;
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
    let mut text = Text::new_on_board();
    text.layer = layer;
    text.base.pos = V2::new(parse_int(&parameters[2], conv_unit)?, parse_int(&parameters[3], conv_unit)?);
    let direction = to_long(&parameters[4]).unwrap_or(0);
    text.base.set_text_angle(EdaAngle(direction as f64 * 90.0));
    let scale = to_long(&parameters[5]).unwrap_or(100);
    let size = ki_round(TEXT_DEFAULT_SIZE * scale as f64 / 100.0);
    text.base.set_text_size(V2::new(size, size));
    text.base.text = parameters[6].clone();
    board.drawings.push(Drawing::Text(Box::new(text)));
    Ok(())
}

fn parse_layer(board: &mut Board, parameters: &[String], reader: &mut LineReader, conv_unit: f64, copper_layers: &mut i32) -> R<()> {
    let count = parameters.len();
    if count < 4 {
        return Ok(());
    }
    let layer_number = to_long(&parameters[2]).unwrap_or(0) as i32;
    let layer_name = if count > 4 { parameters[3].as_str() } else { "" };
    let layer = map_layer(layer_number, layer_name);
    let is_copper = layer.is_copper();
    if is_copper && layer_number > *copper_layers {
        *copper_layers = layer_number;
    }
    let mut conv_unit = conv_unit;
    while reader.read_line() {
        let parameters = parse_parameters(reader);
        if parameters.is_empty() || parameters[0] == "(" {
            continue;
        }
        if parameters[0] == ")" {
            break;
        }
        let here = parameters.len();
        conv_unit = unit_for(&parameters, conv_unit);
        let keyword = parameters[0].as_str();
        if is_keyword(keyword, "Line") {
            if here < 9 {
                continue;
            }
            layer_line(board, &parameters, conv_unit, layer, is_copper)?;
        } else if is_keyword(keyword, "Arc") {
            if here < 11 {
                continue;
            }
            layer_arc(board, &parameters, conv_unit, layer, is_copper)?;
        } else if is_keyword(keyword, "Polygon") {
            layer_polygon(board, reader, conv_unit, layer)?;
        } else if is_keyword(keyword, "Text") {
            if here < 8 {
                continue;
            }
            layer_text(board, &parameters, conv_unit, layer)?;
        }
    }
    Ok(())
}

fn parse_net_list(board: &mut Board, reader: &mut LineReader) {
    let mut by_reference: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        by_reference.insert(footprint.reference().to_string(), index);
    }
    while reader.read_line() {
        let parameters = parse_parameters(reader);
        if parameters.is_empty() {
            continue;
        }
        if parameters[0] == ")" {
            break;
        }
        if parameters[0] == "(" {
            continue;
        }
        if !is_keyword(&parameters[0], "Net") {
            continue;
        }
        let net_name = if parameters.len() > 3 { parameters[2].clone() } else { String::new() };
        let code = match board.find_net_by_name(&net_name) {
            Some(code) => code,
            None => {
                board.nets.push(net_name);
                board.nets.len() as i32 - 1
            }
        };
        while reader.read_line() {
            let net_parameters = parse_parameters(reader);
            if net_parameters.is_empty() {
                continue;
            }
            if net_parameters[0] == ")" {
                break;
            }
            if net_parameters[0] == "(" {
                continue;
            }
            if is_keyword(&net_parameters[0], "Connect") && net_parameters.len() > 3 {
                let connect = &net_parameters[2];
                let Some(last_dash) = connect.rfind('-') else { continue };
                let (reference, pin_number) = (&connect[..last_dash], &connect[last_dash + 1..]);
                let Some(&index) = by_reference.get(reference) else { continue };
                if let Some(pad) = board.footprints[index].pads.iter_mut().find(|pad| pad.number == pin_number) {
                    pad.net = code;
                }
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
        if parameters.is_empty() {
            continue;
        }
        conv_unit = unit_for(&parameters, conv_unit);
        let keyword = parameters[0].as_str();
        if is_keyword(keyword, "PCB") {
            if parameters.len() > 4 {
                let width = parse_int(&parameters[3], conv_unit)?;
                let height = parse_int(&parameters[4], conv_unit)?;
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
