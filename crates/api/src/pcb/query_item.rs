// Port of KiCad 10.0.8 pcbnew/board_design_settings.cpp (GetBiggestClearanceValue) and pcbnew/board.cpp (GetMaxClearanceValue, FillItemMap): the item and clearance queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::core::Engine;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::component_class::{combined_component_classes, ComponentClassSettings};
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::cache::{biggest_clearance_value, max_clearance_value};
use kelvin_engine::pcb::drc::describe::{item_description_full, item_map};
use kelvin_engine::pcb::drc::engine::DrcEngine;
use kelvin_engine::pcb::export::vrml::layer_contours::convert_brd_layer_to_polygonal_contours;
use kelvin_engine::pcb::expr::ExprBoard;
use kelvin_engine::pcb::footprint::StackupMode;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::text_polygons::{text_to_polygon, transform_text_to_poly_set};
use kelvin_engine::properties::ItemRef;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::item_hit::{
    drawing_hit_area, drawing_hit_point, drawing_hit_poly, footprint_hit_area, footprint_hit_point, footprint_hit_poly, pad_hit_area, pad_hit_point, pad_hit_poly, point_hit_area, point_hit_point,
    text_hit_area, text_hit_point, text_hit_poly, track_hit_area, track_hit_point, track_hit_poly, zone_hit_area, zone_hit_point, zone_hit_poly, Area,
};
use kelvin_engine::geom::shape::{ErrorLoc, Shape};
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::layer::PcbLayerId;
use serde_json::{json, Value};

use super::query::{point_json, Arguments};
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn units(value: i64) -> EdaUnits {
    match value {
        0 => EdaUnits::Inch,
        1 => EdaUnits::Mm,
        3 => EdaUnits::Degrees,
        4 => EdaUnits::Percent,
        5 => EdaUnits::Mils,
        6 => EdaUnits::Um,
        7 => EdaUnits::Cm,
        8 => EdaUnits::Fs,
        9 => EdaUnits::Ps,
        10 => EdaUnits::PsPerInch,
        11 => EdaUnits::PsPerCm,
        12 => EdaUnits::PsPerMm,
        _ => EdaUnits::Unscaled,
    }
}

fn with_expr<R>(engine: &Engine, board: &Board, connectivity: &ConnectivityData, look: impl FnOnce(&ExprBoard) -> R) -> R {
    let file = engine.project.as_ref().map(|project| &project.file);
    let design = BoardDesignSettings::load(file, board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let mut expr = ExprBoard::new(board, &design, &net_settings, connectivity);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(file));
    expr.set_component_classes(classes);
    look(&expr)
}

fn chain_json(chain: &ShapeLineChain) -> Value {
    json!({ "points": chain.cpoints().iter().map(|p| point_json(*p)).collect::<Vec<_>>(), "closed": chain.is_closed() })
}

fn poly_json(poly: &ShapePolySet) -> Value {
    Value::Array(
        (0..poly.outline_count())
            .map(|index| json!({ "outline": chain_json(poly.coutline(index)), "holes": (0..poly.hole_count(index)).map(|hole| chain_json(poly.chole(index, hole))).collect::<Vec<_>>() }))
            .collect(),
    )
}

fn shape_json(shape: &Shape) -> Value {
    match shape {
        Shape::Rect(rect) => json!({ "type": "rect", "position": point_json(rect.get_position()), "size": point_json(rect.get_size()) }),
        Shape::Segment(segment) => json!({ "type": "segment", "a": point_json(segment.get_start()), "b": point_json(segment.get_end()), "width": segment.width() }),
        Shape::LineChain(chain) => json!({ "type": "chain", "chain": chain_json(chain) }),
        Shape::Circle(circle) => json!({ "type": "circle", "center": point_json(circle.center()), "radius": circle.radius() }),
        Shape::Simple(simple) => json!({ "type": "simple", "points": (0..simple.point_count()).map(|index| point_json(simple.cpoint(index))).collect::<Vec<_>>() }),
        Shape::PolySet(poly) => json!({ "type": "poly", "polygons": poly_json(poly) }),
        Shape::Compound(compound) => json!({ "type": "compound", "shapes": compound.shapes().iter().map(shape_json).collect::<Vec<_>>() }),
        Shape::Arc(arc) => json!({ "type": "arc", "start": point_json(arc.p0()), "mid": point_json(arc.arc_mid()), "end": point_json(arc.p1()), "width": arc.width() }),
        Shape::Null => json!({ "type": "null" }),
    }
}

