use std::collections::HashSet;

use kelvin_engine::core::{Applied, Call, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::sch::common::unescape_string;
use serde_json::{Value, json};

use crate::error::Failure;

pub const SUGAR: [(&str, &str, &str); 3] = [
    ("board.add_track", "net", "Also takes: net (checked: the track must start on that net)"),
    ("board.route", "waypoints", "Also takes: waypoints [[x,y],...] in nm: straight board.add_track segments through them, with no router, shove or clearance search"),
    ("symbol.assign_footprints", "assignments", "Also takes: assignments as a map {\"R1\": \"Lib:Name\"}"),
];

pub(crate) fn text_for(command: &str) -> Option<String> {
    let lines: Vec<&str> = SUGAR.iter().filter(|(name, _, _)| *name == command).map(|(_, _, text)| *text).collect();
    (!lines.is_empty()).then(|| lines.join("; "))
}

pub(crate) fn rewrite(calls: &mut [Call]) -> Vec<Option<String>> {
    let mut asked = Vec::with_capacity(calls.len());
    for call in calls.iter_mut() {
        let mut net = None;
        if let Some(args) = call.args.as_object_mut() {
            if call.command == "board.add_track"
                && let Some(Value::String(want)) = args.get("net").cloned().filter(serde_json::Value::is_string)
            {
                args.remove("net");
                net = Some(want);
            }
            if call.command == "symbol.assign_footprints"
                && let Some(Value::Object(map)) = args.get("assignments").cloned()
            {
                let mut entries: Vec<(String, Value)> = map.into_iter().collect();
                entries.sort_by(|left, right| left.0.cmp(&right.0));
                args.insert(
                    "assignments".to_owned(),
                    Value::Array(entries.into_iter().map(|(reference, footprint)| json!({ "reference": reference, "footprint": footprint })).collect()),
                );
            }
        }
        asked.push(net);
    }
    asked
}

pub(crate) fn expand_routes(calls: &mut Vec<Call>, asked: &mut Vec<Option<String>>) -> Result<(), Failure> {
    let old_calls = std::mem::take(calls);
    let old_asked = std::mem::take(asked);
    let mut done_calls = Vec::with_capacity(old_calls.len());
    let mut done_asked = Vec::with_capacity(old_asked.len());
    for (index, (mut call, net)) in old_calls.into_iter().zip(old_asked).enumerate() {
        let waypoints = call.args.get("waypoints").cloned();
        let plain_route = call.command == "board.route" && call.args.is_object();
        if !plain_route || waypoints.is_none() {
            done_calls.push(call);
            done_asked.push(net);
            continue;
        }
        let target = format!("calls[{index}] board.route waypoints");
        let Some(Value::Array(points)) = waypoints else {
            return Err(Failure::new("bad arguments", target, "waypoints is not a list of [x, y] points", "pass waypoints: [[x, y], ...] in nanometres, or leave it out"));
        };
        let args = call.args.as_object_mut().expect("a route call has object arguments");
        let refused = |cause: String| Failure::new("bad arguments", target, cause, "a waypoint route takes from, to, waypoints, layer, width and net; the router and its mode are not used");
        let extra: Vec<&str> = args.keys().map(String::as_str).filter(|name| !["from", "to", "waypoints", "layer", "width", "net"].contains(name)).collect();
        if let Some(extra) = extra.first() {
            return Err(refused(format!("a waypoint route takes from, to, waypoints, layer, width and net; {extra} is not one of them")));
        }
        if !args.contains_key("layer") {
            return Err(refused("a waypoint route takes from, to, waypoints, layer, width and net; layer is missing, so the segments would silently lie on F.Cu".to_owned()));
        }
        let asked_net = match args.get("net") {
            None | Some(Value::String(_)) => args.get("net").and_then(Value::as_str).map(str::to_owned),
            Some(_) => return Err(refused("a waypoint route takes from, to, waypoints, layer, width and net; net must be a net name".to_owned())),
        };
        let from = args.remove("from").unwrap_or(Value::Null);
        let to = args.remove("to").unwrap_or(Value::Null);
        let layer = args.remove("layer").expect("layer was checked above");
        let width = args.remove("width");
        args.remove("waypoints");
        args.remove("net");
        let chain: Vec<Value> = std::iter::once(from).chain(points).chain(std::iter::once(to)).collect();
        for [a, b] in chain.array_windows() {
            let mut segment = serde_json::Map::new();
            segment.insert("layer".to_owned(), layer.clone());
            segment.insert("start".to_owned(), a.clone());
            segment.insert("end".to_owned(), b.clone());
            if let Some(width) = &width {
                segment.insert("width".to_owned(), width.clone());
            }
            done_calls.push(Call { command: "board.add_track".to_owned(), args: Value::Object(segment) });
            done_asked.push(asked_net.clone());
        }
    }
    *calls = done_calls;
    *asked = done_asked;
    Ok(())
}

fn coordinate(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| number.as_f64().filter(|float| float.fract() == 0.0).map(|float| float as i64)),
        Value::String(text) => kelvin_engine::ax::nm_of(text),
        _ => None,
    }
}

