use super::*;
use crate::shell::model::length_nm;

const COLUMNS: [(&str, &str, &str); 5] = [
    ("width", "Preferred width", "opt"),
    ("clearance", "Min clearance", "min"),
    ("gap", "Preferred gap", "opt"),
    ("length", "Max length", "max"),
    ("impedance", "Impedance", "ohms"),
];

pub(in crate::shell::net_inspector) struct Table {
    revision: u64,
    worker: Latest<Readout>,
    result: Option<Readout>,
    edit: Option<Edit>,
}

struct Edit {
    name: String,
    column: usize,
    input: TextEdit,
    previous: String,
}

pub(in crate::shell::net_inspector) fn load_table(s: &mut State) {
    let (Some(engine), Some(inspector)) = (s.engine.as_ref(), s.net_inspector.as_mut()) else { return };
    let nets = inspector.rows.iter().map(|row| row.code).filter(|&code| code > 0).collect();
    let Some(job) = engine.net_rule_job(nets, false) else {
        inspector.table = None;
        return;
    };
    let worker = inspector.table.take().map(|old| old.worker).unwrap_or_default();
    let mut table = Table { revision: engine.revision(), worker, result: None, edit: None };
    if let Some(waker) = s.waker.clone() {
        table.worker.set_waker(waker);
        table.worker.request((), move |()| job());
    } else {
        table.result = Some(job());
    }
    inspector.table = Some(table);
}

pub(in crate::shell::net_inspector) fn toggle(s: &mut State) {
    if s.net_inspector.as_mut().and_then(|i| i.table.take()).is_none() {
        load_table(s);
    }
}

pub(super) fn poll(s: &mut State) -> bool {
    let Some(table) = s.net_inspector.as_mut().and_then(|i| i.table.as_mut()) else { return false };
    if s.engine.as_ref().is_some_and(|e| e.revision() != table.revision) {
        refresh(s);
        return true;
    }
    let Some(result) = table.worker.take() else { return false };
    table.result = Some(result);
    true
}

pub(in crate::shell::net_inspector) fn head(s: &State) -> El {
    let label = |title: &'static str| Cut::Tail.text(title).font(ty::LABEL_STRONG).color(s.theme.c.ink_muted).min_w(0.0);
    let mut columns = row().grow(5.0).min_w(0.0).gap(8.0);
    let compact = available_width(s) < 750.0;
    for (index, (_, title, _)) in COLUMNS.into_iter().enumerate() {
        let title = if compact { ["Width", "Clearance", "Pair gap", "Max length", "Impedance"][index] } else { title };
        columns = columns.child(el().grow(1.0).min_w(0.0).child(label(title)));
    }
    row().h(ROW_H).pl(8.0).pr(16.0).gap(8.0).items_center()
        .child(el().grow(1.0).min_w(0.0).child(label("Net")))
        .child(columns)
}

fn summary(s: &State, data: &Value, kind: &str, field: &str) -> String {
    if kind == "impedance" {
        return data[kind][field].as_f64().map_or_else(|| "None".into(), |ohms| format!("{ohms} Ω"));
    }
    let Some(rows) = data[kind].as_array() else { return "None".into() };
    let Some(first) = rows.first() else { return "None".into() };
    if rows.iter().any(|row| row["checked"] == false) { return "Unchecked".into(); }
    if rows.iter().any(|row| row["unit"] != first["unit"]) { return "Varies".into(); }
    if rows.iter().any(|row| row[field] != first[field]) {
        let values = rows.iter().map(|row| row[field].as_i64()).collect::<Option<Vec<_>>>();
        if let Some(values) = values && let (Some(&low), Some(&high)) = (values.iter().min(), values.iter().max()) {
            if first["unit"] == "ps" { return format!("{low}–{high} ps"); }
            let min = crate::shell::model::field_length(low, s.doc.cursor.units);
            let max = crate::shell::model::compact_length(high, s.doc.cursor.units);
            return format!("{min}–{max}");
        }
        return "Varies".into();
    }
    first[field].as_i64().map_or_else(|| "None".into(), |v| length(s, first["unit"] == "ps", v))
}