fn item_of(board: &Board, arguments: &Arguments) -> Result<ItemId, ApiResponseStatus> {
    let text = arguments.text("item");
    Kiid::parse(text).and_then(|uuid| item_map(board).get(&uuid).copied()).ok_or_else(|| bad_request(format!("item is not an item of the board: {text}")))
}

fn effective_shape(engine: &Engine, board: &Board, connectivity: &ConnectivityData, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let layer = PcbLayerId(arguments.integer("layer") as i32);
    Ok(with_expr(engine, board, connectivity, |expr| json!({ "shape": shape_json(&expr.effective_shape(item, layer)) })))
}

fn polygon(engine: &Engine, board: &Board, connectivity: &ConnectivityData, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let layer = PcbLayerId(arguments.integer("layer") as i32);
    let error_loc = if arguments.integer("error_loc") == 0 { ErrorLoc::Outside } else { ErrorLoc::Inside };
    let mut buffer = ShapePolySet::new();
    let (clearance, error) = (arguments.integer("clearance") as i32, arguments.integer("error") as i32);
    let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
    match item.view(board) {
        ItemRef::PcbText(text) => text_to_polygon(board, footprint, text, &mut buffer, clearance, error, error_loc),
        ItemRef::PcbField(field) => text_to_polygon(board, footprint, &field.text, &mut buffer, clearance, error, error_loc),
        _ => with_expr(engine, board, connectivity, |expr| expr.transform_shape_to_polygon(item, &mut buffer, layer, clearance, error, error_loc)),
    }
    Ok(json!({ "polygons": poly_json(&buffer) }))
}

fn clearances(engine: &Engine, board: &Board, connectivity: &ConnectivityData) -> Value {
    with_expr(engine, board, connectivity, |expr| clearances_of(engine, expr))
}

fn clearances_of(engine: &Engine, expr: &ExprBoard) -> Value {
    let rules = engine.design().rules_source();
    let (drc, _) = DrcEngine::with_rules_text(expr, rules.text, &rules.name);
    json!({ "biggest": biggest_clearance_value(&drc, expr), "max": max_clearance_value(&drc, expr) })
}

fn own_clearance(engine: &Engine, board: &Board, connectivity: &ConnectivityData, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let layer = PcbLayerId(arguments.integer("layer") as i32);
    let rules = engine.design().rules_source();
    Ok(with_expr(engine, board, connectivity, |expr| {
        let (drc, _) = DrcEngine::with_rules_text(expr, rules.text, &rules.name);
        json!({ "value": drc.cached_own_clearance(expr, item, layer) })
    }))
}

fn layer_contours(board: &Board, connectivity: &ConnectivityData, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let mut outlines = ShapePolySet::new();
    convert_brd_layer_to_polygonal_contours(board, connectivity, PcbLayerId(arguments.integer("layer") as i32), &mut outlines, arguments.integer("max_error") as i32).map_err(|error| bad_request(format!("{error:?}")))?;
    Ok(json!({ "polygons": poly_json(&outlines) }))
}

fn description(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let text = arguments.text("item");
    let item = Kiid::parse(text).and_then(|uuid| item_map(board).get(&uuid).copied()).ok_or_else(|| bad_request(format!("item is not an item of the board: {text}")))?;
    let mut value = item_description_full(board, item, units(arguments.integer("units")), arguments.flag("full"));
    if arguments.flag("disambiguate") {
        if let Some(footprint) = board.footprints.iter().find(|footprint| Kiid::parse(text).is_some_and(|uuid| footprint.uuid == uuid)) {
            value = format!("{value} ({})", footprint.fpid.format());
        }
    }
    Ok(json!({ "text": value }))
}

