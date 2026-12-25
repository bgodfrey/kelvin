use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::calc::{
    attenuators, board_class, cable_size, coax, color_code, coplanar, coupled_microstrip, coupled_stripline, electrical_spacing_iec60664,
    electrical_spacing_ipc2221, eseries, fusing_current, galvanic_corrosion, microstrip, rect_waveguide, regulator, resistor_combination, stripline,
    track_width, transline::Synthesis, twisted_pair, via_size, wavelength,
};

use super::args::{ArgDef, ArgKind, Args};
use super::{CommandError, Engine, refused};

pub const INPUTS: &[ArgDef] = &[ArgDef::new(
    "inputs",
    ArgKind::Json,
    "An object with the inputs of the calculator in SI units (metres, hertz, ohms, radians, seconds, volts, amperes). A \
     missing input takes the value that KiCad's panel shows when it opens.",
)
.default("{}")];

pub const REQUIRED_INPUTS: &[ArgDef] = &[ArgDef::new("inputs", ArgKind::Json, "An object with the inputs of the calculator in SI units.").required()];

pub const TRANSLINE: &[ArgDef] = &[
    ArgDef::new("model", ArgKind::Text, "The transmission line model.").required().values(&[
        "microstrip",
        "coupled_microstrip",
        "stripline",
        "coupled_stripline",
        "coplanar",
        "grounded_coplanar",
        "twisted_pair",
        "coax",
        "rect_waveguide",
    ]),
    ArgDef::new("action", ArgKind::Text, "Analyse the given geometry, or synthesize the geometry that gives the given impedance.")
        .default("\"analyse\"")
        .values(&["analyse", "synthesize"]),
    ArgDef::new(
        "solve_for",
        ArgKind::Text,
        "What a synthesis solves: width or gap (coplanar), width, spacing or even_odd (coupled lines), inner_diameter or outer_diameter \
         (coax and twisted pair). Left out, width, or inner_diameter for coax and twisted pair. Analysis and the other models ignore it.",
    )
    .values(&["width", "gap", "spacing", "even_odd", "inner_diameter", "outer_diameter"]),
    ArgDef::new("inputs", ArgKind::Json, "An object of numbers in SI units (m, Hz, ohm, rad) that replace the model's defaults, such as {\"width_m\":0.0002,\"substrate_height_m\":0.0002,\"epsilon_r\":4.5}. Left out, {}. Other names are refused. Every model takes epsilon_r, rho_ohm_m, frequency_hz, mur_conductor, length_m; every model but coupled_stripline takes tan_delta. Also microstrip: substrate_height_m, cover_height_m, conductor_thickness_m, roughness_m, mur_substrate, width_m, z0_ohm, angle_rad. coupled_microstrip: substrate_height_m, cover_height_m, conductor_thickness_m, roughness_m, width_m, spacing_m, z0_even_ohm, z0_odd_ohm, angle_rad. stripline: substrate_height_m, distance_to_top_plane_m, conductor_thickness_m, width_m, z0_ohm. coupled_stripline: substrate_height_m, conductor_thickness_m, width_m, spacing_m, z0_even_ohm, z0_odd_ohm. coplanar and grounded_coplanar: substrate_height_m, conductor_thickness_m, width_m, gap_m, z0_ohm, angle_rad. twisted_pair: twists_per_m, epsilon_r_environment, inner_diameter_m, outer_diameter_m, z0_ohm, angle_rad. coax: mur_insulator, inner_diameter_m, outer_diameter_m, z0_ohm, angle_rad. rect_waveguide: mur_insulator, width_a_m, height_b_m, z0_ohm, angle_rad.").default("{}"),
];

pub const ESERIES: &[ArgDef] = &[
    ArgDef::new("series", ArgKind::Text, "The E series.").required().values(&["E1", "E3", "E6", "E12", "E24", "E48", "E96", "E192"]),
    ArgDef::new("decade_exponent", ArgKind::Integer, "The decade as a power of ten; the values are those of 10^n to 10^(n+1) ohms.").default("0"),
];

pub const BANDS: &[ArgDef] = &[ArgDef::new(
    "bands",
    ArgKind::Json,
    "The colour bands from the first digit on: Black, Brown, Red, Orange, Yellow, Green, Blue, Violet, Grey, White, Gold, Silver, \
     NoBand. Four, five, or six bands.",
)
.required()];

fn json_of(value: impl Serialize) -> Value {
    serde_json::to_value(value).expect("a calculator result serializes")
}

