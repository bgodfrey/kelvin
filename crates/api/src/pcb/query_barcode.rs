// Port of KiCad 10.0.8 pcbnew/pcb_barcode.cpp: the PCB_BARCODE geometry queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::barcode::Barcode;
use kelvin_engine::pcb::barcode_geom::BarcodeShape;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::PcbLayerId;
use prost::Message;
use serde_json::{json, Value};

use super::query::{hex_bytes, polygons, Arguments};
use super::query_zone::parsed_set;
use crate::board::unpack_barcode;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn unpacked_barcode(arguments: &Arguments) -> Result<Barcode, ApiResponseStatus> {
    let bytes = hex_bytes(arguments.text("data")).ok_or_else(|| bad_request("the barcode data is not hexadecimal"))?;
    let message = bt::Barcode::decode(bytes.as_slice()).map_err(|error| bad_request(format!("the barcode data is not a barcode: {error}")))?;
    Ok(unpack_barcode(message)?)
}

fn footprint_of<'a>(board: &'a Board, arguments: &Arguments) -> Option<&'a Footprint> {
    let uuid = Kiid::parse(arguments.text("footprint"))?;
    board.footprints.iter().find(|footprint| footprint.uuid == uuid).map(|footprint| &**footprint)
}

fn set_argument(arguments: &Arguments, name: &str) -> ShapePolySet {
    arguments.value(name).map_or_else(ShapePolySet::new, parsed_set)
}

fn box_json(set: &ShapePolySet) -> Value {
    let bbox: Box2I = set.bbox(0);
    json!({ "valid": set.outline_count() > 0, "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height() })
}

fn text_position(barcode: &Barcode, arguments: &Arguments) -> V2 {
    if arguments.value("text_x").is_some() { V2::new(arguments.integer("text_x") as i32, arguments.integer("text_y") as i32) } else { barcode.pos }
}

pub(super) fn answer(board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let barcode = unpacked_barcode(arguments)?;
    let footprint = footprint_of(board, arguments);
    Ok(match name {
        "barcode.assemble" => {
            let shape = barcode.assemble_with_text_at(board, footprint, text_position(&barcode, arguments));
            json!({
                "poly": polygons(&shape.poly),
                "symbol": polygons(&shape.symbol_poly),
                "text": polygons(&shape.text_poly),
                "bbox": box_json(&shape.poly),
                "last_error": shape.last_error,
                "width": shape.width,
                "height": shape.height,
            })
        }
        "barcode.compute" => {
            let (symbol, last_error) = barcode.compute_symbol(board, footprint);
            json!({ "symbol": polygons(&symbol), "last_error": last_error })
        }
        "barcode.text_poly" => json!({ "text": polygons(&barcode.compute_text_poly(board, footprint, &set_argument(arguments, "symbol"), text_position(&barcode, arguments))) }),
        "barcode.set_rect" => {
            let mut symbol = set_argument(arguments, "symbol");
            let corner = |x: &str, y: &str| V2::new(arguments.integer(x) as i32, arguments.integer(y) as i32);
            let (position, width, height) = barcode.set_rect(&mut symbol, corner("left", "top"), corner("right", "bottom"));
            json!({ "symbol": polygons(&symbol), "x": position.x, "y": position.y, "width": width, "height": height })
        }
        "barcode.hull" => {
            let shape = BarcodeShape { symbol_poly: set_argument(arguments, "symbol"), text_poly: set_argument(arguments, "text"), ..BarcodeShape::default() };
            let mut buffer = ShapePolySet::new();
            barcode.bounding_hull(&shape, &mut buffer, PcbLayerId(arguments.integer("layer") as i32), arguments.integer("clearance") as i32);
            polygons(&buffer)
        }
        "barcode.inflate" => {
            let mut poly = set_argument(arguments, "poly");
            let error_loc = if arguments.integer("error_loc") == 0 { ErrorLoc::Outside } else { ErrorLoc::Inside };
            poly.inflate(arguments.integer("clearance") as i32, CornerStrategy::ChamferAcuteCorners, arguments.integer("error") as i32, error_loc == ErrorLoc::Inside);
            polygons(&poly)
        }
        "barcode.shown_text" => json!({ "text": barcode.shown_text(board, footprint) }),
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}
