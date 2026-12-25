use super::{Action, Undo};
use kelvin_engine::ax::Hint;
use serde_json::{Map, Value, json};

pub(super) fn look<S>(state: &mut S, inner: super::Inner<S>, look: &Value, schematic: bool, reply: &mut Value, pictures: &mut Vec<String>) {
    let mut request = match look {
        Value::String(focus) => json!({"size": 640, "focus": focus}),
        Value::Bool(true) => json!({"size": 640}),
        Value::Number(size) => json!({"size": size}),
        _ => return,
    };
    if schematic && !look.as_str().is_some_and(|name| name.starts_with("pcb:")) {
        request["view"] = json!("schematic");
    }
    match inner(state, "render", super::with_json(request)) {
        Ok(view) if !view.png_base64.is_empty() => {
            pictures.extend(view.png_base64);
            reply["look"] = serde_json::from_str(&view.text).unwrap_or(Value::String(view.text));
        }
        Ok(view) => reply["look_failed"] = Value::String(view.text),
        Err(message) => reply["look_failed"] = Value::String(message),
    }
}

pub(super) fn laid_out(reply: &Value) -> bool {
    reply["result"]["board"]["placed"] == "auto" && reply["applied"] == true
}

fn part_ref(items: &str) -> Option<String> {
    items.split(", ").find_map(|token| {
        let head = token.trim().split(['.', ':']).next().unwrap_or_default();
        let reference = head.starts_with(|c: char| c.is_ascii_alphabetic()) && head.chars().all(|c| c.is_ascii_alphanumeric()) && head.chars().any(|c| c.is_ascii_digit());
        reference.then(|| head.to_string())
    })
}

fn autoroute_spot(reply: &Value) -> Option<(f64, f64)> {
    let pair = |at: &Value| at.as_array().and_then(|at| Some((at.first()?.as_f64()?, at.get(1)?.as_f64()?)));
    let row = reply["reports"].as_array().into_iter().flatten().filter(|report| report["command"] == "board.autoroute").find_map(|report| pair(&report["left"][0]["at"]));
    row.or_else(|| {
        let digests = reply["autoroute"].as_array().map_or_else(|| vec![&reply["autoroute"]], |runs| runs.iter().collect());
        digests.into_iter().chain([&reply["result"], &reply["result"]["output"][0]]).filter(|run| run["routed"].is_u64()).find_map(|run| pair(&run["failed"][0]["at_mm"]))
    })
}

const PLAIN_WARNING: u8 = 2;

pub(super) fn rank(row: &Value) -> u8 {
    if row["severity"] == "error" {
        0
    } else if row["rule"] == "net_conflict" {
        1
    } else {
        PLAIN_WARNING
    }
}

fn worse_rows<'a>(verified: &'a Map<String, Value>, name: &str) -> impl Iterator<Item = &'a Value> {
    verified.get(name).and_then(|block| block["worse"].as_array()).into_iter().flatten()
}

pub(super) fn unstarted_board(report: &Value) -> Option<Value> {
    let rules = report["rules"].as_array()?;
    let count = |name: &str| rules.iter().filter(|row| row["rule"] == name).filter_map(|row| row["count"].as_u64()).sum::<u64>();
    let missing = count("missing_footprint");
    let only = rules.iter().all(|row| row["rule"] == "missing_footprint" || row["rule"] == "invalid_outline");
    (only && missing > 0 && count("invalid_outline") > 0).then(|| json!(format!("the board has no outline yet, {missing} symbols are not on it")))
}

pub(super) fn compact(verified: &mut Map<String, Value>) {
    for field in ["revision", "library_checks", "rules_changed"] {
        if let Some(shared) = verified.get("drc").and_then(|drc| drc.get(field))
            && verified.get("erc").and_then(|erc| erc.get(field)) == Some(shared)
        {
            let shared = shared.clone();
            for name in ["drc", "erc"] {
                verified.get_mut(name).and_then(Value::as_object_mut).expect("the check has this field").remove(field);
            }
            verified.insert(field.into(), shared);
        }
    }
    for row in verified.get_mut("drc").and_then(|block| block.get_mut("worse")).and_then(Value::as_array_mut).into_iter().flatten() {
        if row["rule"] == "missing_footprint" && row["more"].as_u64() > Some(NAMED_MISSING) {
            row.as_object_mut().map(|row| row.remove("spots"));
            row["means"] = json!("symbols that are not on the board yet");
        }
    }
    if !["drc", "erc"].iter().any(|name| worse_rows(verified, name).any(|row| rank(row) < PLAIN_WARNING)) {
        return;
    }
    for block in verified.values_mut() {
        for row in block.get_mut("worse").and_then(Value::as_array_mut).into_iter().flatten() {
            if rank(row) == PLAIN_WARNING
                && let Some(spots) = row.get_mut("spots").and_then(Value::as_array_mut)
            {
                spots.truncate(1);
            }
        }
    }
}

