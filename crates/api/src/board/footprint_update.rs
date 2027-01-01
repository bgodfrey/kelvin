// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/footprint.cpp (FOOTPRINT::Deserialize onto a clone of the footprint).

use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::core::pcb_item::{move_item, BoardItem};
use kelvin_engine::core::pcb_transform::{flip_item, refusal, set_footprint_orientation, FlipContext};
use kelvin_engine::geom::shape::FlipDirection;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::shape::{Shape, ShapeType};
use kelvin_engine::pcb::text::{Field, FieldId, Text};

use super::footprint::{pack_footprint, unpack_footprint};
use super::graphics::unpack_field;
use super::{BoardCtx, Nets};
use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

const SIDE_ALONE: &str = "a footprint changes its side alone, or with a new position or angle: send only these first, without the definition, then the other changes";

fn is_text_only(field: &bt::Field) -> bool {
    let board_text = field.text.clone().unwrap_or_default();
    let text = board_text.text.unwrap_or_default();
    board_text.layer == bt::BoardLayer::BlUnknown as i32 && text.position.is_none() && text.attributes.is_none()
}

fn merge_field(given: &bt::Field, before: &Field, field: &mut Field) -> Result<(), UnpackError> {
    if is_text_only(given) {
        let text = given.text.clone().unwrap_or_default().text.unwrap_or_default();
        field.text.base.text = text.text;
        if !text.hyperlink.is_empty() {
            field.text.base.hyperlink = text.hyperlink;
        }
        field.text.base.visible |= given.visible;
        return Ok(());
    }
    let turned = field.text.base.angle;
    unpack_field(bt::Field { id: Some(bt::FieldId { id: field.id as i32 }), ..given.clone() }, field)?;
    if field.text.base.angle == before.text.base.angle {
        field.text.base.angle = turned;
    }
    Ok(())
}

fn texts(footprint: &Footprint) -> impl Iterator<Item = &Text> {
    footprint.fields.iter().map(|field| &field.text).chain(footprint.drawings.iter().filter_map(|drawing| if let Drawing::Text(text) = drawing { Some(&**text) } else { None }))
}

fn keep_corner_order(shape: &mut Shape, stored: &Footprint) {
    let old = stored.drawings.iter().find_map(|drawing| if let Drawing::Shape(old) = drawing { (old.uuid == shape.uuid).then_some(&old.base) } else { None });
    let Some(old) = old.filter(|old| old.shape == ShapeType::Rectangle && shape.base.shape == ShapeType::Rectangle) else { return };
    let mut normal = old.clone();
    normal.normalize();
    if (normal.start, normal.end) == (shape.base.start, shape.base.end) {
        (shape.base.start, shape.base.end) = (old.start, old.end);
    }
}

fn turn_with_footprint(text: &mut Text, before: &Footprint, turned: &Footprint) {
    let find = |footprint| texts(footprint).find(|old| old.uuid == text.uuid).map(|old| old.base.angle);
    if let (Some(old), Some(angle)) = (find(before), find(turned))
        && old == text.base.angle
    {
        text.base.angle = angle;
    }
}

fn side_of(layers: impl IntoIterator<Item = PcbLayerId>) -> Option<bool> {
    let sides: BTreeSet<bool> = layers.into_iter().filter(|layer| layer.is_front() || layer.is_back()).map(PcbLayerId::is_back).collect();
    sides.first().copied().filter(|_| sides.len() == 1)
}

fn sides(footprint: &Footprint) -> BTreeMap<Kiid, bool> {
    let fields = footprint.fields.iter().map(|field| (field.text.uuid, side_of([field.text.layer])));
    let pads = footprint.pads.iter().map(|pad| (pad.uuid, side_of(pad.padstack.layer_set.seq())));
    let drawings = footprint.drawings.iter().map(|drawing| (drawing.uuid(), side_of(drawing.layer_set().seq())));
    let zones = footprint.zones.iter().map(|zone| (zone.uuid, side_of(zone.layers.seq())));
    fields.chain(pads).chain(drawings).chain(zones).filter_map(|(id, side)| Some((id, side?))).collect()
}

fn is_made_for_the_other_side(given: &Footprint, stored: &Footprint) -> bool {
    let (given, before) = (sides(given), sides(stored));
    !given.is_empty() && given.iter().all(|(id, side)| side != before.get(id).unwrap_or(&stored.layer.is_back()))
}

fn flipped(footprint: Footprint, board: &Board) -> Result<Footprint, UnpackError> {
    let centre = footprint.pos;
    let mut item = BoardItem::Footprint(footprint);
    if let Some(why) = refusal(&item, None) {
        return Err(UnpackError::Refused(why));
    }
    flip_item(&mut item, centre, FlipDirection::LeftRight, &FlipContext::new(board));
    Ok(footprint_of(item))
}

fn footprint_of(item: BoardItem) -> Footprint {
    let BoardItem::Footprint(footprint) = item else { unreachable!("the item is a footprint") };
    footprint
}

