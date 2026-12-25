// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp.

use crate::shell::chrome::Cut;
use kelvin_engine::core::Engine;
use kelvin_engine::settings::pcb_calculator_settings::PcbCalculatorSettings;
use rune::{El, col, el, row, text};
use serde_json::json;

use crate::calculator::form::{Body, ChoiceSpec, Event, FieldSpec, Form, Panel, Row, ask, number};
use crate::calculator::format::{double_from_string, g};
use crate::calculator::units::Units;
use crate::calculator::{Calculator, widgets};
use crate::shell::State;
use crate::theme::{radius, space, text as ty};

const VOLTAGE: usize = 0;
const UNIT: usize = 0;
const UPDATE: usize = 0;
const CLASS_COUNT: usize = 10;
const VALUE_COUNT: usize = 7;
const UPPER_LIMITS: [f64; CLASS_COUNT - 1] = [15.0, 30.0, 50.0, 100.0, 150.0, 170.0, 250.0, 300.0, 500.0];
const CASES: [&str; VALUE_COUNT] = [
    "B1InternalConductors",
    "B2ExternalUncoatedBelow3050m",
    "B3ExternalUncoatedAbove3050m",
    "B4ExternalPermanentPolymerCoating",
    "A5ExternalConformalCoating",
    "A6ComponentLeadUncoated",
    "A7ComponentLeadConformalCoating",
];
const COLUMN_LABELS: [&str; VALUE_COUNT] = ["B1", "B2", "B3", "B4", "A5", "A6", "A7"];
const ROW_LABELS: [&str; CLASS_COUNT] = ["0 .. 15 V", "16 .. 30 V", "31 .. 50 V", "51 .. 100 V", "101 .. 150 V", "151 .. 170 V", "171 .. 250 V", "251 .. 300 V", "301 .. 500 V", " > 500 V"];
const LEGEND: &str = "*  B1 - Internal Conductors\n*  B2 - External Conductors, uncoated, sea level to 3050 m\n*  B3 - External Conductors, uncoated, over 3050 m\n*  B4 - External Conductors, with permanent polymer coating (any elevation)\n*  A5 - External Conductors, with conformal coating over assembly (any elevation)\n*  A6 - External Component lead/termination, uncoated\n*  A7 - External Component lead termination, with conformal coating (any elevation)";
const CELL_W: f32 = 84.0;
const ROW_LABEL_W: f32 = 104.0;

const FIELDS: &[FieldSpec] = &[FieldSpec::input("Voltage > 500 V:", "", Units::Fixed, "500").suffix("V")];

const CHOICES: &[ChoiceSpec] = &[ChoiceSpec { label: "Unit:", tip: "", options: &["mm", "um", "cm", "mil", "inch"], default: 0 }];

const TOP: &[Row] = &[Row::Choice(UNIT), Row::Field(VOLTAGE), Row::Gap, Row::Button { label: "Update Values", id: UPDATE }];

fn update(form: &mut Form, engine: &Engine) {
    let typed = form.text(VOLTAGE);
    let mut voltage = if typed.is_empty() { 500.0 } else { double_from_string(&typed) };
    if voltage < 500.0 || voltage.is_nan() {
        voltage = 500.0;
    }
    form.set_text(VOLTAGE, g(voltage));
    let scale = Units::Length.scale(form.choices[UNIT]);
    form.notes.clear();
    for limit in UPPER_LIMITS.iter().chain(std::iter::once(&voltage)) {
        let out = ask(engine, "calc.spacing_ipc2221", json!({ "inputs": { "voltage_v": limit } })).unwrap_or_default();
        for case in CASES {
            form.notes.push(g(number(&out["minimum_spacing_m"][case]) / scale));
        }
    }
}

fn on(form: &mut Form, engine: &Engine, event: Event) {
    if matches!(event, Event::Init | Event::Choice(_) | Event::Press(_)) {
        update(form, engine);
    }
}

fn load(form: &mut Form, s: &PcbCalculatorSettings) {
    form.choices[UNIT] = usize::try_from(s.electrical_spacing_units).unwrap_or(0).min(Units::Length.labels().len() - 1);
    form.set_text(VOLTAGE, &s.electrical_spacing_voltage);
}

fn save(form: &Form, s: &mut PcbCalculatorSettings) {
    s.electrical_spacing_units = form.choices[UNIT] as i32;
    s.electrical_spacing_voltage = form.text(VOLTAGE).to_owned();
}

fn cell(content: String, width: f32, strong: bool, s: &State) -> El {
    let c = &s.theme.c;
    row().w(width)
        .h(space::ROW_H)
        .px(8.0)
        .items_center()
        .child(Cut::Tail.text(content).font(if strong { ty::LABEL_STRONG } else { ty::FIGURE }).color(if strong { c.ink_muted } else { c.ink }))
}

fn view(s: &State, calculator: &Calculator, form: &Form) -> El {
    let c = &s.theme.c;
    let card = || col().gap(2.0).padding(16.0).fill(c.panel).radius(radius::PANEL).border(0.5, c.edge);
    let mut header = row().child(cell(String::new(), ROW_LABEL_W, true, s));
    for label in COLUMN_LABELS {
        header = header.child(cell(label.to_owned(), CELL_W, true, s));
    }
    let mut table = card().child(widgets::section("Minimal spacing (IPC 2221)", c)).child(header);
    for (index, label) in ROW_LABELS.iter().enumerate() {
        let mut line = row().child(cell((*label).to_owned(), ROW_LABEL_W, true, s));
        for column in 0..VALUE_COUNT {
            line = line.child(cell(form.note_text(index * VALUE_COUNT + column).to_owned(), CELL_W, false, s));
        }
        table = table.child(line);
    }
    let legend = card().child(text("Note: Values are minimal values (from IPC 2221)").font(ty::LABEL).color(c.ink_muted)).child(el().h(space::ROW_PAD)).child(text(LEGEND).font(ty::LABEL).color(c.ink_muted).wrap());
    col().gap(space::EDGE * 2.0).child(card().child(widgets::rows(s, calculator, form, TOP))).child(table).child(legend)
}

pub static PANEL: Panel = Panel {
    slug: "electrical_spacing_ipc2221",
    title: "Electrical Spacing (IPC 2221)",
    fields: FIELDS,
    choices: CHOICES,
    body: Body::Custom(view),
    on,
    load,
    save,
};
