// Port of KiCad 10.0.8 the protobuf Serialize and Deserialize methods of pcbnew/pcb_point.cpp, pcbnew/pcb_group.cpp,
// pcbnew/pcb_table.cpp, pcbnew/pcb_tablecell.cpp, pcbnew/pcb_barcode.cpp and pcbnew/pcb_reference_image.cpp, with
// the dispatch of `BOARD_ITEM::Serialize` over a footprint's or a board's drawings.

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
use kelvin_engine::pcb::footprint::{Footprint, LibId};
use kelvin_engine::pcb::group::Group;
use kelvin_engine::pcb::image::ReferenceImage;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{PcbLayerId, DWGS_USER};
use kelvin_engine::pcb::point::Point;
use kelvin_engine::pcb::shape::{LineStyle, Stroke};
use kelvin_engine::pcb::table::{Table, TableCell};
use kelvin_engine::pcb::target::Target;
use kelvin_engine::pcb::text::Text;
use kelvin_engine::pcb::textbox::TextBox;
use kelvin_engine::pcb::trigo::{EdaAngle, ANGLE_0};
use kelvin_engine::pcb::units::{mils_to_iu, mm_to_iu};
use kelvin_engine::sch::items::{base64_decode, base64_encode};
use prost_types::Any;

use super::dimension::{new_dimension, pack_dimension, unpack_dimension};
use super::graphics::{pack_board_shape, pack_board_text, pack_board_text_box, unpack_board_shape, unpack_board_text, unpack_board_text_box};
use super::zone::{pack_zone, unpack_zone};
use super::{BoardCtx, Nets};
use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board::commands as bc;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

fn parent(ctx: &BoardCtx, footprint: Option<Kiid>) -> Option<ct::Kiid> {
    footprint.map_or_else(|| ctx.board_parent(), pack_kiid)
}

pub fn pack_point(ctx: &BoardCtx, point: &Point, footprint: Option<Kiid>) -> bt::ReferencePoint {
    bt::ReferencePoint {
        id: pack_kiid(point.uuid),
        layer: layer_to_proto(point.layer),
        position: pack_vector2(point.pos),
        size: pack_distance(point.size),
        locked: locked_state(ctx.is_locked(point.uuid, point.locked)),
        parent: parent(ctx, footprint),
    }
}

pub fn unpack_point(msg: &bt::ReferencePoint) -> Result<Point, UnpackError> {
    Ok(Point {
        uuid: kiid_or_random(msg.id.as_ref()),
        layer: layer_from_proto(msg.layer),
        pos: unpack_vector2(msg.position.as_ref(), "position")?,
        size: unpack_distance(msg.size.as_ref(), "size")?,
        locked: is_locked(msg.locked),
    })
}

pub fn pack_target(target: &Target) -> bc::KelvinTarget {
    bc::KelvinTarget {
        id: pack_kiid(target.uuid),
        shape: i32::from(target.is_x),
        position: pack_vector2(target.pos),
        size: target.size,
        width: target.width,
        layer: layer_to_proto(target.layer),
        locked: target.locked,
    }
}

pub fn unpack_target(msg: &bc::KelvinTarget) -> Result<Target, UnpackError> {
    Ok(Target {
        is_x: msg.shape != 0,
        pos: unpack_vector2(msg.position.as_ref(), "position")?,
        size: msg.size,
        width: msg.width,
        layer: layer_from_proto(msg.layer),
        locked: msg.locked,
        uuid: kiid_or_random(msg.id.as_ref()),
    })
}

pub fn pack_group(ctx: &BoardCtx, group: &Group, footprint: Option<Kiid>) -> bt::Group {
    bt::Group {
        id: pack_kiid(group.uuid),
        name: group.name.clone(),
        items: group.members.iter().map(|member| ct::Kiid { value: member.to_string() }).collect(),
        parent: parent(ctx, footprint),
        locked: locked_state(ctx.is_locked(group.uuid, group.locked)),
        lib_id: group.lib_id.as_deref().map(|id| {
            let id = LibId::parse(id);
            ct::LibraryIdentifier { library_nickname: id.library, entry_name: id.item }
        }),
    }
}

