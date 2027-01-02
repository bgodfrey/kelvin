use super::*;
use crate::shell::{chrome::scrolled, palette};
use rune::Latest;
use crate::shell::net_name::display_net;

mod presets;
mod table;
pub(super) use table::{Table, cells, editor, head, load_table, toggle};

type Readout = Result<std::collections::BTreeMap<i32, Value>, String>;

pub(super) struct Detail {
    code: i32,
    revision: u64,
    name: String,
    preset: Option<presets::Preset>,
    worker: Latest<Readout>,
    result: Option<Readout>,
}

fn back(s: &mut State) {
    if let Some(inspector) = s.net_inspector.as_mut() {
        inspector.detail = None;
    }
}

pub(super) fn open(s: &mut State, code: i32) {
    let (Some(engine), Some(inspector)) = (s.engine.as_ref(), s.net_inspector.as_mut()) else { return };
    let Some(job) = engine.net_rule_job(vec![code], true) else { return back(s) };
    let name = engine.design().pcb().net_name(code).to_owned();
    let mut detail = Detail { code, revision: engine.revision(), name, preset: None, worker: Latest::default(), result: None };
    if let Some(waker) = s.waker.clone() {
        detail.worker.set_waker(waker);
        detail.worker.request((), move |()| job());
    } else {
        detail.result = Some(job());
    }
    inspector.detail = Some(detail);
    s.set_net(Some(code));
}

pub(in crate::shell) fn poll(s: &mut State) -> bool {
    let changed = table::poll(s);
    let Some(detail) = s.net_inspector.as_mut().and_then(|i| i.detail.as_mut()) else { return changed };
    let Some(engine) = s.engine.as_ref() else { return false };
    if engine.revision() != detail.revision {
        let code = detail.code;
        if engine.design().board.as_ref().is_some_and(|(_, board)| (code as usize) < board.net_count() && board.net_name(code) == detail.name) {
            open(s, code);
        } else {
            back(s);
        }
        return true;
    }
    let changed = presets::poll(detail) || changed;
    let Some(result) = detail.worker.take() else { return changed };
    detail.result = Some(result);
    true
}

fn edit(s: &mut State, kind: &str) {
    let Some(detail) = s.net_inspector.as_ref().and_then(|i| i.detail.as_ref()) else { return };
    if s.view_only() || s.engine.as_ref().is_none_or(|engine| engine.revision() != detail.revision) {
        return;
    }
    let name = detail.name.clone();
    palette::open_form(s, "board.set_net_rule");
    if let Some(form) = s.palette.form.as_mut() {
        form.fill("net", &name);
        form.preset_choice("rule", kind);
        s.ui.palette_open = true;
        palette::form::check(s);
    }
}

fn names(list: &Value) -> String {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
}

fn origin(value: &Value) -> &str {
    ["name", "class", "setting", "text"].iter().find_map(|key| value[*key].as_str()).unwrap_or("Source unavailable")
}

fn explanation(s: &State, row: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(reason) = row["why_unchecked"].as_str() {
        parts.push(format!("Unchecked · {reason}"));
    }
    for (field, label) in [("min", "Min"), ("opt", "Preferred"), ("max", "Max")] {
        if let Some(value) = row[field].as_i64() {
            let value = length(s, row["unit"] == "ps", value);
            let source = &row["from"][field];
            let rule = if source.is_null() { origin(&row["source"]) } else { origin(source) };
            parts.push(format!("{label} {value} ({rule})"));
        }
    }
    if let Some(actual) = row["actual"].as_f64() {
        parts.push(format!("Measured {}", length(s, row["unit"] == "ps", actual.round() as i64)));
    }
    let layers = names(&row["layers"]);
    let assumed = names(&row["assumed_layers"]);
    if !layers.is_empty() && layers == assumed {
        parts.push(format!("Routed and assumed pairs on {layers}"));
    } else {
        if !layers.is_empty() { parts.push(format!("On {layers}")); }
        if !assumed.is_empty() { parts.push(format!("Assumed on {assumed}")); }
    }
    let count = row["with_count"].as_u64().unwrap_or_default();
    if count > 4 {
        parts.push(format!("Against {count} nets"));
    } else if count > 0 {
        parts.push(format!("Against {}", display_net(&names(&row["with"]))));
    }
    parts.join(" · ")
}

fn values(s: &State, data: &Value, kind: &str) -> String {
    if kind == "impedance" {
        let target = &data[kind];
        let Some(ohms) = target["ohms"].as_f64() else { return "No impedance target".into() };
        let mut lines = vec![format!("{ohms} Ω · {}", target["profile"].as_str().unwrap_or("Signal type"))];
        for estimate in target["estimates"].as_array().into_iter().flatten() {
            let layer = estimate["layer"].as_str().unwrap_or_default();
            let value = estimate["result"]["ohms"].as_f64().map_or_else(|| "Estimate unavailable".to_owned(), |v| format!("≈ {} Ω", v.round()));
            lines.push(format!("{layer} {value}"));
        }
        return lines.join(" · ");
    }
    let lines: Vec<_> = data[kind].as_array().into_iter().flatten().map(|row| explanation(s, row)).filter(|s| !s.is_empty()).collect();
    if lines.is_empty() { "No rule found".into() } else { lines.join("\n") }
}

pub(super) fn view(s: &State, detail: &Detail) -> El {
    let c = &s.theme.c;
    let kit = crate::theme::kit(c);
    if let Some(preset) = &detail.preset { return presets::view(s, detail, preset); }
    let head = row().items_center().gap(12.0).px(8.0).py(4.0)
        .child(button(&kit, "net-rules-back", "Back to nets", Weight::Secondary).on_press(back))
        .child(Cut::Middle.text(format!("Rules for {}", display_net(&detail.name))).font(ty::LABEL_STRONG).color(c.ink).min_w(0.0).grow(1.0))
        .child(button(&kit, "rule-presets", "Presets", Weight::Secondary).on_press(presets::open));
    let mut body = scrolled(col().grow(1.0).min_h(0.0).gap(8.0).px(12.0).py(8.0));
    match &detail.result {
        None => body = body.child(text("Checking the board…").font(ty::LABEL).color(c.ink_muted)),
        Some(Err(error)) => body = body.child(text(error.clone()).font(ty::LABEL).color(c.ink).wrap()),
        Some(Ok(rows)) => {
            let Some(data) = rows.get(&detail.code) else { return head };
            for (kind, label) in [("width", "Width"), ("clearance", "Clearance"), ("gap", "Pair gap"), ("length", "Length"), ("impedance", "Impedance")] {
                if kind == "gap" && data["partner"].is_null() { continue; }
                let mut line = row().items_center().gap(8.0)
                    .child(text(label).font(ty::LABEL_STRONG).color(c.ink).w(96.0))
                    .child(text(values(s, data, kind)).font(ty::LABEL).color(c.ink).min_w(0.0).grow(1.0).wrap());
                if !s.view_only() {
                    line = line.child(button(&kit, format!("edit-net-{kind}"), "Edit", Weight::Secondary)
                        .label(format!("Edit {label} for {}", display_net(&detail.name))).on_press(move |s: &mut State| edit(s, kind)));
                }
                body = body.child(line);
            }
        }
    }
    panel(c).key("net-rule-panel").w_full().h_full().child(face(col().h_full().min_h(0.0), "net-rules-face").child(head).child(body))
}