fn pad_point(engine: &Engine, text: &str) -> Option<V2> {
    let (_, board) = engine.design().board.as_ref()?;
    let rest = text.strip_prefix("id:").unwrap_or(text);
    let (reference, number) = rest.rsplit_once(['.', ':'])?;
    if number.is_empty() {
        return None;
    }
    let footprint = match kelvin_engine::kiid::Kiid::parse(reference) {
        Some(uuid) => board.footprints.iter().find(|footprint| footprint.uuid == uuid)?,
        None => board.footprints.iter().find(|footprint| footprint.reference() == reference)?,
    };
    let pad = match number.strip_prefix('#').and_then(|nth| nth.parse::<usize>().ok()) {
        Some(nth) => footprint.pads.iter().filter(|pad| pad.number.is_empty()).nth(nth.wrapping_sub(1))?,
        None => footprint.pads.iter().find(|pad| pad.number == number)?,
    };
    Some(pad.pos)
}

fn point_at(engine: &Engine, value: &Value) -> Option<V2> {
    match value {
        Value::Array(pair) if pair.len() == 2 => Some(V2::new(i32::try_from(coordinate(&pair[0])?).ok()?, i32::try_from(coordinate(&pair[1])?).ok()?)),
        Value::String(text) => pad_point(engine, text),
        _ => None,
    }
}

pub(crate) fn check_nets(engine: &Engine, given: &[Call], asked: &[Option<String>], applied: &Applied) -> Result<(), Failure> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Ok(()) };
    let added: HashSet<&str> = applied.diff.added.iter().map(|change| change.id.as_str()).collect();
    let placed: Vec<&kelvin_engine::pcb::track::Track> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(segment) if added.contains(segment.uuid.to_string().as_str()) => Some(segment),
            _ => None,
        })
        .collect();
    for (index, (call, want)) in given.iter().zip(asked.iter()).enumerate() {
        let Some(want) = want else { continue };
        let target = format!("calls[{index}] board.add_track");
        let hint = format!("start the track on a pad, via or track of {want}, or leave net out");
        let start = call.args.get("start").and_then(|value| point_at(engine, value));
        let segment = start.and_then(|at| placed.iter().find(|segment| segment.start == at));
        let Some(segment) = segment else {
            return Err(Failure::new("wrong net", target, format!("no track was added at the start point, so it cannot be on net {want}"), hint));
        };
        let raw = board.net_name(segment.net);
        let shown = unescape_string(raw);
        if want.as_str() != raw && want.as_str() != shown.as_str() {
            let actual = if shown.is_empty() { "no-net".to_owned() } else { shown };
            return Err(Failure::new("wrong net", target, format!("the track starts on net {actual}, not {want}"), hint));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn assign_footprints_takes_a_map() {
        let mut calls = vec![Call { command: "symbol.assign_footprints".to_owned(), args: json!({ "assignments": { "R1": "Lib:R", "C1": "Lib:C" } }) }];
        let asked = rewrite(&mut calls);
        assert_eq!(asked, vec![None]);
        assert_eq!(calls[0].args, json!({ "assignments": [{ "reference": "C1", "footprint": "Lib:C" }, { "reference": "R1", "footprint": "Lib:R" }] }));
    }


}