fn hit_test(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let text = arguments.text("item");
    let item = Kiid::parse(text).and_then(|uuid| item_map(board).get(&uuid).copied()).ok_or_else(|| bad_request(format!("item is not an item of the board: {text}")))?;
    let accuracy = arguments.integer("accuracy") as i32;
    let max_error = board.design.max_error;
    let position = V2::new(arguments.integer("x") as i32, arguments.integer("y") as i32);
    let rect = arguments.integers("rect");
    let area = Area { rect: Box2I::new(V2::new(*rect.first().unwrap_or(&0), *rect.get(1).unwrap_or(&0)), V2::new(*rect.get(2).unwrap_or(&0), *rect.get(3).unwrap_or(&0)).into()), contained: arguments.flag("contained") };
    let points: Vec<V2> = arguments.integers("points").chunks(2).map(|pair| V2::new(pair[0], pair[1])).collect();
    let mut poly = ShapeLineChain::from_points(&points, true);
    poly.set_closed(true);
    let mode = arguments.text("mode");
    let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
    let hit = match item.view(board) {
        ItemRef::Track(_) | ItemRef::Via(_) => {
            let ItemId::Track(index) = item else { return Ok(json!({ "hit": null })) };
            let track = &board.tracks[index as usize];
            match mode {
                "point" => Some(track_hit_point(track, position, accuracy)),
                "area" => Some(track_hit_area(track, area, accuracy)),
                _ => Some(track_hit_poly(board, track, &poly, area.contained)),
            }
        }
        ItemRef::Zone(zone) => match mode {
            "point" => Some(zone_hit_point(zone, position, accuracy)),
            "area" => Some(zone_hit_area(zone, area, accuracy)),
            _ => Some(zone_hit_poly(zone, &poly, area.contained)),
        },
        ItemRef::Pad(pad) => match mode {
            "point" => Some(pad_hit_point(pad, position, accuracy, max_error)),
            "area" => Some(pad_hit_area(pad, area, accuracy, max_error)),
            _ => Some(pad_hit_poly(board, pad, &poly, area.contained, &|_| true)),
        },
        ItemRef::Footprint(fp) => match mode {
            "point" => footprint_hit_point(board, fp, position, accuracy),
            "area" => footprint_hit_area(board, fp, area, accuracy),
            _ => footprint_hit_poly(board, fp, &poly, area.contained, &|pad| pad_hit_poly(board, pad, &poly, area.contained, &|_| true)),
        },
        ItemRef::PcbField(field) => match mode {
            "point" => Some(text_hit_point(board, footprint, &field.text, position, accuracy)),
            "area" => Some(text_hit_area(board, footprint, &field.text, area, accuracy)),
            _ => Some(text_hit_poly(board, footprint, &field.text, &poly, area.contained)),
        },
        ItemRef::Point(point) => match mode {
            "point" => Some(point_hit_point(point, position, accuracy)),
            "area" => Some(point_hit_area(point, area, accuracy)),
            _ => None,
        },
        _ => {
            let drawing = match item {
                ItemId::Drawing(index) => board.drawings.get(index as usize),
                ItemId::FpDrawing { footprint, drawing } => board.footprints[footprint as usize].drawings.get(drawing as usize),
                _ => None,
            };
            drawing.and_then(|drawing| match mode {
                "point" => drawing_hit_point(board, footprint, drawing, position, accuracy),
                "area" => drawing_hit_area(board, footprint, drawing, area, accuracy),
                _ => drawing_hit_poly(board, footprint, drawing, &poly, area.contained),
            })
        }
    };
    Ok(json!({ "hit": hit }))
}

fn pad_view_margins(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let ItemId::Pad { footprint, pad } = item else { return Err(bad_request("item is not a pad")) };
    let owner = &board.footprints[footprint as usize];
    let pad = &owner.pads[pad as usize];
    let (mut mask, mut paste) = (0, V2::new(0, 0));
    for layer in pad.padstack.unique_layers() {
        mask = mask.max(pad.solder_mask_expansion(board, Some(owner), layer).max(0));
        let margin = pad.solder_paste_margin(board, Some(owner), layer);
        paste = V2::new(paste.x.max(margin.x), paste.y.max(margin.y));
    }
    Ok(json!({ "x": mask.max(paste.x), "y": mask.max(paste.y) }))
}

fn text_polygons(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let error_loc = if arguments.integer("error_loc") == 0 { ErrorLoc::Outside } else { ErrorLoc::Inside };
    let mut buffer = ShapePolySet::new();
    let (clearance, error) = (arguments.integer("clearance") as i32, arguments.integer("error") as i32);
    let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
    match item.view(board) {
        ItemRef::PcbText(text) => transform_text_to_poly_set(board, footprint, text, &mut buffer, clearance, error, error_loc),
        _ => return Err(bad_request("item is not a text")),
    }
    Ok(json!({ "polygons": poly_json(&buffer) }))
}

