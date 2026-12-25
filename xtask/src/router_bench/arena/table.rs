use std::collections::BTreeMap;

use serde_json::Value;

const HEAD: &str = "| Board | Layers | To join | Done | Open | New errors | New warnings | Vias, same nets | Length, same nets | Wall s | CPU s | Peak MB | Notes |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n";

pub(super) fn name(record: &Value) -> String {
    let identity = &record["identity"];
    let text = |key: &str| identity[key].as_str().unwrap_or("?");
    match text("variant") {
        "all" => text("board").to_string(),
        variant => format!("{} ({variant})", text("board")),
    }
}

fn sum(counts: &Value) -> u64 {
    counts.as_object().into_iter().flatten().filter_map(|(_, count)| count.as_u64()).sum()
}

fn kinds(counts: &Value) -> String {
    let mut list: Vec<(u64, &str)> = counts.as_object().into_iter().flatten().filter_map(|(kind, count)| Some((count.as_u64()?, kind.as_str()))).collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    list.iter().map(|(count, kind)| format!("{count} {}", kind.replace('_', " "))).collect::<Vec<_>>().join(", ")
}

fn ratio(record: &Value, ours: &str, theirs: &str) -> Option<f64> {
    let matched = &record["matched"];
    let whole = matched[theirs].as_f64().filter(|whole| *whole > 0.0)?;
    Some(matched[ours].as_f64()? / whole)
}

fn times(value: Option<f64>) -> String {
    value.map_or("-".to_string(), |value| format!("{value:.2}×"))
}

fn notes(record: &Value) -> String {
    let mut notes = Vec::new();
    for key in ["judge_error", "router_error"] {
        if let Some(message) = record[key].as_str() {
            notes.push(format!("{}: {}", key.replace('_', " "), message.replace('|', "/")));
        }
    }
    if record["cost"]["hit_limit"] == true {
        notes.push("stopped by the time limit".to_string());
    }
    if record["input"]["open_is_a_floor"] == true || record["open_is_a_floor"] == true {
        notes.push("KiCad stopped counting opens".to_string());
    }
    for (key, words) in [("joins_broken", "joined pad groups broken"), ("locked_copper_lost", "locked tracks changed")] {
        if let Some(count) = record[key].as_u64().filter(|count| *count > 0) {
            notes.push(format!("{count} {words}"));
        }
    }
    if let Some(cut) = record["count_cut_short"].as_array().filter(|cut| !cut.is_empty()) {
        notes.push(format!("KiCad stopped counting {}", cut.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")));
    }
    if let Some(open) = record["original"]["open"].as_u64().filter(|open| *open > 0) {
        notes.push(format!("the original leaves {open} open"));
    }
    if let Some(lost) = record["shapes_lost"].as_object().filter(|lost| !lost.is_empty()) {
        let nets: Vec<String> = lost.iter().map(|(net, mm)| format!("{net} {:.0} to {:.0} mm", mm[0].as_f64().unwrap_or(0.0), mm[1].as_f64().unwrap_or(0.0))).collect();
        notes.push(format!("shapes drawn as tracks, such as coils, are gone: {}", nets.join(", ")));
    }
    if let Some(at) = record["last_gain_s"].as_f64() {
        notes.push(format!("fewest open after {at:.0} s"));
    }
    if let Some(unread) = record["rules_unread"].as_array().filter(|unread| !unread.is_empty()) {
        notes.push(format!("{} design rules the router could not read", unread.len()));
    }
    if record["repeats"]["same_copper"] == false {
        notes.push("copper differs between repeats".to_string());
    }
    notes.join("; ")
}

pub(super) fn line(record: &Value) -> String {
    let done = record["completion"].as_f64().map_or("no score".to_string(), |done| format!("{:.1} % done, {} open, {} new errors, {:.0} s", done * 100.0, record["result"]["open"], sum(&record["new_errors"]), record["cost"]["wall_s"].as_f64().unwrap_or(0.0)));
    [done, notes(record)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("; ")
}

pub(super) fn finished(record: &Value) -> bool {
    record["finished"] == true && sum(&record["new_errors"]) == 0 && record["joins_broken"] == 0 && record["locked_copper_lost"] == 0
}

fn causes(records: &[Value]) -> String {
    let mut all: BTreeMap<&str, u64> = BTreeMap::new();
    for (cause, count) in records.iter().filter_map(|record| record["causes"].as_object()).flatten() {
        *all.entry(cause).or_default() += count.as_u64().unwrap_or(0);
    }
    let mut out = String::from("\n| Why the router left a connection open | Connections |\n| --- | --- |\n");
    let mut rows: Vec<_> = all.into_iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.1));
    for (cause, count) in rows {
        out.push_str(&format!("| {cause} | {count} |\n"));
    }
    out
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0_u32), |(sum, count), value| (sum + value, count + 1));
    sum / f64::from(count.max(1))
}

