// Port of KiCad 10.0.8 GetItemDescription and GetPosition of every board item class (board.cpp, footprint.cpp,
// pad.cpp, pcb_track.cpp, pcb_shape.cpp, eda_shape.cpp, pcb_text.cpp, pcb_field.cpp, pcb_textbox.cpp,
// pcb_table.cpp, pcb_tablecell.cpp, zone.cpp, pcb_dimension.cpp, pcb_group.cpp, pcb_tuning_pattern.h,
// pcb_target.cpp, pcb_reference_image.h, pcb_barcode.cpp, pcb_point.cpp), BOARD_ITEM::LayerMaskDescribe,
// BOARD_CONNECTED_ITEM::GetNetnameMsg and BOARD::FillItemMap.

use crate::pcb::board::indices;
use std::collections::HashMap;

use crate::font::strings::unescape_string;
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::vector2d::{V2, V2D};
use crate::kiid::Kiid;
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::properties::units::message_text_from_value;
use crate::properties::ItemRef;
use crate::sch::erc::describe::ellipsize_menu_text;

use super::super::board::Board;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::barcode::Barcode;
use super::super::footprint::Footprint;
use super::super::item::Drawing;
use super::super::layer::*;
use super::super::pad::{Pad, PadAttrib};
use super::super::shape::{EdaShape, Shape, ShapeType};
use super::super::text::FieldId;
use super::super::text_vars::{field_shown_text, shown_text, textbox_shown_text};
use super::super::track::{Track, ViaType};
use super::super::trigo::calc_arc_center;
use super::super::zone::{TeardropType, Zone};

fn each_mapped(board: &Board, add: &mut impl FnMut(ItemId)) {
    indices(&board.tracks).for_each(|i| add(ItemId::Track(i)));
    for (index, fp) in (0..).zip(board.footprints.iter()) {
        let footprint = index;
        add(ItemId::Footprint(footprint));
        indices(&fp.pads).for_each(|pad| add(ItemId::Pad { footprint, pad }));
        for id in [FieldId::Reference, FieldId::Value] {
            if let Some(field) = fp.fields.iter().position(|f| f.id == id) {
                add(ItemId::Field { footprint, field: field as u32 });
            }
        }
        indices(&fp.drawings).for_each(|drawing| add(ItemId::FpDrawing { footprint, drawing }));
    }
    indices(&board.zones).for_each(|i| add(ItemId::Zone(i)));
    indices(&board.drawings).for_each(|i| add(ItemId::Drawing(i)));
    indices(&board.groups).for_each(|i| add(ItemId::Group(i)));
    indices(&board.points).for_each(|i| add(ItemId::Point(i)));
    indices(&board.generators).for_each(|i| add(ItemId::Generator(i)));
}

pub fn item_map(board: &Board) -> HashMap<Kiid, ItemId> {
    let mut map = HashMap::new();
    each_mapped(board, &mut |item| {
        map.insert(item.uuid(board), item);
    });
    map
}

pub fn items_named(board: &Board, wanted: &std::collections::HashSet<Kiid>) -> HashMap<Kiid, ItemId> {
    let mut found = HashMap::new();
    each_mapped(board, &mut |item| {
        let uuid = item.uuid(board);
        if wanted.contains(&uuid) {
            found.insert(uuid, item);
        }
    });
    found
}

fn netname_msg(board: &Board, net: i32) -> String {
    let name = if net >= 0 { board.nets.get(net as usize).map(String::as_str).unwrap_or_default() } else { "" };
    if name.is_empty() { "[<no net>]".to_string() } else { format!("[{}]", unescape_string(name)) }
}

const TECH_LAYERS: [PcbLayerId; 12] = [F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, F_CRTYD, B_CRTYD, F_FAB, B_FAB];

pub(crate) fn layer_mask_describe(board: &Board, layers: Lset) -> String {
    let layers = layers.and(board.enabled_layers);
    let copper = layers.and(Lset::all_cu());
    let tech = layers.and(Lset::of(&TECH_LAYERS));
    if copper.count() as i32 == board.copper_layer_count {
        return "all copper layers".to_string();
    }
    for test in [copper, tech, layers] {
        if let Some(layer) = (0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|&layer| test.contains(layer)) {
            let mut info = board.layer_name(layer);
            if test.count() > 1 {
                info.push_str(" and others");
            }
            return info;
        }
    }
    "no layers".to_string()
}

fn pad_description(board: &Board, fp: &Footprint, pad: &Pad) -> String {
    let reference = fp.reference();
    let net = netname_msg(board, pad.net);
    let smd = matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn);
    if pad.attribute == PadAttrib::Npth {
        return format!("NPTH pad of {reference}");
    }
    let layers = || layer_mask_describe(board, pad.padstack.layer_set);
    match (pad.number.is_empty(), smd) {
        (true, true) => format!("Pad {net} of {reference} on {}", layers()),
        (true, false) => format!("PTH pad {net} of {reference}"),
        (false, true) => format!("Pad {} {net} of {reference} on {}", pad.number, layers()),
        (false, false) => format!("PTH pad {} {net} of {reference}", pad.number),
    }
}

