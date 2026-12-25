// Port of KiCad 10.0.8 common/api/api_handler_common.cpp (handleGetTextExtents, handleGetTextAsShapes) and
// common/eda_text.cpp (EDA_TEXT::Deserialize, GetTextBox, GetEffectiveTextShape).

use kelvin_engine::core::pcb_item_reads::text_extents;
use kelvin_engine::font::strings::unescape_string;
use kelvin_engine::font::get_font;
use kelvin_engine::geom::shape::Shape;
use kelvin_engine::pcb::shape::{EdaShape, LineStyle, ShapeType, Stroke};
use kelvin_engine::pcb::text::EdaText;
use kelvin_engine::pcb::text_polygons::effective_shown_text_shape;

use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use crate::server::status;
use crate::utils::{OutOfRange, pack_shape, pack_vector2, unpack_text, unpack_vector2};

fn deserialize(text: ct::Text) -> Result<EdaText, OutOfRange> {
    let mut base = EdaText::default();
    unpack_text(&mut base, text)?;
    Ok(base)
}

pub fn handle_get_text_extents(request: cmd::GetTextExtents) -> Result<ct::Box2, ApiResponseStatus> {
    let base = deserialize(request.text.unwrap_or_default())?;
    let bbox = text_extents(&base);
    Ok(ct::Box2 { position: pack_vector2(bbox.position()), size: Some(ct::Vector2 { x_nm: bbox.width(), y_nm: bbox.height() }) })
}

fn segment(start: kelvin_engine::geom::V2, end: kelvin_engine::geom::V2, width: i32) -> ct::GraphicShape {
    let mut shape = EdaShape::new(ShapeType::Segment);
    shape.start = start;
    shape.end = end;
    shape.stroke = Stroke::new(width, LineStyle::Default);
    pack_shape(&shape)
}

fn border_segment(start: kelvin_engine::geom::V2, end: kelvin_engine::geom::V2, width: i64) -> ct::GraphicShape {
    ct::GraphicShape {
        attributes: Some(ct::GraphicAttributes {
            stroke: Some(ct::StrokeAttributes { width: Some(ct::Distance { value_nm: width }), ..ct::StrokeAttributes::default() }),
            fill: None,
        }),
        geometry: Some(ct::graphic_shape::Geometry::Segment(ct::GraphicSegmentAttributes { start: pack_vector2(start), end: pack_vector2(end) })),
    }
}

pub fn handle_get_text_as_shapes(request: cmd::GetTextAsShapes) -> Result<cmd::GetTextAsShapesResponse, ApiResponseStatus> {
    use cmd::text_or_text_box::Inner;
    let mut reply = cmd::GetTextAsShapesResponse::default();
    for message in request.text {
        let (text, textbox) = match &message.inner {
            Some(Inner::Textbox(textbox)) => {
                let text = ct::Text { text: textbox.text.clone(), attributes: textbox.attributes.clone(), ..ct::Text::default() };
                (text, Some(textbox))
            }
            Some(Inner::Text(text)) => (text.clone(), None),
            None => (ct::Text::default(), None),
        };
        let base = deserialize(text)?;
        if get_font(&base.font_name, base.bold, base.italic, &[]).is_outline() {
            return Err(status(ApiStatusCode::AsUnimplemented, "Kelvin does not return the outlines of an outline font as shapes yet"));
        }
        let shown = unescape_string(&base.text);
        let compound = effective_shown_text_shape(&base, &shown, base.angle.normalized());
        let mut shapes: Vec<ct::GraphicShape> = compound
            .shapes()
            .iter()
            .filter_map(|shape| match shape {
                Shape::Segment(segment_shape) => {
                    let seg = segment_shape.get_seg();
                    Some(segment(seg.a, seg.b, segment_shape.width()))
                }
                _ => None,
            })
            .collect();
        if let Some(textbox) = textbox {
            let width = textbox.attributes.as_ref().and_then(|attributes| attributes.stroke_width.as_ref()).map_or(0, |distance| distance.value_nm);
            let top_left = unpack_vector2(textbox.top_left.as_ref(), "top_left")?;
            let bottom_right = unpack_vector2(textbox.bottom_right.as_ref(), "bottom_right")?;
            let top_right = kelvin_engine::geom::V2::new(bottom_right.x, top_left.y);
            let bottom_left = kelvin_engine::geom::V2::new(top_left.x, bottom_right.y);
            shapes.push(border_segment(top_left, top_right, width));
            shapes.push(border_segment(top_right, bottom_right, width));
            shapes.push(border_segment(bottom_right, bottom_left, width));
            shapes.push(border_segment(bottom_left, top_left, width));
        }
        reply.text_with_shapes.push(cmd::TextWithShapes { text: Some(message), shapes: Some(ct::CompoundShape { shapes }) });
    }
    Ok(reply)
}
