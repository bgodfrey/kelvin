// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_track_width.cpp.

use kelvin_engine::core::Engine;
use kelvin_engine::settings::pcb_calculator_settings::PcbCalculatorSettings;
use serde_json::{Value, json};

use crate::calculator::form::{Body, Event, FieldSpec, Form, Panel, Row, ask, number};
use crate::calculator::format::g;
use crate::calculator::help;
use crate::calculator::units::Units;

const CURRENT: usize = 0;
const DELTA_T: usize = 1;
const LENGTH: usize = 2;
const RESISTIVITY: usize = 3;
const EXT_WIDTH: usize = 4;
const EXT_THICKNESS: usize = 5;
const INT_WIDTH: usize = 6;
const INT_THICKNESS: usize = 7;
const EXT_AREA: usize = 8;
const EXT_RESISTANCE: usize = 9;
const EXT_DROP: usize = 10;
const EXT_LOSS: usize = 11;
const INT_AREA: usize = 12;
const INT_RESISTANCE: usize = 13;
const INT_DROP: usize = 14;
const INT_LOSS: usize = 15;
const RESET: usize = 0;
const COPPER_RESISTIVITY: &str = "1.72e-8";

const FIELDS: &[FieldSpec] = &[
    FieldSpec::input("Current (I):", "", Units::Fixed, "1").suffix("A"),
    FieldSpec::input("Temperature rise (\u{394}T):", "", Units::Fixed, "10").suffix("\u{b0}C"),
    FieldSpec::input("Conductor length:", "", Units::Length, "20"),
    FieldSpec::output("Copper resistivity:", "", Units::Fixed).suffix("\u{3a9}\u{b7}m"),
    FieldSpec::input("Track width (W):", "", Units::Length, "0.2"),
    FieldSpec::input("Track thickness (H):", "", Units::Thickness, "35"),
    FieldSpec::input("Track width (W):", "", Units::Length, "0.2"),
    FieldSpec::input("Track thickness (H):", "", Units::Thickness, "35"),
    FieldSpec::output("Cross-section area:", "", Units::Fixed),
    FieldSpec::output("Resistance:", "", Units::Fixed).suffix("\u{3a9}"),
    FieldSpec::output("Voltage drop:", "", Units::Fixed).suffix("V"),
    FieldSpec::output("Power loss:", "", Units::Fixed).suffix("W"),
    FieldSpec::output("Cross-section area:", "", Units::Fixed),
    FieldSpec::output("Resistance:", "", Units::Fixed).suffix("\u{3a9}"),
    FieldSpec::output("Voltage drop:", "", Units::Fixed).suffix("V"),
    FieldSpec::output("Power loss:", "", Units::Fixed).suffix("W"),
];

const ROWS: &[&[Row]] = &[
    &[
        Row::Section("Parameters"),
        Row::Field(CURRENT),
        Row::Field(DELTA_T),
        Row::Field(LENGTH),
        Row::Field(RESISTIVITY),
        Row::Gap,
        Row::Help(help::track_width),
        Row::Gap,
        Row::Button { label: "Reset to Defaults", id: RESET },
    ],
    &[
        Row::Section("External Layer Tracks"),
        Row::Field(EXT_WIDTH),
        Row::Field(EXT_THICKNESS),
        Row::Field(EXT_AREA),
        Row::Field(EXT_RESISTANCE),
        Row::Field(EXT_DROP),
        Row::Field(EXT_LOSS),
        Row::Gap,
        Row::Section("Internal Layer Tracks"),
        Row::Field(INT_WIDTH),
        Row::Field(INT_THICKNESS),
        Row::Field(INT_AREA),
        Row::Field(INT_RESISTANCE),
        Row::Field(INT_DROP),
        Row::Field(INT_LOSS),
    ],
];