pub fn track_length(track: &Track) -> f64 {
    let distance = |a: V2, b: V2| ((f64::from(b.x) - f64::from(a.x)).powi(2) + (f64::from(b.y) - f64::from(a.y)).powi(2)).sqrt();
    match track.mid {
        None => distance(track.start, track.end),
        Some(mid) => {
            let center = calc_arc_center(track.start, mid, track.end);
            let radius = distance(center, track.start).min(f64::from(i32::MAX) / 2.0);
            let angle_of = |p: V2| EdaAngle::from_vector_d(V2D::new(f64::from(p.x) - f64::from(center.x), f64::from(p.y) - f64::from(center.y)));
            let angle1 = (angle_of(mid) - angle_of(track.start)).normalized180();
            let angle2 = (angle_of(track.end) - angle_of(mid)).normalized180();
            radius * (angle1 + angle2).as_radians().abs()
        }
    }
}

fn friendly_name(shape: &EdaShape) -> &'static str {
    match shape.shape {
        ShapeType::Circle => "Circle",
        ShapeType::Arc => "Arc",
        ShapeType::Bezier => "Curve",
        ShapeType::Ellipse => "Ellipse",
        ShapeType::EllipseArc => "Elliptical Arc",
        ShapeType::Poly => "Polygon",
        ShapeType::Rectangle => "Rectangle",
        ShapeType::Segment => "Segment",
    }
}

fn shape_position(shape: &EdaShape) -> V2 {
    match shape.shape {
        ShapeType::Arc => shape.arc_center,
        ShapeType::Poly => shape.poly.first().and_then(|p| p.first()).and_then(|c| c.points.first()).copied().unwrap_or_default(),
        _ => shape.start,
    }
}

fn zone_layers_description(board: &Board, layers: Lset) -> String {
    let names: Vec<String> = layers.seq().map(|layer| board.layer_name(layer)).collect();
    match names.len() {
        0 => String::new(),
        1 => format!("on {}", names[0]),
        2 => format!("on {} and {}", names[0], names[1]),
        3 => format!("on {}, {} and {}", names[0], names[1], names[2]),
        n => format!("on {}, {} and {} more", names[0], names[1], n - 2),
    }
}

pub(crate) fn shape_description(board: &Board, parent: Option<&Footprint>, shape: &Shape, on_board: bool) -> String {
    let name = friendly_name(&shape.base);
    let layer = if on_board { board.layer_name(shape.layer) } else { shape.layer.standard_name() };
    let net = || if on_board { netname_msg(board, shape.net) } else { "[** NO BOARD DEFINED **]".to_string() };
    match (shape.layer.is_copper(), parent) {
        (true, Some(fp)) => format!("{name} {} of {} on {layer}", net(), fp.reference()),
        (true, None) => format!("{name} {} on {layer}", net()),
        (false, Some(fp)) => format!("{name} of {} on {layer}", fp.reference()),
        (false, None) => format!("{name} on {layer}"),
    }
}

pub(crate) fn barcode_description(board: &Board, barcode: &Barcode, on_board: bool) -> String {
    let layer = if on_board { board.layer_name(barcode.layer) } else { barcode.layer.standard_name() };
    format!("Barcode '{}' on {layer}", barcode.text)
}

pub(crate) fn zone_description(board: &Board, zone: &Zone) -> String {
    let layers = zone_layers_description(board, zone.layers);
    let net = netname_msg(board, zone.net);
    if zone.is_rule_area {
        if zone.name.is_empty() { format!("Rule Area {layers}") } else { format!("Rule area '{}' {layers}", zone.name) }
    } else if zone.teardrop_type != TeardropType::None {
        format!("Teardrop {net} {layers}")
    } else if zone.name.is_empty() {
        format!("Zone {net} {layers}, priority {}", zone.priority)
    } else {
        format!("Zone '{}' {net} {layers}, priority {}", zone.name, zone.priority)
    }
}

pub fn item_description(board: &Board, item: ItemId, units: EdaUnits) -> String {
    item_description_full(board, item, units, true)
}

