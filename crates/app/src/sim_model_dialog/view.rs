// Port of KiCad 10.0.8 eeschema/dialogs/dialog_sim_model_base.cpp: the source, device and type lists, the parameter grid, the pin assignments, the code preview and the Value option of the Simulation Model Editor in Kelvin's look.

use rune::{Color, Cursor, El, FileDialogOptions, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, TextInput};
use serde_json::{Value, json};

use super::{SimModelDialog, SimTarget, TITLE, sim_library_edit, panel, sim_param_edit};
use crate::shell::{List, State, chrome, parts};
use crate::shell::chrome::group_label;
use crate::shell::chrome::Cut;
use crate::shell::dialog_shell;
use crate::shell::palette::form::chip;
use crate::theme::{Colors, radius, space, text as ty};

const WIDTH: f32 = 1080.0;
const LIBRARY_PATH_CHARS: usize = 34;
const HEIGHT: f32 = 700.0;
const SIDE_W: f32 = 340.0;
const ROW_H: f32 = space::ROW_H;
const MODEL_H: f32 = 44.0;
const CODE_H: f32 = 132.0;
const IBIS_CODE_H: f32 = 56.0;
const PINS_H: f32 = 168.0;
const IBIS_LIST_H: f32 = 146.0;

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn choice_row(c: &Colors, key: String, label: String, on: bool, edit: Value) -> El {
    let line = row().key(key).h(ROW_H).px(space::ROW_PAD).items_center().radius(radius::ROW)
        .cursor(Cursor::Pointer).press(c.pressed).focusable(true).role("row").checked(on)
        .label(label.clone()).on_press(move |s: &mut State| s.sim_model_edit(edit.clone()))
        .child(text(label.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).truncate().help_when_truncated(label));
    line.fill(if on { c.active } else { Color::TRANSPARENT })
}

fn filter(d: &SimModelDialog, label: &'static str) -> El {
    let field = TextInput::new(&d.filter).width(None).height(ROW_H).label(label).placeholder(label).leading_icon(&rune_kit::glyphs::SEARCH)
        .on_edit(|s: &mut State| &mut super::panel(s).filter)
        .clear_button().on_action(|s: &mut State, _| super::panel(s).filter = rune::TextEdit::new(""))
        .build(&d.kit).key("sim-model-search");
    col().px(space::ROW_PAD).pb(4.0).child(field)
}

fn choices(s: &State, id: List, key: &'static str, rows: Vec<El>, empty: &str, row_h: f32) -> El {
    let c = &s.theme.c;
    let body = if rows.is_empty() {
        row().px(8.0).h(ROW_H).items_center().child(text(empty.to_owned()).font(ty::LABEL).color(c.ink_muted))
    } else {
        chrome::glide(id, chrome::hovered(s, id), row_h, rows.len(), rows, c)
    };
    scroll_list(key, vec![body]).px(space::ROW_PAD)
}

fn whole_rows_list(key: &'static str, rows: Vec<El>, visible: usize) -> El {
    let shown = rows.len().clamp(1, visible.max(1));
    crate::shell::chrome::scrolled(col().key(key).h(shown as f32 * ROW_H).shrink().min_h(0.0)).children(rows)
}

fn scroll_list(key: &'static str, rows: Vec<El>) -> El {
    crate::shell::chrome::scrolled(col().key(key).grow(rows.len().max(1) as f32).min_h(0.0)).children(rows)
}

fn source_switch(d: &SimModelDialog, c: &Colors) -> El {
    let library = text_of(&d.view, "source") == "library";
    let pick = |label: &'static str, key: &'static str, on: bool, source: &'static str| {
        chip(key.to_owned(), label.to_owned(), on, c).on_press(move |s: &mut State| s.sim_model_edit(json!({ "op": "set_source", "source": source })))
    };
    row().h(44.0).px(12.0).gap(8.0).items_center().child(pick("Library model", "sim-source-library", library, "library")).child(pick("Built-in model", "sim-source-builtin", !library, "builtin"))
}

fn choose_library(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Select Library File".into(), ..FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            let embed = panel(s).embed;
            s.sim_model_edit(json!({ "op": "set_library", "path": path.to_string_lossy(), "embed": embed }));
        }
    });
}