fn shape_fill(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let ItemRef::PcbShape(shape) = item.view(board) else {
        return Err(bad_request("item is not a shape"));
    };
    Ok(json!({ "fill": shape.base.fill as i32 }))
}

fn text_line_box(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    use kelvin_engine::pcb::item_bbox::text_line_box;
    let item = item_of(board, arguments)?;
    let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
    let ItemRef::PcbText(text) = item.view(board) else {
        return Err(bad_request("item is not a text"));
    };
    let bounds = text_line_box(board, footprint, text, arguments.integer("line") as i32);
    Ok(json!({ "box": [bounds.x(), bounds.y(), bounds.width(), bounds.height()] }))
}

fn bezier_points(arguments: &Arguments) -> Value {
    use kelvin_engine::font::bezier::{cubic_poly, quad_poly};
    use kelvin_engine::geom::{V2, V2D};
    let coordinates = arguments.integers("points");
    let control: Vec<V2D> = coordinates.as_chunks().0.iter().map(|&[x, y]| V2::new(x, y).into()).collect();
    let max_error = f64::from(arguments.integer("max_error") as i32);
    let points = match control.as_slice() {
        &[start, control, end] => quad_poly([start, control, end], max_error),
        &[start, control1, control2, end, ..] => cubic_poly([start, control1, control2, end], max_error),
        _ => Vec::new(),
    };
    let points: Vec<Value> = points.into_iter().map(V2D::round).map(|p| json!([p.x, p.y])).collect();
    json!({ "points": points })
}

fn shape_polygon(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let item = item_of(board, arguments)?;
    let ItemRef::PcbShape(shape) = item.view(board) else {
        return Err(bad_request("item is not a shape"));
    };
    let mut base = shape.base.clone();
    if arguments.flag("ignore_line_width") {
        base.stroke.width = 0;
    }
    let error_loc = if arguments.integer("error_loc") == 0 { ErrorLoc::Outside } else { ErrorLoc::Inside };
    let mut buffer = ShapePolySet::new();
    base.transform_shape_to_polygon_with_fill(&mut buffer, arguments.integer("clearance") as i32, arguments.integer("error") as i32, error_loc, arguments.flag("proxy"), arguments.flag("include_fill"));
    Ok(json!({ "polygons": poly_json(&buffer) }))
}

fn textbox_attributes(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    use kelvin_engine::pcb::item_bbox::textbox_min_size;
    let item = item_of(board, arguments)?;
    let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
    let ItemRef::PcbTextBox(original) = item.view(board) else {
        return Err(bad_request("item is not a text box"));
    };
    let mut textbox = original.clone();
    if let [left, top, right, bottom] = arguments.integers("margins")[..] {
        (textbox.margin_left, textbox.margin_top, textbox.margin_right, textbox.margin_bottom) = (left, top, right, bottom);
    }
    let min_size = textbox_min_size(board, footprint, &textbox);
    Ok(json!({
        "border_enabled": original.border_enabled,
        "width": original.shape.stroke.width,
        "margins": [original.margin_left, original.margin_top, original.margin_right, original.margin_bottom],
        "min_size": [min_size.x, min_size.y],
    }))
}

