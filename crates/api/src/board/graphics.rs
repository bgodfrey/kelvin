// Port of KiCad 10.0.8 the protobuf Serialize and Deserialize methods of pcbnew/pcb_shape.cpp, pcbnew/pcb_text.cpp,
// pcbnew/pcb_textbox.cpp and pcbnew/pcb_field.cpp.

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::F_SILKS;
use kelvin_engine::pcb::shape::{poly_set_vertices, Shape, ShapeType};
use kelvin_engine::pcb::text::{Field, FieldId, Text};
use kelvin_engine::pcb::textbox::TextBox;

use super::{BoardCtx, Nets};
use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

fn parent(ctx: &BoardCtx, footprint: Option<Kiid>) -> Option<ct::Kiid> {
    footprint.map_or_else(|| ctx.board_parent(), pack_kiid)
}

pub fn pack_board_shape(ctx: &BoardCtx, shape: &Shape, footprint: Option<Kiid>) -> bt::BoardGraphicShape {
    let mut base = shape.base.clone();
    if kelvin_engine::backplane::compatible() && footprint.is_some() && base.shape == ShapeType::Rectangle {
        base.normalize();
    }
    bt::BoardGraphicShape {
        shape: Some(pack_shape(&base)),
        layer: layer_to_proto(shape.layer),
        net: ctx.pack_net(shape.net),
        id: pack_kiid(shape.uuid),
        locked: locked_state(ctx.is_locked(shape.uuid, shape.locked)),
        parent: parent(ctx, footprint),
        solder_mask: shape.has_solder_mask.then(|| bt::SolderMaskOverrides {
            solder_mask_margin: shape.local_solder_mask_margin.and_then(pack_distance),
            expose_copper: true,
        }),
    }
}

pub fn unpack_board_shape(msg: &bt::BoardGraphicShape, nets: &mut Nets) -> Result<Shape, UnpackError> {
    let mut shape = Shape::new(ShapeType::Segment);
    shape.uuid = kiid_or_random(msg.id.as_ref());
    shape.locked = is_locked(msg.locked);
    shape.set_layer(layer_from_proto(msg.layer));
    shape.net = nets.unpack(msg.net.as_ref());
    unpack_shape(&mut shape.base, &msg.shape.clone().unwrap_or_default())?;
    match &msg.solder_mask {
        Some(overrides) => {
            shape.has_solder_mask = overrides.expose_copper;
            shape.local_solder_mask_margin = overrides.solder_mask_margin.as_ref().map(|m| unpack_distance(Some(m), "solder_mask_margin")).transpose()?;
        }
        None => {
            shape.has_solder_mask = false;
            shape.local_solder_mask_margin = None;
        }
    }
    Ok(shape)
}

pub fn pack_board_text(ctx: &BoardCtx, text: &Text, footprint: Option<Kiid>) -> bt::BoardText {
    bt::BoardText {
        id: pack_kiid(text.uuid),
        text: Some(pack_text(&text.base)),
        layer: layer_to_proto(text.layer),
        knockout: text.knockout,
        locked: locked_state(ctx.is_locked(text.uuid, text.locked)),
        parent: parent(ctx, footprint),
    }
}

pub fn unpack_board_text(msg: &bt::BoardText, mut text: Text) -> Result<Text, UnpackError> {
    text.layer = layer_from_proto(msg.layer);
    text.uuid = kiid_or_random(msg.id.as_ref());
    text.knockout = msg.knockout;
    text.locked = is_locked(msg.locked);
    let proto = msg.text.clone().unwrap_or_default();
    unpack_text(&mut text.base, &proto)?;
    text.base.pos = unpack_vector2(proto.position.as_ref(), "position")?;
    Ok(text)
}

pub fn pack_board_text_box(ctx: &BoardCtx, textbox: &TextBox, footprint: Option<Kiid>) -> bt::BoardTextBox {
    let shape = &textbox.shape;
    let position = match shape.shape {
        ShapeType::Poly => poly_set_vertices(&shape.poly).next().unwrap_or_default(),
        _ => shape.start,
    };
    bt::BoardTextBox {
        id: pack_kiid(textbox.uuid),
        textbox: Some(ct::TextBox {
            top_left: pack_vector2(position),
            bottom_right: pack_vector2(shape.end),
            attributes: Some(pack_text_attributes(&textbox.text)),
            text: textbox.text.text.clone(),
            border_enabled: textbox.border_enabled,
            margin_left: pack_distance(textbox.margin_left),
            margin_top: pack_distance(textbox.margin_top),
            margin_right: pack_distance(textbox.margin_right),
            margin_bottom: pack_distance(textbox.margin_bottom),
        }),
        layer: layer_to_proto(textbox.layer),
        locked: locked_state(ctx.is_locked(textbox.uuid, textbox.locked)),
        parent: parent(ctx, footprint),
        knockout: textbox.knockout,
    }
}

pub fn unpack_board_text_box(msg: &bt::BoardTextBox, mut textbox: TextBox) -> Result<TextBox, UnpackError> {
    textbox.uuid = kiid_or_random(msg.id.as_ref());
    textbox.layer = layer_from_proto(msg.layer);
    textbox.locked = is_locked(msg.locked);
    let proto = msg.textbox.clone().unwrap_or_default();
    textbox.shape.start = unpack_vector2(proto.top_left.as_ref(), "top_left")?;
    textbox.shape.end = unpack_vector2(proto.bottom_right.as_ref(), "bottom_right")?;
    textbox.text.text = proto.text.clone();
    if let Some(attributes) = &proto.attributes {
        unpack_text_attributes(&mut textbox.text, attributes)?;
        let angle = textbox.text.angle.normalized();
        textbox.text.set_text_angle(angle);
    }
    for (value, margin, field) in [
        (&proto.margin_left, &mut textbox.margin_left, "margin_left"),
        (&proto.margin_top, &mut textbox.margin_top, "margin_top"),
        (&proto.margin_right, &mut textbox.margin_right, "margin_right"),
        (&proto.margin_bottom, &mut textbox.margin_bottom, "margin_bottom"),
    ] {
        if let Some(value) = value {
            *margin = unpack_distance(Some(value), field)?;
        }
    }
    textbox.border_enabled = proto.border_enabled;
    textbox.knockout = msg.knockout;
    Ok(textbox)
}

fn field_id_from_proto(id: i32) -> FieldId {
    match id {
        1 => FieldId::Reference,
        2 => FieldId::Value,
        3 => FieldId::Footprint,
        4 => FieldId::Datasheet,
        5 => FieldId::Description,
        _ => FieldId::User,
    }
}

pub fn pack_field(ctx: &BoardCtx, field: &Field, footprint: Kiid) -> bt::Field {
    bt::Field {
        id: Some(bt::FieldId { id: field.id as i32 }),
        name: field.name(),
        text: Some(pack_board_text(ctx, &field.text, Some(footprint))),
        visible: field.text.base.visible,
    }
}

pub fn unpack_field(msg: &bt::Field, field: &mut Field) -> Result<(), UnpackError> {
    if let Some(id) = &msg.id {
        field.id = field_id_from_proto(id.id);
    }
    if !field.is_mandatory() {
        field.name = msg.name.clone();
    }
    if let Some(text) = &msg.text {
        field.text = unpack_board_text(text, field.text.clone())?;
    }
    field.text.base.visible = msg.visible;
    if msg.text.as_ref().map_or(0, |text| text.layer) == bt::BoardLayer::BlUnknown as i32 {
        field.text.layer = F_SILKS;
    }
    Ok(())
}
