use kelvin_engine::core::Engine;
use kelvin_engine::fab::stitch::{Along, DEFAULT_SPACING, Request, Setting, net_code, plan, zone_for};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::drc::geometry::zone_outline_poly_set;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;

const OP: &str = "kelvin.board.stitchPlan";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanArgs {
    #[serde(default)]
    net: Option<String>,
    #[serde(default)]
    zone: Option<String>,
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    spacing: Option<i32>,
    #[serde(default)]
    offset: Option<i32>,
    #[serde(default)]
    diameter: Option<i32>,
    #[serde(default)]
    drill: Option<i32>,
}

pub(crate) fn stitch_plan(engine: &Engine, args: PlanArgs) -> Result<Value, Failure> {
    let Some((path, board)) = engine.design().board.as_ref() else { return Err(Failure::example("no board", OP, "the open design has no board", "open a design with a board first; kelvin.summary() shows what is open", "kelvin.summary()")) };
    let refused = |error: kelvin_engine::fab::FabError| Failure::new("cannot plan the vias", OP, error.to_string(), "check the net or zone named; kelvin.find({kind: \"net\"}) lists the nets");
    let (net, along) = match &args.zone {
        Some(zone) => {
            let id = Kiid::parse(zone).ok_or_else(|| Failure::new("bad arguments", OP, format!("{zone:?} is not an id"), "ids come from kelvin.items({kind: \"zone\"})"))?;
            let (net, zone) = zone_for(board, args.net.as_deref(), Some(id)).map_err(refused)?;
            (net, Along::Zone(zone))
        }
        None => {
            let names: Vec<String> = board.nets.iter().filter(|net| !net.is_empty()).cloned().collect();
            let name = args.net.as_deref().ok_or_else(|| Failure::choices("bad arguments", OP, "name the net of the vias", "pass net or zone", &names))?;
            let along = match args.trace {
                Some(trace) => Along::Trace(Kiid::parse(&trace).ok_or_else(|| Failure::new("bad arguments", OP, "invalid trace id", "select one trace"))?),
                None => Along::Edge,
            };
            (net_code(board, name).map_err(refused)?, along)
        }
    };
    let size = match (args.diameter, args.drill) {
        (Some(diameter), Some(drill)) => Some((diameter, drill)),
        (None, None) => None,
        _ => {
            return Err(match &args.net {
                Some(net) => Failure::example("bad arguments", OP, "give the diameter with the drill", "give the diameter with the drill, both in nm", format!("kelvin.board.stitchPlan({{net: {net:?}, diameter: 600000, drill: 300000}})")),
                None => Failure::new("bad arguments", OP, "give the diameter with the drill", "give the diameter with the drill, both in nm"),
            })
        }
    };
    let project = engine.project.as_ref().map(|project| &project.file);
    let setting = Setting { path, project, rules: None, rules_file: "", teardrops: false };
    let request = Request { net, along, spacing: args.spacing.unwrap_or(DEFAULT_SPACING), offset: args.offset, size, fill_gaps: false, keep_away: Vec::new(), signals: Vec::new() };
    let planned = plan(board, &setting, &request).map_err(refused)?;
    let places: Vec<Value> = planned.places.iter().map(|(at, fits)| json!([at.x, at.y, fits])).collect();
    let blocked: Vec<Value> = planned.blocked.iter().map(|(at, reason)| json!({"at": [at.x, at.y], "reason": reason})).collect();
    Ok(json!({ "places": places, "blocked": blocked, "diameter": planned.diameter, "drill": planned.drill, "offset": planned.offset, "clearance": planned.clearance }))
}

pub(crate) fn pours(engine: &Engine, net: &str) -> Result<Value, Failure> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Err(Failure::example("no board", "kelvin.board.pours", "the open design has no board", "open a design with a board first; kelvin.summary() shows what is open", "kelvin.summary()")) };
    let names: Vec<String> = board.nets.iter().filter(|name| !name.is_empty()).cloned().collect();
    net_code(board, net).map_err(|error| Failure::choices("no such net", "kelvin.board.pours", error.to_string(), "name a net of the board", &names))?;
    let mut seen: Vec<Vec<[i32; 2]>> = Vec::new();
    let mut pours = Vec::new();
    for zone in board.zones.iter().filter(|zone| !zone.is_rule_area && !zone.is_teardrop_area() && board.net_name(zone.net) == net) {
        let set = zone_outline_poly_set(zone);
        let outline: Vec<[i32; 2]> = set.cpolygons().iter().flatten().flat_map(kelvin_engine::geom::shape_line_chain::ShapeLineChain::cpoints).map(|point| [point.x, point.y]).collect();
        if seen.contains(&outline) {
            continue;
        }
        let layers: Vec<String> = zone.layers.copper_only().seq().map(|layer| layer.standard_name()).collect();
        pours.push(json!({ "id": zone.uuid.to_string(), "name": zone.name, "layers": layers }));
        seen.push(outline);
    }
    match pours.is_empty() {
        true => Err(Failure::new("no zone of the net", "kelvin.board.pours", format!("net {net:?} has no copper zone"), "pour a zone for the net first")),
        false => Ok(Value::Array(pours)),
    }
}
