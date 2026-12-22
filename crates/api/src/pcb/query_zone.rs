// Port of KiCad 10.0.8 pcbnew/zone.cpp: the ZONE geometry queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::geometry::zone_outline_poly_set;
use kelvin_engine::pcb::item_hit::{zone_hit_area, zone_hit_for_corner, zone_hit_for_edge, zone_hit_point, zone_hit_poly};
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::zone::Zone;
use kelvin_engine::pcb::zone_fill::{zone_interacting_zones, zone_smoothed_outline_polygon, zone_smoothed_poly, FillRules};
use prost::Message;
use serde_json::{json, Value};

use super::query::{area, error_loc, hex_bytes, layer, net_names, point, polygons, Arguments};
use crate::board::{unpack_zone, Nets};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn parsed_chain(value: &Value) -> ShapeLineChain {
    let points: Vec<V2> = value.as_array().map_or_else(Vec::new, |values| values.iter().filter_map(|point| Some(V2::new(point.get(0)?.as_i64()? as i32, point.get(1)?.as_i64()? as i32))).collect());
    ShapeLineChain::from_points(&points, true)
}

pub(super) fn parsed_set(value: &Value) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for polygon in value.get("polygons").and_then(Value::as_array).into_iter().flatten() {
        let outline = set.add_outline(&parsed_chain(&polygon["outline"]));
        for hole in polygon.get("holes").and_then(Value::as_array).into_iter().flatten() {
            set.add_hole(&parsed_chain(hole), outline);
        }
    }
    set
}

fn unpacked_zone(board: &Board, arguments: &Arguments) -> Result<Option<Zone>, ApiResponseStatus> {
    let bytes = hex_bytes(&arguments.text("data")).ok_or_else(|| bad_request("the zone data is not hexadecimal"))?;
    let message = bt::Zone::decode(bytes.as_slice()).map_err(|error| bad_request(format!("the zone data is not a zone: {error}")))?;
    let mut names = net_names(board);
    Ok(unpack_zone(&message, !arguments.text("footprint").is_empty(), &mut Nets(&mut names))?)
}

fn board_outline(arguments: &Arguments) -> Option<ShapePolySet> {
    arguments.value("board_outline").map(parsed_set)
}

fn with_zone(board: &Board, zone: Zone) -> (Board, usize) {
    let mut board = board.clone();
    let index = match board.zones.iter().position(|candidate| candidate.uuid == zone.uuid) {
        Some(index) => {
            board.zones[index] = zone.into();
            index
        }
        None => {
            board.zones.push(zone.into());
            board.zones.len() - 1
        }
    };
    (board, index)
}