fn merged<I: Default + Serialize + DeserializeOwned>(given: &Value) -> Result<I, CommandError> {
    let mut base = json_of(I::default());
    match given {
        Value::Null => {}
        Value::Object(given) => {
            for (name, value) in given {
                match base.get_mut(name) {
                    Some(slot) => *slot = value.clone(),
                    None => return Err(CommandError::argument("inputs", format!("the calculator has no input named {name:?}"))),
                }
            }
        }
        other => return Err(CommandError::argument("inputs", format!("expected an object, found {other}"))),
    }
    serde_json::from_value(base).map_err(|error| CommandError::argument("inputs", error.to_string()))
}

fn required<I: DeserializeOwned>(given: &Value) -> Result<I, CommandError> {
    serde_json::from_value(given.clone()).map_err(|error| CommandError::argument("inputs", error.to_string()))
}

pub fn via_size(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    Ok(json_of(via_size::calculate(&merged(args.json("inputs"))?)))
}

pub fn track_width(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    Ok(json_of(track_width::calculate(&merged(args.json("inputs"))?)))
}

pub fn fusing_current(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    fusing_current::calculate(&merged(args.json("inputs"))?).map(json_of).map_err(refused)
}

pub fn cable_size(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    Ok(json_of(cable_size::calculate(&merged(args.json("inputs"))?)))
}

pub fn wavelength(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    wavelength::calculate(&merged(args.json("inputs"))?).map(json_of).map_err(refused)
}

pub fn attenuator(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    Ok(json_of(attenuators::calculate(&merged(args.json("inputs"))?)))
}

pub fn regulator(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    regulator::calculate(&merged(args.json("inputs"))?).map(json_of).map_err(refused)
}

pub fn resistor_combination(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    resistor_combination::find_combinations(&required(args.json("inputs"))?).map(json_of).map_err(refused)
}

pub fn spacing_ipc2221(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    #[derive(serde::Deserialize)]
    struct Input {
        voltage_v: f64,
    }
    let Input { voltage_v } = required(args.json("inputs"))?;
    let cases = [
        ("B1InternalConductors", electrical_spacing_ipc2221::Ipc2221Case::B1InternalConductors),
        ("B2ExternalUncoatedBelow3050m", electrical_spacing_ipc2221::Ipc2221Case::B2ExternalUncoatedBelow3050m),
        ("B3ExternalUncoatedAbove3050m", electrical_spacing_ipc2221::Ipc2221Case::B3ExternalUncoatedAbove3050m),
        ("B4ExternalPermanentPolymerCoating", electrical_spacing_ipc2221::Ipc2221Case::B4ExternalPermanentPolymerCoating),
        ("A5ExternalConformalCoating", electrical_spacing_ipc2221::Ipc2221Case::A5ExternalConformalCoating),
        ("A6ComponentLeadUncoated", electrical_spacing_ipc2221::Ipc2221Case::A6ComponentLeadUncoated),
        ("A7ComponentLeadConformalCoating", electrical_spacing_ipc2221::Ipc2221Case::A7ComponentLeadConformalCoating),
    ];
    let spacing: Map<String, Value> = cases.iter().map(|(name, case)| ((*name).to_string(), json!(electrical_spacing_ipc2221::minimum_spacing_m(voltage_v, *case)))).collect();
    Ok(json!({ "minimum_spacing_m": spacing }))
}

pub fn spacing_iec60664(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    #[derive(serde::Deserialize)]
    struct Rated {
        overvoltage_category: electrical_spacing_iec60664::OvervoltageCategory,
        rated_voltage_v: f64,
    }
    match args.json("inputs").get("overvoltage_category") {
        Some(_) => {
            let Rated { overvoltage_category, rated_voltage_v } = required(args.json("inputs"))?;
            Ok(json!({ "rated_impulse_withstand_voltage_v": electrical_spacing_iec60664::rated_impulse_withstand_voltage_v(overvoltage_category, rated_voltage_v) }))
        }
        None => {
            let input: electrical_spacing_iec60664::Iec60664Input = required(args.json("inputs"))?;
            Ok(json_of(electrical_spacing_iec60664::compute(&input)))
        }
    }
}

pub fn eseries(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let series: eseries::ESeries = serde_json::from_value(json!(args.text("series"))).map_err(refused)?;
    let exponent = i32::try_from(args.int("decade_exponent")).map_err(|_| CommandError::bad_argument("decade_exponent", "out of range"))?;
    Ok(json!({ "values_ohm": eseries::eseries_in_decade(series, exponent), "mantissas": eseries::eseries_values(series) }))
}

pub fn color_code(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let bands: Vec<color_code::Band> = required(args.json("bands"))?;
    color_code::decode(&bands).map(json_of).map_err(refused)
}

pub fn board_class(_: &Engine, _: &Args) -> Result<Value, CommandError> {
    Ok(json!({ "classes": board_class::board_classes() }))
}

