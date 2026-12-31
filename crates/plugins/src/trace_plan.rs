use kelvin_engine::core::{Engine, plan_traces};
use kelvin_engine::geom::shape_arc::ShapeArc;
use kelvin_engine::pcb::trace_shape::{Made, without_holes};
use serde_json::{Value, json};

use crate::error::Failure;

const OP: &str = "kelvin.board.tracePlan";

pub(crate) fn trace_plan(engine: &Engine, args: &Value) -> Result<Value, Failure> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Err(Failure::example("no board", OP, "the open design has no board", "open a design with a board first; kelvin.summary() shows what is open", "kelvin.summary()")) };
    let planned = plan_traces(board, args).map_err(|error| Failure::new("cannot shape the traces", OP, error.to_string(), "the arguments are those of board_item.shape_traces"))?;
    let rows = planned.iter().map(|shaped| {
        let (mut outlines, mut path) = (Vec::new(), Vec::new());
        match &shaped.made {
            Made::Copper(made) => outlines = without_holes(&made.copper).iter().flat_map(|piece| piece.cpolygons()).flatten().map(|chain| chain.cpoints().iter().map(|at| [at.x, at.y]).collect::<Vec<_>>()).collect(),
            Made::Tracks(legs) => {
                for leg in legs {
                    let points = leg.mid.map_or_else(|| vec![leg.start, leg.end], |mid| ShapeArc::new(leg.start, mid, leg.end, 0).convert_to_polyline(board.design.max_error, None).cpoints().to_vec());
                    path.extend(points.into_iter().skip(usize::from(!path.is_empty())).map(|at| [at.x, at.y]));
                }
            }
        }
        json!({ "net": board.net_name(shaped.pattern.net), "width": shaped.pattern.width, "length": shaped.length.round() as i64, "limited": shaped.limited, "cut_percent": shaped.cuts, "outlines": outlines, "path": path })
    });
    Ok(Value::Array(rows.collect()))
}
