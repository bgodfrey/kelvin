// Port of KiCad 10.0.8 pcbnew/connectivity/connectivity_data.cpp: the CONNECTIVITY_DATA queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_connected_item::ItemRef as ConnectedRef;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::item_hit::Area;
use kelvin_engine::pcb::layer::PcbLayerId;
use serde_json::{json, Value};

use super::info::{connected_item, connected_ref_by_uuid, item_uuid};
use super::{board, PcbHandler};
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::{bad_request, unhandled};

pub(super) struct Arguments(pub(super) Value);

impl Arguments {
    pub(super) fn integer(&self, name: &str) -> i64 {
        self.0.get(name).and_then(Value::as_i64).unwrap_or(0)
    }

    pub(super) fn text(&self, name: &str) -> &str {
        self.0.get(name).and_then(Value::as_str).unwrap_or_default()
    }

    pub(super) fn strings(&self, name: &str) -> Vec<String> {
        self.0.get(name).and_then(Value::as_array).map_or_else(Vec::new, |values| values.iter().filter_map(Value::as_str).map(str::to_owned).collect())
    }

    pub(super) fn value(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|value| !value.is_null())
    }

    pub(super) fn points(&self, name: &str) -> Vec<(i64, i64)> {
        self.0.get(name).and_then(Value::as_array).map_or_else(Vec::new, |values| {
            values.iter().filter_map(|value| Some((value.get(0)?.as_i64()?, value.get(1)?.as_i64()?))).collect()
        })
    }

    pub(super) fn json(&self, name: &str) -> &Value {
        self.0.get(name).unwrap_or(&Value::Null)
    }

    pub(super) fn flag(&self, name: &str) -> bool {
        self.0.get(name).and_then(Value::as_bool).unwrap_or(false)
    }

    pub(super) fn integers(&self, name: &str) -> Vec<i32> {
        self.0.get(name).and_then(Value::as_array).map_or_else(Vec::new, |values| values.iter().filter_map(Value::as_i64).map(|value| value as i32).collect())
    }

    fn item(&self, board: &Board, name: &str) -> Result<ConnectedRef, ApiResponseStatus> {
        let text = self.0.get(name).and_then(Value::as_str).unwrap_or_default();
        Kiid::parse(text)
            .and_then(|uuid| connected_ref_by_uuid(board, uuid))
            .ok_or_else(|| bad_request(format!("{name} is not a connected item of the board: {text}")))
    }
}

fn identifiers(board: &Board, items: &[ConnectedRef]) -> Value {
    Value::Array(items.iter().map(|&item| Value::String(item_uuid(connected_item(board, item)).to_string())).collect())
}

pub(super) fn point_json(position: V2) -> Value {
    json!([position.x, position.y])
}

pub(super) fn point(arguments: &Arguments) -> V2 {
    V2::new(arguments.integer("x") as i32, arguments.integer("y") as i32)
}

pub(super) fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len() / 2).map(|index| text.get(index * 2..index * 2 + 2).and_then(|pair| u8::from_str_radix(pair, 16).ok())).collect()
}

pub(super) fn net_names(board: &Board) -> Vec<String> {
    let mut names = vec![String::new()];
    names.extend(board.nets.iter().skip(1).cloned());
    names
}

pub(super) fn chain_points(chain: &ShapeLineChain) -> Value {
    Value::Array(chain.cpoints().iter().map(|point| json!([point.x, point.y])).collect())
}

pub(super) fn polygons(set: &ShapePolySet) -> Value {
    let polygons: Vec<Value> = (0..set.outline_count())
        .map(|index| json!({ "outline": chain_points(set.coutline(index)), "holes": (0..set.hole_count(index)).map(|hole| chain_points(set.chole(index, hole))).collect::<Vec<_>>() }))
        .collect();
    json!({ "polygons": polygons })
}

pub(super) fn error_loc(arguments: &Arguments) -> ErrorLoc {
    if arguments.integer("error_loc") == 0 { ErrorLoc::Outside } else { ErrorLoc::Inside }
}

