use super::*;
use crate::shell::chrome::button_if;
use crate::shell::model::{field_length, length_nm};

const SETS: [(&str, &str); 4] = [("hand_solder", "Hand solder"), ("usb2", "USB 2.0"), ("usb3", "USB 3"), ("high_voltage", "High voltage")];
const FIELDS: [(&str, &str); 5] = [("width", "Width"), ("clearance", "Clearance"), ("gap", "Pair gap"), ("first_bend", "First bend"), ("interlayer", "Interlayer")];

pub(super) struct Preset {
    selected: usize,
    fields: [TextEdit; 5],
    worker: Latest<Result<Value, String>>,
    reviewed: Value,
    report: Option<Result<Value, String>>,
}

fn current(s: &mut State) -> Option<&mut Detail> {
    s.net_inspector.as_mut()?.detail.as_mut()
}

pub(super) fn open(s: &mut State) {
    choose(s, 0);
}

fn choose(s: &mut State, selected: usize) {
    let units = s.doc.cursor.units;
    let clearance = s.net_inspector.as_ref().and_then(|i| i.detail.as_ref()).and_then(|detail| {
        detail.result.as_ref()?.as_ref().ok()?.get(&detail.code)?["clearance"].as_array()?.iter()
            .filter_map(|row| row["min"].as_i64()).max()
    }).unwrap_or_default();
    let defaults = match selected {
        0 => [300_000, clearance.max(250_000), 0, 300_000, 0],
        _ => [0, 0, 0, 150_000, 0],
    };
    if let Some(detail) = current(s) {
        detail.preset = Some(Preset {
            selected,
            fields: defaults.map(|nm| if nm > 0 { TextEdit::new(&field_length(nm, units)) } else { TextEdit::default() }),
            worker: Latest::default(),
            reviewed: Value::Null,
            report: None,
        });
    }
}

fn visible(set: usize, field: usize) -> bool {
    match field {
        0 => set == 0 || set == 3,
        2 => set == 1 || set == 2,
        _ => true,
    }
}

fn args(s: &State, detail: &Detail, preset: &Preset) -> Result<Value, String> {
    let mut fields = json!({"net":detail.name,"preset":SETS[preset.selected].0});
    for (i, (key, label)) in FIELDS.iter().enumerate() {
        if !visible(preset.selected, i) { continue; }
        let raw = preset.fields[i].text.trim();
        if raw.is_empty() {
            if i == 3 || (preset.selected == 0 && i < 2) || (preset.selected == 3 && matches!(i, 1 | 4)) {
                return Err(format!("Enter the {label} distance for this design."));
            }
            continue;
        }
        let value = length_nm(raw, s.doc.cursor.units).filter(|nm| (1..=500_000_000).contains(nm))
            .ok_or_else(|| format!("{label} needs a positive distance up to 500 mm."))?;
        fields[*key] = json!(value);
    }
    Ok(fields)
}

fn review(s: &mut State) {
    let Some(detail) = s.net_inspector.as_ref().and_then(|i| i.detail.as_ref()) else { return };
    let Some(preset) = &detail.preset else { return };
    let Some(engine) = s.engine.as_ref().filter(|e| e.revision() == detail.revision) else { return };
    let Ok(fields) = args(s, detail, preset) else { return };
    let Some(job) = engine.rule_preset_job(fields.clone()) else { return };
    let waker = s.waker.clone();
    let Some(preset) = current(s).and_then(|d| d.preset.as_mut()) else { return };
    preset.reviewed = fields;
    preset.report = None;
    if let Some(waker) = waker {
        preset.worker.set_waker(waker);
        preset.worker.request((), move |()| job());
    } else {
        preset.report = Some(job());
    }
}

pub(super) fn poll(detail: &mut Detail) -> bool {
    let Some(preset) = detail.preset.as_mut() else { return false };
    let Some(result) = preset.worker.take() else { return false };
    preset.report = Some(result);
    true
}

fn apply(s: &mut State) {
    let Some(detail) = s.net_inspector.as_ref().and_then(|i| i.detail.as_ref()) else { return };
    if s.view_only() || s.engine.as_ref().is_none_or(|e| e.revision() != detail.revision) { return; }
    let Some(preset) = &detail.preset else { return };
    let Ok(fields) = args(s, detail, preset) else { return };
    if fields == preset.reviewed && matches!(preset.report, Some(Ok(_))) {
        s.run_command("board.apply_rule_preset", fields);
    }
}

fn field(s: &State, preset: &Preset, i: usize) -> El {
    let c = &s.theme.c;
    let (key, name) = FIELDS[i];
    let placeholder = if i == 2 { "From class" } else { s.doc.cursor.units.short_name() };
    let input = text_input(&preset.fields[i], ty::BODY).key(format!("preset-{key}")).label(name)
        .single_line().color(c.ink).placeholder(placeholder, c.ink_muted).caret(c.accent, c.text_selection)
        .min_w(0.0).grow(1.0)
        .on_edit(edit_access(move |s: &mut State| &mut current(s).and_then(|d| d.preset.as_mut()).expect("a visible preset owns its fields").fields[i]))
        .on_input_key(|s: &mut State, ev, tx| {
            if ev.key != Key::Enter { return false; }
            tx.instant();
            review(s);
            true
        });
    col().min_w(88.0).grow(1.0).gap(crate::theme::step::HALF)
        .child(text(name).font(ty::LABEL).color(c.ink_muted))
        .child(row().h(28.0).px(crate::theme::step::S1H).items_center().radius(radius::ROW).fill(c.well).child(input))
}

