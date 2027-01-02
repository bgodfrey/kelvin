use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope};
use serde_json::{Value, json};

const CALLER_SET: &str = "caller_set";

pub(super) const AUTOROUTE: CommandDef = CommandDef {
    name: "board.autoroute",
    effects: &[],
    title: "Autoroute",
    description: "Routes the unrouted connections of the board, of the given nets, or of the given items, with KiCad's \
                  router, and keeps the board's design rules. Connections go shortest first. Each one is \
                  searched over the clearance field of the board: every copper layer whose type is not power or the given layers, a via wherever one fits. The \
                  router lays the found path, so the track has the widths and clearances of the board's rules, except that \
                  a pad which leaves no room for the class width gets a narrower track, never below half of that width or \
                  the board minimum: narrowed lists those. A pad can reach a pour on another layer by a short stub and via. The skipped \
                  list covers other zone and shape ends. With plan_only nothing is searched or changed, and the output says what a run would route. Tracks \
                  and vias that were on the board before the call stay as they are, the same items, unless shove or an unlock is set. Keep wins over unlock. \
                  The result is checked before it is kept: a route that would add a clearance, hole, edge, solder mask, \
                  disallow, track or via size, length, skew, via count or differential pair violation, or cut a zone off from \
                  its net, is routed again without the layer or the vias that did it, or is reported as failed. A violation \
                  that moves to another item counts as added. When the call would add a skew violation, every net of that rule \
                  that it routed is reported as failed. A net that stays partly open is not held to a minimum \
                  length or via count. Except elapsed_ms, timing and a stop by max_seconds, the result does not depend on the \
                  machine or its load. All kept tracks are one undo step. \
                  Zones that were filled are then filled again, so that they clear the new copper. No via is placed in the \
                  courtyard of an edge connector, a footprint with pads of KiCad's connect type: that is its contact area. \
                  The output gives the number routed, the vias placed, and for each connection that failed the net, its two \
                  ends, the start point and the reason. stopped is null, or says why the run ended early; not_tried lists the \
                  connections it did not reach. verified names the design rule codes the search guarantees, and with check \
                  full, warnings lists every other code that the new copper adds. A run can take minutes on a large board \
                  (the Jetson baseboard took 209 s for 8 connections): pass `max_seconds`, and read `stopped` and `failed`. Example: {\"nets\":[\"GND\"],\"preset\":\"fast\"}.",
    args: ARGS.split_at(ARGS.len() - 1).0,
    kicad_actions: &["pcbnew.InteractiveRouter.Autoroute"],
    run: super::pcb_route_auto_job::autoroute,
};

