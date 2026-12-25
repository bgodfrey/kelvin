// Port of KiCad 10.0.8 the protobuf Serialize and Deserialize methods of pcbnew/pcb_dimension.cpp, with the
// dimension enum conversions of pcbnew/api/api_pcb_enums.cpp.

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::dimension::{ArrowDirection, Dimension, DimensionKind};

use super::BoardCtx;
use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

fn shifted_to_proto(value: i32) -> i32 {
    value + 1
}

fn shifted_from_proto(value: i32, unknown: i32) -> i32 {
    if value == 0 { unknown } else { value - 1 }
}

const UNITS_AUTOMATIC: i32 = 3;
const UNITS_FORMAT_NO_SUFFIX: i32 = 0;
const PRECISION_V_VV: i32 = 6;
const TEXT_POSITION_OUTSIDE: i32 = 0;
const TEXT_BORDER_NONE: i32 = 0;

pub fn pack_dimension(ctx: &BoardCtx, dimension: &Dimension, footprint: Option<Kiid>) -> bt::Dimension {
    use bt::dimension::DimensionStyle;
    let text = &dimension.text;
    let mut packed_text = pack_text(&text.base);
    packed_text.text = dimension.get_value_text();
    let style = match dimension.kind {
        DimensionKind::Aligned { height, extension_height } => DimensionStyle::Aligned(bt::AlignedDimensionAttributes {
            start: pack_vector2(dimension.start),
            end: pack_vector2(dimension.end),
            height: pack_distance(height),
            extension_height: pack_distance(extension_height),
        }),
        DimensionKind::Orthogonal { height, extension_height, vertical } => DimensionStyle::Orthogonal(bt::OrthogonalDimensionAttributes {
            start: pack_vector2(dimension.start),
            end: pack_vector2(dimension.end),
            height: pack_distance(height),
            extension_height: pack_distance(extension_height),
            alignment: if vertical { ct::AxisAlignment::AaYAxis } else { ct::AxisAlignment::AaXAxis } as i32,
        }),
        DimensionKind::Radial { leader_length } => DimensionStyle::Radial(bt::RadialDimensionAttributes {
            center: pack_vector2(dimension.start),
            radius_point: pack_vector2(dimension.end),
            leader_length: pack_distance(leader_length),
        }),
        DimensionKind::Leader { text_border } => DimensionStyle::Leader(bt::LeaderDimensionAttributes {
            start: pack_vector2(dimension.start),
            end: pack_vector2(dimension.end),
            border_style: shifted_to_proto(text_border),
        }),
        DimensionKind::Center => {
            DimensionStyle::Center(bt::CenterDimensionAttributes { center: pack_vector2(dimension.start), end: pack_vector2(dimension.end) })
        }
    };
    bt::Dimension {
        id: pack_kiid(text.uuid),
        locked: locked_state(ctx.is_locked(text.uuid, text.locked)),
        layer: layer_to_proto(text.layer),
        text: Some(packed_text),
        override_text_enabled: dimension.override_text.is_some(),
        override_text: dimension.override_text.clone().unwrap_or_default(),
        prefix: dimension.prefix.clone(),
        suffix: dimension.suffix.clone(),
        unit: shifted_to_proto(dimension.units_mode()),
        unit_format: shifted_to_proto(dimension.units_format),
        arrow_direction: match dimension.arrow_direction {
            ArrowDirection::Inward => bt::DimensionArrowDirection::DadInward,
            ArrowDirection::Outward => bt::DimensionArrowDirection::DadOutward,
        } as i32,
        precision: shifted_to_proto(dimension.precision),
        suppress_trailing_zeroes: dimension.suppress_zeroes,
        line_thickness: pack_distance(dimension.line_thickness),
        arrow_length: pack_distance(dimension.arrow_length),
        extension_offset: pack_distance(dimension.extension_offset),
        text_position: shifted_to_proto(dimension.text_position),
        keep_text_aligned: dimension.keep_text_aligned,
        parent: footprint.map_or_else(|| ctx.board_parent(), pack_kiid),
        dimension_style: Some(style),
    }
}