pub fn unpack_group(msg: bt::Group, resolves: impl Fn(Kiid) -> bool) -> Result<Group, UnpackError> {
    let mut seen = std::collections::HashSet::new();
    Ok(Group {
        uuid: kiid_or_random(msg.id.as_ref()),
        name: msg.name,
        locked: is_locked(msg.locked),
        members: msg.items.iter().filter_map(|id| Kiid::parse(&id.value)).filter(|id| seen.insert(*id) && resolves(*id)).collect(),
        lib_id: msg.lib_id.map(|id| LibId { library: id.library_nickname, item: id.entry_name }.format()),
    })
}

fn table_stroke_mode(enabled: bool) -> i32 {
    if enabled { bt::TableStrokeMode::TsmEnabled as i32 } else { bt::TableStrokeMode::TsmDisabled as i32 }
}

pub fn pack_table(ctx: &BoardCtx, table: &Table, footprint: Option<Kiid>) -> bt::Table {
    bt::Table {
        id: pack_kiid(table.uuid),
        column_count: table.col_count,
        column_widths: (0..table.col_count.max(0) as usize).map(|col| table.col_width(col)).collect(),
        row_heights: (0..table.row_count()).map(|row| table.row_height(row)).collect(),
        layer: layer_to_proto(table.layer),
        locked: locked_state(ctx.is_locked(table.uuid, table.locked)),
        cells: table
            .cells
            .iter()
            .map(|cell| bt::TableCell {
                text_box: Some(pack_board_text_box(ctx, &cell.textbox, footprint)),
                column_span: cell.col_span,
                row_span: cell.row_span,
            })
            .collect(),
        external_border: table_stroke_mode(table.stroke_external),
        header_separator: table_stroke_mode(table.stroke_header_separator),
        border_stroke: Some(pack_stroke(&table.border_stroke)),
        row_separators: table_stroke_mode(table.stroke_rows),
        column_separators: table_stroke_mode(table.stroke_columns),
        separators_stroke: Some(pack_stroke(&table.separators_stroke)),
        parent: parent(ctx, footprint),
    }
}

pub fn unpack_table(msg: bt::Table) -> Result<Option<Table>, UnpackError> {
    if msg.column_count < 1 {
        return Ok(None);
    }
    let enabled = bt::TableStrokeMode::TsmEnabled as i32;
    let mut table = Table {
        col_count: msg.column_count,
        col_widths: msg.column_widths.iter().take(msg.column_count as usize).copied().collect(),
        row_heights: Vec::new(),
        cells: Vec::new(),
        stroke_external: msg.external_border == enabled,
        stroke_header_separator: msg.header_separator == enabled,
        border_stroke: Stroke::new(-1, LineStyle::Default),
        stroke_rows: msg.row_separators == enabled,
        stroke_columns: msg.column_separators == enabled,
        separators_stroke: Stroke::new(-1, LineStyle::Default),
        layer: layer_from_proto(msg.layer),
        locked: is_locked(msg.locked),
        uuid: kiid_or_random(msg.id.as_ref()),
    };
    for cell in msg.cells {
        let Some(text_box) = cell.text_box else { continue };
        let textbox = unpack_board_text_box(text_box, TextBox::default())?;
        table.cells.push(TableCell { textbox, col_span: cell.column_span, row_span: cell.row_span });
    }
    let row_count = table.cells.len() / table.col_count as usize;
    table.row_heights = msg.row_heights.iter().take(row_count).copied().collect();
    if let Some(stroke) = &msg.border_stroke {
        unpack_stroke(&mut table.border_stroke, stroke)?;
    }
    if let Some(stroke) = &msg.separators_stroke {
        unpack_stroke(&mut table.separators_stroke, stroke)?;
    }
    Ok(Some(table))
}

const BARCODE_KINDS: [(BarcodeKind, bt::BarcodeKind); 5] = [
    (BarcodeKind::Code39, bt::BarcodeKind::BkCode39),
    (BarcodeKind::Code128, bt::BarcodeKind::BkCode128),
    (BarcodeKind::DataMatrix, bt::BarcodeKind::BkDataMatrix),
    (BarcodeKind::QrCode, bt::BarcodeKind::BkQrCode),
    (BarcodeKind::MicroQrCode, bt::BarcodeKind::BkMicroQrCode),
];

const BARCODE_ECCS: [(BarcodeEcc, bt::BarcodeErrorCorrection); 4] = [
    (BarcodeEcc::L, bt::BarcodeErrorCorrection::BecL),
    (BarcodeEcc::M, bt::BarcodeErrorCorrection::BecM),
    (BarcodeEcc::Q, bt::BarcodeErrorCorrection::BecQ),
    (BarcodeEcc::H, bt::BarcodeErrorCorrection::BecH),
];