const AREA_BLIND: [&str; 18] = [
    "unconnected_items", "isolated_copper", "creepage", "missing_footprint", "duplicate_footprints", "extra_footprint",
    "net_conflict", "footprint_symbol_mismatch", "footprint_filters_mismatch", "footprint_symbol_field_mismatch",
    "lib_footprint_issues", "lib_footprint_mismatch", "length_out_of_range", "skew_out_of_range", "too_many_vias",
    "diff_pair_gap_out_of_range", "diff_pair_uncoupled_length_too_long", "copper_sliver",
];
const PARITY_RULES: [&str; 7] = [
    "missing_footprint", "duplicate_footprints", "extra_footprint", "net_conflict", "footprint_symbol_mismatch",
    "footprint_filters_mismatch", "footprint_symbol_field_mismatch",
];

pub(super) fn without_parity(verdict: &Value) -> Value {
    let parity = |rule: Option<&str>| rule.is_some_and(|rule| PARITY_RULES.contains(&rule));
    let mut judged = verdict.clone();
    if let Some(rows) = judged["worse"].as_array_mut() {
        rows.retain(|row| !parity(row["rule"].as_str()));
    }
    if let Some(rules) = judged["not_countable"].as_array_mut() {
        rules.retain(|rule| !parity(rule.as_str()));
    }
    judged
}
const REPAIR_HINTS: usize = 3;
const NAMED_MISSING: u64 = 3;
const BUILT_ITEMS: u64 = 10;

fn new_rows(verified: &Map<String, Value>) -> Vec<(bool, &Value)> {
    let mut rows: Vec<(bool, &Value)> = [(false, "drc"), (true, "erc")].into_iter().flat_map(|(erc, name)| worse_rows(verified, name).map(move |row| (erc, row))).collect();
    rows.sort_by_key(|(_, row)| rank(row));
    rows
}