pub fn new_dimension(msg: &bt::Dimension) -> Option<Dimension> {
    use bt::dimension::DimensionStyle;
    let kind = match msg.dimension_style.as_ref()? {
        DimensionStyle::Aligned(_) => DimensionKind::Aligned { height: 0, extension_height: 0 },
        DimensionStyle::Orthogonal(_) => DimensionKind::Orthogonal { height: 0, extension_height: 0, vertical: false },
        DimensionStyle::Radial(_) => DimensionKind::Radial { leader_length: 0 },
        DimensionStyle::Leader(_) => DimensionKind::Leader { text_border: TEXT_BORDER_NONE },
        DimensionStyle::Center(_) => DimensionKind::Center,
    };
    Some(Dimension::new(kind))
}

pub fn unpack_dimension(msg: bt::Dimension, mut dimension: Dimension) -> Result<Option<Dimension>, UnpackError> {
    use bt::dimension::DimensionStyle;
    dimension.text.layer = layer_from_proto(msg.layer);
    dimension.text.uuid = kiid_or_random(msg.id.as_ref());
    dimension.text.locked = is_locked(msg.locked);
    dimension.arrow_direction =
        if msg.arrow_direction() == bt::DimensionArrowDirection::DadInward { ArrowDirection::Inward } else { ArrowDirection::Outward };
    unpack_text(&mut dimension.text.base, msg.text.unwrap_or_default())?;
    dimension.override_text = msg.override_text_enabled.then_some(msg.override_text);
    dimension.prefix = msg.prefix;
    dimension.suffix = msg.suffix;
    dimension.set_units_mode(shifted_from_proto(msg.unit, UNITS_AUTOMATIC));
    dimension.units_format = shifted_from_proto(msg.unit_format, UNITS_FORMAT_NO_SUFFIX);
    dimension.precision = shifted_from_proto(msg.precision, PRECISION_V_VV);
    dimension.suppress_zeroes = msg.suppress_trailing_zeroes;
    dimension.line_thickness = unpack_distance(msg.line_thickness.as_ref(), "line_thickness")?;
    dimension.arrow_length = unpack_distance(msg.arrow_length.as_ref(), "arrow_length")?;
    dimension.extension_offset = unpack_distance(msg.extension_offset.as_ref(), "extension_offset")?;
    dimension.text_position = shifted_from_proto(msg.text_position, TEXT_POSITION_OUTSIDE);
    dimension.keep_text_aligned = msg.keep_text_aligned;
    dimension.update();
    let Some(style) = msg.dimension_style.as_ref() else { return Ok(None) };
    match (&mut dimension.kind, style) {
        (DimensionKind::Aligned { height, extension_height }, DimensionStyle::Aligned(aligned)) => {
            dimension.start = unpack_vector2(aligned.start.as_ref(), "start")?;
            dimension.end = unpack_vector2(aligned.end.as_ref(), "end")?;
            *height = unpack_distance(aligned.height.as_ref(), "height")?;
            *extension_height = unpack_distance(aligned.extension_height.as_ref(), "extension_height")?;
        }
        (DimensionKind::Orthogonal { height, extension_height, vertical }, DimensionStyle::Orthogonal(orthogonal)) => {
            dimension.start = unpack_vector2(orthogonal.start.as_ref(), "start")?;
            dimension.end = unpack_vector2(orthogonal.end.as_ref(), "end")?;
            *height = unpack_distance(orthogonal.height.as_ref(), "height")?;
            *extension_height = unpack_distance(orthogonal.extension_height.as_ref(), "extension_height")?;
            *vertical = orthogonal.alignment() == ct::AxisAlignment::AaYAxis;
        }
        (DimensionKind::Radial { leader_length }, DimensionStyle::Radial(radial)) => {
            dimension.start = unpack_vector2(radial.center.as_ref(), "center")?;
            dimension.end = unpack_vector2(radial.radius_point.as_ref(), "radius_point")?;
            *leader_length = unpack_distance(radial.leader_length.as_ref(), "leader_length")?;
        }
        (DimensionKind::Leader { text_border }, DimensionStyle::Leader(leader)) => {
            dimension.start = unpack_vector2(leader.start.as_ref(), "start")?;
            dimension.end = unpack_vector2(leader.end.as_ref(), "end")?;
            *text_border = shifted_from_proto(leader.border_style, TEXT_BORDER_NONE);
        }
        (DimensionKind::Center, DimensionStyle::Center(center)) => {
            dimension.start = unpack_vector2(center.center.as_ref(), "center")?;
            dimension.end = unpack_vector2(center.end.as_ref(), "end")?;
        }
        _ => return Ok(None),
    }
    dimension.update();
    Ok(Some(dimension))
}