const ARGS: &[ArgDef] = &[
    ArgDef::new("scope", ArgKind::Text, "Which connections to route. Omit to infer it from items, nets or region_mm (else board). A given scope must match the argument given: selection needs items, nets needs nets, region needs region_mm.").values(&["board","selection","nets","region"]).default(r#""board""#),
    ArgDef::new("region_mm", ArgKind::Json, "One box [x1,y1,x2,y2] in millimetres, such as [10,10,60,40]: route connections with either end inside. Omit for no region limit; give only one of items, nets, region_mm and moved."),
    ArgDef::new("preset", ArgKind::Text, "Routing effort; omit for balanced. The preset sets check, variants, dfm and max_seconds when you omit them.").values(&["fast","balanced","thorough"]).default(r#""balanced""#),
    ArgDef::new("moved", ArgKind::Texts, "Footprint references you moved, such as [\"U3\"]: repair local copper. With retry:true new tracks can also reach existing tracks or vias outside the area. Existing copper outside stays fixed. Cannot be combined with nets, items or unlock arguments (keep masks are allowed). Omit for a normal run."),
    ArgDef::new("nets", ArgKind::Texts, "Net names such as [\"GND\",\"SDA\"]: only connections of these nets are routed; an empty list is refused. Omit for no net filter."),
    ArgDef::new("items", ArgKind::Ids, "Ids of pads, footprints, tracks and vias: only connections that touch them are routed; an empty list is refused. Omit for no item filter."),
    ArgDef::new("vias", ArgKind::Bool, "Try through vias: to change layers, and to pass under or over an obstacle.").default("true"),
    ArgDef::new("via_kinds", ArgKind::Json, "Blind, buried and micro vias that a run of the whole board may also use, one entry per pair of layers, such as [{\"layers\":[\"F.Cu\",\"In1.Cu\"],\"diameter_mm\":0.25,\"drill_mm\":0.1}]. layers names the two ends; micro says whether the hole is made by laser (true for neighbouring layers when omitted). Holes at one spot may be stacked, and a microvia may sit in a pad. Name only what the fab makes. Omit for through vias only."),
    ArgDef::new("layers", ArgKind::Texts, "Copper layer names such as [\"F.Cu\",\"B.Cu\"]: new tracks go on these layers only, and a via can still reach a filled zone on another layer. A net with its own layers in intent_overrides uses those instead. A connection to a pad with no copper on the layers stays open. An unknown name, a layer that is not copper, a layer whose type is power and an empty list are refused. Omit for every enabled copper layer whose type is not power."),
    ArgDef::new("pairs", ArgKind::Bool, "On by default for retries scoped to nets. Try to couple differential pairs (USB+/USB-, USB_P1/USB_N1) and lengthen the shorter trace. The router can route legs separately. Check pairs[].skew_nm against skew_limit_nm, coupled_share and vias. Zero opens does not establish impedance.").default("false"),
    ArgDef::new("skew", ArgKind::Integer, "With pairs: the largest difference between the track lengths of a pair's two nets, in nanometres. Omit to use the board's skew rule, else 150000."),
    ArgDef::new("explain", ArgKind::Bool, "For each connection that failed, add the step that gave up, the work spent, and whether the pad can be left on any layer and a via placed near either end.").default("false"),
    ArgDef::new("keep_nets", ArgKind::Texts, "Net names whose existing tracks and vias are protected; keep wins over unlock. Omit to protect none by name (locked items stay protected)."),
    ArgDef::new("keep_regions_mm", ArgKind::Json, "Protect whole items whose bounding box meets any box, keep wins over unlock, given as [[x1,y1,x2,y2],...] in millimetres, such as [[10,10,30,20]]. Omit for none."),
    ArgDef::new("unlock_nets", ArgKind::Texts, "Net names whose tracks may be shoved, except kept or file-locked items. Omit to unlock none."),
    ArgDef::new("unlock_regions_mm", ArgKind::Json, "Allow shove on items meeting any box, except kept or file-locked items, given as [[x1,y1,x2,y2],...] in millimetres, such as [[10,10,30,20]]. Omit for none."),
    ArgDef::new("dry_run", ArgKind::Bool, "Run this command alone to hold the result without editing. Use its run_id with board.autoroute_accept.").default("false"),
    ArgDef::new("shove", ArgKind::Bool, "Retry the connections that still fail in shove mode. Shove mode may move, merge or replace tracks and vias that were on the board before the call, of any net.").default("false"),
    ArgDef::new("field", ArgKind::Bool, "Search each connection on a clearance map of the layers for tracks, vias wherever they fit, and lay the found path with the router; false skips this search.").default("true"),
    ArgDef::new("dfm", ArgKind::Bool, "Check proposed manufacturing improvements on newly routed copper.").default("true"),
    ArgDef::new("plane_cost", ArgKind::Bool, "Avoid crossing gaps in the adjacent reference plane.").default("true"),
    ArgDef::new("via_cost", ArgKind::Integer, "The track length in nanometres that one via is worth to the path search: a longer way on one layer is taken up to this much before a via is placed. Omit it to use the project's kelvin.route_costs, else 30 mm, or 10 mm when a layer has a track direction. Differential pairs then count at least 30 mm."),
    ArgDef::new("variants", ArgKind::Bool, "After the field search, try the fixed layer and via variants.").default("true"),
    ArgDef::new("timing", ArgKind::Bool, "Add the measured times of the stages and of the connections to the output. They differ from run to run; the rest of the output does not.").default("false"),
    ArgDef::new("max_seconds", ArgKind::Integer, "Time limit in seconds for the whole run: search, checks and zone refill. At the limit it stops, keeps only routes that passed the checks, and reports stopped: time_limit with the rest in not_tried and failed. 0 means no limit. A stopped run is not repeatable: the result then depends on the machine.").default("0"),
    ArgDef::new("check", ArgKind::Text, "full (also when omitted): after the search, run the whole design rule check on the refilled result and list in warnings the new violations of codes the search does not guarantee. fast: skip that run.").values(&["full", "fast"]).default(r#""full""#),
    ArgDef::new("intent", ArgKind::Bool, "Use inferred routing priorities and constraints.").default("true"),
    ArgDef::new("confirm_hv", ArgKind::Texts, "Net names that you confirm are high voltage, for this run. Omit to confirm none."),
    ArgDef::new("intent_rev", ArgKind::Text, "The intent_rev returned by board.autoroute_intent; the run is refused if the intent changed since. Omit to skip that check."),
    ArgDef::new("intent_overrides", ArgKind::Json, "Array of per-net overrides such as [{\"net\":\"GND\",\"role\":\"ground\",\"width_mm\":0.5}]. Keys: net (required, must exist, once), role (ground, power, diff_pair, clock, high_speed_bus, reset_strap, signal, analog_sensitive, switch_node, high_voltage or rf_protected), width_mm (narrowing a pair below its class width on a retry or named net requires soft:true), min_width_mm (not above width_mm), max_skew_mm (0 allowed), current_a (positive), layers (copper layer names for the new tracks of the net, no power layer), protect, skip, soft. Unknown keys are refused. Omit to use the inferred values. Requires intent true."),
    ArgDef::new("plan_only", ArgKind::Bool, "Read the board and the rules and report what a run would route and how, without searching or changing anything.").default("false"),
    ArgDef::new("retry", ArgKind::Bool, "After the requested run, search the failed connections again: in another order and, for shove and plane_cost that you omit, across reference plane gaps, shoving the copper this run laid, and both. When connections stay refused by copper this run laid, route the whole request again from the original board with the refused nets first. Masks and max_seconds still apply. Only an attempt that connects more, loses none and adds no violation is kept; retry lists the attempts.").default("false"),
    ArgDef::new("continue_id", ArgKind::Text, "The continue_id of a run that stopped early: route the connections it did not try. Only max_seconds may be given with it. Omit for a new run."),
    ArgDef::new(CALLER_SET, ArgKind::Texts, "Internal: the search settings that the request gave."),
];

pub(super) fn parse(args: &Value) -> Result<Args, CommandError> {
    let mut input = args.clone();
    if input.is_null() {
        input = json!({});
    }
    if let Some(obj) = input.as_object()
        && obj.get("continue_id").is_some_and(|id| !id.is_null())
        && let Some(extra) = obj.keys().find(|key| !["continue_id", "max_seconds"].contains(&key.as_str()))
    {
        return Err(CommandError::argument(extra, "a continuation keeps the request of its run; pass only continue_id and max_seconds".into()));
    }
    if let Some(obj) = input.as_object_mut() {
        let mut scope = "board";
        for (key, name) in [("items", "selection"), ("nets", "nets"), ("region_mm", "region")] {
            if obj.get(key).is_some_and(|v| !v.is_null()) {
                if scope != "board" || obj.contains_key("moved") {
                    return Err(CommandError::argument(key, "choose only one of items, nets, region_mm or moved".into()));
                }
                scope = name;
            }
        }
        if let Some(chosen) = obj.get("scope").and_then(Value::as_str) {
            if scope != chosen {
                let reason = match chosen {
                    "selection" => "scope selection needs items",
                    "nets" => "scope nets needs nets",
                    "region" => "scope region needs region_mm",
                    _ => "scope must match the requested connections",
                };
                return Err(CommandError::argument("scope", reason.into()));
            }
        }
        obj.entry("scope").or_insert(json!(scope));
        if scope == "nets" && obj.get("retry") == Some(&Value::Bool(true)) && obj.get("pairs").is_none_or(Value::is_null) {
            obj.insert("pairs".into(), Value::Bool(true));
        }
        if let Some(name) = obj.get("preset").and_then(Value::as_str) {
            let (check, variants, dfm, seconds) = match name {
                "fast" => ("fast", false, false, 30),
                "thorough" => ("full", true, true, 600),
                _ => ("full", true, true, 120),
            };
            for (key, value) in [
                ("check", json!(check)),
                ("variants", json!(variants)),
                ("dfm", json!(dfm)),
                ("max_seconds", json!(seconds)),
            ] {
                if obj.get(key).is_none_or(Value::is_null) {
                    obj.insert(key.into(), value);
                }
            }
        }
    }
    Args::parse(AUTOROUTE.args, &input)?;
    if let Some(obj) = input.as_object_mut() {
        let given: Vec<&str> = ["shove", "plane_cost"].into_iter().filter(|key| obj.get(*key).is_some_and(|v| !v.is_null())).collect();
        obj.insert(CALLER_SET.into(), json!(given));
    }
    let args = Args::parse(ARGS, &input)?;
    if args.opt_texts("nets").is_some_and(|v| v.is_empty()) || args.opt_ids("items").is_some_and(|v| v.is_empty()) {
        return Err(CommandError::argument("scope", "select at least one net or item".into()));
    }
    Ok(args)
}

pub(super) fn caller_set(args: &Args, key: &str) -> bool {
    args.declares(CALLER_SET) && args.opt_texts(CALLER_SET).is_some_and(|keys| keys.iter().any(|given| given == key))
}

pub(super) fn preset(args: &Args) -> Value {
    json!({"name":args.text("preset"),"effective":{"check":args.opt_text("check").unwrap_or("full"),"variants":args.bool("variants"),"dfm":args.bool("dfm"),"max_seconds":args.int("max_seconds")}})
}

pub(super) const FAILED: QueryDef = QueryDef {
    name: "board.autoroute_failed",
    title: "Read open connections",
    description: "Read a page of open connections from one of the last four autoroutes. historical: true means the board was edited since.",
    effects: &[],
    scope: ReadScope::Board,
    args: &[
        ArgDef::new("run_id", ArgKind::Text, "The run_id returned by board.autoroute; only the last four runs are kept.").required(),
        ArgDef::new("cursor", ArgKind::Text, "The next_cursor or failed_cursor of the previous page, such as \"f_60\". Omit to start at the first connection."),
        ArgDef::new("limit", ArgKind::Integer, "One to 200 connections per page, subject to a 16 KiB limit.").default("60"),
    ],
    run: failed,
};

fn failed(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = args.text("run_id");
    let limit = args.int("limit");
    if !(1..=200).contains(&limit) {
        return Err(CommandError::argument("limit", "use a value from 1 to 200".into()));
    }
    let stamp = engine.stamp();
    let (of, _, rows) = engine
        .autoroute_reports
        .rows
        .iter()
        .find(|(_, key, _)| key == id)
        .ok_or_else(|| CommandError::argument("run_id", "no report has this run_id; Kelvin keeps the last four".into()))?;
    let start = match args.opt_text("cursor") {
        None => 0,
        Some(cursor) => cursor
            .strip_prefix("f_")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&i| i < rows.len() && cursor == format!("f_{i}"))
            .ok_or_else(|| CommandError::argument("cursor", "use the cursor from the previous page".into()))?,
    };
    let mut out = page(id, rows, start, limit as usize, 16384);
    if *of != stamp {
        out["historical"] = json!(true);
    }
    Ok(out)
}

pub(super) fn page(id: &str, rows: &[Value], start: usize, limit: usize, cap: usize) -> Value {
    let mut size = 128;
    let mut end = start;
    for row in rows.iter().skip(start).take(limit) {
        size += row.to_string().len() + 1;
        if size > cap {
            break;
        }
        end += 1;
    }
    json!({"run_id":id,"failed":&rows[start..end],"next_cursor":(end<rows.len()).then(||format!("f_{end}"))})
}

pub(super) type Resumes = std::collections::VecDeque<std::sync::Arc<super::pcb_route_auto_job::Continuation>>;

#[derive(Debug, Clone, Default)]
pub(super) struct Reports {
    rows: std::collections::VecDeque<(super::Stamp, String, std::sync::Arc<[Value]>)>,
    pub(super) resumes: Resumes,
}

#[derive(Debug, Clone)]
pub(super) struct Held {
    pub(super) limit: (Option<std::time::Instant>, bool),
    pending: Option<std::sync::Arc<super::Autorouted>>,
    reports: Reports,
}

impl Engine {
    pub(super) fn held_routes(&self) -> Held {
        Held {
            limit: self.run_job.route_limit(),
            pending: self.pending_autoroute.clone(),
            reports: self.autoroute_reports.clone(),
        }
    }

    pub(super) fn restore_routes(&mut self, state: Held) {
        self.pending_autoroute = state.pending;
        self.autoroute_reports = state.reports;
    }

    pub(super) fn remember_route(&mut self, output: &Value) {
        let Some(id) = output["run_id"].as_str() else { return };
        let of = self.stamp();
        let rows = &mut self.autoroute_reports.rows;
        rows.retain(|(_, key, _)| key != id);
        rows.push_front((of, id.into(), super::pcb_route_report::open_rows(output).into()));
        rows.truncate(4);
    }
}

#[cfg(test)]
mod tests;