pub fn item_description_full(board: &Board, item: ItemId, units: EdaUnits, full: bool) -> String {
    let parent = item.parent_footprint().map(|fp| &*board.footprints[fp]);
    match item.view(board) {
        ItemRef::Footprint(fp) => {
            let reference = fp.reference();
            format!("Footprint {}", if reference.is_empty() { "<no reference designator>" } else { reference })
        }
        ItemRef::Pad(pad) => pad_description(board, parent.expect("a pad has a footprint"), pad),
        ItemRef::Track(track) => {
            let length = message_text_from_value(&PCB_IU_SCALE, units, track_length(track), true, EdaDataType::Distance);
            let kind = if track.mid.is_some() { "Track (arc)" } else { "Track" };
            format!("{kind} {} on {}, length {length}", netname_msg(board, track.net), board.layer_name(track.layer))
        }
        ItemRef::Via(via) => {
            let kind = match via.via_type {
                ViaType::Blind => "Blind via",
                ViaType::Buried => "Buried via",
                ViaType::Micro => "Micro via",
                ViaType::Through => "Via",
            };
            let (top, bottom) = via.layer_pair();
            format!("{kind} {} on {} - {}", netname_msg(board, via.net), board.layer_name(top), board.layer_name(bottom))
        }
        ItemRef::PcbShape(shape) => shape_description(board, parent, shape, true),
        ItemRef::PcbText(text) => {
            let content = if full { shown_text(board, parent, text, 0) } else { ellipsize_menu_text(&text.base.text) };
            match parent {
                Some(fp) => format!("Footprint text of {} ({content})", fp.reference()),
                None => format!("PCB text '{content}' on {}", board.layer_name(text.layer)),
            }
        }
        ItemRef::PcbField(field) => {
            let fp = parent.expect("a field has a footprint");
            let content = if full { field_shown_text(board, fp, field, 0) } else { ellipsize_menu_text(&field.text.base.text) };
            let reference = fp.reference();
            match field.id {
                FieldId::Reference => format!("Reference field of {reference}"),
                FieldId::Value => format!("Value field of {reference} ({content})"),
                FieldId::Footprint => format!("Footprint field of {reference} ({content})"),
                FieldId::Datasheet => format!("Datasheet field of {reference} ({content})"),
                _ => format!("{} field of {reference} ({content})", field.name()),
            }
        }
        ItemRef::PcbTextBox(textbox) => {
            let content = if full { textbox_shown_text(board, parent, textbox, 0) } else { ellipsize_menu_text(&textbox.text.text) };
            format!("PCB text box '{content}' on {}", board.layer_name(textbox.layer))
        }
        ItemRef::PcbTableCell(_) => {
            let (drawings, table, cell) = match item {
                ItemId::TableCell { table, cell } => (&*board.drawings, table, cell),
                ItemId::FpTableCell { footprint, table, cell } => (&board.footprint(footprint).drawings, table, cell),
                _ => unreachable!("a table cell item names its table"),
            };
            let Drawing::Table(table) = &drawings[table as usize] else { unreachable!("a table cell names a table") };
            let columns = table.col_count.max(1) as u32;
            let (row, column) = (cell / columns, cell % columns);
            format!("Table cell {}{}", char::from(b'A' + (column % 26) as u8), row + 1)
        }
        ItemRef::PcbTable(table) => format!("{} column table", table.col_count),
        ItemRef::Zone(zone) => zone_description(board, zone),
        ItemRef::Dimension(dimension) => {
            let content = if full { shown_text(board, parent, &dimension.text, 0) } else { ellipsize_menu_text(&dimension.text.base.text) };
            format!("Dimension '{content}' on {}", board.layer_name(dimension.text.layer))
        }
        ItemRef::PcbGroup(group) => {
            if group.name.is_empty() {
                format!("Unnamed Group, {} members", group.members.len())
            } else {
                format!("Group '{}', {} members", group.name, group.members.len())
            }
        }
        ItemRef::ReferenceImage(_) => "Reference Image".to_string(),
        ItemRef::Barcode(barcode) => barcode_description(board, barcode, true),
        ItemRef::Target(_) => "Target".to_string(),
        ItemRef::TuningPattern(_) => "Tuning Pattern".to_string(),
        ItemRef::Point(_) => "Point".to_string(),
        _ => unreachable!("a board item"),
    }
}

pub fn item_position(board: &ExprBoard, item: ItemId) -> V2 {
    match item.view(board.board) {
        ItemRef::Footprint(fp) => fp.pos,
        ItemRef::Pad(pad) => pad.pos,
        ItemRef::Track(track) => match track.mid {
            Some(mid) => calc_arc_center(track.start, mid, track.end),
            None => track.start,
        },
        ItemRef::Via(via) => via.pos,
        ItemRef::PcbShape(shape) => shape_position(&shape.base),
        ItemRef::PcbText(text) => text.base.pos,
        ItemRef::PcbField(field) => field.text.base.pos,
        ItemRef::PcbTextBox(textbox) => shape_position(&textbox.shape),
        ItemRef::PcbTableCell(cell) => shape_position(&cell.textbox.shape),
        ItemRef::PcbTable(table) => table.cells.first().map_or(V2::default(), |cell| shape_position(&cell.textbox.shape)),
        ItemRef::Zone(zone) => zone.outline.first().and_then(|outline| outline.points.first()).copied().unwrap_or_default(),
        ItemRef::Dimension(dimension) => dimension.start,
        ItemRef::PcbGroup(group) => {
            let mut boxes = group.members.iter().filter_map(|uuid| board.item_by_uuid(uuid)).map(|member| board.bounding_box(member));
            let mut bbox: Box2I = boxes.next().unwrap_or_default();
            for member in boxes {
                bbox.merge(&member);
            }
            bbox.inflate_by(super::super::units::mm_to_iu(0.25));
            bbox.centre()
        }
        ItemRef::ReferenceImage(image) => image.pos,
        ItemRef::Barcode(barcode) => barcode.pos,
        ItemRef::Target(target) => target.pos,
        ItemRef::TuningPattern(generator) => generator.pattern.origin,
        ItemRef::Point(point) => point.pos,
        _ => unreachable!("a board item"),
    }
}