pub(super) fn layer(arguments: &Arguments, name: &str) -> PcbLayerId {
    PcbLayerId(arguments.integer(name) as i32)
}

pub(super) fn rect(arguments: &Arguments) -> Box2I {
    Box2I::new(V2::new(arguments.integer("x") as i32, arguments.integer("y") as i32), V2::new(arguments.integer("width") as i32, arguments.integer("height") as i32).into())
}

pub(super) fn area(arguments: &Arguments) -> Area {
    Area { rect: rect(arguments), contained: arguments.flag("contained") }
}

fn answer(engine: &Engine, board: &Board, data: &ConnectivityData, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    Ok(match name {
        "connectivity.connected_items" => {
            let flags = arguments.integer("flags");
            json!({ "items": identifiers(board, &data.connected_items_clean(board, arguments.item(board, "item")?, flags & 1 != 0, flags & 2 != 0)) })
        }
        "connectivity.connected_tracks" => json!({ "items": identifiers(board, &data.connected_tracks(arguments.item(board, "item")?)) }),
        "connectivity.connected_pads" => json!({ "items": identifiers(board, &data.connected_pads(arguments.item(board, "item")?)) }),
        "connectivity.net_count" => json!({ "count": data.net_count() }),
        "connectivity.node_count" => json!({ "count": data.node_count(arguments.integer("net") as i32) }),
        "connectivity.pad_count" => json!({ "count": data.pad_count(board, arguments.integer("net") as i32) }),
        "connectivity.unconnected_count" => json!({ "count": data.unconnected_count(arguments.flag("visible_only")) }),
        "connectivity.is_connected_on_layer" => {
            let item = arguments.item(board, "item")?;
            json!({ "value": data.is_connected_on_layer(board, item, PcbLayerId(arguments.integer("layer") as i32), &arguments.integers("types")) })
        }
        "connectivity.dangling" => {
            let found = data.test_track_endpoint_dangling(board, arguments.item(board, "item")?, arguments.flag("ignore_tracks_in_pads"));
            json!({ "dangling": found.is_some(), "position": found.map(point_json) })
        }
        "connectivity.zone_islands" => {
            let islands = data.zone_island_connections(arguments.item(board, "item")?, PcbLayerId(arguments.integer("layer") as i32));
            json!({ "islands": islands.iter().map(|island| identifiers(board, &island.iter().copied().collect::<Vec<_>>())).collect::<Vec<_>>() })
        }
        _ => return super::query_board::answer(engine, board, data, name, arguments),
    })
}

impl PcbHandler {
    pub(super) fn handle_query(&mut self, engine: &mut Engine, request: &bc::KelvinQuery) -> Result<bc::KelvinQueryResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let arguments = Arguments(serde_json::from_str(&request.arguments).map_err(|error| bad_request(format!("the arguments are not JSON: {error}")))?);
        if request.name == "shape.call" {
            let result = super::query_shape::answer(&arguments.0)?;
            return Ok(bc::KelvinQueryResponse { header: request.header.clone(), result: result.to_string() });
        }
        if request.name == "step.call" {
            let result = super::query_step::answer(&arguments.0)?;
            return Ok(bc::KelvinQueryResponse { header: request.header.clone(), result: result.to_string() });
        }
        let (_, board) = board(engine)?;
        if request.name == "board.targets" {
            return Ok(bc::KelvinQueryResponse { header: request.header.clone(), result: super::query_targets::answer(board).to_string() });
        }
        if request.name.starts_with("library.") {
            let result = super::query_library::answer(engine, board, self.board_uuid, &request.name, &arguments)?;
            return Ok(bc::KelvinQueryResponse { header: request.header.clone(), result: result.to_string() });
        }
        let data = engine.design().connectivity().ok_or_else(|| bad_request("the board has no connectivity data"))?;
        let result = answer(engine, board, data, &request.name, &arguments)?;
        Ok(bc::KelvinQueryResponse { header: request.header.clone(), result: result.to_string() })
    }
}