pub fn pack_barcode(ctx: &BoardCtx, barcode: &Barcode, footprint: Option<Kiid>) -> bt::Barcode {
    let kind = BARCODE_KINDS.iter().find(|(kind, _)| *kind == barcode.kind).map_or(0, |(_, proto)| *proto as i32);
    let ecc = BARCODE_ECCS.iter().find(|(ecc, _)| *ecc == barcode.error_correction).map_or(0, |(_, proto)| *proto as i32);
    bt::Barcode {
        id: pack_kiid(barcode.uuid),
        text: barcode.text.clone(),
        kind,
        error_correction: ecc,
        position: pack_vector2(barcode.pos),
        orientation: pack_angle(barcode.angle),
        layer: layer_to_proto(barcode.layer),
        width: pack_distance(barcode.width),
        height: pack_distance(barcode.height),
        show_text: barcode.show_text,
        text_height: pack_distance(barcode.text_size),
        knockout: barcode.knockout,
        knockout_margin: pack_vector2(barcode.margin),
        locked: locked_state(ctx.is_locked(barcode.uuid, barcode.locked)),
        parent: parent(ctx, footprint),
    }
}

pub fn unpack_barcode(msg: bt::Barcode) -> Result<Barcode, UnpackError> {
    let mut barcode = Barcode {
        pos: V2::default(),
        angle: ANGLE_0,
        layer: DWGS_USER,
        width: mm_to_iu(40.0),
        height: mm_to_iu(40.0),
        text: String::new(),
        text_size: mils_to_iu(50.0),
        show_text: true,
        kind: BarcodeKind::QrCode,
        error_correction: BarcodeEcc::L,
        knockout: false,
        margin: V2::default(),
        locked: false,
        uuid: kiid_or_random(msg.id.as_ref()),
    };
    barcode.text = msg.text;
    barcode.set_kind(BARCODE_KINDS.iter().find(|(_, proto)| *proto as i32 == msg.kind).map_or(BarcodeKind::QrCode, |(kind, _)| *kind));
    let ecc = BARCODE_ECCS.iter().find(|(_, proto)| *proto as i32 == msg.error_correction).map_or(BarcodeEcc::L, |(ecc, _)| *ecc);
    barcode.error_correction = if barcode.kind == BarcodeKind::MicroQrCode && ecc == BarcodeEcc::H { BarcodeEcc::Q } else { ecc };
    barcode.pos = unpack_vector2(msg.position.as_ref(), "position")?;
    barcode.angle = EdaAngle(msg.orientation.as_ref().map_or(0.0, |angle| angle.value_degrees));
    barcode.layer = layer_from_proto(msg.layer);
    barcode.width = unpack_distance(msg.width.as_ref(), "width")?;
    barcode.height = unpack_distance(msg.height.as_ref(), "height")?;
    barcode.show_text = msg.show_text;
    if msg.text_height.is_some() {
        barcode.text_size = unpack_distance(msg.text_height.as_ref(), "text_height")?.max(1);
    }
    barcode.margin = unpack_vector2(msg.knockout_margin.as_ref(), "knockout_margin")?;
    barcode.knockout = msg.knockout;
    barcode.locked = is_locked(msg.locked);
    Ok(barcode)
}

pub fn pack_reference_image(ctx: &BoardCtx, image: &ReferenceImage, footprint: Option<Kiid>) -> bt::ReferenceImage {
    bt::ReferenceImage {
        id: pack_kiid(image.uuid),
        layer: layer_to_proto(image.layer),
        position: pack_vector2(image.pos),
        transform_origin_offset: pack_vector2(image.transform_origin_offset),
        image_scale: Some(ct::Ratio { value: image.scale }),
        image_data: base64_decode(&image.data).unwrap_or_default(),
        locked: locked_state(ctx.is_locked(image.uuid, image.locked)),
        parent: parent(ctx, footprint),
    }
}

pub fn unpack_reference_image(msg: &bt::ReferenceImage) -> Result<ReferenceImage, UnpackError> {
    Ok(ReferenceImage {
        pos: unpack_vector2(msg.position.as_ref(), "position")?,
        layer: layer_from_proto(msg.layer),
        scale: msg.image_scale.as_ref().map_or(1.0, |scale| scale.value),
        locked: is_locked(msg.locked),
        data: base64_encode(&msg.image_data),
        uuid: kiid_or_random(msg.id.as_ref()),
        transform_origin_offset: unpack_vector2(msg.transform_origin_offset.as_ref(), "transform_origin_offset")?,
        rotation: 0.0,
        opacity: 1.0,
        exact_ppi: false,
    })
}

