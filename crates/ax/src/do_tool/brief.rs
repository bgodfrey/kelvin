use serde_json::{Map, Value, json};

pub(super) fn shorten(reply: &mut Value) {
    let Some(fields) = reply.as_object_mut() else { return };
    fields.remove("ms");
    let routed = shorten_routes(fields);
    let routed_said = fields.contains_key("autoroute");
    if routed {
        if let Some(finish) = fields.get_mut("result").and_then(|result| result.get_mut("finish")).and_then(Value::as_object_mut) {
            finish.remove("route");
        }
        if let Some(copper) = fields.get("final_copper").and_then(copper) {
            fields.insert("final_copper".into(), json!(copper));
        }
    }
    if let Some(rows) = fields.get_mut("reports").and_then(Value::as_array_mut) {
        rows.retain(|row| match row["command"].as_str() {
            Some("zone.fill") => row["refused"] != 0 && !empty(&row["refused"]),
            Some("board.autoroute") => !routed_said || row["cancelled"] == true || !empty(&row["left"]),
            _ => true,
        });
        if rows.is_empty() {
            fields.remove("reports");
        }
    }
    if fields.get("persisted") == Some(&json!(true)) {
        for name in ["blocked", "replayed"] {
            if fields.get(name) == Some(&json!(false)) {
                fields.remove(name);
            }
        }
        fields.remove("session_changes");
        let written = fields.get("saved").and_then(Value::as_object).filter(|saved| saved.keys().all(|key| matches!(key.as_str(), "history" | "revision" | "written"))).and_then(|saved| saved.get("written")).cloned();
        if let Some(written) = written {
            fields.insert("saved".into(), written);
        }
    }
    if let Some(line) = fields.get("delivery").and_then(delivered) {
        fields.insert("delivery".into(), line);
    }
    if let Some(verified) = fields.get_mut("verify").and_then(Value::as_object_mut) {
        shorten_checks(verified);
    }
}

fn shorten_routes(fields: &mut Map<String, Value>) -> bool {
    let Some(route) = fields.get_mut("autoroute") else { return false };
    let runs: Vec<&mut Value> = match route {
        Value::Array(runs) => runs.iter_mut().collect(),
        one => vec![one],
    };
    let mut all = true;
    let last = runs.len().saturating_sub(1);
    for (at, run) in runs.into_iter().enumerate() {
        if !run["passes"].is_null() && run["last"].is_object() {
            *run = run["last"].take();
        }
        match finished(run) {
            Some(line) => *run = json!(line),
            None => {
                all = false;
                if let Some(short) = partial(run, at == last) {
                    *run = short;
                }
            }
        }
    }
    all
}

const SAID: [&str; 19] = ["board_copper", "board_opens", "failed", "failed_cursor", "failed_total", "length_mm", "net_opens", "next", "not_tried_count", "of", "routed", "run_id", "seconds", "stage", "status", "vias", "warnings", "retry", "connections"];

fn told(run: &Value) -> bool {
    run.as_object().is_some_and(|run| run.keys().all(|key| SAID.contains(&key.as_str())))
        && run["warnings"].as_array().into_iter().flatten().all(|row| row["code"] == "zones_filled_before_search")
}

fn line(run: &Value) -> String {
    format!("{} of {} routed, {} open on the board, {} vias, {} mm, {} s", run["routed"], run["of"], run["board_opens"], run["vias"], run["length_mm"], run["seconds"])
}

fn partial(run: &Value, last: bool) -> Option<Value> {
    let failed = run["failed"].as_array().filter(|rows| !rows.is_empty())?;
    if !told(run) {
        return None;
    }
    if !last {
        return Some(json!(line(run)));
    }
    let mut short = json!({"run": line(run), "failed": failed});
    for key in ["next", "not_tried_count", "retry"] {
        if !empty(&run[key]) {
            short[key] = run[key].clone();
        }
    }
    if !empty(&run["failed_cursor"]) {
        for key in ["failed_total", "failed_cursor", "run_id"] {
            short[key] = run[key].clone();
        }
    }
    Some(short)
}

fn empty(value: &Value) -> bool {
    value.is_null() || value == 0 || value.as_array().is_some_and(Vec::is_empty)
}

fn finished(run: &Value) -> Option<String> {
    let open = ["net_opens", "failed", "failed_total", "not_tried_count"].iter().any(|key| !empty(&run[*key]));
    (told(run) && !open && run["status"] == "complete").then(|| {
        if empty(&run["board_opens"]) {
            format!("{} of {} routed, 0 open, {} vias, {} mm, {} s", run["routed"], run["of"], run["vias"], run["length_mm"], run["seconds"])
        } else {
            line(run)
        }
    })
}