fn report(s: &State, mut body: El, data: &Value) -> El {
    let c = &s.theme.c;
    let issues = data["issues"].as_array().map(Vec::as_slice).unwrap_or_default();
    let label = |words: String| text(words).font(ty::LABEL).color(c.ink).wrap();
    if let Some(layers) = data["signal"]["layers"].as_array() {
        for layer in layers {
            let name = layer["signal_layer"].as_str().unwrap_or_default();
            let width = length(s, false, layer["width"].as_i64().unwrap_or_default());
            let gap = length(s, false, layer["diff_pair_gap"].as_i64().unwrap_or_default());
            body = body.child(label(format!("{name} · 90 Ω · width {width} · gap {gap}")));
        }
    }
    let entries = &data["entries"];
    let bends = &data["bends"];
    let pairs = &data["layer_pairs"];
    body = body.child(label(format!("{} findings · {entries} pad exits · {bends} bends · {pairs} layer pairs", issues.len())));
    for message in [&data["signal"]["warnings"], &data["skipped"]] {
        for line in message.as_array().into_iter().flatten().filter_map(Value::as_str) {
            body = body.child(label(line.into()));
        }
    }
    for (i, issue) in issues.iter().enumerate() {
        let check = match issue["check"].as_str() {
            Some("pad_entry_span") => "Pad entry too wide",
            Some("first_bend") => "Bend too close",
            _ => "Layers too close",
        };
        let layer = issue["layer"].as_str().map(str::to_owned).unwrap_or_else(|| names(&issue["layers"]));
        let actual = length(s, false, issue["actual"].as_i64().unwrap_or_default());
        let limit = length(s, false, issue["limit"].as_i64().unwrap_or_default());
        let at = [0, 1].map(|index| issue["at"][index].as_f64().unwrap_or_default());
        let ids = [issue["track"].as_str(), issue["items"][0].as_str(), issue["items"][1].as_str()]
            .into_iter().flatten().filter_map(kelvin_engine::kiid::Kiid::parse).collect::<HashSet<_>>();
        body = body.child(row().items_center().gap(8.0)
            .child(label(format!("{check} · {layer} · {actual} · limit {limit}")).min_w(0.0).grow(1.0))
            .child(button(&s.theme.kit, format!("preset-locate-{i}"), "Show", Weight::Secondary)
                .on_press(move |s: &mut State| {
                    s.set_selection(ids.clone());
                    s.focus_on_location(at);
                })));
    }
    body
}

pub(super) fn view(s: &State, detail: &Detail, preset: &Preset) -> El {
    let c = &s.theme.c;
    let fields = args(s, detail, preset);
    let reviewed = fields.as_ref().is_ok_and(|v| *v == preset.reviewed);
    let mut head = row().items_center().gap(8.0).px(8.0).py(4.0)
        .child(button(&s.theme.kit, "close-presets", "Back to rules", Weight::Secondary).on_press(|s: &mut State| {
            if let Some(detail) = current(s) { detail.preset = None; }
        }))
        .child(Cut::Middle.text(display_net(&detail.name)).font(ty::LABEL_STRONG).color(c.ink).min_w(0.0).grow(1.0))
        .child(button_if(&s.theme.kit, "preset-review", "Check copper", Weight::Secondary, fields.is_ok())
            .on_press(review));
    if !s.view_only() {
        head = head.child(button_if(&s.theme.kit, "preset-apply", "Apply rules", Weight::Secondary, reviewed && matches!(preset.report, Some(Ok(_)))).on_press(apply));
    }
    let mut choices = row().gap(8.0).items_center().flex_wrap();
    for (index, (id, name)) in SETS.into_iter().enumerate() {
        choices = choices.child(chip(format!("preset-{id}"), name, preset.selected == index, c).on_press(move |s: &mut State| choose(s, index)));
    }
    let mut inputs = row().gap(8.0).flex_wrap();
    for i in 0..FIELDS.len() {
        if visible(preset.selected, i) { inputs = inputs.child(field(s, preset, i)); }
    }
    let mut body = scrolled(col().grow(1.0).min_h(0.0).gap(crate::theme::step::S1H).px(12.0).py(4.0)).child(choices).child(inputs);
    let hint = |msg: &str| text(msg.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap();
    if let Err(message) = fields {
        body = body.child(hint(&message));
    } else if reviewed {
        body = match &preset.report {
            Some(Ok(data)) => report(s, body, data),
            Some(Err(message)) => body.child(hint(message)),
            None => body.child(hint("Checking copper…")),
        };
    }
    body = body.child(hint("Apply changes the KiCad rules. Run the pad, bend and interlayer checks here again after routing."));
    panel(c).key("net-rule-presets").w_full().h_full().child(face(col().h_full().min_h(0.0), "preset-face").child(head).child(body))
}
