use kelvin_engine::ax::mm;
use serde_json::{Value, json};

const MAX_BYTES: usize = 400;
const MAX_REASON: usize = 120;

pub(crate) fn reports(command: &str) -> bool {
    REPORTING.iter().any(|(name, _)| *name == command)
}

pub(crate) fn digest(command: &str, output: &Value) -> Option<(&'static str, Value)> {
    let (name, make) = REPORTING.iter().find(|(name, _)| *name == command)?;
    let mut value = make(output)?;
    cap(&mut value);
    Some((name, value))
}

const REPORTING: &[(&str, fn(&Value) -> Option<Value>)] = &[
    ("board.autoroute", autoroute),
    ("board.route", route),
    ("board.route_diff_pair", route),
    ("board.route_ribbon", route),
    ("board.stitch_vias", stitch),
    ("zone.fill", zone_fill),
    ("board.place_footprint", place),
    ("board.exchange_footprints", exchange),
    ("net.rename", rename),
];

fn left_of(output: &Value) -> Option<Value> {
    let left = output["left"].as_array()?;
    let entries: Vec<Value> = left.iter().filter(|entry| entry.is_object()).cloned().collect();
    (!entries.is_empty()).then(|| Value::Array(entries))
}

fn with_left(mut out: serde_json::Map<String, Value>, output: &Value) -> Value {
    if let Some(left) = left_of(output) {
        out.insert("left".to_owned(), left);
    }
    Value::Object(out)
}

fn reason_short(text: &str) -> String {
    let end = text.find(". ").map_or(text.len(), |at| at + 1);
    cut(&text[..end], MAX_REASON)
}

fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

fn at_mm(entry: &Value) -> Option<Value> {
    let at = entry["at"].as_array()?;
    Some(json!([mm(at.first()?.as_i64()?), mm(at.get(1)?.as_i64()?)]))
}

const FINISH: &str = "kelvin.converge({budget_s: 300})";

fn autoroute(output: &Value) -> Option<Value> {
    let failed = output["failed"].as_array()?;
    let mut left: Vec<Value> = Vec::new();
    let mut more = 0usize;
    for entry in failed {
        let shown = (|| {
            let mut row = json!({
                "net": entry["net"].as_str()?,
                "at": at_mm(entry)?,
                "reason": reason_short(entry["reason"].as_str()?),
            });
            for key in ["blocker", "fix"] {
                if let Some(text) = entry[key].as_str() {
                    row[key] = json!(text);
                }
            }
            Some(row)
        })();
        match shown {
            Some(entry) if left.len() < 5 => left.push(entry),
            _ => more += 1,
        }
    }
    let mut out = json!({
        "routed": output["routed"].as_u64()?,
        "of": output["connections"].as_u64()?,
        "vias": output["vias"].as_u64()?,
        "left": left,
        "cancelled": output["cancelled"].as_bool().unwrap_or(false),
    });
    if more > 0 {
        out["left_more"] = json!(more);
    }
    if !failed.is_empty() && output["stopped"].is_null() {
        out["finish"] = json!(FINISH);
    }
    if let Some(stopped) = output["stopped"].as_str() {
        out["stopped"] = json!(stopped);
        let untried: std::collections::BTreeSet<&str> = output["not_tried"].as_array().into_iter().flatten().filter_map(|entry| entry["net"].as_str()).collect();
        out["not_tried"] = json!(output["not_tried_count"].as_u64().unwrap_or(0));
        out["not_tried_nets"] = json!(untried);
    }
    Some(out)
}

fn route(output: &Value) -> Option<Value> {
    let mut out = json!({ "length_mm": output["length_mm"].as_f64()? });
    if let Some(vias) = output["vias"].as_u64() {
        out["vias"] = json!(vias);
    }
    Some(out)
}

fn stitch(output: &Value) -> Option<Value> {
    let mut out = json!({ "placed": output["placed"].as_u64()? });
    if let Some(removed_for) = output["removed_for"].as_object() {
        let rows: Vec<Value> = removed_for
            .iter()
            .filter_map(|(rule, count)| Some(json!({ "rule": rule, "n": count.as_u64()? })))
            .take(3)
            .collect();
        if !rows.is_empty() {
            out["removed_for"] = json!(rows);
        }
    }
    if let Some(left) = left_of(output) {
        out["left"] = left;
    }
    Some(out)
}

fn zone_fill(output: &Value) -> Option<Value> {
    let zones = output["zones"].as_u64()?;
    let (refused, names) = match &output["refused"] {
        Value::Array(names) => (
            names.len(),
            names.iter().filter_map(Value::as_str).take(3).map(str::to_owned).collect::<Vec<_>>(),
        ),
        Value::Number(count) => (count.as_u64()? as usize, Vec::new()),
        _ => return None,
    };
    let mut out = json!({ "zones": zones, "refused": refused });
    if output["refill_converged"] == false {
        out["refill_converged"] = json!(false);
    }
    if !names.is_empty() {
        out["refused_names"] = json!(names);
    }
    Some(out)
}

fn place(output: &Value) -> Option<Value> {
    let at = output["at_mm"].as_array()?;
    if at.len() != 2 || !at.iter().all(Value::is_number) {
        return None;
    }
    let mut out = json!({
        "ref": output["placed"].as_str()?,
        "at": at,
        "side": output["side"].as_str()?,
    });
    if left_of(output).is_some() {
        if let Some(why) = output["left"][0]["why"].as_str() {
            out["note"] = json!(cut(why, 160));
        }
        return Some(with_left(out.as_object().expect("a digest is an object").clone(), output));
    }
    Some(out)
}