pub(super) fn answer(engine: &Engine, board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let Some(zone) = unpacked_zone(board, arguments)? else {
        return Ok(json!({ "empty": true }));
    };
    let accuracy = arguments.integer("accuracy") as i32;
    Ok(match name {
        "zone.hit_point" => json!({ "value": zone_hit_point(&zone, point(arguments), accuracy) }),
        "zone.hit_rect" => json!({ "value": zone_hit_area(&zone, area(arguments), accuracy) }),
        "zone.hit_poly" => {
            let chain = arguments.value("points").map_or_else(|| ShapeLineChain::from_points(&[], true), parsed_chain);
            json!({ "value": zone_hit_poly(&zone, &chain, arguments.flag("contained")) })
        }
        "zone.hit_corner" => json!({ "value": zone_hit_for_corner(&zone, point(arguments), accuracy) }),
        "zone.hit_edge" => json!({ "value": zone_hit_for_edge(&zone, point(arguments), accuracy) }),
        "zone.hit_cutout" => {
            let poly = zone_outline_poly_set(&zone);
            let position = point(arguments);
            let hit = (0..poly.outline_count()).find_map(|outline| (0..poly.hole_count(outline)).find(|&hole| poly.chole(outline, hole).point_inside(position, 0, false)).map(|hole| (outline, hole)));
            json!({ "value": hit.is_some(), "outline": hit.map(|(outline, _)| outline), "hole": hit.map(|(_, hole)| hole) })
        }
        "zone.hit_filled" => {
            let layer = layer(arguments, "layer");
            let value = if zone.is_rule_area { zone_outline_poly_set(&zone).contains(point(arguments), -1, accuracy, false) } else { zone.hit_test_filled_area(layer, point(arguments), accuracy) };
            json!({ "value": value })
        }
        "zone.remove_cutout" => {
            let mut poly = zone_outline_poly_set(&zone);
            let (outline, hole) = (arguments.integer("outline_index") as i32, arguments.integer("hole_index") as i32);
            if outline >= poly.outline_count() || hole >= poly.hole_count(outline) {
                return Ok(polygons(&poly));
            }
            let mut cutout = ShapePolySet::new();
            cutout.add_outline(poly.chole(outline, hole));
            poly.boolean_add(&cutout);
            polygons(&poly)
        }
        "zone.outline_area" => json!({ "value": zone_outline_poly_set(&zone).area().abs() }),
        "zone.filled_area" => json!({ "value": zone.fills.keys().map(|&layer| zone.fill_poly_set(layer).area()).sum::<f64>() }),
        "zone.fill" => {
            let layer = layer(arguments, "layer");
            if zone.fills.contains_key(&layer) { json!({ "present": true, "set": polygons(&zone.fill_poly_set(layer)) }) } else { json!({ "present": false }) }
        }
        "zone.fill_hash" => {
            let layer = layer(arguments, "layer");
            let hash = if zone.fills.contains_key(&layer) { zone.fill_poly_set(layer).get_hash() } else { ShapePolySet::new().get_hash() };
            json!({ "value": [hash.value64[0].to_string(), hash.value64[1].to_string()] })
        }
        "zone.effective_shape" => {
            if zone.is_rule_area {
                json!({ "kind": "poly", "set": polygons(&zone_outline_poly_set(&zone)) })
            } else if zone.fills.contains_key(&layer(arguments, "layer")) {
                json!({ "kind": "poly", "set": polygons(&zone.fill_poly_set(layer(arguments, "layer"))) })
            } else {
                json!({ "kind": "null" })
            }
        }
        "zone.transform_shape" => {
            let fill_layer = layer(arguments, "layer");
            let mut clearance = arguments.integer("clearance") as i32;
            let error = arguments.integer("error") as i32;
            if !zone.fills.contains_key(&fill_layer) {
                return Ok(polygons(&ShapePolySet::new()));
            }
            let mut buffer = zone.fill_poly_set(fill_layer);
            if clearance != 0 && (clearance > 0 || error_loc(arguments) == ErrorLoc::Outside) {
                if error_loc(arguments) == ErrorLoc::Outside {
                    clearance += error;
                }
                buffer.inflate_with_linked_holes(clearance, CornerStrategy::RoundAllCorners, error);
            }
            polygons(&buffer)
        }
        "zone.solid_areas" => {
            let fill_layer = layer(arguments, "layer");
            let set = if zone.fills.contains_key(&fill_layer) { zone.fill_poly_set(fill_layer) } else { ShapePolySet::new() };
            polygons(&set)
        }
        "zone.smoothed" | "zone.smoothed_outline" | "zone.interacting" => rules_answer(engine, board, zone, name, arguments)?,
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}

fn rules_answer(engine: &Engine, board: &Board, zone: Zone, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let file = engine.project.as_ref().map(|project| &project.file);
    let design = BoardDesignSettings::load(file, board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let source = engine.design().rules_source();
    let rules = FillRules {
        design: &design,
        net_settings: &net_settings,
        project: file,
        rules_text: source.text,
        rules_name: &source.name,
        prototype_zone_fill: false,
        iterative_refill: false,
        progress: None,
        memo: None,
    };
    let (mut board, index) = with_zone(board, zone);
    let outline = board_outline(arguments);
    Ok(match name {
        "zone.smoothed" => match zone_smoothed_poly(&mut board, &rules, index, layer(arguments, "layer"), outline.as_ref(), arguments.flag("apron")) {
            Some(smoothed) => json!({ "success": true, "set": polygons(&smoothed.polygon), "apron": smoothed.apron.as_ref().map(polygons) }),
            None => json!({ "success": false }),
        },
        "zone.smoothed_outline" => {
            let buffer = zone_smoothed_outline_polygon(&mut board, &rules, index, arguments.integer("clearance") as i32, error_loc(arguments), outline.as_ref());
            polygons(&buffer)
        }
        _ => {
            let (same, other) = zone_interacting_zones(&mut board, &rules, index, layer(arguments, "layer"));
            let uuid = |index: &usize| board.zones[*index].uuid.to_string();
            json!({ "same_net": same.iter().map(uuid).collect::<Vec<_>>(), "other_net": other.iter().map(uuid).collect::<Vec<_>>() })
        }
    })
}
