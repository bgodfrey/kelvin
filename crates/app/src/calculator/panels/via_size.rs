// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_via_size.cpp.

use kelvin_engine::core::Engine;
use kelvin_engine::settings::pcb_calculator_settings::PcbCalculatorSettings;
use serde_json::json;

use crate::calculator::form::{Access, Body, Event, FieldSpec, Form, Panel, Row, ask, number};
use crate::calculator::format::g;
use crate::calculator::lists::{DIELECTRIC_CONSTANTS, RESISTIVITIES};
use crate::calculator::units::Units;

const HOLE: usize = 0;
const PLATING: usize = 1;
const LENGTH: usize = 2;
const PAD: usize = 3;
const CLEARANCE: usize = 4;
const IMPEDANCE: usize = 5;
const CURRENT: usize = 6;
const RESISTIVITY: usize = 7;
const PERMITTIVITY: usize = 8;
const TEMPERATURE: usize = 9;
const RISE_TIME: usize = 10;
const RESISTANCE: usize = 11;
const DROP: usize = 12;
const LOSS: usize = 13;
const AMPACITY: usize = 14;
const THERMAL: usize = 15;
const CAPACITANCE: usize = 16;
const DEGRADATION: usize = 17;
const INDUCTANCE: usize = 18;
const REACTANCE: usize = 19;
const RESET: usize = 0;

const FIELDS: &[FieldSpec] = &[
    FieldSpec::input("Finished hole diameter (D):", "", Units::Length, "0.4"),
    FieldSpec::input("Plating thickness (T):", "", Units::Length, "0.035"),
    FieldSpec::input("Via length:", "Via length is the board thickness for through hole vias", Units::Length, "1.6"),
    FieldSpec::input("Via pad diameter:", "Diameter of pad surrounding via (annular ring)", Units::Length, "0.6"),
    FieldSpec::input("Clearance hole diameter:", "Diameter of clearance hole in ground plane(s)", Units::Length, "1.0"),
    FieldSpec::input("Z0:", "Characteristic impedance of conductor", Units::Resistor, "50"),
    FieldSpec::input("Applied current:", "", Units::Fixed, "1").suffix("A"),
    FieldSpec::input("Plating resistivity:", "Specific resistance in ohms * meters", Units::Fixed, "1.72e-8").suffix("\u{3a9}\u{b7}m"),
    FieldSpec::input("Substrate relative permittivity:", "Relative dielectric constant (epsilon r)", Units::Fixed, "4.5"),
    FieldSpec::input("Temperature rise:", "Maximum acceptable rise in temperature", Units::Fixed, "10").suffix("\u{b0}C"),
    FieldSpec::input("Pulse rise time:", "Pulse rise time to calculate reactance", Units::Fixed, "1").suffix("ns"),
    FieldSpec::output("Resistance:", "", Units::Fixed).suffix("\u{3a9}"),
    FieldSpec::output("Voltage drop:", "", Units::Fixed).suffix("V"),
    FieldSpec::output("Power loss:", "", Units::Fixed).suffix("W"),
    FieldSpec::output("Estimated ampacity:", "Based on temperature rise", Units::Fixed).suffix("A"),
    FieldSpec::output("Thermal resistance:", "Using thermal conductivity value 401 Watts/(meter-Kelvin)", Units::Fixed).suffix("\u{b0}C/W"),
    FieldSpec::output("Capacitance:", "", Units::Fixed).suffix("pF"),
    FieldSpec::output("Rise time degradation:", "Rise time degradation for given Z0 and calculated capacitance", Units::Fixed).suffix("ps"),
    FieldSpec::output("Inductance:", "", Units::Fixed).suffix("nH"),
    FieldSpec::output("Reactance:", "Inductive reactance for given rise time and calculated inductance", Units::Fixed).suffix("\u{3a9}"),
];

fn warning(form: &Form) -> String {
    if form.abs_si(CLEARANCE) <= form.abs_si(PAD) {
        "Warning:\nVia pad diameter >= Clearance hole diameter.\nSome parameters cannot be calculated for a via inside a copper zone.".into()
    } else {
        String::new()
    }
}

const ROWS: &[&[Row]] = &[
    &[
        Row::Section("Parameters"),
        Row::Field(HOLE),
        Row::Field(PLATING),
        Row::Field(LENGTH),
        Row::Field(PAD),
        Row::Field(CLEARANCE),
        Row::Field(IMPEDANCE),
        Row::Field(CURRENT),
        Row::Pick { field: RESISTIVITY, list: RESISTIVITIES, title: "Electrical Resistivity in Ohm*m" },
        Row::Pick { field: PERMITTIVITY, list: DIELECTRIC_CONSTANTS, title: "Relative Dielectric Constants" },
        Row::Field(TEMPERATURE),
        Row::Field(RISE_TIME),
        Row::Note(warning),
    ],
    &[
        Row::Section("Results"),
        Row::Field(RESISTANCE),
        Row::Field(DROP),
        Row::Field(LOSS),
        Row::Field(THERMAL),
        Row::Field(AMPACITY),
        Row::Field(CAPACITANCE),
        Row::Field(DEGRADATION),
        Row::Field(INDUCTANCE),
        Row::Field(REACTANCE),
        Row::Gap,
        Row::Button { label: "Reset to Defaults", id: RESET },
    ],
];