fn rename(output: &Value) -> Option<Value> {
    let changed = output["changed"].as_array()?;
    let total = changed.len() + output["more"].as_u64().unwrap_or(0) as usize;
    let mut out = json!({ "changed": total });
    if let Some(joined) = output.get("joined") {
        out["joined"] = joined.clone();
    }
    let out = with_left(out.as_object().expect("a digest is an object").clone(), output);
    (out.as_object().is_some_and(|out| out.len() > 1)).then_some(out)
}

fn exchange(output: &Value) -> Option<Value> {
    let rows = output["report"].as_array()?;
    let count = |severity: &str| rows.iter().filter(|row| row["severity"] == severity).count();
    let mut out = json!({ "changed": count("action"), "kept": count("info") });
    if let Some(left) = left_of(output) {
        let missing: Vec<Value> = left
            .as_array()
            .expect("a left list")
            .iter()
            .filter_map(|entry| entry["what"].as_str().map(|what| json!(what)))
            .take(5)
            .collect();
        if !missing.is_empty() {
            out["missing"] = json!(missing);
        }
        out["left"] = left;
    }
    if let Some(warning) = output["warning"].as_str() {
        out["warning"] = json!(warning);
    }
    Some(out)
}

fn cap(value: &mut Value) {
    while value.to_string().len() > MAX_BYTES {
        let popped = value
            .get_mut("left")
            .and_then(Value::as_array_mut)
            .is_some_and(|left| left.len() > 1 && {
                left.pop();
                true
            });
        if popped {
            match value.get_mut("left_more") {
                Some(more) => *more = json!(more.as_u64().unwrap_or(0) + 1),
                None => value["left_more"] = json!(1),
            }
            continue;
        }
        if value.as_object_mut().is_some_and(|fields| fields.remove("note").is_some()) {
            continue;
        }
        if !shrink(value) {
            break;
        }
    }
}

fn shrink(value: &mut Value) -> bool {
    match value {
        Value::String(text) if text.len() > 24 => {
            let mut end = text.len() / 2;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            true
        }
        Value::Array(items) => items.iter_mut().rev().any(shrink),
        Value::Object(fields) => fields.values_mut().any(shrink),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_that_does_not_find_its_fields_is_dropped_and_not_invented() {
        let older: Vec<(&str, Value)> = vec![
            ("board.autoroute", json!({ "routed": 3, "connections": 5, "vias": 1 })),
            ("board.route", json!({ "description": "routed" })),
            ("board.route_diff_pair", json!({ "vias": 2 })),
            ("board.stitch_vias", json!({ "removed_for": { "clearance": 2 } })),
            ("zone.fill", json!({ "warnings": ["Zone abc was not filled"] })),
            ("board.place_footprint", json!({ "placed": "R1" })),
            ("board.exchange_footprints", json!({ "changed": 2 })),
        ];
        for (command, output) in older {
            assert!(digest(command, &output).is_none(), "{command} invented {output}");
        }
        for (command, _) in REPORTING {
            assert!(digest(command, &json!({})).is_none(), "{command} invented from an empty output");
            assert!(digest(command, &json!({ "left": [] })).is_none(), "{command} invented from an empty left");
        }
        let failed: Vec<Value> = (0..7)
            .map(|n| json!({ "net": format!("N{n}"), "at": [1_500_000, 2_500_000], "reason": format!("blocked by pad P{n}. try the other layer. then stop") }))
            .collect();
        let output = json!({ "routed": 4, "connections": 11, "vias": 2, "failed": failed, "cancelled": false });
        let (_, shown) = digest("board.autoroute", &output).unwrap();
        assert_eq!((shown["routed"].as_u64(), shown["of"].as_u64(), shown["left_more"].as_u64()), (Some(4), Some(11), Some(3)), "{shown}");
        assert_eq!(shown["left"][0], json!({ "net": "N0", "at": [1.5, 2.5], "reason": "blocked by pad P0." }), "{shown}");
        assert!(shown.to_string().len() <= MAX_BYTES, "{shown}");
        let names = ["A_Library_With_A_Long_Name:A_Footprint_With_A_Long_Name_Too"; 5].join(", ");
        let output = json!({ "report": [{ "severity": "action", "message": "OK" }], "warning": format!("Unsaved library edits were not used (9 edited). Edited: {names}") });
        let (_, shown) = digest("board.exchange_footprints", &output).unwrap();
        assert!(shown.to_string().len() <= MAX_BYTES && shown["warning"].as_str().is_some_and(|text| text.contains("not used (9 edited)")), "a long warning is cut, not dropped: {shown}");
        let placed = json!({ "placed": "R9", "at_mm": [16.0, 15.0], "side": "front", "left": [{ "what": "free spot beside U1.1", "why": "nearest free spot is 4.2 mm away; blocked by C1", "at": [16.0, 15.0], "fix": "pass at: [16, 15] to place it there directly" }] });
        let (_, shown) = digest("board.place_footprint", &placed).unwrap();
        assert_eq!((shown["ref"].as_str(), shown["note"].as_str().map(|note| note.contains("4.2 mm"))), (Some("R9"), Some(true)), "{shown}");
    }
}