fn copper(copper: &Value) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for layer in copper["tracks"].as_array()? {
        let width = match (&layer["width_mm"], &layer["width_range_mm"]) {
            (Value::Number(width), _) => format!("{width}"),
            (_, Value::Array(range)) => format!("{} to {}", range.first()?, range.get(1)?),
            _ => return None,
        };
        parts.push(format!("{} {} mm, {width} mm wide", layer["layer"].as_str()?, layer["length_mm"]));
    }
    parts.push(format!("{} vias", copper["vias"]));
    Some(parts.join("; "))
}

fn delivered(delivery: &Value) -> Option<Value> {
    let export = &delivery["export"];
    if delivery["status"] != "delivered" || delivery["readiness"]["status"] != "ready" || delivery["reopen"]["status"] != "verified" {
        return None;
    }
    let files: Vec<&str> = export["files"].as_array()?.iter().filter_map(|file| file["path"].as_str()).collect();
    let checked: Vec<String> = delivery["readiness"]["preflight"].as_array()?.iter().filter_map(|row| Some(format!("{} {}", row["check"].as_str()?, row["detail"].as_str()?))).collect();
    let mut line = json!({"status": "delivered", "folder": export["folder"], "files": files, "checked": format!("{}; every file read back and verified", checked.join("; "))});
    if export["status"] != "published" {
        line["export"] = export["status"].clone();
    }
    let others: Vec<&Value> = export["warnings"].as_array().into_iter().flatten().filter(|row| row["check"] != "drc" && row["check"] != "erc").collect();
    if !others.is_empty() {
        line["warnings"] = json!(others);
    }
    Some(line)
}

const NONE_NEW: &str = " (none new)";

fn clean_check(block: &Value) -> Option<String> {
    let told = block.as_object()?.keys().all(|key| matches!(key.as_str(), "coverage" | "errors" | "warnings" | "scope" | "since_previous"));
    let live = block["coverage"].is_null() || block["coverage"]["input"] == "live";
    let count = |name: &str| block[name].as_str().map(str::to_owned).or_else(|| block[name].as_u64().map(|count| count.to_string()));
    let errors = count("errors")?;
    let old = errors.strip_suffix(NONE_NEW);
    (told && live && (old.is_some() || errors == "0" || errors.starts_with("0 "))).then(|| Some(format!("{} errors{}, {} warnings", old.unwrap_or(&errors), old.map_or("", |_| NONE_NEW), count("warnings")?)))?
}

fn shorten_checks(verified: &mut Map<String, Value>) {
    for name in ["drc", "erc"] {
        let Some(block) = verified.get_mut(name).and_then(Value::as_object_mut) else { continue };
        let grew = block.contains_key("worse") || block.contains_key("not_countable");
        for name in ["errors", "warnings"] {
            if let Some([before, after]) = block.get(name).and_then(Value::as_array).map(Vec::as_slice) {
                let line = if before == after && name == "errors" && !grew && *after != 0 { json!(format!("{after}{NONE_NEW}")) } else if before == after { after.clone() } else { json!(format!("{after} (was {before})")) };
                block.insert(name.into(), line);
            }
        }
        let clean = block.get("errors") == Some(&json!(0)) || block.get("errors").and_then(Value::as_str).is_some_and(|line| line.starts_with("0 "));
        if clean && !block.contains_key("worse") {
            block.remove("better");
        }
        block.remove("revision");
        if block.get("library_checks").and_then(Value::as_str).is_some_and(|line| line.starts_with("ran against")) {
            block.remove("library_checks");
        }
    }
    for name in ["drc", "erc"] {
        if let Some(line) = verified.get(name).and_then(clean_check) {
            verified.insert(name.into(), json!(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_that_left_something_open_says_so() {
        let whole = json!({"routed": 3, "of": 3, "status": "complete", "board_opens": 0, "failed": [], "vias": 1, "length_mm": 9.5, "seconds": 0.2});
        let mut open = whole.clone();
        open["board_opens"] = json!(1);
        let mut reply = json!({"autoroute": open, "delivery": {"status": "not_delivered", "why": "x"}});
        shorten(&mut reply);
        assert_eq!((&reply["autoroute"], &reply["delivery"]["why"]), (&json!("3 of 3 routed, 1 open on the board, 1 vias, 9.5 mm, 0.2 s"), &json!("x")));
        let mut reply = json!({"autoroute": whole});
        shorten(&mut reply);
        assert_eq!(reply["autoroute"], "3 of 3 routed, 0 open, 1 vias, 9.5 mm, 0.2 s");
    }
}
