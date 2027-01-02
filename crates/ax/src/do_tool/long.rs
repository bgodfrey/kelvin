use serde_json::{Map, Value, json};

pub(super) fn bounds(given: &Map<String, Value>) -> Result<(), String> {
    if let Some(limit) = given.get("limit").filter(|v| !v.is_null()) && !limit.as_u64().is_some_and(|n| (1..=900).contains(&n)) {
        return Err(format!("do: limit is seconds from 1 to 900, not {limit}"));
    }
    if let Some(wait) = given.get("wait").filter(|v| !v.is_null()) && !wait.as_u64().is_some_and(|n| n > 0) {
        return Err(format!("do: wait takes whole positive seconds, not {wait}"));
    }
    Ok(())
}

pub(super) fn stopped_run(value: &Value) -> Option<&Value> {
    find_stopped(value, false)
}

pub(super) fn cancelled_route(value: &Value) -> bool {
    find_stopped(value, true).is_some()
}

fn find_stopped(value: &Value, cancelled_only: bool) -> Option<&Value> {
    let find = |item| find_stopped(item, cancelled_only);
    match value {
        Value::Object(fields) if (!cancelled_only || value["stopped"] != "time_limit") && fields.get("stopped").is_some_and(Value::is_string) && (fields.contains_key("not_tried") || fields.contains_key("not_tried_count")) => Some(value),
        Value::Object(fields) => fields.values().find_map(find),
        Value::Array(items) => items.iter().rev().find_map(find),
        _ => None,
    }
}

fn next_call(reply: &Value, run: &Value, limit: u64, preview: bool) -> Option<String> {
    if preview || reply.get("failure").is_some() {
        return None;
    }
    let id = run["continue_id"].as_str()?;
    if !id.strip_prefix("c_").is_some_and(|key| !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_hexdigit())) {
        return None;
    }
    let longer = run["continue_max_seconds"].as_u64();
    let timed = run["stopped"] == "time_limit";
    if timed && run["routed"] == 0 && longer.is_none() && limit >= 900 {
        return None;
    }
    let seconds = longer.map_or_else(String::new, |seconds| format!(", max_seconds: {seconds}"));
    let within = if timed { format!(", limit: {}", limit.max(600)) } else { String::new() };
    Some(format!("do {{code: \"kelvin.apply('board.autoroute', {{continue_id: '{id}'{seconds}}})\"{within}}}"))
}

fn cut_short(reply: &Value, limit: u64, preview: bool) -> Option<Map<String, Value>> {
    let run = stopped_run(reply)?;
    let mut out = Map::new();
    out.insert("stopped".into(), run["stopped"].clone());
    if run["stopped"] == "time_limit" {
        out.insert("limit".into(), json!(format!("this call had {limit} s; do takes limit: up to 900")));
    }
    let left = run["not_tried"].as_u64().or_else(|| run["not_tried_count"].as_u64()).unwrap_or(0);
    if left > 0 {
        let of = run["of"].as_u64().or_else(|| run["connections"].as_u64()).unwrap_or(left);
        out.insert("left".into(), json!(format!("{left} of {of} connections not tried")));
    }
    if let Some(call) = next_call(reply, run, limit, preview) {
        out.insert("continue".into(), json!(call));
        out.insert("requires".into(), json!("Unchanged board and rules. After edits, start a new run with the original restrictions."));
    }
    Some(out)
}

pub(super) fn report(reply: &mut Value, limit: u64, preview: bool) {
    let Some(summary) = cut_short(reply, limit, preview) else { return };
    if (preview || summary.contains_key("continue") || reply.get("failure").is_some())
        && let Some(id) = stopped_run(reply).and_then(|run| run["continue_id"].as_str()).map(str::to_owned)
    {
        offered_once(reply, &id);
    }
    for report in reply.get_mut("reports").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(fields) = report.as_object_mut() {
            fields.remove("not_tried_nets");
        }
    }
    if let Some(object) = reply.as_object_mut() {
        object.extend(summary);
    }
}

fn offered_once(reply: &mut Value, id: &str) {
    let runs: Vec<&mut Value> = match reply.get_mut("autoroute") {
        Some(Value::Array(runs)) => runs.iter_mut().collect(),
        Some(run) => vec![run],
        None => Vec::new(),
    };
    for run in runs.into_iter().filter_map(Value::as_object_mut) {
        let Some(next) = run.get_mut("next").and_then(Value::as_array_mut) else { continue };
        next.retain(|call| call["args"]["continue_id"] != id);
        if next.is_empty() {
            run.remove("next");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stopped(routed: u64, id: Option<&str>) -> Value {
        let mut digest = json!({ "routed": routed, "of": 42, "stopped": "time_limit", "not_tried_count": 42 - routed });
        if let Some(id) = id {
            digest["continue_id"] = json!(id);
        }
        json!({
            "autoroute": digest,
            "reports": [{ "command": "board.autoroute", "routed": routed, "of": 42, "stopped": "time_limit", "not_tried": 42 - routed, "not_tried_nets": ["N'1", "N\"2"] }],
        })
    }

    #[test]
    fn a_stopped_run_is_continued_by_its_id_and_never_by_a_list_of_nets() {
        let mut reply = stopped(3, Some("c_1"));
        report(&mut reply, 120, false);
        assert_eq!(reply["continue"], "do {code: \"kelvin.apply('board.autoroute', {continue_id: 'c_1'})\", limit: 600}");
        assert_eq!(reply["left"], "39 of 42 connections not tried");
        assert!(reply["reports"][0].get("not_tried_nets").is_none(), "{reply}");

        let mut shove = stopped(42, Some("c_1"));
        report(&mut shove, 120, false);
        assert_eq!(shove["continue"], reply["continue"]);
        assert!(shove.get("left").is_none());

        let mut multiple = json!({"autoroute": [
            {"stopped": "user", "of": 7, "not_tried_count": 2, "continue_id": "c_2"},
            {"stopped": "time_limit", "of": 42, "not_tried_count": 39, "continue_id": "c_3"}
        ]});
        report(&mut multiple, 120, false);
        assert_eq!(multiple["left"], "39 of 42 connections not tried");
        assert_eq!(multiple["continue"], "do {code: \"kelvin.apply('board.autoroute', {continue_id: 'c_3'})\", limit: 600}");
    }

}