fn calculate(form: &mut Form, engine: &Engine) {
    let inputs = json!({
        "hole_diameter_m": form.abs_si(HOLE),
        "plating_thickness_m": form.abs_si(PLATING),
        "via_length_m": form.abs_si(LENGTH),
        "pad_diameter_m": form.abs_si(PAD),
        "clearance_diameter_m": form.abs_si(CLEARANCE),
        "characteristic_impedance_ohm": form.abs_si(IMPEDANCE),
        "applied_current_a": form.number(CURRENT).abs(),
        "plating_resistivity_ohm_m": form.number(RESISTIVITY).abs(),
        "relative_permittivity": form.number(PERMITTIVITY).abs(),
        "temperature_rise_c": form.number(TEMPERATURE).abs(),
        "pulse_rise_time_ns": form.number(RISE_TIME).abs(),
    });
    let Ok(out) = ask(engine, "calc.via_size", json!({ "inputs": inputs })) else { return };
    for (field, key) in [
        (RESISTANCE, "resistance_ohm"),
        (DROP, "voltage_drop_v"),
        (LOSS, "power_loss_w"),
        (AMPACITY, "estimated_ampacity_a"),
        (THERMAL, "thermal_resistance_c_per_w"),
        (CAPACITANCE, "capacitance_pf"),
        (DEGRADATION, "rise_time_degradation_ps"),
        (INDUCTANCE, "inductance_nh"),
        (REACTANCE, "reactance_ohm"),
    ] {
        form.set_text(field, g(number(&out[key])));
    }
}

fn on(form: &mut Form, engine: &Engine, event: Event) {
    match event {
        Event::Press(RESET) => form.reset(),
        Event::Edit(field) if form.panel.fields[field].access == Access::Output => return,
        _ => {}
    }
    calculate(form, engine);
}

fn load(form: &mut Form, s: &PcbCalculatorSettings) {
    let units = [s.via_size_hole_diameter_units, s.via_size_thickness_units, s.via_size_length_units, s.via_size_pad_diameter_units, s.via_size_clearance_diameter_units, s.via_size_characteristic_impedance_units];
    let texts = [
        &s.via_size_hole_diameter,
        &s.via_size_thickness,
        &s.via_size_length,
        &s.via_size_pad_diameter,
        &s.via_size_clearance_diameter,
        &s.via_size_characteristic_impedance,
        &s.via_size_applied_current,
        &s.via_size_plating_resistivity,
        &s.via_size_permittivity,
        &s.via_size_temp_rise,
        &s.via_size_pulse_rise_time,
    ];
    for (field, text) in texts.into_iter().enumerate() {
        form.set_text(field, text);
    }
    for (field, unit) in units.into_iter().enumerate() {
        form.fields[field].unit = usize::try_from(unit).unwrap_or(0);
    }
}

fn save(form: &Form, s: &mut PcbCalculatorSettings) {
    let unit = |field: usize| form.fields[field].unit as i32;
    let text = |field: usize| form.text(field).to_owned();
    s.via_size_hole_diameter = text(HOLE);
    s.via_size_hole_diameter_units = unit(HOLE);
    s.via_size_thickness = text(PLATING);
    s.via_size_thickness_units = unit(PLATING);
    s.via_size_length = text(LENGTH);
    s.via_size_length_units = unit(LENGTH);
    s.via_size_pad_diameter = text(PAD);
    s.via_size_pad_diameter_units = unit(PAD);
    s.via_size_clearance_diameter = text(CLEARANCE);
    s.via_size_clearance_diameter_units = unit(CLEARANCE);
    s.via_size_characteristic_impedance = text(IMPEDANCE);
    s.via_size_characteristic_impedance_units = unit(IMPEDANCE);
    s.via_size_applied_current = text(CURRENT);
    s.via_size_plating_resistivity = text(RESISTIVITY);
    s.via_size_permittivity = text(PERMITTIVITY);
    s.via_size_temp_rise = text(TEMPERATURE);
    s.via_size_pulse_rise_time = text(RISE_TIME);
}

pub static PANEL: Panel = Panel { slug: "via_size", title: "Via Size", fields: FIELDS, choices: &[], body: Body::Rows(ROWS), on, load, save };