pub fn update_footprint(stored: &Footprint, msg: &bt::FootprintInstance, board: &Board, nets: &mut Nets) -> Result<Option<Footprint>, UnpackError> {
    let layer = layer_from_proto(msg.layer);
    if layer == stored.layer || !layer.is_external_copper() || !stored.layer.is_external_copper() {
        return update_on_its_side(stored, msg, board, nets);
    }
    let here = bt::FootprintInstance { layer: bt::BoardLayer::BlUnknown as i32, ..msg.clone() };
    let fields = [&msg.reference_field, &msg.value_field, &msg.datasheet_field, &msg.description_field];
    if msg.definition.is_none() && fields.iter().all(|field| field.as_ref().is_none_or(is_text_only)) {
        let Some(edited) = update_on_its_side(stored, &bt::FootprintInstance { orientation: None, ..here }, board, nets)? else { return Ok(None) };
        let angle = bt::FootprintInstance { id: msg.id.clone(), orientation: msg.orientation, ..Default::default() };
        return update_on_its_side(&flipped(edited, board)?, &angle, board, nets);
    }
    let Some(edited) = update_on_its_side(stored, &here, board, nets)? else { return Ok(None) };
    let mut named = board.clone();
    named.nets.clone_from(nets.0);
    let ctx = BoardCtx::new(&named, Kiid::NIL);
    if pack_footprint(&ctx, &edited) == pack_footprint(&ctx, stored) {
        return flipped(stored.clone(), board).map(Some);
    }
    let Some(given) = unpack_footprint(msg.clone(), board.copper_layer_count, nets)? else { return Ok(None) };
    if msg.definition.is_none() || fields.iter().any(|field| field.is_none()) || !is_made_for_the_other_side(&given, stored) {
        return Err(UnpackError::Refused(SIDE_ALONE.to_string()));
    }
    let mut start = stored.clone();
    start.drawings.clear();
    start.fields.retain(Field::is_mandatory);
    let placed = bt::FootprintInstance { id: msg.id.clone(), position: msg.position, orientation: msg.orientation, ..Default::default() };
    let Some(start) = update_on_its_side(&flipped(start, board)?, &placed, board, nets)? else { return Ok(None) };
    update_on_its_side(&start, msg, board, nets)
}

fn update_on_its_side(stored: &Footprint, msg: &bt::FootprintInstance, board: &Board, nets: &mut Nets) -> Result<Option<Footprint>, UnpackError> {
    let whole = msg.definition.is_some() && msg.attributes.is_some();
    let mut item = BoardItem::Footprint(stored.clone());
    if msg.position.is_some() {
        move_item(&mut item, unpack_vector2(msg.position.as_ref(), "position")? - stored.pos);
    }
    let mut footprint = footprint_of(item);
    if msg.orientation.is_some() {
        set_footprint_orientation(&mut footprint, unpack_angle(msg.orientation.as_ref()), board.design.max_error);
    }
    if msg.layer != bt::BoardLayer::BlUnknown as i32 {
        footprint.layer = layer_from_proto(msg.layer);
    }
    if msg.locked != ct::LockedState::LsUnknown as i32 {
        footprint.locked = is_locked(msg.locked);
    }
    let complete = bt::FootprintInstance {
        position: pack_vector2(footprint.pos),
        orientation: pack_angle(footprint.orient),
        layer: layer_to_proto(footprint.layer),
        reference_field: None,
        value_field: None,
        datasheet_field: None,
        description_field: None,
        ..msg.clone()
    };
    let Some(given) = unpack_footprint(complete, board.copper_layer_count, nets)? else { return Ok(None) };
    for (proto, id) in [
        (&msg.reference_field, FieldId::Reference),
        (&msg.value_field, FieldId::Value),
        (&msg.datasheet_field, FieldId::Datasheet),
        (&msg.description_field, FieldId::Description),
    ] {
        let before = stored.fields.iter().find(|field| field.id == id);
        if let (Some(proto), Some(before), Some(field)) = (proto, before, footprint.fields.iter_mut().find(|field| field.id == id)) {
            merge_field(proto, before, field)?;
        }
    }
    if msg.attributes.is_some() {
        footprint.attributes = given.attributes;
        footprint.allow_missing_courtyard = given.allow_missing_courtyard;
        footprint.allow_solder_mask_bridges = given.allow_solder_mask_bridges;
    }
    if msg.definition.is_some() {
        let turned = footprint.clone();
        footprint.fpid = given.fpid;
        footprint.lib_description = given.lib_description;
        footprint.keywords = given.keywords;
        footprint.net_tie_pad_groups = given.net_tie_pad_groups;
        footprint.duplicate_pad_numbers_are_jumpers = given.duplicate_pad_numbers_are_jumpers;
        footprint.jumper_pad_groups = given.jumper_pad_groups;
        footprint.private_layers = given.private_layers;
        footprint.fields.retain(Field::is_mandatory);
        footprint.fields.extend(given.fields.into_iter().filter(|field| !field.is_mandatory()));
        footprint.pads = given.pads;
        footprint.drawings = given.drawings;
        footprint.zones = given.zones;
        footprint.groups = given.groups;
        footprint.models = given.models;
        footprint.points = given.points;
        for field in footprint.fields.iter_mut().filter(|field| !field.is_mandatory()) {
            turn_with_footprint(&mut field.text, stored, &turned);
        }
        for drawing in &mut footprint.drawings {
            match drawing {
                Drawing::Text(text) => turn_with_footprint(text, stored, &turned),
                Drawing::Shape(shape) => keep_corner_order(shape, stored),
                _ => {}
            }
        }
    }
    if let Some(overrides) = &msg.overrides {
        footprint.clearance = given.clearance;
        footprint.solder_mask_margin = given.solder_mask_margin;
        if overrides.solder_paste.is_some() {
            footprint.solder_paste_margin = given.solder_paste_margin;
            footprint.solder_paste_margin_ratio = given.solder_paste_margin_ratio;
        }
        footprint.zone_connection = given.zone_connection;
    }
    if msg.symbol_path.is_some() {
        footprint.path = given.path;
        footprint.sheetname = given.sheetname;
        footprint.sheetfile = given.sheetfile;
        footprint.filters = given.filters;
    }
    if msg.embedded_files.is_some() {
        footprint.embedded_files = given.embedded_files;
    }
    if whole || !msg.variants.is_empty() {
        footprint.variants = given.variants;
    }
    if whole || !msg.symbol_units.is_empty() {
        footprint.units = given.units;
    }
    Ok(Some(footprint))
}
