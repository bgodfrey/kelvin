// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_eseries_display.cpp.

use kelvin_engine::core::Engine;
use kelvin_engine::settings::pcb_calculator_settings::PcbCalculatorSettings;
use rune::{El, col, row, text};
use serde_json::json;

use crate::calculator::form::{Body, Event, Form, Panel, ask};
use crate::calculator::help;
use crate::calculator::{Calculator, widgets};
use crate::shell::State;
use crate::theme::{radius, space, text as ty};

const E12_AT: usize = 0;
const E24_AT: usize = 12;
const E96_AT: usize = 36;
const STRIPES: usize = 4;
const STRIPE_HEIGHT: usize = 96 / STRIPES;
const CELL_W: f32 = 72.0;
const CELL_H: f32 = 22.0;

fn load_series(form: &mut Form, engine: &Engine, series: &str) {
    let out = ask(engine, "calc.eseries", json!({ "series": series, "decade_exponent": 0 })).unwrap_or_default();
    for value in out["mantissas"].as_array().into_iter().flatten() {
        form.notes.push(value.as_u64().unwrap_or(0).to_string());
    }
}

fn on(form: &mut Form, engine: &Engine, event: Event) {
    if event == Event::Init {
        form.notes.clear();
        for series in ["E12", "E24", "E96"] {
            load_series(form, engine, series);
        }
    }
}

fn load(_: &mut Form, _: &PcbCalculatorSettings) {}

fn save(_: &Form, _: &mut PcbCalculatorSettings) {}

fn column(s: &State, header: &str, cells: Vec<(String, usize)>) -> El {
    let c = &s.theme.c;
    let mut body = col().w(CELL_W).gap(1.0);
    body = body.child(row().h(CELL_H).center().child(text(header).font(ty::MICRO).color(c.ink_muted)));
    for (index, (value, span)) in cells.into_iter().enumerate() {
        let height = CELL_H * span as f32 + (span as f32 - 1.0);
        body = body.child(row().h(height).center().radius(radius::ROW).fill(if index % 2 == 0 { c.hover } else { c.well }).child(text(value).font(ty::FIGURE).color(c.ink)));
    }
    body
}

fn spanned(form: &Form, at: usize, count: usize, step: usize, span: usize) -> Vec<(String, usize)> {
    (0..count).step_by(step).map(|i| (form.note_text(at + i).to_owned(), span)).collect()
}

fn view(s: &State, _: &Calculator, form: &Form) -> El {
    let c = &s.theme.c;
    let card = || col().gap(8.0).padding(16.0).fill(c.panel).radius(radius::PANEL).border(0.5, c.edge);
    let small = row()
        .gap(1.0)
        .items_start()
        .child(column(s, "E1", vec![(form.note_text(E12_AT).to_owned(), 12)]))
        .child(column(s, "E3", spanned(form, E12_AT, 12, 4, 4)))
        .child(column(s, "E6", spanned(form, E12_AT, 12, 2, 2)))
        .child(column(s, "E12", spanned(form, E12_AT, 12, 1, 1)));
    let mut large = row().gap(CELL_W / 3.0).items_start();
    for stripe in 0..STRIPES {
        let e24: Vec<(String, usize)> = (0..24).filter(|i| (i * 4) / STRIPE_HEIGHT == stripe).map(|i| (form.note_text(E24_AT + i).to_owned(), 4)).collect();
        let first = stripe * STRIPE_HEIGHT;
        let e48: Vec<(String, usize)> = (first..first + STRIPE_HEIGHT).step_by(2).map(|i| (form.note_text(E96_AT + i).to_owned(), 2)).collect();
        let e96: Vec<(String, usize)> = (first..first + STRIPE_HEIGHT).map(|i| (form.note_text(E96_AT + i).to_owned(), 1)).collect();
        large = large.child(row().gap(1.0).items_start().child(column(s, "E24", e24)).child(column(s, "E48", e48)).child(column(s, "E96", e96)));
    }
    col().gap(space::EDGE * 2.0)
        .child(card().child(widgets::section("E1,E3,E6,E12", c)).child(small))
        .child(card().child(widgets::section("E24,E48,E96", c)).child(large))
        .child(card().child(widgets::section("Help", c)).child(col().gap(8.0).children(help::paragraphs(&help::eseries()).into_iter().map(|p| text(p).font(ty::LABEL).color(c.ink_muted).wrap()))))
}

pub static PANEL: Panel = Panel { slug: "eseries", title: "E-Series", fields: &[], choices: &[], body: Body::Custom(view), on, load, save };

