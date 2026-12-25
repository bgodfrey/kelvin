// Port of KiCad 10.0.8 pcbnew/pad.cpp and pcbnew/footprint.cpp: the PAD and FOOTPRINT geometry queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::core::footprint_edit::pad_edit::plan_recombine;
use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;

use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::footprint_diff::footprint_diff;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::footprint_courtyard::courtyard;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::footprint_hull::{bounding_hull, hit_test_accurate, transform_fp_texts_to_poly_set, transform_hole_to_polygon};
use kelvin_engine::pcb::footprint_layers::{hit_test_on_layer, hit_test_on_layer_rect, layer_bounding_box};
use kelvin_engine::pcb::item_bbox::{footprint_bbox, pad_bbox};
use kelvin_engine::pcb::item_hit::{footprint_hit_area, footprint_hit_point, footprint_hit_poly, pad_hit_area, pad_hit_poly, track_hit_area, track_hit_point, track_hit_poly};
use kelvin_engine::pcb::item_polygons::{merge_primitives_as_polygon, pad_effective_polygon};
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, UNDEFINED_LAYER};
use kelvin_engine::pcb::pad::Pad;
use kelvin_engine::pcb::shape::ShapeType;
use kelvin_engine::pcb::plot::layer_outlines::{footprint_pads_to_poly_set, track_to_polygon, transform_fp_shapes_to_poly_set};
use kelvin_engine::pcb::track::{BoardTrack, Via};
use serde_json::{json, Value};

use super::query::{area, error_loc, hex_bytes, layer, net_names, point, polygons, rect, Arguments};
use crate::board::{adopt_arc_center, unpack_arc, unpack_board_shape, unpack_footprint, unpack_pad, unpack_track, unpack_via};
use crate::board::Nets;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;
use prost::Message;

fn chain(arguments: &Arguments) -> ShapeLineChain {
    let points: Vec<V2> = arguments.points("points").into_iter().map(|(x, y)| V2::new(x as i32, y as i32)).collect();
    ShapeLineChain::from_points(&points, true)
}

fn footprint_of<'a>(board: &'a Board, arguments: &Arguments) -> Option<&'a Footprint> {
    let uuid = Kiid::parse(&arguments.text("footprint"))?;
    board.footprints.iter().find(|footprint| footprint.uuid == uuid).map(|footprint| &**footprint)
}

fn unpacked_pad(board: &Board, arguments: &Arguments) -> Result<Pad, ApiResponseStatus> {
    let bytes = hex_bytes(&arguments.text("data")).ok_or_else(|| bad_request("the pad data is not hexadecimal"))?;
    let message = bt::Pad::decode(bytes.as_slice()).map_err(|error| bad_request(format!("the pad data is not a pad: {error}")))?;
    let position = footprint_of(board, arguments).map_or(V2::default(), |footprint| footprint.pos);
    let mut names = net_names(board);
    Ok(unpack_pad(message, Pad::new(position, board.copper_layer_count), &mut Nets(&mut names))?)
}

fn unpacked_footprint(board: &Board, arguments: &Arguments) -> Result<Footprint, ApiResponseStatus> {
    let mut footprint = unpacked_footprint_from(board, &arguments.text("data"))?;
    if let Some(centers) = arguments.value("arc_centers").and_then(Value::as_object) {
        for drawing in &mut footprint.drawings {
            let Drawing::Shape(shape) = drawing else { continue };
            if shape.base.shape != ShapeType::Arc {
                continue;
            }
            let Some(candidate) = centers.get(&shape.uuid.to_string()).and_then(|center| Some(V2::new(center.get(0)?.as_i64()? as i32, center.get(1)?.as_i64()? as i32))) else { continue };
            adopt_arc_center(&mut shape.base, candidate);
        }
    }
    if let Some(stored) = arguments.value("bezier_points").and_then(Value::as_object) {
        for drawing in &mut footprint.drawings {
            let Drawing::Shape(shape) = drawing else { continue };
            let Some(points) = stored.get(&shape.uuid.to_string()).and_then(Value::as_array) else { continue };
            shape.base.stored_bezier_points = Some(points.iter().filter_map(|point| Some(V2::new(point.get(0)?.as_i64()? as i32, point.get(1)?.as_i64()? as i32))).collect());
        }
    }
    Ok(footprint)
}

