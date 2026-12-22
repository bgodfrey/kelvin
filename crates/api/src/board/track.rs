// Port of KiCad 10.0.8 the protobuf Serialize and Deserialize methods of pcbnew/pcb_track.cpp (PCB_TRACK, PCB_ARC,
// PCB_VIA) and pcbnew/padstack.cpp (PADSTACK, with unpackCopperLayer).

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, B_CU, F_CU, UNDEFINED_LAYER};
use kelvin_engine::pcb::padstack::{
    default_thermal_spoke_angle_for_shape, DrillProps, DrillShape, PadShape, Padstack, PadstackMode, PostMachining, PostMachiningMode, Primitive,
    INNER_LAYERS,
};
use kelvin_engine::pcb::track::{Track, Via};

use super::graphics::{pack_board_shape, unpack_board_shape};
use super::{pack_layer_set, pack_teardrop, pack_zone_layer_overrides, unpack_layer_set, unpack_teardrop, unpack_zone_layer_overrides, BoardCtx, Nets};
use crate::enums::*;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

const RECT_CHAMFER_TOP_LEFT: i32 = 1;
const RECT_CHAMFER_TOP_RIGHT: i32 = 2;
const RECT_CHAMFER_BOTTOM_LEFT: i32 = 4;
const RECT_CHAMFER_BOTTOM_RIGHT: i32 = 8;
const RECT_CHAMFER_ALL: i32 = 15;

fn pack_solder_mask(has_solder_mask: bool, margin: Option<i32>) -> Option<bt::SolderMaskOverrides> {
    has_solder_mask.then(|| bt::SolderMaskOverrides { solder_mask_margin: margin.and_then(pack_distance), expose_copper: true })
}

fn unpack_solder_mask(overrides: Option<&bt::SolderMaskOverrides>) -> Result<(bool, Option<i32>), OutOfRange> {
    match overrides {
        Some(overrides) => Ok((overrides.expose_copper, overrides.solder_mask_margin.as_ref().map(|m| unpack_distance(Some(m), "solder_mask_margin")).transpose()?)),
        None => Ok((false, None)),
    }
}

pub fn pack_track(ctx: &BoardCtx, track: &Track) -> bt::Track {
    bt::Track {
        id: pack_kiid(track.uuid),
        start: pack_vector2(track.start),
        end: pack_vector2(track.end),
        width: pack_distance(track.width),
        locked: locked_state(ctx.is_locked(track.uuid, track.locked)),
        layer: layer_to_proto(track.layer),
        net: ctx.pack_net(track.net),
        parent: ctx.board_parent(),
        solder_mask: pack_solder_mask(track.has_solder_mask, track.local_solder_mask_margin),
    }
}

pub fn unpack_track(msg: &bt::Track, nets: &mut Nets) -> Result<Track, UnpackError> {
    let (has_solder_mask, local_solder_mask_margin) = unpack_solder_mask(msg.solder_mask.as_ref())?;
    Ok(Track {
        start: unpack_vector2(msg.start.as_ref(), "start")?,
        mid: None,
        end: unpack_vector2(msg.end.as_ref(), "end")?,
        width: unpack_distance(msg.width.as_ref(), "width")?,
        layer: layer_from_proto(msg.layer),
        has_solder_mask,
        local_solder_mask_margin,
        net: nets.unpack(msg.net.as_ref()),
        locked: is_locked(msg.locked),
        uuid: kiid_or_random(msg.id.as_ref()),
    })
}

pub fn pack_arc(ctx: &BoardCtx, arc: &Track) -> bt::Arc {
    bt::Arc {
        id: pack_kiid(arc.uuid),
        start: pack_vector2(arc.start),
        mid: pack_vector2(arc.mid.unwrap_or_default()),
        end: pack_vector2(arc.end),
        width: pack_distance(arc.width),
        locked: locked_state(ctx.is_locked(arc.uuid, arc.locked)),
        layer: layer_to_proto(arc.layer),
        net: ctx.pack_net(arc.net),
        parent: ctx.board_parent(),
        solder_mask: pack_solder_mask(arc.has_solder_mask, arc.local_solder_mask_margin),
    }
}

pub fn unpack_arc(msg: &bt::Arc, nets: &mut Nets) -> Result<Track, UnpackError> {
    let (has_solder_mask, local_solder_mask_margin) = unpack_solder_mask(msg.solder_mask.as_ref())?;
    Ok(Track {
        start: unpack_vector2(msg.start.as_ref(), "start")?,
        mid: Some(unpack_vector2(msg.mid.as_ref(), "mid")?),
        end: unpack_vector2(msg.end.as_ref(), "end")?,
        width: unpack_distance(msg.width.as_ref(), "width")?,
        layer: layer_from_proto(msg.layer),
        has_solder_mask,
        local_solder_mask_margin,
        net: nets.unpack(msg.net.as_ref()),
        locked: is_locked(msg.locked),
        uuid: kiid_or_random(msg.id.as_ref()),
    })
}

