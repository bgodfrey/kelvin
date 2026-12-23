use serde_json::{Value, json};

use super::{Keys, delta};

fn comparable(report: &Value) -> bool {
    report["revision"].is_u64()
        && report["project"].is_string()
        && report["not_checked"].is_null()
        && report["unread"].is_null()
        && report["next_from"].is_null()
        && report["rules"].as_array().is_some_and(|rows| rows.iter().all(|row| {
            row["capped"] != true && row["violations"].as_array().is_some_and(|spots| row["count"].as_u64() == Some(spots.len() as u64))
        }))
}

pub(super) fn describe(keys: &mut Keys, erc: bool, report: Value, verdict: &mut Value, shorten: bool) {
    let slot = &mut keys.last_check[usize::from(erc)];
    let previous = slot.take();
    let kept = comparable(&report) && report.to_string().len() <= 256 * 1024;
    let prior = previous.filter(|prior| kept && ["project", "scope", "coverage", "library_checks"].iter().all(|key| prior[*key] == report[*key]));
    for name in ["scope", "coverage", "revision", "library_checks"] {
        if let Some(value) = report.get(name).filter(|_| prior.is_none() || matches!(name, "scope" | "revision")) {
            verdict[name] = value.clone();
        }
    }
    if !kept {
        return;
    }
    *slot = Some(report);
    let Some(previous) = prior else { return };
    let current = slot.as_ref().expect("the current report was stored");
    let changes = delta(&previous, current);
    let count = |group: &str, field: &str| changes[group].as_array().into_iter().flatten().filter_map(|row| row[field].as_u64()).sum::<u64>();
    let (added, resolved) = (count("worse", "more"), count("better", "fewer"));
    if added != 0 || resolved != 0 {
        verdict["since_previous"] = json!({ "revision": previous["revision"], "new": added, "resolved": resolved });
    }
    if !shorten {
        return;
    }
    let mut hidden = false;
    for row in verdict.get_mut("worse").and_then(Value::as_array_mut).into_iter().flatten() {
        if row["severity"] != "warning" || row["rule"] == "net_conflict" || !row["spots"].as_array().is_some_and(|spots| !spots.is_empty()) {
            continue;
        }
        let same_rule = |group: &&Value| group["rule"] == row["rule"] && group["severity"] == row["severity"];
        let mut now = current["rules"].as_array().unwrap().iter().filter(same_rule).peekable();
        let prior = previous["rules"].as_array().unwrap().iter().filter(same_rule);
        if now.peek().is_some() && now.eq(prior) {
            row.as_object_mut().expect("a warning row").remove("spots");
            hidden = true;
        }
    }
    if hidden {
        let full = current.to_string();
        let id = keys.store_kept(full);
        verdict["unchanged_warnings"] = json!({ "job": id, "from": 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_warnings_shrink_but_a_replacement_error_is_still_new() {
        let mut keys = Keys::default();
        let report = |id: &str| json!({"revision":3,"project":"a","scope":"all","coverage":{"input":"live"},"rules":[
            {"rule":"width","severity":"error","count":1,"violations":[{"items":id,"uuids":[id],"n":1}]},
            {"rule":"silk","severity":"warning","count":1,"violations":[{"items":"U1","n":2}]}
        ]});
        let mut verdict = delta(&json!({}), &report("R1"));
        describe(&mut keys, false, report("R1"), &mut verdict, true);
        describe(&mut keys, false, report("R1"), &mut verdict, true);
        assert_eq!(verdict["worse"][0]["spots"][0]["items"], "R1");
        assert_eq!(verdict["unchanged_warnings"]["job"], "r1");
        assert!(verdict["worse"][1].get("spots").is_none());
        let mut verdict = delta(&json!({}), &report("R2"));
        describe(&mut keys, false, report("R2"), &mut verdict, true);
        assert_eq!(verdict["since_previous"], json!({"revision":3,"new":1,"resolved":1}));
        assert_eq!(verdict["worse"][0]["spots"][0]["items"], "R2");
        assert!(verdict["worse"][1].get("spots").is_none());
        let mut moved = report("R2");
        moved["rules"][1]["violations"][0]["items"] = json!("U2");
        let mut verdict = delta(&json!({}), &moved);
        describe(&mut keys, false, moved, &mut verdict, true);
        assert_eq!(verdict["worse"][1]["spots"][0]["items"], "U2");
        keys.leave_project();
        let mut next = delta(&json!({}), &report("R2"));
        describe(&mut keys, false, report("R2"), &mut next, true);
        assert_eq!(next["worse"][1]["spots"][0]["items"], "U1");
    }
}