pub fn pack_drawing(ctx: &BoardCtx, drawing: &Drawing, footprint: Option<Kiid>) -> Any {
    match drawing {
        Drawing::Shape(shape) => pack_any(&pack_board_shape(ctx, shape, footprint)),
        Drawing::Text(text) => pack_any(&pack_board_text(ctx, text, footprint)),
        Drawing::TextBox(textbox) => pack_any(&pack_board_text_box(ctx, textbox, footprint)),
        Drawing::Dimension(dimension) => pack_any(&pack_dimension(ctx, dimension, footprint)),
        Drawing::Table(table) => pack_any(&pack_table(ctx, table, footprint)),
        Drawing::Barcode(barcode) => pack_any(&pack_barcode(ctx, barcode, footprint)),
        Drawing::ReferenceImage(image) => pack_any(&pack_reference_image(ctx, image, footprint)),
        Drawing::Target(target) => pack_any(&pack_target(target)),
    }
}

pub fn pack_footprint_item(ctx: &BoardCtx, footprint: &Footprint) -> Vec<Any> {
    let parent = Some(footprint.uuid);
    let mut items: Vec<Any> = footprint.drawings.iter().map(|drawing| pack_drawing(ctx, drawing, parent)).collect();
    items.extend(footprint.points.iter().map(|point| pack_any(&pack_point(ctx, point, parent))));
    items.extend(footprint.zones.iter().map(|zone| pack_any(&pack_zone(ctx, zone, parent))));
    items
}

pub fn unpack_drawing(any: &Any, frame: Option<(V2, PcbLayerId)>, nets: &mut Nets) -> Result<Option<Drawing>, UnpackError> {
    if let Some(msg) = unpack_any::<bt::BoardGraphicShape>(any) {
        return Ok(Some(Drawing::Shape(unpack_board_shape(&msg, nets)?)));
    }
    if let Some(msg) = unpack_any::<bt::BoardText>(any) {
        let mut text = Box::new(match frame {
            Some((pos, layer)) => Text::new_in_footprint(pos, layer),
            None => Text::new_on_board(),
        });
        unpack_board_text(msg, &mut text)?;
        return Ok(Some(Drawing::Text(text)));
    }
    if let Some(msg) = unpack_any::<bt::BoardTextBox>(any) {
        return Ok(Some(Drawing::TextBox(Box::new(unpack_board_text_box(msg, TextBox::default())?))));
    }
    if let Some(msg) = unpack_any::<bc::KelvinTarget>(any) {
        return Ok(Some(Drawing::Target(unpack_target(&msg)?)));
    }
    if let Some(msg) = unpack_any::<bt::Dimension>(any) {
        let Some(base) = new_dimension(&msg) else { return Ok(None) };
        return Ok(unpack_dimension(msg, base)?.map(|dimension| Drawing::Dimension(Box::new(dimension))));
    }
    if let Some(msg) = unpack_any::<bt::Table>(any) {
        return Ok(unpack_table(msg)?.map(|table| Drawing::Table(Box::new(table))));
    }
    if let Some(msg) = unpack_any::<bt::Barcode>(any) {
        return Ok(Some(Drawing::Barcode(unpack_barcode(msg)?)));
    }
    if let Some(msg) = unpack_any::<bt::ReferenceImage>(any) {
        return Ok(Some(Drawing::ReferenceImage(unpack_reference_image(&msg)?)));
    }
    Ok(None)
}

pub fn unpack_footprint_item(footprint: &mut Footprint, any: &Any, nets: &mut Nets) -> Result<(), UnpackError> {
    if let Some(msg) = unpack_any::<bt::ReferencePoint>(any) {
        footprint.points.push(unpack_point(&msg)?);
    } else if let Some(msg) = unpack_any::<bt::Zone>(any) {
        if let Some(zone) = unpack_zone(msg, true, nets)? {
            footprint.zones.push(zone);
        }
    } else if let Some(drawing) = unpack_drawing(any, Some((footprint.pos, footprint.layer)), nets)? {
        footprint.drawings.push(drawing);
    }
    Ok(())
}
