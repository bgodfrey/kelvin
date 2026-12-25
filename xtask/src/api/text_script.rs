use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kelvin_api::enums::layer_to_proto;
use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::ApiResponse;
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_api::utils::{pack_poly_line, pack_text, pack_vector2};
use kelvin_engine::core::pcb_item_reads::{pad_outline, with_expr_board};
use kelvin_engine::core::Engine;
use kelvin_engine::font::get_font;
use kelvin_engine::font::strings::unescape_string;
use kelvin_engine::geom::shape::Shape;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_bbox::text_bbox;
use kelvin_engine::pcb::layer::{B_CU, F_MASK};
use kelvin_engine::pcb::pad::Pad;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::text::{EdaText, Text};
use kelvin_engine::pcb::text_polygons::effective_text_shape;
use kelvin_engine::pcb::text_vars::shown_text;
use kelvin_engine::pcb::trigo::EdaAngle;
use serde_json::json;

use super::{ok, request, with_server, Snapshot, Tally};

const PADS_PROBED: usize = 8;

fn strokes(board: &Board, text: &Text) -> Vec<ct::GraphicShape> {
    effective_text_shape(board, None, text)
        .shapes()
        .iter()
        .filter_map(|shape| match shape {
            Shape::Segment(piece) => Some(segment(piece.get_seg().a, piece.get_seg().b, i64::from(piece.width()))),
            _ => None,
        })
        .collect()
}

fn segment(start: V2, end: V2, width: i64) -> ct::GraphicShape {
    ct::GraphicShape {
        attributes: Some(ct::GraphicAttributes {
            stroke: Some(ct::StrokeAttributes { width: Some(ct::Distance { value_nm: width }), style: ct::StrokeLineStyle::SlsDefault as i32, color: None }),
            fill: Some(ct::GraphicFillAttributes { fill_type: ct::GraphicFillType::GftUnfilled as i32, color: None }),
        }),
        geometry: Some(ct::graphic_shape::Geometry::Segment(ct::GraphicSegmentAttributes { start: pack_vector2(start), end: pack_vector2(end) })),
    }
}

