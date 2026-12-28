// Port of KiCad 10.0.8 pcbnew/board.cpp (BOARD::GetBoardPolygonOutlines): the BOARD queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::geom::clipper::msvc_sort_for_oracle;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::board_outline::build_board_outlines_reporting;
use kelvin_engine::pcb::footprint_hull::transform_hole_to_polygon;
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::text_vars::set_project_from;
use serde_json::{json, Value};

use super::query::Arguments;
use crate::kiapi::common::ApiResponseStatus;

fn chain_points(chain: &kelvin_engine::geom::shape_line_chain::ShapeLineChain) -> Value {
    Value::Array(chain.cpoints().iter().map(|point| json!([point.x, point.y])).collect())
}

fn polygon_outlines(board: &Board, arguments: &Arguments) -> Value {
    let mut outlines = ShapePolySet::new();
    let max_error = arguments.integer("max_error") as i32;
    let success = build_board_outlines_reporting(board, &mut outlines, max_error, arguments.integer("epsilon") as i32, arguments.flag("infer"), None);
    if arguments.flag("npth") {
        for footprint in &board.footprints {
            for pad in footprint.pads.iter().filter(|pad| pad.attribute == PadAttrib::Npth) {
                let mut hole = ShapePolySet::new();
                transform_hole_to_polygon(pad, &mut hole, 0, max_error, ErrorLoc::Inside);
                if hole.outline_count() > 0 {
                    outlines.boolean_subtract(&hole);
                }
            }
        }
    }
    outlines.simplify();
    let polygons: Vec<Value> = (0..outlines.outline_count())
        .map(|index| json!({ "outline": chain_points(outlines.coutline(index)), "holes": (0..outlines.hole_count(index)).map(|hole| chain_points(outlines.chole(index, hole))).collect::<Vec<_>>() }))
        .collect();
    json!({ "success": success, "polygons": polygons })
}

fn sorted_pads(board: &Board, arguments: &Arguments) -> Value {
    let net = arguments.integer("net");
    let mut pads: Vec<_> =
        board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| net < 0 || i64::from(pad.net) == net).map(|pad| (pad.pos, pad.uuid)).collect();
    msvc_sort_for_oracle(&mut pads, |a, b| if a.0.x == b.0.x { a.0.y < b.0.y } else { a.0.x < b.0.x });
    json!({ "ids": pads.iter().map(|pad| pad.1.to_string()).collect::<Vec<_>>() })
}

fn project(engine: &Engine, board: &Board) -> Value {
    let mut board = board.clone();
    set_project_from(&mut board, &engine.design().file(DocId::Board), engine.project.as_ref().map(|project| &project.file));
    let vars = board.project.map(|project| project.vars).unwrap_or_default();
    json!({ "name": vars.name, "text_vars": vars.text_vars, "vcs_hash": vars.vcs_hash, "vcs_short_hash": vars.vcs_short_hash })
}

pub(super) fn answer(engine: &Engine, board: &Board, connectivity: &ConnectivityData, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    Ok(match name {
        "board.polygon_outlines" => polygon_outlines(board, arguments),
        "board.project" => project(engine, board),
        "board.variants" => json!({ "variants": board.variants.iter().map(|variant| json!({ "name": variant.name, "description": variant.description })).collect::<Vec<_>>(), "current": board.current_variant }),
        "board.project_files" => match super::document::project_texts(engine, arguments.text("stem"), Some((arguments.text("visible_layers"), arguments.flag("visible_layers_forced"))), arguments.value("visible_items").is_some().then(|| arguments.integers("visible_items").into_iter().collect()).as_ref(), true, arguments.json("design_overrides")) {
            Some((project, local)) => json!({ "project": project, "local_settings": local }),
            None => Value::Null,
        },
        "board.project_written" => {
            engine.renote_project_written_as(arguments.text("text"));
            Value::Null
        }
        "board.properties" => json!({ "properties": board.properties }),
        "board.sorted_pads" => sorted_pads(board, arguments),
        "board.generators" => json!({ "count": board.generators.len() }),
        "board.drawing_order" => json!({ "ids": board.drawings.iter().map(|drawing| drawing.uuid().to_string()).collect::<Vec<_>>() }),
        _ => return super::query_item::answer(engine, board, connectivity, name, arguments),
    })
}