fn begin(s: &mut State, code: i32, column: usize) {
    let Some(table) = s.net_inspector.as_ref().and_then(|i| i.table.as_ref()) else { return };
    let Some(engine) = s.engine.as_ref().filter(|e| e.revision() == table.revision) else { return };
    let Some(data) = table.result.as_ref().and_then(|r| r.as_ref().ok()).and_then(|rows| rows.get(&code)) else { return };
    let (kind, _, field) = COLUMNS[column];
    let value = summary(s, data, kind, field);
    let ambiguous = data[kind].as_array().is_some_and(|rows| rows.iter().any(|row| {
        row["checked"] == false || row["unit"] == "ps" || row[field] != rows[0][field]
    }));
    if s.view_only() || ambiguous {
        return open(s, code);
    }
    let name = engine.design().pcb().net_name(code).to_owned();
    if let Some(table) = s.net_inspector.as_mut().and_then(|i| i.table.as_mut()) {
        table.edit = Some(Edit { name, column, input: TextEdit::default(), previous: value });
    }
}

pub(in crate::shell::net_inspector) fn cells(s: &State, table: &Table, net: &NetRow) -> El {
    let c = &s.theme.c;
    let mut columns = row().grow(5.0).min_w(0.0).gap(8.0);
    let code = net.code;
    let Some(data) = table.result.as_ref().and_then(|r| r.as_ref().ok()).and_then(|rows| rows.get(&code)) else { return columns };
    for (column, (kind, title, field)) in COLUMNS.into_iter().enumerate() {
        let slot = row().min_w(0.0).grow(1.0).h(ROW_H).items_center();
        if kind == "gap" && data["partner"].is_null() {
            columns = columns.child(slot);
            continue;
        }
        let value = summary(s, data, kind, field);
        let help = values(s, data, kind);
        columns = columns.child(slot.key(format!("rule-{code}-{kind}")).cursor(Cursor::Pointer)
            .label(format!("{} {title} {value}", display_net(&net.name))).help(help).hover(c.hover).press(c.pressed)
            .child(Cut::Tail.text(value).font(ty::FIGURE).color(c.ink).min_w(0.0))
            .on_press(move |s: &mut State| begin(s, code, column)));
    }
    columns
}

fn cancel(s: &mut State) {
    if let Some(table) = s.net_inspector.as_mut().and_then(|i| i.table.as_mut()) {
        table.edit = None;
    }
}

fn argument(s: &State, edit: &Edit) -> Option<Value> {
    let (kind, _, field) = COLUMNS[edit.column];
    let raw = edit.input.text.trim();
    let value = if field == "ohms" {
        json!(raw.trim_end_matches('Ω').trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)?)
    } else {
        json!(length_nm(raw, s.doc.cursor.units).filter(|v| *v > 0)?)
    };
    Some(json!({"net":edit.name,"rule":kind,(field):value}))
}

fn apply(s: &mut State) {
    let Some(table) = s.net_inspector.as_ref().and_then(|i| i.table.as_ref()) else { return };
    if s.view_only() || s.engine.as_ref().is_none_or(|e| e.revision() != table.revision) { return; }
    let Some(args) = table.edit.as_ref().and_then(|edit| argument(s, edit)) else { return };
    cancel(s);
    s.run_command("board.set_net_rule", args);
}

pub(in crate::shell::net_inspector) fn editor(s: &State, table: &Table) -> Option<El> {
    let c = &s.theme.c;
    let line = row().px(8.0).py(4.0).gap(8.0).items_center();
    let status = match &table.result {
        None => Some("Checking the board…"),
        Some(Err(error)) => Some(error.as_str()),
        Some(Ok(_)) => None,
    };
    if let Some(message) = status {
        return Some(line.child(text(message.to_owned()).font(ty::LABEL).color(c.ink).wrap()));
    }
    let edit = table.edit.as_ref()?;
    let (kind, title, _) = COLUMNS[edit.column];
    let label = format!("{} · {title} · {}", display_net(&edit.name), edit.previous);
    let units = if kind == "impedance" { "Ω" } else { s.doc.cursor.units.short_name() };
    let input = text_input(&edit.input, ty::BODY).key("net-rule-input").autofocus().label(label.clone())
        .color(c.ink).single_line().w(130.0).placeholder(units, c.ink_muted).caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.net_inspector.as_mut().and_then(|i| i.table.as_mut()).and_then(|t| t.edit.as_mut()).expect("active rule editor").input))
        .on_input_key(|s: &mut State, ev, tx| {
            match ev.key {
                Key::Enter => apply(s),
                Key::Escape => cancel(s),
                _ => return false,
            }
            tx.instant();
            true
        });
    Some(line.child(Cut::Middle.text(label).font(ty::LABEL_STRONG).color(c.ink).grow(1.0).min_w(0.0))
        .child(input)
        .child(crate::shell::chrome::button_if(&s.theme.kit, "net-rule-apply", "Apply", Weight::Secondary, argument(s, edit).is_some()).on_press(apply))
        .child(button(&s.theme.kit, "net-rule-cancel", "Cancel", Weight::Secondary).on_press(cancel)))
}