fn model_description(name: &str, device: &str) -> String {
    if device == "Diode" {
        let code = name.to_ascii_uppercase();
        let kind = code.trim_start_matches('D').trim_start_matches(['_', '-']);
        match kind {
            "FAST" => return "Fast diode".into(),
            "POWER" => return "Power diode".into(),
            "SWITCH" => return "Switching diode".into(),
            _ => {}
        }
    }
    if device.is_empty() { "Library model".into() } else { device.to_owned() }
}

fn library_side(s: &State, d: &SimModelDialog, c: &Colors) -> El {
    let input = TextInput::new(&d.library)
        .width(None)
        .label("Library file")
        .text_style(ty::FIGURE)
        .height(28.0)
        .on_edit(sim_library_edit)
        .on_change(|s: &mut State, _| s.sim_model_library_edited())
        .build(&d.kit)
        .key("sim-library-path");
    let cut = d.library.text.chars().count() > LIBRARY_PATH_CHARS && !d.library_editing;
    let field = if cut {
        el()
            .key("sim-library-path-short")
            .h(28.0)
            .px(8.0)
            .items_center()
            .grow(1.0)
            .min_w(0.0)
            .cursor(Cursor::Text)
            .on_press(|s: &mut State| {
                panel(s).library_editing = true;
            })
            .child(Cut::Head.text(&d.library.text).font(ty::FIGURE).color(c.ink))
    } else {
        input.grow(1.0).min_w(0.0)
    };
    let path = row()
        .h(44.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(row().fill(c.well).radius(radius::ROW).border(0.5, c.edge).grow(1.0).min_w(0.0).help(d.library.text.clone()).items_center().child(field))
        .child(Button::new("Browse").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(choose_library).build(&d.kit).key("sim-library-browse"));
    let embed_label = if matches!(d.target, SimTarget::Library { .. }) { "Embed the file in the library symbol" } else { "Embed the file in the schematic" };
    let embed_box = Checkbox::new(d.embed).label(embed_label).on_toggle(|s: &mut State| s.sim_model_toggle_embed()).build(&d.kit).key("sim-library-embed");
    let library = &d.view["library"];
    let chosen = text_of(library, "model");
    let query = d.filter.text.trim().to_lowercase();
    let models = library["models"].as_array().map_or(&[][..], Vec::as_slice);
    let rows = models.iter().enumerate().filter_map(|(index, model)| {
        let name = model.as_str()?;
        let description = model_description(name, library["descriptions"][index].as_str().unwrap_or_default());
        if !name.to_lowercase().contains(&query) && !description.to_lowercase().contains(&query) {
            return None;
        }
        let selected = name == chosen;
        let title = format!("{name}, {description}");
        let name = name.to_owned();
        let line = col().key(format!("sim-model-{index}")).h(MODEL_H).px(space::ROW_PAD).justify_center().radius(radius::ROW)
            .cursor(Cursor::Pointer).press(c.pressed).focusable(true).role("row").checked(selected).label(title)
            .child(text(name.clone()).font(if selected { ty::MONO_STRONG } else { ty::MONO }).color(c.ink).truncate().help_when_truncated(name.clone()))
            .child(text(description.clone()).font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(description))
            .on_press(move |s: &mut State| s.sim_model_edit(json!({ "op": "choose_model", "name": name })));
        Some(chrome::row_state(line, c, if selected { chrome::RowState::Selected } else { chrome::RowState::Rest }))
    }).collect();
    let empty = if models.is_empty() { "No models in this library." } else { "No matching models. Try another name." };
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(group_label(c, "Library file"))
        .child(path)
        .child(row().h(32.0).px(12.0).items_center().child(embed_box))
        .child(group_label(c, "Model"))
        .child(filter(d, "Search models"))
        .child(choices(s, List::SimulationModels, "sim-models", rows, empty, MODEL_H))
}

fn builtin_side(s: &State, d: &SimModelDialog, c: &Colors) -> El {
    let query = d.filter.text.trim().to_lowercase();
    let devices: Vec<El> = d.view["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, device)| ["device", "description"].iter().any(|key| text_of(device, key).to_lowercase().contains(&query)))
        .map(|(index, device)| {
            let field = text_of(device, "device");
            choice_row(c, format!("sim-device-{index}"), text_of(device, "description").to_owned(), device["selected"] == true, json!({ "op": "choose_device", "device": field }))
                .child(spacer()).child(text(field.to_owned()).font(ty::MONO).color(c.ink_muted))
        })
        .collect();
    let types: Vec<El> = d.view["types"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(row_index, model)| {
            let description = text_of(model, "description");
            let label = match description {
                "" => "Default",
                "VBIC" => "VBIC · Vertical bipolar intercompany model",
                "HICUM level 2" => "HICUM · High-current model, level 2",
                other => other,
            }.to_owned();
            choice_row(c, format!("sim-type-{row_index}"), label, model["selected"] == true, json!({ "op": "choose_type", "type": model["index"] }))
        })
        .collect();
    let type_h = types.len().clamp(1, 5) as f32 * ROW_H;
    col().grow(1.0).min_h(0.0)
        .child(group_label(c, "Device"))
        .child(filter(d, "Search devices"))
        .child(choices(s, List::SimulationDevices, "sim-devices", devices, "No matching devices. Try another name.", ROW_H))
        .child(group_label(c, "Device type"))
        .child(col().h(type_h).child(choices(s, List::SimulationTypes, "sim-types", types, "No device types.", ROW_H)))
}

fn side(s: &State, d: &SimModelDialog, c: &Colors) -> El {
    let body = if text_of(&d.view, "source") == "library" { library_side(s, d, c) } else { builtin_side(s, d, c) };
    col().w(SIDE_W).shrink().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(source_switch(d, c)).child(body)
}

fn param_input(d: &SimModelDialog, c: &Colors, index: usize, param: &Value, hint: &str) -> El {
    let choices: Vec<&str> = param["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let name = text_of(param, "name").to_owned();
    if choices.is_empty() {
        let input = TextInput::new(&d.params[index].edit)
            .width(None)
            .label(text_of(param, "label"))
            .description(hint)
            .text_style(ty::FIGURE)
            .height(space::FIELD_H)
            .on_edit(move |s: &mut State| sim_param_edit(s, index))
            .on_change(move |s: &mut State, _| s.sim_model_param_edited(index));
        let input = match d.target {
            SimTarget::Instance { .. } => input.on_submit(|s: &mut State, _| s.sim_model_edit(json!({ "op": "evaluate_params" }))),
            SimTarget::Library { .. } => input,
        };
        let input = input.build(&d.kit)
            .key(format!("sim-param-{name}"));
        return input.w(200.0);
    }
    let current = text_of(param, "value");
    let current = if current.is_empty() { text_of(param, "default") } else { current };
    let pills = choices.into_iter().enumerate().map(|(position, choice)| {
        let (label, value) = (choice.to_owned(), choice.to_owned());
        let param_name = name.clone();
        chip(format!("sim-param-{name}-{position}"), label, choice == current, c).on_press(move |s: &mut State| s.sim_model_edit(json!({ "op": "set_param", "name": param_name, "value": value })))
    });
    row().gap(4.0).items_center().children(pills)
}

fn ibis_list(c: &Colors, key: &'static str, title: &'static str, empty: &'static str, rows: Vec<El>) -> El {
    let body = if rows.is_empty() { row().px(12.0).h(ROW_H).items_center().child(text(empty).font(ty::LABEL).color(c.ink_muted)) } else { whole_rows_list(key, rows, 4) };
    col().grow(1.0).min_w(0.0).h(IBIS_LIST_H).child(group_label(c, title)).child(body)
}

fn ibis_block(d: &SimModelDialog, c: &Colors) -> El {
    let ibis = &d.view["ibis"];
    let pins: Vec<El> = ibis["pins"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, pin)| choice_row(c, format!("sim-ibis-pin-{index}"), text_of(pin, "label").to_owned(), pin["selected"] == true, json!({ "op": "set_ibis_pin", "pin": text_of(pin, "number") })))
        .collect();
    let chosen = text_of(ibis, "model");
    let models: Vec<El> = ibis["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .enumerate()
        .map(|(index, name)| choice_row(c, format!("sim-ibis-model-{index}"), name.to_owned(), name == chosen, json!({ "op": "set_ibis_model", "name": name })))
        .collect();
    let waveforms = ibis["waveforms"].as_array().into_iter().flatten().enumerate().map(|(position, waveform)| {
        let on = waveform["selected"] == true;
        let edit = json!({ "op": "choose_waveform", "type": waveform["index"] });
        chip(format!("sim-ibis-waveform-{position}"), text_of(waveform, "description").to_owned(), on, c).on_press(move |s: &mut State| s.sim_model_edit(edit.clone()))
    });
    let diff = ibis["can_diff"] == true;
    let on = ibis["diff"] == true;
    let differential = diff.then(|| Checkbox::new(on).label("Differential").on_toggle(move |s: &mut State| s.sim_model_edit(json!({ "op": "set_ibis_diff", "on": !on }))).build(&d.kit).key("sim-ibis-diff"));
    col()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(row().gap(12.0).px(4.0).child(ibis_list(c, "sim-ibis-pins", "Pin", "The component has no pin.", pins)).child(ibis_list(c, "sim-ibis-models", "Pin model", "Choose a pin first, or the file defines no model for it.", models)))
        .child(row().h(44.0).px(12.0).gap(8.0).items_center().child(text("Waveform").font(ty::MICRO).color(c.ink_muted)).children(waveforms).child(spacer()).children(differential))
}

fn params(d: &SimModelDialog, c: &Colors) -> El {
    let list = params_list(d, c);
    if d.view["ibis"].is_object() {
        return col().grow(1.0).min_h(0.0).child(ibis_block(d, c)).child(list);
    }
    list
}

fn params_list(d: &SimModelDialog, c: &Colors) -> El {
    let mut index = 0;
    let mut sections = Vec::new();
    for group in d.view["groups"].as_array().into_iter().flatten() {
        let title = text_of(group, "title").to_owned();
        let open = d.open_group(group);
        let heading_title = title.clone();
        let heading = row()
            .key(format!("sim-group-{title}"))
            .h(ROW_H)
            .px(12.0)
            .gap(6.0)
            .items_center()
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("button")
            .label(title.clone())
            .on_press(move |s: &mut State| s.sim_model_toggle_group(&heading_title))
            .child(crate::shell::chrome::disclosure(c, open))
            .child(text(title.clone()).font(ty::MICRO).color(c.ink_muted));
        sections.push(heading);
        for param in group["params"].as_array().into_iter().flatten() {
            let position = index;
            index += 1;
            if !open {
                continue;
            }
            let unit = text_of(param, "unit");
            let label = text_of(param, "label").to_owned();
            let default = text_of(param, "default");
            let hint = if param["choices"].as_array().is_some_and(|choices| !choices.is_empty()) {
                String::new()
            } else if !default.is_empty() {
                let value = format!("{default} {unit}");
                format!("Leave empty for default ({})", value.trim())
            } else if text_of(param, "name") == "temp" && unit == "°C" {
                "Leave empty for simulation temperature (default 27 °C)".to_owned()
            } else {
                String::new()
            };
            let control = row().gap(8.0).items_center().child(param_input(d, c, position, param, &hint))
                .child(text(unit.to_owned()).font(ty::LABEL).color(c.ink_muted).w(56.0).truncate().help_when_truncated(unit.to_owned()));
            let label = col().grow(1.0).min_w(0.0)
                .child(text(label.clone()).font(ty::LABEL).color(c.ink).truncate().help_when_truncated(label))
                .children((!hint.is_empty()).then(|| text(hint.clone()).font(ty::LABEL).color(c.ink_muted).wrap()));
            sections.push(parts::field_row(label, control, false).px(16.0).py(4.0));
        }
    }
    crate::shell::chrome::scrolled(col().key("sim-params").grow(1.0).min_h(0.0)).children(sections)
}

fn pins(d: &SimModelDialog, c: &Colors) -> El {
    let model_pins: Vec<&str> = d.view["model_pins"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let lines: Vec<El> = d.view["pins"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|pin| {
            let number = text_of(pin, "pin").to_owned();
            let assigned = pin["model_pin"].as_u64();
            let mut pills = Vec::new();
            for (index, label) in model_pins.iter().enumerate() {
                let chosen_pin = number.clone();
                pills.push(chip(format!("sim-pin-{number}-{index}"), (*label).to_owned(), assigned == Some(index as u64), c).on_press(move |s: &mut State| s.sim_model_edit(json!({ "op": "set_pin", "pin": chosen_pin, "model_pin": index }))));
            }
            let none_pin = number.clone();
            pills.push(chip(format!("sim-pin-{number}-none"), "Not Connected".to_owned(), assigned.is_none(), c).on_press(move |s: &mut State| s.sim_model_edit(json!({ "op": "set_pin", "pin": none_pin, "model_pin": null }))));
            row()
                .h(ROW_H + 4.0)
                .px(12.0)
                .gap(8.0)
                .items_center()
                .child(Cut::Middle.text(text_of(pin, "label").to_owned()).font(ty::FIGURE).color(c.ink).w(150.0).shrink())
                .child(row().gap(4.0).items_center().children(pills))
        })
        .collect();
    let height = (ROW_H + 8.0 + lines.len() as f32 * (ROW_H + 4.0)).min(PINS_H);
    col().h(height).shrink().border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(group_label(c, "Pin assignments")).child(crate::shell::chrome::scrolled(col().key("sim-pins").grow(1.0).min_h(0.0)).children(lines))
}

fn code(d: &SimModelDialog, c: &Colors) -> El {
    let store = d.view["stored_in_value"] == true;
    let enabled = d.view["store_enabled"] == true;
    let label = text_of(&d.view, "store_label").to_owned();
    let check = Checkbox::new(store).disabled(!enabled).on_toggle(move |s: &mut State| s.sim_model_edit(json!({ "op": "set_stored_in_value", "on": !store }))).build(&d.kit).key("sim-store-in-value").label(label.clone());
    let preview = crate::shell::chrome::scrolled(col()
        .key("sim-code")
        .max_h(if d.view["ibis"].is_object() { IBIS_CODE_H } else { CODE_H })
        .shrink()
        .fill(c.well)
        .radius(radius::ROW)
        .border(0.5, c.edge)
        .px(8.0)
        .py(8.0)
        )
        .child(text(text_of(&d.view, "code").to_owned()).font(ty::FIGURE).color(c.ink).wrap());
    col()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .child(row().h(ROW_H).gap(8.0).items_center().child(check).child(Cut::Tail.text(label).font(ty::LABEL).color(if enabled { c.ink } else { c.ink_muted }).grow(1.0).min_w(0.0)))
        .child(text("Code preview").font(ty::MICRO).color(c.ink_muted))
        .child(preview)
}

pub fn content(s: &State, d: &SimModelDialog) -> El {
    let c = &s.theme.c;
    let detail = col().grow(1.0).min_w(0.0).min_h(0.0).h_full().child(group_label(c, "Parameters")).child(params(d, c)).child(pins(d, c)).child(code(d, c));
    row().w_full().h_full().min_h(0.0).child(side(s, d, c).h_full()).child(detail)
}

pub fn view(s: &State, d: &SimModelDialog, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let content = content(s, d).border_sides([0.5, 0.0, 0.0, 0.0], c.rule);
    let spec = dialog_shell::Spec {
        key: "sim-model-dialog",
        scrim: "sim-model-dialog-scrim",
        content: "sim-model-dialog-content",
        subject: Some(text_of(&d.view, "reference").to_owned()),
        width: dialog_shell::Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::close_sim_model_dialog)
    };
    let summary = d.error.clone().unwrap_or_else(|| text_of(&d.view, "message").to_owned());
    let footer = dialog_shell::Footer::Actions {
        summary: Some(summary).filter(|message| !message.is_empty()),
        error: d.error.is_some(),
        extra: Vec::new(),
        cancel: Some(("Cancel", State::close_sim_model_dialog)),
        primary: dialog_shell::Primary::Ready { key: "sim-ok".to_owned(), label: "Save model".to_owned(), press: State::apply_sim_model_dialog },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