fn spots(row: &Value) -> &[Value] {
    row["spots"].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn items(spot: &Value) -> impl Iterator<Item = &str> {
    spot["items"].as_str().unwrap_or_default().split(", ").map(str::trim)
}

fn pad(row: &Value, why: &'static str) -> Vec<Hint> {
    let found = spots(row).iter().filter_map(|spot| items(spot).find(|item| item.contains('.') && part_ref(item).is_some()));
    found.take(2).map(|pad| Hint::new("summary", why).arg("of", pad)).collect()
}

fn pins(row: &Value, why: &'static str) -> Vec<Hint> {
    let mut parts: Vec<String> = spots(row).first().into_iter().flat_map(items).filter_map(part_ref).collect();
    parts.dedup();
    parts.into_iter().take(2).map(|part| Hint::new("find", why).arg("kind", "pin").arg("ref", part)).collect()
}

fn tidy_labels(row: &Value) -> Vec<Hint> {
    let mut refs: Vec<&str> = spots(row)
        .iter()
        .flat_map(items)
        .filter_map(|item| item.strip_suffix(" reference"))
        .filter(|name| part_ref(name).as_deref() == Some(*name))
        .collect();
    refs.sort_unstable();
    refs.dedup();
    if refs.is_empty() {
        return Vec::new();
    }
    let calls = json!([{ "command": "board.tidy_silkscreen", "args": { "refs": refs } }]);
    vec![Hint::new("edit", "preview only: where tidy would move these reference labels, and which it has to leave").arg("calls", calls).arg("preview", true)]
}

fn route_runs(reply: &Value) -> impl Iterator<Item = &Value> {
    let digests = reply["autoroute"].as_array().map_or_else(|| vec![&reply["autoroute"]], |runs| runs.iter().collect());
    let reports = reply["reports"].as_array().into_iter().flatten().filter(|report| report["command"] == "board.autoroute");
    digests.into_iter().chain([&reply["result"], &reply["result"]["output"][0], &reply["result"]["finish"]["route"]]).chain(reports)
}

fn opens(reply: &Value) -> Hint {
    let routed = route_runs(reply).any(|run| run["routed"].is_u64());
    Hint::new("opens", if routed {
        "after the route that ran: each connection still open, with net and ends; keep the routed tracks"
    } else {
        "each open connection with its net and ends"
    })
}

fn built(reply: &Value) -> bool {
    let report = &reply["result"];
    report["parts"].is_u64() && report["placed"].is_u64()
        || route_runs(reply).any(|run| run["routed"].as_u64().is_some_and(|routed| routed > 0))
        || reply["changes"]["added"].as_object().into_iter().flatten().filter_map(|(_, count)| count.as_u64()).sum::<u64>() >= BUILT_ITEMS
}

fn repairs(reply: &Value, erc: bool, row: &Value) -> Vec<Hint> {
    match (erc, row["rule"].as_str().unwrap_or_default()) {
        (false, "unconnected_items") => vec![opens(reply)],
        (false, "starved_thermal") => {
            let pour_tried = reply["logs"].as_array().into_iter().flatten().any(|line| line.as_str().is_some_and(|line| line.contains("starved_thermal remain")));
            pad(row, if pour_tried {
                "the pour already tried other gaps and spokes (see logs); read this pad's net and layers before a copper or connection change"
            } else {
                "read the starved pad's net and layers; it needs spoke copper, or another thermal gap or spoke width on its zone"
            })
        }
        (false, "net_conflict") => pad(row, "read the pad's board net; compare it with the schematic and correct the side that is wrong"),
        (false, "silk_overlap" | "silk_over_copper" | "silk_edge_clearance") if reply["result"]["finish"]["silk"].is_null() => tidy_labels(row),
        (true, "pin_not_connected") => pins(row, "pin numbers, names, nets and types; wire a pin that needs a net, mark no-connect only if it is meant to be open"),
        (true, "pin_to_pin") => pins(row, "compare pin numbers, names and types with the datasheet before a wire or symbol change"),
        (true, "power_pin_not_driven" | "pin_not_driven") => pins(row, "see the undriven pin's net; a power flag is right only if that net is really supplied"),
        _ => Vec::new(),
    }
}

fn add(hints: &mut Vec<Hint>, more: impl IntoIterator<Item = Hint>) {
    for hint in more {
        if !hints.iter().any(|known| known.tool == hint.tool && known.args == hint.args) {
            hints.push(hint);
        }
    }
}

pub(super) fn next_hints(reply: &Value, verified: &Map<String, Value>, applied: bool, save_ok: bool, action: &Option<Action>) -> Vec<Hint> {
    if save_ok {
        return Vec::new();
    }
    let left = reply["left_undone"].as_u64().unwrap_or(0) > 0;
    let rows = new_rows(verified);
    let first = rows.iter().find_map(|&(erc, row)| spots(row).iter().find(|spot| spot["n"].is_u64()).map(|spot| (erc, row, spot)));
    if let Some((erc, row, spot)) = first {
        let unsure = verified.values().any(|block| ["not_checked", "skipped", "failed_after_the_change"].iter().any(|key| !block[*key].is_null()));
        let mut hints = Vec::new();
        if let Some(n) = spot["n"].as_u64() {
            let mut render = Hint::new("render", "look at the first new violation").arg("violation", n);
            if erc {
                render = render.arg("view", "schematic");
            }
            hints.push(render);
        }
        let own = !unsure && !repairs(reply, erc, row).is_empty();
        if !erc && !own && !AREA_BLIND.iter().any(|rule| row["rule"] == *rule) {
            if let Some(reference) = part_ref(spot["items"].as_str().unwrap_or_default()) {
                hints.push(Hint::new("check", "check around the part").arg("parts", json!([reference])));
            } else if let Some((x, y)) = spot["x"].as_f64().zip(spot["y"].as_f64()) {
                hints.push(Hint::new("check", "check around this spot").arg("box", json!([x - 2.0, y - 2.0, x + 2.0, y + 2.0])));
            }
        }
        if !unsure {
            let blocking = rank(rows[0].1) < PLAIN_WARNING;
            let mut repair = Vec::new();
            for &(erc, row) in rows.iter().filter(|(_, row)| !blocking || rank(row) < PLAIN_WARNING) {
                add(&mut repair, repairs(reply, erc, row));
            }
            if applied && left && autoroute_spot(reply).is_some() {
                add(&mut repair, [opens(reply)]);
            }
            repair.truncate(REPAIR_HINTS);
            add(&mut repair, hints);
            hints = repair;
        }
        if applied && !left && super::long::stopped_run(reply).is_none() {
            match action {
                Some(Action::Undo(Undo::Last | Undo::All | Undo::To(_))) => hints.push(Hint::new("undo", "put the change back").arg("redo", true)),
                Some(Action::Undo(Undo::Redo)) => {}
                _ if built(reply) => {}
                _ => hints.push(Hint::new("undo", "take the change back")),
            }
        }
        return hints;
    }
    if left && let Some((x, y)) = autoroute_spot(reply) {
        let mut hints = Vec::new();
        if applied {
            hints.push(opens(reply));
        }
        hints.push(Hint::new("render", "see where the autoroute stopped").arg("box", json!([x - 5.0, y - 5.0, x + 5.0, y + 5.0])).arg("annotate", json!(["ratsnest"])));
        return hints;
    }
    Vec::new()
}