fn unpacked_footprint_from(board: &Board, text: &str) -> Result<Footprint, ApiResponseStatus> {
    let bytes = hex_bytes(text).ok_or_else(|| bad_request("the footprint data is not hexadecimal"))?;
    let message = bt::FootprintInstance::decode(bytes.as_slice()).map_err(|error| bad_request(format!("the footprint data is not a footprint: {error}")))?;
    let mut names = net_names(board);
    unpack_footprint(message, board.copper_layer_count, &mut Nets(&mut names))?.ok_or_else(|| bad_request("the footprint data cannot be read"))
}

fn pad_answer(board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let pad = unpacked_pad(board, arguments)?;
    let footprint = footprint_of(board, arguments);
    let max_error = board.design.max_error;
    Ok(match name {
        "pad.hit_point" => json!({ "value": pad.hit_test(point(arguments), arguments.integer("accuracy") as i32, max_error) }),
        "pad.hit_on_layer" => json!({ "value": pad.hit_test_on_layer(point(arguments), arguments.integer("accuracy") as i32, layer(arguments, "layer"), max_error) }),
        "pad.hit_rect" => json!({ "value": pad_hit_area(&pad, area(arguments), arguments.integer("accuracy") as i32, max_error) }),
        "pad.hit_poly" => json!({ "value": pad_hit_poly(board, &pad, &chain(arguments), arguments.flag("contained"), &|_| true) }),
        "pad.bbox" => {
            let bbox = pad_bbox(&pad, max_error);
            json!({ "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height() })
        }
        "pad.bounding_radius" => json!({ "value": pad.bounding_radius(max_error) }),
        "pad.mask_expansion" => json!({ "value": pad.solder_mask_expansion(board, footprint, layer(arguments, "layer")) }),
        "pad.paste_margin" => {
            let margin = pad.solder_paste_margin(board, footprint, layer(arguments, "layer"));
            json!({ "x": margin.x, "y": margin.y })
        }
        "pad.effective_polygon" => polygons(&pad_effective_polygon(&pad, layer(arguments, "layer"), max_error, error_loc(arguments))),
        "pad.shape_polygon" => {
            let mut buffer = ShapePolySet::new();
            pad.transform_shape_to_polygon(&mut buffer, layer(arguments, "layer"), arguments.integer("clearance") as i32, arguments.integer("error") as i32, error_loc(arguments), max_error);
            polygons(&buffer)
        }
        "pad.hole_polygon" => {
            let mut buffer = ShapePolySet::new();
            transform_hole_to_polygon(&pad, &mut buffer, arguments.integer("clearance") as i32, arguments.integer("error") as i32, error_loc(arguments));
            polygons(&buffer)
        }
        "pad.recombine" => {
            let footprint = footprint.ok_or_else(|| bad_request("the pad has no footprint"))?;
            let index = footprint.pads.iter().position(|candidate| candidate.uuid == pad.uuid).ok_or_else(|| bad_request("the pad is not in its footprint"))?;
            let mut local = footprint.clone();
            local.pads[index] = pad;
            let plan = plan_recombine(&local, index, arguments.integer("error") as i32, arguments.flag("dry_run"));
            let uuids = |positions: &[usize]| -> Vec<String> { positions.iter().filter_map(|&position| if let Drawing::Shape(shape) = &local.drawings[position] { Some(shape.uuid.to_string()) } else { None }).collect() };
            json!({ "merged": uuids(&plan.merged), "added": uuids(&plan.added) })
        }
        "pad.custom_polygon" => polygons(&merge_primitives_as_polygon(&pad, layer(arguments, "layer"), max_error, error_loc(arguments))),
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}

fn unpacked_track(board: &Board, arguments: &Arguments) -> Result<BoardTrack, ApiResponseStatus> {
    let bytes = hex_bytes(&arguments.text("data")).ok_or_else(|| bad_request("the track data is not hexadecimal"))?;
    let mut names = net_names(board);
    let mut nets = Nets(&mut names);
    let unreadable = |error: prost::DecodeError| bad_request(format!("the track data is not a track: {error}"));
    Ok(match arguments.text("kind") {
        "via" => {
            let message = bt::Via::decode(bytes.as_slice()).map_err(unreadable)?;
            BoardTrack::Via(unpack_via(&message, Via::new(), &mut nets)?.ok_or_else(|| bad_request("the via data cannot be read"))?)
        }
        "arc" => BoardTrack::Track(unpack_arc(&bt::Arc::decode(bytes.as_slice()).map_err(unreadable)?, &mut nets)?),
        _ => BoardTrack::Track(unpack_track(&bt::Track::decode(bytes.as_slice()).map_err(unreadable)?, &mut nets)?),
    })
}

fn track_answer(board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let track = unpacked_track(board, arguments)?;
    let accuracy = arguments.integer("accuracy") as i32;
    Ok(match name {
        "track.hit_point" => json!({ "value": track_hit_point(&track, point(arguments), accuracy) }),
        "track.hit_rect" => json!({ "value": track_hit_area(&track, area(arguments), accuracy) }),
        "track.hit_poly" => json!({ "value": track_hit_poly(board, &track, &chain(arguments), arguments.flag("contained")) }),
        "track.shape_polygon" => {
            let mut buffer = ShapePolySet::new();
            track_to_polygon(board, &track, &mut buffer, layer(arguments, "layer"), arguments.integer("clearance") as i32, arguments.integer("error") as i32, error_loc(arguments));
            polygons(&buffer)
        }
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}

fn board_footprint<'a>(board: &'a Board, arguments: &Arguments) -> Option<&'a Footprint> {
    footprint_of(board, arguments)
}

fn footprint_answer(board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let unpacked;
    let footprint = if arguments.text("data").is_empty() {
        board_footprint(board, arguments).ok_or_else(|| bad_request("the item is not a footprint of the board"))?
    } else {
        unpacked = unpacked_footprint(board, arguments)?;
        &unpacked
    };
    let max_error = board.design.max_error;
    let accuracy = arguments.integer("accuracy") as i32;
    Ok(match name {
        "footprint.hit_point" => json!({ "value": footprint_hit_point(board, footprint, point(arguments), accuracy) }),
        "footprint.hit_rect" => json!({ "value": footprint_hit_area(board, footprint, area(arguments), accuracy) }),
        "footprint.hit_poly" => {
            let poly = chain(arguments);
            json!({ "value": footprint_hit_poly(board, footprint, &poly, arguments.flag("contained"), &|pad| pad_hit_poly(board, pad, &poly, arguments.flag("contained"), &|_| true)) })
        }
        "footprint.hit_accurate" => json!({ "value": hit_test_accurate(board, footprint, point(arguments), accuracy) }),
        "footprint.hit_on_layer" => json!({ "value": hit_test_on_layer(board, footprint, point(arguments), accuracy, layer(arguments, "layer")) }),
        "footprint.hit_rect_on_layer" => json!({ "value": hit_test_on_layer_rect(board, footprint, rect(arguments), layer(arguments, "layer")) }),
        "footprint.hull" => polygons(&bounding_hull(board, footprint).unwrap_or_default()),
        "footprint.courtyard" => polygons(&courtyard(footprint, layer(arguments, "layer"))),
        "footprint.bbox" => match footprint_bbox(board, footprint, arguments.flag("include_text")) {
            Some(bbox) => json!({ "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height() }),
            None => return Err(bad_request("the footprint has an item without a box")),
        },
        "footprint.layer_bbox" => {
            let layers = arguments.integers("layers").into_iter().fold(Lset::EMPTY, |mut set, layer| *set.set(PcbLayerId(layer)));
            match layer_bounding_box(board, footprint, layers) {
                Some(bbox) => json!({ "valid": true, "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height() }),
                None => json!({ "valid": false }),
            }
        }
        "footprint.transform_pads" => {
            let mut with_footprint = board.clone();
            with_footprint.footprints.push(footprint.clone().into());
            let index = with_footprint.footprints.len() - 1;
            let flashed = arguments.integers("flashed");
            let is_flashed = |pad: usize| flashed.get(pad).is_some_and(|&value| value != 0);
            let (pads_layer, clearance, error) = (layer(arguments, "layer"), arguments.integer("clearance") as i32, arguments.integer("error") as i32);
            let mut buffer = ShapePolySet::new();
            if pads_layer == UNDEFINED_LAYER {
                for (pad_index, pad) in footprint.pads.iter().enumerate() {
                    for unique in pad.padstack.unique_layers() {
                        footprint_pads_to_poly_set(&with_footprint, index, &mut buffer, unique, clearance, error, error_loc(arguments), |candidate| candidate == pad_index && is_flashed(pad_index));
                    }
                }
            } else {
                footprint_pads_to_poly_set(&with_footprint, index, &mut buffer, pads_layer, clearance, error, error_loc(arguments), is_flashed);
            }
            polygons(&buffer)
        }
        "footprint.transform_text" => {
            let mut buffer = ShapePolySet::new();
            transform_fp_texts_to_poly_set(board, footprint, &mut buffer, arguments.integer("clearance") as i32, arguments.integer("error") as i32, error_loc(arguments));
            polygons(&buffer)
        }
        "footprint.transform_shapes" => {
            let mut buffer = ShapePolySet::new();
            transform_fp_shapes_to_poly_set(
                board,
                footprint,
                &mut buffer,
                layer(arguments, "layer"),
                arguments.integer("clearance") as i32,
                arguments.integer("error") as i32,
                error_loc(arguments),
                arguments.flag("include_text"),
                arguments.flag("include_shapes"),
                arguments.flag("include_private"),
            );
            polygons(&buffer)
        }
        "footprint.needs_update" => {
            let library = unpacked_footprint_from(board, &arguments.text("library"))?;
            json!({ "value": footprint_diff(board, footprint, &library, max_error, arguments.integer("flags") as i32, None).unwrap_or(true) })
        }
        "footprint.get_pad" => {
            let layers = arguments.integers("layers").into_iter().fold(Lset::EMPTY, |mut set, layer| *set.set(PcbLayerId(layer)));
            let position = point(arguments);
            let found = footprint.pads.iter().find(|pad| pad.padstack.layer_set.and(layers).any() && pad.hit_test(position, 0, max_error));
            json!({ "pad": found.map(|pad| pad.uuid.to_string()) })
        }
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}

pub(super) fn answer(engine: &Engine, board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let known = ["pad.", "track.", "footprint.", "zone.", "barcode.", "shape."].iter().any(|prefix| name.starts_with(prefix));
    if !known {
        return super::query_netclass::answer(engine, board, name, arguments);
    }
    let max_error = BoardDesignSettings::load(engine.project.as_ref().map(|project| &project.file), board).max_error;
    if max_error == board.design.max_error {
        return dispatch(engine, board, name, arguments);
    }
    let mut with_project_error = board.clone();
    with_project_error.design.max_error = max_error;
    dispatch(engine, &with_project_error, name, arguments)
}

fn shape_bounding_box(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let bytes = hex_bytes(&arguments.text("data")).ok_or_else(|| bad_request("the shape data is not hexadecimal"))?;
    let message = bt::BoardGraphicShape::decode(bytes.as_slice()).map_err(|error| bad_request(format!("the shape data is not a shape: {error}")))?;
    let mut names = net_names(board);
    let mut shape = unpack_board_shape(&message, &mut Nets(&mut names))?;
    if let Some(center) = arguments.value("arc_center").and_then(Value::as_array) {
        if let (Some(x), Some(y)) = (center.first().and_then(Value::as_i64), center.get(1).and_then(Value::as_i64)) {
            adopt_arc_center(&mut shape.base, V2::new(x as i32, y as i32));
        }
    }
    let bbox = shape.base.bounding_box(board.design.max_error);
    Ok(json!({ "x": bbox.x(), "y": bbox.y(), "width": bbox.width(), "height": bbox.height() }))
}

fn dispatch(engine: &Engine, board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    if name.starts_with("pad.") {
        pad_answer(board, name, arguments)
    } else if name.starts_with("track.") {
        track_answer(board, name, arguments)
    } else if name.starts_with("footprint.") {
        footprint_answer(board, name, arguments)
    } else if name.starts_with("zone.") {
        super::query_zone::answer(engine, board, name, arguments)
    } else if name.starts_with("barcode.") {
        super::query_barcode::answer(board, name, arguments)
    } else if name == "shape.bounding_box" {
        shape_bounding_box(board, arguments)
    } else {
        Err(bad_request(format!("unknown query {name}")))
    }
}