pub fn pack_via(ctx: &BoardCtx, via: &Via) -> bt::Via {
    let mut pad_stack = pack_padstack(ctx, &via.padstack, None);
    let design = &ctx.board.design;
    pad_stack.layers = pack_layer_set(via.layer_set(ctx.board.copper_layer_count, design.tent_vias_front, design.tent_vias_back));
    bt::Via {
        id: pack_kiid(via.uuid),
        position: pack_vector2(via.pos),
        pad_stack: Some(pad_stack),
        locked: locked_state(ctx.is_locked(via.uuid, via.locked)),
        net: ctx.pack_net(via.net),
        r#type: via_type_to_proto(via.via_type) as i32,
        parent: ctx.board_parent(),
        teardrop: Some(pack_teardrop(&via.teardrop)),
        zone_layer_overrides: pack_zone_layer_overrides(&via.zone_layer_overrides),
        is_free: via.is_free,
    }
}

pub fn unpack_via(msg: &bt::Via, mut via: Via, nets: &mut Nets) -> Result<Option<Via>, UnpackError> {
    via.uuid = kiid_or_random(msg.id.as_ref());
    via.pos = unpack_vector2(msg.position.as_ref(), "position")?;
    if !unpack_padstack(&mut via.padstack, &msg.pad_stack.clone().unwrap_or_default(), nets)? {
        return Ok(None);
    }
    via.padstack.layer_set = Lset::EMPTY;
    via.via_type = via_type_from_proto(msg.r#type());
    via.net = nets.unpack(msg.net.as_ref());
    via.locked = is_locked(msg.locked);
    match &msg.teardrop {
        Some(teardrop) => unpack_teardrop(&mut via.teardrop, teardrop)?,
        None => via.teardrop.enabled = false,
    }
    via.is_free = msg.is_free;
    via.zone_layer_overrides.clear();
    unpack_zone_layer_overrides(&mut via.zone_layer_overrides, &msg.zone_layer_overrides);
    Ok(Some(via))
}

fn unpack_optional(value: i32, (true_value, false_value): (i32, i32)) -> Option<bool> {
    if value == true_value {
        Some(true)
    } else if value == false_value {
        Some(false)
    } else {
        None
    }
}

fn pack_optional(value: Option<bool>, (true_value, false_value): (i32, i32)) -> i32 {
    match value {
        Some(true) => true_value,
        Some(false) => false_value,
        None => 0,
    }
}

const CAPPED: (i32, i32) = (bt::ViaDrillCappingMode::VdcmCapped as i32, bt::ViaDrillCappingMode::VdcmUncapped as i32);
const FILLED: (i32, i32) = (bt::ViaDrillFillingMode::VdfmFilled as i32, bt::ViaDrillFillingMode::VdfmUnfilled as i32);
const MASKED: (i32, i32) = (bt::SolderMaskMode::SmmMasked as i32, bt::SolderMaskMode::SmmUnmasked as i32);
const COVERED: (i32, i32) = (bt::ViaCoveringMode::VcmCovered as i32, bt::ViaCoveringMode::VcmUncovered as i32);
const PLUGGED: (i32, i32) = (bt::ViaPluggingMode::VpmPlugged as i32, bt::ViaPluggingMode::VpmUnplugged as i32);

fn pack_main_drill(drill: &DrillProps) -> bt::DrillProperties {
    let mut proto = pack_drill(drill);
    if kelvin_engine::backplane::compatible() && drill.size == V2::ZERO {
        proto.start_layer = layer_to_proto(UNDEFINED_LAYER);
        proto.end_layer = layer_to_proto(UNDEFINED_LAYER);
        proto.shape = bt::DrillShape::DsUndefined as i32;
    }
    proto
}

fn pack_drill(drill: &DrillProps) -> bt::DrillProperties {
    bt::DrillProperties {
        start_layer: layer_to_proto(drill.start),
        end_layer: layer_to_proto(drill.end),
        diameter: pack_vector2(drill.size),
        shape: drill_shape_to_proto(drill.shape) as i32,
        capped: pack_optional(drill.is_capped, CAPPED),
        filled: pack_optional(drill.is_filled, FILLED),
    }
}

fn unpack_drill(drill: &mut DrillProps, proto: &bt::DrillProperties) -> Result<(), OutOfRange> {
    drill.size = unpack_vector2(proto.diameter.as_ref(), "diameter")?;
    drill.start = layer_from_proto(proto.start_layer);
    drill.end = layer_from_proto(proto.end_layer);
    drill.shape = drill_shape_from_proto(proto.shape());
    drill.is_capped = unpack_optional(proto.capped, CAPPED);
    drill.is_filled = unpack_optional(proto.filled, FILLED);
    Ok(())
}

fn clear_drill(drill: &mut DrillProps) {
    drill.size = V2::default();
    drill.shape = DrillShape::Undefined;
    drill.start = UNDEFINED_LAYER;
    drill.end = UNDEFINED_LAYER;
    drill.is_capped = None;
    drill.is_filled = None;
}

fn pack_post_machining(props: &PostMachining) -> bt::PostMachiningProperties {
    let mode = match props.mode {
        Some(PostMachiningMode::Counterbore) => bt::ViaDrillPostMachiningMode::VdpmCounterbore as i32,
        Some(PostMachiningMode::Countersink) => bt::ViaDrillPostMachiningMode::VdpmCountersink as i32,
        None => 0,
    };
    bt::PostMachiningProperties { mode, size: props.size, depth: props.depth, angle: props.angle }
}

fn unpack_post_machining(props: &mut PostMachining, proto: &bt::PostMachiningProperties) {
    props.mode = match proto.mode() {
        bt::ViaDrillPostMachiningMode::VdpmCounterbore => Some(PostMachiningMode::Counterbore),
        bt::ViaDrillPostMachiningMode::VdpmCountersink => Some(PostMachiningMode::Countersink),
        _ => None,
    };
    props.size = proto.size;
    props.depth = proto.depth;
    props.angle = proto.angle;
}

fn pack_copper_layer(ctx: &BoardCtx, padstack: &Padstack, layer: PcbLayerId, footprint: Option<Kiid>) -> bt::PadStackLayer {
    let props = padstack.copper_layer(layer);
    let shape = &props.shape;
    let positions = shape.chamfered_rect_positions;
    let corners = bt::ChamferedRectCorners {
        top_left: positions & RECT_CHAMFER_TOP_LEFT != 0,
        top_right: positions & RECT_CHAMFER_TOP_RIGHT != 0,
        bottom_left: positions & RECT_CHAMFER_BOTTOM_LEFT != 0,
        bottom_right: positions & RECT_CHAMFER_BOTTOM_RIGHT != 0,
    };
    bt::PadStackLayer {
        layer: layer_to_proto(layer),
        shape: pad_shape_to_proto(shape.shape) as i32,
        size: pack_vector2(shape.size),
        corner_rounding_ratio: shape.round_rect_radius_ratio,
        chamfer_ratio: shape.chamfered_rect_ratio,
        chamfered_corners: (positions & RECT_CHAMFER_ALL != 0).then_some(corners),
        custom_shapes: props.custom_shapes.iter().map(|primitive| pack_board_shape(ctx, &primitive.shape, footprint)).collect(),
        custom_anchor_shape: pad_shape_to_proto(shape.anchor_shape) as i32,
        zone_settings: None,
        trapezoid_delta: if shape.shape == PadShape::Trapezoid { pack_vector2(shape.trapezoid_delta_size) } else { None },
        offset: pack_vector2(shape.offset),
    }
}

pub fn pack_padstack(ctx: &BoardCtx, padstack: &Padstack, footprint: Option<Kiid>) -> bt::PadStack {
    let mut proto = bt::PadStack {
        r#type: padstack_mode_to_proto(padstack.mode) as i32,
        layers: pack_layer_set(padstack.layer_set),
        angle: pack_angle(padstack.orientation),
        drill: Some(pack_main_drill(&padstack.drill)),
        ..bt::PadStack::default()
    };
    if padstack.secondary_drill.size.x > 0 {
        proto.secondary_drill = Some(pack_drill(&padstack.secondary_drill));
    }
    if padstack.tertiary_drill.size.x > 0 {
        proto.tertiary_drill = Some(pack_drill(&padstack.tertiary_drill));
    }
    if padstack.front_post_machining.mode.is_some() || padstack.front_post_machining.size > 0 {
        proto.front_post_machining = Some(pack_post_machining(&padstack.front_post_machining));
    }
    if padstack.back_post_machining.mode.is_some() || padstack.back_post_machining.size > 0 {
        proto.back_post_machining = Some(pack_post_machining(&padstack.back_post_machining));
    }
    proto.copper_layers = padstack.unique_layers().into_iter().map(|layer| pack_copper_layer(ctx, padstack, layer, footprint)).collect();
    let all = padstack.copper_layer(F_CU);
    let mut zone_settings: Option<bt::ZoneConnectionSettings> = None;
    if let Some(connection) = all.zone_connection {
        zone_settings.get_or_insert_with(Default::default).zone_connection = zone_connection_to_proto(connection) as i32;
    }
    if let Some(gap) = all.thermal_gap {
        thermals(&mut zone_settings).gap = pack_distance(gap);
    }
    if let Some(width) = all.thermal_spoke_width {
        thermals(&mut zone_settings).width = pack_distance(width);
    }
    if let Some(angle) = all.thermal_spoke_angle {
        thermals(&mut zone_settings).angle = pack_angle(angle);
    }
    proto.zone_settings = zone_settings;
    proto.unconnected_layer_removal = unconnected_layer_mode_to_proto(padstack.unconnected_layer_mode) as i32;
    let mut front: Option<bt::PadStackOuterLayer> = None;
    let mut back: Option<bt::PadStackOuterLayer> = None;
    for (side, mask, covering, plugging) in [
        (&mut front, padstack.front_mask, padstack.front_covering, padstack.front_plugging),
        (&mut back, padstack.back_mask, padstack.back_covering, padstack.back_plugging),
    ] {
        if mask.is_some() {
            side.get_or_insert_with(Default::default).solder_mask_mode = pack_optional(mask, MASKED);
        }
        if covering.is_some() {
            side.get_or_insert_with(Default::default).covering_mode = pack_optional(covering, COVERED);
        }
        if plugging.is_some() {
            side.get_or_insert_with(Default::default).plugging_mode = pack_optional(plugging, PLUGGED);
        }
    }
    for (side, mask_margin, paste_margin, paste_ratio) in [
        (&mut front, padstack.solder_mask_margin, padstack.solder_paste_margin, padstack.solder_paste_margin_ratio),
        (&mut back, padstack.back_solder_mask_margin, padstack.back_solder_paste_margin, padstack.back_solder_paste_margin_ratio),
    ] {
        if let Some(margin) = mask_margin {
            let settings = side.get_or_insert_with(Default::default).solder_mask_settings.get_or_insert_with(Default::default);
            settings.solder_mask_margin = pack_distance(margin);
        }
        if let Some(margin) = paste_margin {
            let settings = side.get_or_insert_with(Default::default).solder_paste_settings.get_or_insert_with(Default::default);
            settings.solder_paste_margin = pack_distance(margin);
        }
        if let Some(ratio) = paste_ratio {
            let settings = side.get_or_insert_with(Default::default).solder_paste_settings.get_or_insert_with(Default::default);
            settings.solder_paste_margin_ratio = Some(ct::Ratio { value: ratio });
        }
    }
    proto.front_outer_layers = front;
    proto.back_outer_layers = back;
    proto
}

fn thermals(settings: &mut Option<bt::ZoneConnectionSettings>) -> &mut bt::ThermalSpokeSettings {
    settings.get_or_insert_with(Default::default).thermal_spokes.get_or_insert_with(Default::default)
}

fn unpack_copper_layer(padstack: &mut Padstack, proto: &bt::PadStackLayer, nets: &mut Nets) -> Result<bool, UnpackError> {
    let layer = layer_from_proto(proto.layer);
    if padstack.mode == PadstackMode::Normal && layer != F_CU {
        return Ok(false);
    }
    if padstack.mode == PadstackMode::FrontInnerBack && layer != F_CU && layer != INNER_LAYERS && layer != B_CU {
        return Ok(false);
    }
    padstack.set_size(unpack_vector2(proto.size.as_ref(), "size")?, layer);
    let props = padstack.copper_layer_mut(layer);
    props.shape.shape = pad_shape_from_proto(proto.shape());
    props.shape.offset = unpack_vector2(proto.offset.as_ref(), "offset")?;
    props.shape.anchor_shape = pad_shape_from_proto(proto.custom_anchor_shape());
    props.shape.chamfered_rect_ratio = proto.chamfer_ratio;
    props.shape.round_rect_radius_ratio = proto.corner_rounding_ratio;
    if props.shape.shape == PadShape::Trapezoid
        && let Some(delta) = &proto.trapezoid_delta
    {
        props.shape.trapezoid_delta_size = unpack_vector2(Some(delta), "trapezoid_delta")?;
    }
    let corners = proto.chamfered_corners.unwrap_or_default();
    for (set, bit) in [
        (corners.top_left, RECT_CHAMFER_TOP_LEFT),
        (corners.top_right, RECT_CHAMFER_TOP_RIGHT),
        (corners.bottom_left, RECT_CHAMFER_BOTTOM_LEFT),
        (corners.bottom_right, RECT_CHAMFER_BOTTOM_RIGHT),
    ] {
        if set {
            props.shape.chamfered_rect_positions |= bit;
        }
    }
    let mut custom_shapes = Vec::new();
    for shape in &proto.custom_shapes {
        custom_shapes.push(Primitive { shape: unpack_board_shape(shape, nets)?, proxy: false });
    }
    props.custom_shapes = custom_shapes;
    Ok(true)
}

pub fn unpack_padstack(padstack: &mut Padstack, proto: &bt::PadStack, nets: &mut Nets) -> Result<bool, UnpackError> {
    padstack.mode = padstack_mode_from_proto(proto.r#type());
    padstack.layer_set = unpack_layer_set(&proto.layers);
    padstack.orientation = unpack_angle(proto.angle.as_ref());
    unpack_drill(&mut padstack.drill, &proto.drill.clone().unwrap_or_default())?;
    if let Some(front) = &proto.front_post_machining {
        unpack_post_machining(&mut padstack.front_post_machining, front);
    }
    if let Some(back) = &proto.back_post_machining {
        unpack_post_machining(&mut padstack.back_post_machining, back);
    }
    match &proto.secondary_drill {
        Some(secondary) => unpack_drill(&mut padstack.secondary_drill, secondary)?,
        None => clear_drill(&mut padstack.secondary_drill),
    }
    match &proto.tertiary_drill {
        Some(tertiary) => unpack_drill(&mut padstack.tertiary_drill, tertiary)?,
        None => clear_drill(&mut padstack.tertiary_drill),
    }
    for layer in &proto.copper_layers {
        if !unpack_copper_layer(padstack, layer, nets)? {
            return Ok(false);
        }
    }
    let all = padstack.copper_layer_mut(F_CU);
    all.thermal_gap = None;
    all.thermal_spoke_width = None;
    match &proto.zone_settings {
        Some(settings) => {
            all.zone_connection = Some(zone_connection_from_proto(settings.zone_connection()));
            if let Some(thermals) = &settings.thermal_spokes {
                all.thermal_gap = thermals.gap.as_ref().map(|gap| unpack_distance(Some(gap), "gap")).transpose()?;
                all.thermal_spoke_width = thermals.width.as_ref().map(|width| unpack_distance(Some(width), "width")).transpose()?;
                padstack.set_thermal_spoke_angle(unpack_angle(thermals.angle.as_ref()), F_CU);
            }
        }
        None => {
            all.zone_connection = Some(zone_connection_from_proto(bt::ZoneConnectionStyle::ZcsInherited));
            all.thermal_spoke_angle = Some(default_thermal_spoke_angle_for_shape(all.shape.shape));
        }
    }
    padstack.unconnected_layer_mode = unconnected_layer_mode_from_proto(proto.unconnected_layer_removal());
    let front = proto.front_outer_layers.clone().unwrap_or_default();
    let back = proto.back_outer_layers.clone().unwrap_or_default();
    padstack.front_mask = unpack_optional(front.solder_mask_mode, MASKED);
    padstack.back_mask = unpack_optional(back.solder_mask_mode, MASKED);
    padstack.front_covering = unpack_optional(front.covering_mode, COVERED);
    padstack.back_covering = unpack_optional(back.covering_mode, COVERED);
    padstack.front_plugging = unpack_optional(front.plugging_mode, PLUGGED);
    padstack.back_plugging = unpack_optional(back.plugging_mode, PLUGGED);
    padstack.solder_mask_margin = front.solder_mask_settings.and_then(|s| s.solder_mask_margin).map(|m| unpack_distance(Some(&m), "solder_mask_margin")).transpose()?;
    let paste = front.solder_paste_settings.unwrap_or_default();
    padstack.solder_paste_margin = paste.solder_paste_margin.map(|m| unpack_distance(Some(&m), "solder_paste_margin")).transpose()?;
    padstack.solder_paste_margin_ratio = paste.solder_paste_margin_ratio.map(|r| r.value);
    padstack.back_solder_mask_margin = back.solder_mask_settings.and_then(|s| s.solder_mask_margin).map(|m| unpack_distance(Some(&m), "solder_mask_margin")).transpose()?;
    let back_paste = back.solder_paste_settings.unwrap_or_default();
    padstack.back_solder_paste_margin = back_paste.solder_paste_margin.map(|m| unpack_distance(Some(&m), "solder_paste_margin")).transpose()?;
    padstack.back_solder_paste_margin_ratio = back_paste.solder_paste_margin_ratio.map(|r| r.value);
    Ok(true)
}