fn mean_done(records: &[&Value]) -> f64 {
    100.0 * mean(records.iter().map(|record| record["completion"].as_f64().unwrap_or(0.0)))
}

fn quality(records: &[Value]) -> String {
    let mut out = String::from(
        "\nQuality, original → result. Corners, jogs, plane and layer changes count only the nets that both closed.\n\n| Board | Nets compared | Corners | Jogs | Acute joints | Length without a plane beside it | Longest gap mm | Layer changes without a return via | Pairs closed | Pairs side by side | Narrower than the original mm | Vias the original does not use |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for record in records.iter().filter(|record| !record["quality"].is_null()) {
        let quality = &record["quality"];
        let both = |part: &str, of: &dyn Fn(&Value) -> Option<String>| {
            let sides = ["original", "result"].map(|side| of(&quality[side][part]).unwrap_or("-".to_string()));
            sides.join(" → ")
        };
        let count = |key: &'static str| move |value: &Value| value[key].as_u64().map(|count| count.to_string());
        let percent = |share: f64| format!("{:.0} %", share * 100.0);
        let bare = |value: &Value| Some(percent(value["without_plane_mm"].as_f64()? / value["length_mm"].as_f64().filter(|length| *length > 0.0)?));
        let gap = |value: &Value| Some(format!("{:.1}", value["longest_gap_mm"].as_f64()?));
        let pairs = &quality["pairs"];
        let wanted = pairs["wanted"].as_u64().unwrap_or(0) > 0;
        let coupled = ["coupled_share_original", "coupled_share"].map(|key| pairs[key].as_f64().map_or("-".to_string(), percent)).join(" → ");
        let liberties = &quality["liberties"];
        let odd_vias = ["vias_drilled_smaller_than_any_original", "blind_or_buried_vias_where_original_has_none"].iter().filter_map(|key| liberties[*key].as_u64()).sum::<u64>();
        let cells = [
            name(record),
            record["matched"]["nets"].to_string(),
            both("looks", &count("corners")),
            both("looks", &count("jogs")),
            both("looks", &count("acute_joints")),
            both("return_path", &bare),
            both("return_path", &gap),
            both("return_path", &count("layer_changes_without_return")),
            if wanted { format!("{} of {}", pairs["closed"], pairs["wanted"]) } else { "-".to_string() },
            if wanted { coupled } else { "-".to_string() },
            liberties["narrower_than_original_mm"].as_f64().map_or("-".to_string(), |narrow| format!("{:.0}", narrow.abs())),
            odd_vias.to_string(),
        ];
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    out
}

pub(super) fn table(records: &[Value]) -> String {
    let mut out = String::from(HEAD);
    for record in records {
        let whole = |value: &Value| value.as_f64().map_or("-".to_string(), |value| format!("{value:.0}"));
        let errors = sum(&record["new_errors"]);
        let cells = [
            name(record),
            whole(&record["input"]["layers"]),
            whole(&record["input"]["open"]),
            record["completion"].as_f64().map_or("-".to_string(), |done| format!("{:.1} %", (done * 1000.0).floor() / 10.0)),
            whole(&record["result"]["open"]),
            if errors == 0 { "0".to_string() } else { format!("{errors}: {}", kinds(&record["new_errors"])) },
            kinds(&record["new_warnings"]),
            times(ratio(record, "vias", "original_vias")),
            times(ratio(record, "mm", "original_mm")),
            whole(&record["cost"]["wall_s"]),
            whole(&record["cost"]["cpu_s"]),
            whole(&record["cost"]["peak_mb"]),
            notes(record),
        ];
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    let all: Vec<&Value> = records.iter().collect();
    let total = |of: &dyn Fn(&Value) -> u64| records.iter().map(of).sum::<u64>();
    out.push_str(&format!(
        "\n{} of {} boards finished (nothing open, no new error), {} with nothing open. Mean done {:.1} %. Open {}. New errors {}. No result on {}.\n",
        records.iter().filter(|record| finished(record)).count(),
        records.len(),
        records.iter().filter(|record| record["finished"] == true).count(),
        mean_done(&all),
        total(&|record| record["result"]["open"].as_u64().unwrap_or(0)),
        total(&|record| sum(&record["new_errors"])),
        total(&|record| u64::from(record["result"].is_null() || !record["router_error"].is_null())),
    ));
    out.push_str(&causes(records));
    out.push_str(&quality(records));
    out
}

fn on_common_nets(old: &Value, new: &Value) -> [String; 3] {
    let nets = |record: &Value| -> BTreeMap<String, (u64, f64)> { serde_json::from_value(record["matched"]["per_net"].clone()).unwrap_or_default() };
    let (old, new) = (nets(old), nets(new));
    let common = || old.iter().filter_map(|(net, before)| Some((before, new.get(net)?)));
    if common().next().is_none() {
        return ["0", "-", "-"].map(str::to_string);
    }
    let vias = common().fold((0, 0), |sum, (a, b)| (sum.0 + a.0, sum.1 + b.0));
    let mm = common().fold((0.0, 0.0), |sum, (a, b)| (sum.0 + a.1, sum.1 + b.1));
    [common().count().to_string(), format!("{} → {}", vias.0, vias.1), format!("{:.0} → {:.0}", mm.0, mm.1)]
}

pub(super) fn compare(before: &[Value], after: &[Value]) -> String {
    let mut out = String::from("| Board | Done | Open | New errors | Nets both closed | Vias on those nets | Length on those nets, mm | Wall s |\n| --- | --- | --- | --- | --- | --- | --- | --- |\n");
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut remarks = Vec::new();
    for old in before {
        let key = name(old);
        let Some(new) = after.iter().find(|new| name(new) == key) else {
            remarks.push(format!("{key}: only in the first run"));
            continue;
        };
        let inputs = [old, new].map(|record| record["input"]["input_sha256"].as_str());
        if inputs[0].is_none() || inputs[0] != inputs[1] {
            remarks.push(format!("{key}: the two runs did not start from the same board"));
            continue;
        }
        for (part, words) in [("limit_s", "time limits"), ("cores", "core counts"), ("kicad", "KiCad versions")] {
            if old["identity"][part] != new["identity"][part] {
                remarks.push(format!("{key}: different {words} ({} and {}), compare with care", old["identity"][part], new["identity"][part]));
            }
        }
        let pair = |of: &dyn Fn(&Value) -> String| format!("{} → {}", of(old), of(new));
        let [nets, vias, length] = on_common_nets(old, new);
        out.push_str(&format!(
            "| {key} | {} | {} | {} | {nets} | {vias} | {length} | {} |\n",
            pair(&|record| format!("{:.1} %", (record["completion"].as_f64().unwrap_or(0.0) * 1000.0).floor() / 10.0)),
            pair(&|record| record["result"]["open"].to_string()),
            pair(&|record| sum(&record["new_errors"]).to_string()),
            pair(&|record| format!("{:.0}", record["cost"]["wall_s"].as_f64().unwrap_or(0.0))),
        ));
        a.push(old);
        b.push(new);
    }
    remarks.extend(after.iter().map(name).filter(|key| !before.iter().any(|old| name(old) == *key)).map(|key| format!("{key}: only in the second run")));
    let finished = |records: &[&Value]| records.iter().filter(|record| finished(record)).count();
    let speed = mean(a.iter().zip(&b).filter_map(|(old, new)| Some((new["cost"]["wall_s"].as_f64()? / old["cost"]["wall_s"].as_f64()?).ln()))).exp();
    out.push_str(&format!("\n{} boards in both. Finished {} → {}. Mean done {:.1} % → {:.1} %. Wall time × {speed:.2} (geometric mean).\n", a.len(), finished(&a), finished(&b), mean_done(&a), mean_done(&b)));
    for line in remarks {
        out.push_str(&format!("- {line}\n"));
    }
    out
}