fn dimension_update(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    use kelvin_engine::pcb::dimension::DimensionKind;
    use kelvin_engine::pcb::dimension_geom::{dimension_shapes, DimShape};
    let item = item_of(board, arguments)?;
    let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
    let ItemRef::Dimension(original) = item.view(board) else {
        return Err(bad_request("item is not a dimension"));
    };
    let mut dimension = original.clone();
    dimension.update();
    let span = dimension.end - dimension.start;
    let measured = match dimension.kind {
        DimensionKind::Aligned { .. } | DimensionKind::Radial { .. } => Some(kelvin_engine::geom::util::ki_round(f64::hypot(f64::from(span.x), f64::from(span.y)))),
        DimensionKind::Orthogonal { vertical, .. } => Some((if vertical { span.y } else { span.x }).abs()),
        DimensionKind::Leader { .. } | DimensionKind::Center => None,
    };
    let crossbar = dimension.crossbar().map(|(start, end)| json!([start.x, start.y, end.x, end.y]));
    let knee = dimension.knee().map(|knee| json!([knee.x, knee.y]));
    let shapes: Vec<Value> = dimension_shapes(board, footprint, &dimension)
        .into_iter()
        .map(|shape| match shape {
            DimShape::Segment(seg) => json!({ "kind": "segment", "a": [seg.a.x, seg.a.y], "b": [seg.b.x, seg.b.y] }),
            DimShape::Circle(center, radius) => json!({ "kind": "circle", "center": [center.x, center.y], "radius": radius }),
        })
        .collect();
    Ok(json!({
        "text": dimension.text.base.text,
        "units": match dimension.units {
            kelvin_engine::pcb::dimension::DimUnits::Inch => 0,
            kelvin_engine::pcb::dimension::DimUnits::Mm => 1,
            kelvin_engine::pcb::dimension::DimUnits::Mils => 5,
        },
        "text_x": dimension.text.base.pos.x,
        "text_y": dimension.text.base.pos.y,
        "text_angle": dimension.text.base.angle.0,
        "measured": measured,
        "crossbar": crossbar,
        "knee": knee,
        "shapes": shapes,
    }))
}

fn footprint_component_class(engine: &Engine, board: &Board, connectivity: &ConnectivityData, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let uuid = Kiid::parse(arguments.text("footprint")).ok_or_else(|| bad_request("the footprint id is not valid"))?;
    let index = board.footprints.iter().position(|footprint| footprint.uuid == uuid).ok_or_else(|| bad_request("the item is not a footprint of the board"))?;
    Ok(with_expr(engine, board, connectivity, |expr| json!({ "name": expr.component_class(index).name() })))
}

fn footprint_stackup(board: &Board, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let uuid = Kiid::parse(arguments.text("footprint")).ok_or_else(|| bad_request("the footprint id is not valid"))?;
    let footprint = board.footprints.iter().find(|footprint| footprint.uuid == uuid).ok_or_else(|| bad_request("the item is not a footprint of the board"))?;
    let mode = match footprint.stackup_mode {
        StackupMode::ExpandInnerLayers => 0,
        StackupMode::CustomLayers => 1,
    };
    Ok(json!({ "mode": mode, "layers": footprint.stackup_layers.seq().map(|layer| layer.0).collect::<Vec<_>>() }))
}

pub(super) fn answer(engine: &Engine, board: &Board, connectivity: &ConnectivityData, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    Ok(match name {
        "board.clearances" => clearances(engine, board, connectivity),
        "footprint.component_class" => footprint_component_class(engine, board, connectivity, arguments)?,
        "footprint.stackup" => footprint_stackup(board, arguments)?,
        "item.own_clearance" => own_clearance(engine, board, connectivity, arguments)?,
        "board.layer_contours" => layer_contours(board, connectivity, arguments)?,
        "item.description" => description(board, arguments)?,
        "item.hit_test" => hit_test(board, arguments)?,
        "pad.view_margins" => pad_view_margins(board, arguments)?,
        "item.effective_shape" => effective_shape(engine, board, connectivity, arguments)?,
        "item.polygon" => polygon(engine, board, connectivity, arguments)?,
        "shape.bezier_points" => bezier_points(arguments),
        "font.interline" => {
            use kelvin_engine::font::attributes::Metrics;
            use kelvin_engine::font::get_font;
            use kelvin_engine::geom::util::ki_round;
            let font = get_font(arguments.text("font"), arguments.flag("bold"), arguments.flag("italic"), &[]);
            json!({ "interline": ki_round(font.interline(arguments.integer("height") as f64, &Metrics::DEFAULT)) })
        }
        "item.text_polygons" => text_polygons(board, arguments)?,
        "item.text_line_box" => text_line_box(board, arguments)?,
        "item.shape_fill" => shape_fill(board, arguments)?,
        "shape.polygon" => shape_polygon(board, arguments)?,
        "textbox.attributes" => textbox_attributes(board, arguments)?,
        "dimension.update" => dimension_update(board, arguments)?,
        _ => return super::query_geometry::answer(engine, board, name, arguments),
    })
}