pub fn galvanic_corrosion(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let threshold_mv = match args.json("inputs").get("threshold_mv") {
        None => 0.0,
        Some(value) => value.as_f64().ok_or_else(|| CommandError::bad_argument("inputs", "threshold_mv is a number in millivolts"))?,
    };
    let entries = &galvanic_corrosion::CORROSION_ENTRIES;
    let cells: Vec<Vec<Value>> =
        entries.iter().map(|row| entries.iter().map(|column| json_of(galvanic_corrosion::corrosion_cell(row, column, threshold_mv))).collect()).collect();
    Ok(json!({ "entries": entries.as_slice(), "cells": cells }))
}

fn pair<O: Serialize>(synthesis: Synthesis<O>) -> Value {
    json!({ "converged": synthesis.converged, "result": synthesis.result })
}

fn solved(output: impl Serialize) -> Value {
    json!({ "converged": true, "result": output })
}

fn unsupported(model: &str, solve_for: &str) -> CommandError {
    CommandError::argument("solve_for", format!("A synthesis of {model} cannot solve for the {}", solve_for.replace('_', " ")))
}

pub fn transline(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let model = args.text("model");
    let synthesize = args.text("action") == "synthesize";
    let solve_for = args.opt_text("solve_for");
    let inputs = args.json("inputs");
    match (model, synthesize) {
        ("microstrip", false) => Ok(solved(microstrip::analyse(&merged(inputs)?))),
        ("microstrip", true) => Ok(pair(microstrip::synthesize(&merged(inputs)?))),
        ("stripline", false) => Ok(solved(stripline::analyse(&merged(inputs)?))),
        ("stripline", true) => Ok(pair(stripline::synthesize(&merged(inputs)?))),
        ("coupled_microstrip", false) => Ok(solved(coupled_microstrip::analyse(&merged(inputs)?))),
        ("coupled_microstrip", true) => {
            let target = coupled_target(model, solve_for)?;
            Ok(pair(coupled_microstrip::synthesize(&merged(inputs)?, target)))
        }
        ("coupled_stripline", false) => Ok(solved(coupled_stripline::analyse(&merged(inputs)?))),
        ("coupled_stripline", true) => {
            let target = coupled_target(model, solve_for)?;
            Ok(pair(coupled_stripline::synthesize(&merged(inputs)?, target)))
        }
        ("coplanar" | "grounded_coplanar", _) => {
            let mut input: coplanar::CoplanarInput = merged(inputs)?;
            input.back_metal = model == "grounded_coplanar";
            if !synthesize {
                return Ok(solved(coplanar::analyse(&input)));
            }
            let solve = match solve_for.unwrap_or("width") {
                "width" => coplanar::CoplanarSolveFor::Width,
                "gap" => coplanar::CoplanarSolveFor::Gap,
                other => return Err(unsupported(model, other)),
            };
            Ok(pair(coplanar::synthesize(&input, solve)))
        }
        ("twisted_pair", false) => Ok(solved(twisted_pair::analyse(&merged(inputs)?))),
        ("twisted_pair", true) => {
            let solve = match solve_for.unwrap_or("inner_diameter") {
                "inner_diameter" => twisted_pair::TwistedPairSolveFor::InnerDiameter,
                "outer_diameter" => twisted_pair::TwistedPairSolveFor::OuterDiameter,
                other => return Err(unsupported(model, other)),
            };
            Ok(pair(twisted_pair::synthesize(&merged(inputs)?, solve)))
        }
        ("coax", false) => Ok(solved(coax::analyse(&merged(inputs)?))),
        ("coax", true) => {
            let solve = match solve_for.unwrap_or("inner_diameter") {
                "inner_diameter" => coax::CoaxSolveFor::InnerDiameter,
                "outer_diameter" => coax::CoaxSolveFor::OuterDiameter,
                other => return Err(unsupported(model, other)),
            };
            Ok(solved(coax::synthesize(&merged(inputs)?, solve)))
        }
        ("rect_waveguide", false) => Ok(solved(rect_waveguide::analyse(&merged(inputs)?))),
        ("rect_waveguide", true) => Ok(solved(rect_waveguide::synthesize(&merged(inputs)?))),
        _ => unreachable!("the model is one of the listed values"),
    }
}

fn coupled_target(model: &str, solve_for: Option<&str>) -> Result<coupled_microstrip::SynthesisTarget, CommandError> {
    match solve_for.unwrap_or("width") {
        "width" => Ok(coupled_microstrip::SynthesisTarget::FixSpacing),
        "spacing" => Ok(coupled_microstrip::SynthesisTarget::FixWidth),
        "even_odd" => Ok(coupled_microstrip::SynthesisTarget::EvenAndOdd),
        other => Err(unsupported(model, other)),
    }
}
