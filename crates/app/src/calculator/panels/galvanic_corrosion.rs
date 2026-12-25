// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_galvanic_corrosion.cpp.

use crate::shell::chrome::Cut;
use kelvin_engine::core::Engine;
use kelvin_engine::settings::pcb_calculator_settings::PcbCalculatorSettings;
use rune::{El, col, row, text};
use serde_json::json;

use crate::calculator::form::{Body, ChoiceSpec, Event, FieldSpec, Form, Panel, Row, ask};
use crate::calculator::format::{double_from_string, g};
use crate::calculator::help;
use crate::calculator::units::Units;
use crate::calculator::{Calculator, widgets};
use crate::shell::State;
use crate::theme::{radius, space, text as ty};

const THRESHOLD: usize = 0;
const NAMES: usize = 0;
const ENTRY_COUNT: usize = 39;
const LABELS_AT: usize = ENTRY_COUNT * ENTRY_COUNT;
const CELL_W: f32 = 38.0;
const CELL_H: f32 = 22.0;
const LABEL_W: f32 = 176.0;
const SAME_METAL: [i32; 3] = [193, 231, 255];
const WITHIN_THRESHOLD: [i32; 3] = [122, 166, 194];
const ROW_IS_MORE_NOBLE: [i32; 3] = [226, 226, 246];
const ROW_IS_MORE_ANODIC: [i32; 3] = [255, 222, 199];

const FIELDS: &[FieldSpec] = &[FieldSpec::input("Threshold voltage:", "", Units::Fixed, "0").suffix("mV")];

const CHOICES: &[ChoiceSpec] = &[ChoiceSpec { label: "Material names:", tip: "", options: &["Chemical symbols", "Names"], default: 0 }];

const TOP: &[Row] = &[Row::Field(THRESHOLD), Row::Choice(NAMES)];

const HELP: &[Row] = &[Row::Section("Help"), Row::Help(help::galvanic_corrosion)];

fn update(form: &mut Form, engine: &Engine) {
    let threshold = double_from_string(form.text(THRESHOLD));
    let out = ask(engine, "calc.galvanic_corrosion", json!({ "inputs": { "threshold_mv": threshold } })).unwrap_or_default();
    form.notes.clear();
    for row in out["cells"].as_array().into_iter().flatten() {
        for cell in row.as_array().into_iter().flatten() {
            let verdict = cell["verdict"].as_str().unwrap_or("");
            form.notes.push(format!("{}|{verdict}|{}", cell["difference_mv_text"].as_str().unwrap_or(""), cell["shade"].as_i64().unwrap_or(0)));
        }
    }
    for entry in out["entries"].as_array().into_iter().flatten() {
        form.notes.push(format!("{}|{}", entry["name"].as_str().unwrap_or(""), entry["symbol"].as_str().unwrap_or("")));
    }
}

fn on(form: &mut Form, engine: &Engine, event: Event) {
    if matches!(event, Event::Init | Event::Edit(THRESHOLD)) {
        update(form, engine);
    }
}

fn load(form: &mut Form, s: &PcbCalculatorSettings) {
    form.set_text(THRESHOLD, &s.corrosion_table_threshold_voltage);
    form.choices[NAMES] = usize::from(!s.corrosion_table_show_symbols);
}

fn save(form: &Form, s: &mut PcbCalculatorSettings) {
    s.corrosion_table_threshold_voltage = g(double_from_string(form.text(THRESHOLD)));
    s.corrosion_table_show_symbols = form.choices[NAMES] == 0;
}

fn label(form: &Form, entry: usize) -> String {
    let (name, symbol) = form.note_text(LABELS_AT + entry).split_once('|').unwrap_or(("", ""));
    let (first, second) = if form.choices[NAMES] == 0 { (symbol, name) } else { (name, symbol) };
    if first.is_empty() { second.to_owned() } else { first.to_owned() }
}

fn background(verdict: &str, shade: i32) -> [i32; 3] {
    match verdict {
        "SameMetal" => SAME_METAL,
        "WithinThreshold" => WITHIN_THRESHOLD,
        "RowIsMoreNoble" => ROW_IS_MORE_NOBLE.map(|channel| channel - shade),
        _ => ROW_IS_MORE_ANODIC.map(|channel| channel - shade),
    }
}

fn swatch(rgb: [i32; 3]) -> (rune::Color, rune::Color) {
    let [r, g, b] = rgb.map(|channel| channel.clamp(0, 255));
    let luminance = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
    let fill = rune::color::hex(&format!("#{r:02x}{g:02x}{b:02x}")).unwrap_or(rune::Color::TRANSPARENT);
    let ink = rune::color::hex(if luminance < 140.0 { "#ffffff" } else { "#000000" }).unwrap_or(rune::Color::TRANSPARENT);
    (fill, ink)
}

fn matrix(s: &State, form: &Form) -> El {
    let c = &s.theme.c;
    let mut grid = col().gap(1.0);
    let mut header = row().gap(1.0).child(row().w(LABEL_W).h(CELL_H));
    for column in 0..ENTRY_COUNT {
        header = header.child(row().w(CELL_W).h(CELL_H * 2.0).items_center().child(Cut::Middle.text(label(form, column)).font(ty::MICRO).color(c.ink_muted)));
    }
    grid = grid.child(header);
    for entry in 0..ENTRY_COUNT {
        let mut line = row().gap(1.0).child(row().w(LABEL_W).h(CELL_H).px(8.0).items_center().justify_end().child(Cut::Middle.text(label(form, entry)).font(ty::LABEL).color(c.ink_muted)));
        for column in 0..ENTRY_COUNT {
            let mut parts = form.note_text(entry * ENTRY_COUNT + column).split('|');
            let (value, verdict, shade) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().and_then(|p| p.parse().ok()).unwrap_or(0));
            let (fill, ink) = swatch(background(verdict, shade));
            line = line.child(row().w(CELL_W).h(CELL_H).center().fill(fill).child(text(value).font(ty::MICRO).color(ink)));
        }
        grid = grid.child(line);
    }
    let height = CELL_H * 2.0 + 1.0 + (CELL_H + 1.0) * ENTRY_COUNT as f32 + 12.0;
    col().scroll_x().scroll_edge_fade(24.0).w_full().child(grid.h(height))
}

fn view(s: &State, calculator: &Calculator, form: &Form) -> El {
    let c = &s.theme.c;
    let card = || col().gap(8.0).padding(16.0).fill(c.panel).radius(radius::PANEL).border(0.5, c.edge);
    col().gap(space::EDGE * 2.0)
        .child(card().child(widgets::rows(s, calculator, form, TOP)))
        .child(card().child(matrix(s, form)))
        .child(card().child(widgets::rows(s, calculator, form, HELP)))
}

pub static PANEL: Panel = Panel { slug: "galvanic_corrosion", title: "Galvanic Corrosion", fields: FIELDS, choices: CHOICES, body: Body::Custom(view), on, load, save };