pub fn kicad_probes(send: &mut impl FnMut(&str, Vec<u8>, ApiResponse), snapshot: &Snapshot, document: &ct::DocumentSpecifier, token: &str) {
    let empty = Engine::empty();
    for (label, text, angle, italic) in [
        ("30 degrees", "Rotated label", 30.0, false),
        ("90 degrees", "Rotated label", 90.0, false),
        ("225 degrees", "Rotated label", 225.0, false),
        ("multiline", "First line\nthe second, longer line", 0.0, false),
        ("multiline at 30 degrees", "First line\nthe second, longer line", 30.0, false),
        ("italic", "Slanted label", 0.0, true),
        ("italic at 225 degrees", "Slanted label", 225.0, true),
    ] {
        let base = EdaText { text: text.to_string(), pos: V2::new(10_000_000, 20_000_000), stroke_width: 150_000, angle: EdaAngle(angle), italic, multiline: true, ..EdaText::default() };
        let args = json!({
            "text": text,
            "position": [base.pos.x, base.pos.y],
            "size": [base.size.x, base.size.y],
            "thickness": base.stroke_width,
            "angle": angle,
            "italic": italic,
        });
        let reply = empty.query("text.extents", &args).unwrap_or_else(|error| panic!("text.extents {label}: {error}"));
        let value = |key: &str| reply[key].as_i64().expect("a length");
        let expected = ct::Box2 { position: Some(ct::Vector2 { x_nm: value("x"), y_nm: value("y") }), size: Some(ct::Vector2 { x_nm: value("width"), y_nm: value("height") }) };
        send(&format!("GetTextExtents ({label})"), request(token, &cmd::GetTextExtents { text: Some(pack_text(&base)) }), ok(token, &expected));
    }

    let engine = Engine::open(&snapshot.path).expect("the copy opened once");
    let mut uses: BTreeMap<Kiid, usize> = BTreeMap::new();
    for pad in snapshot.board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        *uses.entry(pad.uuid).or_default() += 1;
    }
    let pads: Vec<&Pad> = snapshot.board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| uses[&pad.uuid] == 1).take(PADS_PROBED).collect();
    let ids: Vec<ct::Kiid> = pads.iter().map(|pad| ct::Kiid { value: pad.uuid.to_string() }).collect();
    for (layer, name) in [(F_MASK, "F.Mask"), (B_CU, "B.Cu")] {
        let polygons: Vec<ct::PolygonWithHoles> = with_expr_board(&engine, |_, settings| {
            pads.iter().map(|pad| ct::PolygonWithHoles { outline: Some(pack_poly_line(&pad_outline(pad, layer, settings.max_error))), holes: Vec::new() }).collect()
        })
        .expect("the board has connectivity");
        let expected = bc::PadShapeAsPolygonResponse { pads: ids.clone(), polygons };
        let get = bc::GetPadShapeAsPolygon { board: Some(document.clone()), pads: ids.clone(), layer: layer_to_proto(layer) };
        send(&format!("GetPadShapeAsPolygon ({name})"), request(token, &get), ok(token, &expected));
    }
}

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, _snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected: ApiResponse| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let board = with_server(shared, |api| api.engine.design().board.clone().expect("a board").1);
    let texts: Vec<_> = board
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Text(text)
                if !text.knockout
                    && shown_text(&board, None, text, 0) == unescape_string(&text.base.text)
                    && !get_font(&text.base.font_name, text.base.bold, text.base.italic, &[]).is_outline() =>
            {
                Some(text)
            }
            _ => None,
        })
        .take(4)
        .collect();
    for text in &texts {
        let message = pack_text(&text.base);
        let bbox = text_bbox(&board, None, text);
        let extents = ct::Box2 { position: pack_vector2(bbox.position()), size: Some(ct::Vector2 { x_nm: bbox.width(), y_nm: bbox.height() }) };
        send("GetTextExtents", request(token, &cmd::GetTextExtents { text: Some(message.clone()) }), ok(token, &extents));

        let expected_shapes = |extra: Vec<ct::GraphicShape>| {
            let mut shapes = strokes(&board, text);
            shapes.extend(extra);
            shapes
        };
        let plain = cmd::TextOrTextBox { inner: Some(cmd::text_or_text_box::Inner::Text(message.clone())) };
        let response = cmd::GetTextAsShapesResponse {
            text_with_shapes: vec![cmd::TextWithShapes { text: Some(plain.clone()), shapes: Some(ct::CompoundShape { shapes: expected_shapes(Vec::new()) }) }],
        };
        send("GetTextAsShapes", request(token, &cmd::GetTextAsShapes { text: vec![plain] }), ok(token, &response));

        let mut moved = message.clone();
        moved.position = pack_vector2(V2::new(0, 0));
        let width = 150_000;
        let mut attributes = message.attributes.clone().unwrap_or_default();
        attributes.stroke_width = Some(ct::Distance { value_nm: width });
        let textbox = ct::TextBox {
            top_left: pack_vector2(V2::new(-1_000_000, -500_000)),
            bottom_right: pack_vector2(V2::new(3_000_000, 700_000)),
            attributes: Some(attributes.clone()),
            text: message.text.clone(),
            ..ct::TextBox::default()
        };
        let boxed = cmd::TextOrTextBox { inner: Some(cmd::text_or_text_box::Inner::Textbox(textbox)) };
        let mut dummy = Text::clone(text);
        dummy.base.pos = V2::new(0, 0);
        dummy.base.stroke_width = width as i32;
        let mut shapes = strokes(&board, &dummy);
        let border = |start: V2, end: V2| ct::GraphicShape {
            attributes: Some(ct::GraphicAttributes { stroke: Some(ct::StrokeAttributes { width: Some(ct::Distance { value_nm: width }), ..ct::StrokeAttributes::default() }), fill: None }),
            geometry: Some(ct::graphic_shape::Geometry::Segment(ct::GraphicSegmentAttributes { start: pack_vector2(start), end: pack_vector2(end) })),
        };
        let (tl, br) = (V2::new(-1_000_000, -500_000), V2::new(3_000_000, 700_000));
        shapes.extend([border(tl, V2::new(br.x, tl.y)), border(V2::new(br.x, tl.y), br), border(br, V2::new(tl.x, br.y)), border(V2::new(tl.x, br.y), tl)]);
        let response = cmd::GetTextAsShapesResponse { text_with_shapes: vec![cmd::TextWithShapes { text: Some(boxed.clone()), shapes: Some(ct::CompoundShape { shapes }) }] };
        send("GetTextAsShapes (text box)", request(token, &cmd::GetTextAsShapes { text: vec![boxed] }), ok(token, &response));
    }
}
