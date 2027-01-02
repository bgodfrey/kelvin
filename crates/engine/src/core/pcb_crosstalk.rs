use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::pcb::crosstalk::{Drive, between};
use crate::pcb::layer::PcbLayerId;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_net_query::{board_of, missing_net, named_net};
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope};
use super::error::refused;

pub(super) const CROSSTALK: QueryDef = QueryDef {
    name: "board.crosstalk",
    effects: &[],
    scope: ReadScope::Board,
    title: "Crosstalk",
    description: "Estimates the noise that one net's edges put on another through the tracks that run side by side, from \
                  the routed board and its stackup: length, gap, resistance, inductance and capacitance as aggressor and \
                  victim, their coupling, and the peak at the victim's receiver, the worse of the receiver at either end. \
                  It covers straight tracks on an outer layer over one poured plane; every other stretch is left out and \
                  listed in notes. The source and load values are guesses until given. spice adds a model for ngspice: subcircuit \
                  for a .subckt with pins A1 A2 B1 B2 REF, deck for a complete netlist of this estimate.",
    args: &[
        ArgDef::new("aggressor", ArgKind::Text, "The net that switches, such as CLK.").required(),
        ArgDef::new("victim", ArgKind::Text, "The net that picks up the noise, such as ADC_IN.").required(),
        ArgDef::new("volts", ArgKind::Number, "The aggressor's voltage step. Omit for 3.3."),
        ArgDef::new("rise_ns", ArgKind::Number, "The aggressor's 10 to 90 % rise time in nanoseconds. Omit for 1."),
        ArgDef::new("driver_ohm", ArgKind::Number, "The aggressor driver's output resistance. Omit for 50."),
        ArgDef::new("victim_ohm", ArgKind::Number, "The resistance that drives the victim net. Omit for 50."),
        ArgDef::new("load_ohm", ArgKind::Number, "The input resistance of each receiver. Omit for 1e6."),
        ArgDef::new("load_pf", ArgKind::Number, "The input capacitance of each receiver in picofarads. Omit for 5."),
        ArgDef::new("waveforms", ArgKind::Bool, "Include time in ns and source, receiver, reflected and quiet-line voltages in V. The reflected wave uses the first section’s single-ended reference impedance.").default("false"),
        ArgDef::new("compare_load_ohm", ArgKind::Number, "Repeat with this input resistance on both receivers. Keep the original worst-case direction and all other inputs fixed."),
        ArgDef::new("spice", ArgKind::Text, "The SPICE text to add as spice. Omit for none.").values(&["subcircuit", "deck"]),
    ],
    run: crosstalk,
};

fn crosstalk(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let (board, _) = board_of(engine)?;
    let net = |key: &str| named_net(board, args.text(key)).ok_or_else(|| missing_net(board, key, args.text(key)));
    let usual = Drive::default();
    let given = |key: &str, usual: f64| args.opt_number(key).unwrap_or(usual);
    let drive = Drive {
        volts: given("volts", usual.volts),
        rise_ns: given("rise_ns", usual.rise_ns),
        driver_ohm: given("driver_ohm", usual.driver_ohm),
        victim_ohm: given("victim_ohm", usual.victim_ohm),
        load_ohm: given("load_ohm", usual.load_ohm),
        load_pf: given("load_pf", usual.load_pf),
    };
    let found = between(board, net("aggressor")?, net("victim")?).map_err(refused)?;
    let noise = found.noise(&drive).map_err(refused)?;
    let totals = found.totals();
    let round = |value: f64, places: i32| (value * 10f64.powi(places)).round() / 10f64.powi(places);
    let place = |points: [V2; 2]| points.map(|at| [at.x, at.y]);
    let layer = |id: PcbLayerId| board.layer_name(id);
    let sections: Vec<Json> = found.sections.iter().map(|section| json!({
        "layer": layer(section.layer),
        "plane": layer(section.plane),
        "plane_net": board.net_name(section.plane_net),
        "aggressor": place(section.aggressor),
        "victim": place(section.victim),
        "length_mm": round(section.length_nm / 1e6, 3),
        "widths_mm": section.shape.width_nm.map(|width| round(width / 1e6, 4)),
        "gap_mm": round(section.shape.gap_nm / 1e6, 4),
        "height_mm": round(section.shape.height_nm / 1e6, 4),
        "epsilon_r": section.shape.epsilon_r,
    })).collect();
    let mut reply = json!({
        "noise_mv": round(noise.volts * 1e3, 2),
        "noise_percent": round(100.0 * noise.volts / drive.volts, 2),
        "receiver": if noise.same_way { "at the aggressor's far end" } else { "at the aggressor's driver end" },
        "length_mm": round(totals.length_mm, 2),
        "least_gap_mm": round(totals.least_gap_mm, 4),
        "resistance_ohm": totals.ohm.map(|ohm| round(ohm, 4)),
        "inductance_nh": totals.nanohenry.map(|nanohenry| round(nanohenry, 3)),
        "mutual_inductance_nh": round(totals.mutual_nanohenry, 3),
        "capacitance_pf": totals.picofarad.map(|picofarad| round(picofarad, 3)),
        "mutual_capacitance_pf": round(totals.mutual_picofarad, 3),
        "used": { "volts": drive.volts, "rise_ns": drive.rise_ns, "driver_ohm": drive.driver_ohm, "victim_ohm": drive.victim_ohm, "load_ohm": drive.load_ohm, "load_pf": drive.load_pf },
        "sections": sections,
        "notes": found.notes(),
    });
    let compare = args.opt_number("compare_load_ohm");
    let waveforms = args.bool("waveforms");
    if compare.is_some() || waveforms {
        let trace = |input: Drive| -> Result<Json, CommandError> {
            let mut trace = found.signal_trace(&input, noise.same_way).map_err(refused)?;
            if !waveforms {
                trace.samples.clear();
            }
            Ok(json!(trace))
        };
        reply["baseline"] = trace(drive)?;
        if let Some(load_ohm) = compare {
            reply["comparison"] = trace(Drive { load_ohm, ..drive })?;
        }
        if waveforms {
            reply["columns"] = json!(["time_ns", "source_v", "receiver_v", "reflected_v", "quiet_v"]);
        }
    }
    match args.opt_text("spice") {
        Some("subcircuit") => reply["spice"] = json!(found.subcircuit(board, &drive)),
        Some("deck") => reply["spice"] = json!(found.deck(board, &drive, &noise)),
        _ => {}
    }
    Ok(reply)
}