fn calculate(form: &mut Form, engine: &Engine) {
    let master = form.master.unwrap_or(CURRENT);
    let inputs = json!({
        "master": match master { EXT_WIDTH => "ExternalWidth", INT_WIDTH => "InternalWidth", _ => "Current" },
        "current_a": form.number(CURRENT).abs(),
        "external_width_m": form.abs_si(EXT_WIDTH),
        "internal_width_m": form.abs_si(INT_WIDTH),
        "external_thickness_m": form.abs_si(EXT_THICKNESS),
        "internal_thickness_m": form.abs_si(INT_THICKNESS),
        "temperature_rise_c": form.number(DELTA_T).abs(),
        "length_m": form.abs_si(LENGTH),
        "resistivity_ohm_m": form.number(RESISTIVITY).abs(),
    });
    let Ok(out) = ask(engine, "calc.track_width", json!({ "inputs": inputs })) else { return };
    if master != CURRENT {
        form.set_text(CURRENT, g(number(&out["current_a"])));
    }
    for (layer, key, width, area, resistance, drop, loss) in
        [(EXT_WIDTH, "external", EXT_WIDTH, EXT_AREA, EXT_RESISTANCE, EXT_DROP, EXT_LOSS), (INT_WIDTH, "internal", INT_WIDTH, INT_AREA, INT_RESISTANCE, INT_DROP, INT_LOSS)]
    {
        let result: &Value = &out[key];
        if master != layer {
            form.put(width, number(&result["width_m"]));
        }
        let scale = Units::Length.scale(form.fields[width].unit);
        form.set_text(area, g(number(&result["area_m2"]) / (scale * scale)));
        form.suffixes[area] = Some(format!("{}\u{b2}", Units::Length.labels()[form.fields[width].unit]));
        form.set_text(resistance, g(number(&result["resistance_ohm"])));
        form.set_text(drop, g(number(&result["voltage_drop_v"])));
        form.set_text(loss, g(number(&result["power_loss_w"])));
    }
}

fn on(form: &mut Form, engine: &Engine, event: Event) {
    match event {
        Event::Edit(field @ (CURRENT | EXT_WIDTH | INT_WIDTH)) => form.master = Some(field),
        Event::Press(RESET) => {
            form.reset();
            form.master = None;
            form.set_text(RESISTIVITY, COPPER_RESISTIVITY);
            form.fields[EXT_THICKNESS].unit = 1;
            form.fields[INT_THICKNESS].unit = 1;
        }
        _ => {}
    }
    calculate(form, engine);
}

fn load(form: &mut Form, s: &PcbCalculatorSettings) {
    let texts = [(CURRENT, &s.track_width_current), (DELTA_T, &s.track_width_delta_tc), (LENGTH, &s.track_width_track_len), (EXT_WIDTH, &s.track_width_ext_track_width), (EXT_THICKNESS, &s.track_width_ext_track_thickness), (INT_WIDTH, &s.track_width_int_track_width), (INT_THICKNESS, &s.track_width_int_track_thickness)];
    for (field, text) in texts {
        form.set_text(field, text);
    }
    form.set_text(RESISTIVITY, COPPER_RESISTIVITY);
    let units = [(LENGTH, s.track_width_track_len_units), (EXT_WIDTH, s.track_width_ext_track_width_units), (EXT_THICKNESS, s.track_width_ext_track_thickness_units), (INT_WIDTH, s.track_width_int_track_width_units), (INT_THICKNESS, s.track_width_int_track_thickness_units)];
    for (field, unit) in units {
        form.fields[field].unit = usize::try_from(unit).unwrap_or(0);
    }
}

fn save(form: &Form, s: &mut PcbCalculatorSettings) {
    let unit = |field: usize| form.fields[field].unit as i32;
    let text = |field: usize| form.text(field).to_owned();
    s.track_width_current = text(CURRENT);
    s.track_width_delta_tc = text(DELTA_T);
    s.track_width_track_len = text(LENGTH);
    s.track_width_track_len_units = unit(LENGTH);
    s.track_width_resistivity = text(RESISTIVITY);
    s.track_width_ext_track_width = text(EXT_WIDTH);
    s.track_width_ext_track_width_units = unit(EXT_WIDTH);
    s.track_width_ext_track_thickness = text(EXT_THICKNESS);
    s.track_width_ext_track_thickness_units = unit(EXT_THICKNESS);
    s.track_width_int_track_width = text(INT_WIDTH);
    s.track_width_int_track_width_units = unit(INT_WIDTH);
    s.track_width_int_track_thickness = text(INT_THICKNESS);
    s.track_width_int_track_thickness_units = unit(INT_THICKNESS);
}

pub static PANEL: Panel = Panel { slug: "track_width", title: "Track Width", fields: FIELDS, choices: &[], body: Body::Rows(ROWS), on, load, save };
