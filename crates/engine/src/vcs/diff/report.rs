use std::fmt::Write;

use serde_json::{json, Value};

use super::{Category, Diff, Entry, Status};

pub const NO_CHANGES: &str = "No differences between the two versions.";

pub(super) fn headline(diff: &Diff) -> String {
    if diff.is_empty() {
        return NO_CHANGES.into();
    }
    Status::ALL
        .iter()
        .filter_map(|&status| {
            let count = diff.count(status);
            (count > 0).then(|| format!("{count} {}", status.word()))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn sheet_title<'a>(diff: &'a Diff, entry: &Entry) -> Option<&'a str> {
    (diff.sheets.len() > 1).then(|| diff.sheets.get(entry.sheet).map(|sheet| sheet.title.as_str())).flatten()
}

fn categories(diff: &Diff) -> impl Iterator<Item = (Category, Vec<&Entry>)> {
    Category::ALL.iter().filter_map(|&category| {
        let entries: Vec<&Entry> = diff.entries.iter().filter(|entry| entry.category == category).collect();
        (!entries.is_empty()).then_some((category, entries))
    })
}

pub fn text_report(diff: &Diff, title: &str, limit: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{title}");
    let _ = writeln!(out, "{}", headline(diff));
    let width = diff.entries.iter().map(|entry| entry.name.chars().count()).max().unwrap_or(0).min(24);
    let mut shown = 0;
    for (category, entries) in categories(diff) {
        if shown >= limit {
            break;
        }
        let _ = writeln!(out, "\n{} ({})", category.title(), entries.len());
        for entry in entries {
            if shown >= limit {
                break;
            }
            shown += 1;
            let sheet = sheet_title(diff, entry).map(|sheet| format!(" [{sheet}]")).unwrap_or_default();
            let _ = writeln!(out, "  {} {:width$}  {}{sheet}", entry.status.mark(), entry.name, entry.headline);
        }
    }
    if shown < diff.entries.len() {
        let _ = writeln!(out, "\nshowing {shown} of {} changes; pass --limit {} for all of them", diff.entries.len(), diff.entries.len());
    }
    out
}

fn escaped(text: &str) -> String {
    text.replace('|', "\\|").replace('<', "&lt;").replace('\n', " ")
}

pub fn markdown_report(diff: &Diff, title: &str, limit: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "### {}", escaped(title));
    let _ = writeln!(out, "\n**{}**", headline(diff));
    let mut shown = 0;
    for (category, entries) in categories(diff) {
        if shown >= limit {
            break;
        }
        let _ = writeln!(out, "\n#### {} ({})\n", category.title(), entries.len());
        let _ = writeln!(out, "| | Item | Change |\n| --- | --- | --- |");
        for entry in entries {
            if shown >= limit {
                break;
            }
            shown += 1;
            let sheet = sheet_title(diff, entry).map(|sheet| format!(" <sub>{}</sub>", escaped(sheet))).unwrap_or_default();
            let _ = writeln!(out, "| {} | **{}**{sheet} | {} |", entry.status.mark(), escaped(&entry.name), escaped(&entry.headline));
        }
    }
    if shown < diff.entries.len() {
        let _ = writeln!(out, "\n_Showing {shown} of {} changes; pass --limit {} for all of them._", diff.entries.len(), diff.entries.len());
    }
    out
}

pub fn json_report(diff: &Diff, title: &str, limit: usize) -> Value {
    let mm = |v: i32| (f64::from(v) / diff.iu_per_mm * 1000.0).round() / 1000.0;
    let entries: Vec<Value> = diff
        .entries
        .iter()
        .take(limit)
        .map(|entry| {
            let mut value = json!({
                "status": entry.status.word(),
                "category": entry.category.title(),
                "name": entry.name,
                "change": entry.headline,
            });
            if !entry.details.is_empty() {
                value["details"] = json!(entry.details);
            }
            if let Some(area) = entry.area.filter(|_| !matches!(entry.category, Category::Net | Category::Rename)) {
                value["area_mm"] = json!([mm(area.left()), mm(area.top()), mm(area.right()), mm(area.bottom())]);
            }
            if let Some(sheet) = sheet_title(diff, entry) {
                value["sheet"] = json!(sheet);
            }
            if let [at] = entry.changes[..]
                && let Some(motion) = diff.changes[at].motion
            {
                let by = motion.by();
                value["motion"] = json!({ "dx_mm": mm(by.x), "dy_mm": mm(by.y), "rotation_deg": motion.turn, "flipped": motion.flipped });
            }
            value
        })
        .collect();
    let counts: serde_json::Map<String, Value> = Status::ALL.iter().map(|&status| (status.word().to_string(), json!(diff.count(status)))).collect();
    json!({
        "title": title,
        "summary": headline(diff),
        "counts": counts,
        "total": diff.entries.len(),
        "shown": entries.len(),
        "changes": entries,
    })
}
