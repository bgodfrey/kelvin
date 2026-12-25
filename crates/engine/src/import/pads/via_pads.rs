use std::path::Path;

use serde_json::{Value, json};

use crate::core::{Call, Engine};
use crate::pcb::layer::F_CU;
use crate::pcb::track::BoardTrack;

use super::parser::Parser;
use super::parser_types::UnitType;
use super::unit_converter::{BASIC_TO_NM, INCHES_TO_NM, MILS_TO_NM, MM_TO_NM};

const PLANE_SHAPES: [&str; 4] = ["RA", "SA", "RT", "ST"];

pub fn give_vias_their_own_pads(engine: &mut Engine, source: &Path) -> Result<Vec<Value>, String> {
    let mut parser = Parser::new();
    parser.parse(&std::fs::read(source).map_err(|error| error.to_string())?)?;
    let unit = match parser.parameters.units {
        _ if parser.is_basic_units => BASIC_TO_NM,
        UnitType::Mils => MILS_TO_NM,
        UnitType::Metric => MM_TO_NM,
        UnitType::Inches => INCHES_TO_NM,
    };
    let nanometres = |value: f64| (value * unit).round() as i32;
    let mut calls = Vec::new();
    let mut told = Vec::new();
    for (name, def) in &parser.via_defs {
        let own = def.stack.iter().filter(|layer| layer.layer != 0 && layer.layer <= parser.parameters.layer_count && !PLANE_SHAPES.contains(&layer.shape.as_str())).map(|layer| layer.size_a).fold(0.0, f64::max);
        let (came_in, own, drill) = (nanometres(def.size), nanometres(own), nanometres(def.drill));
        if own <= drill || own >= came_in {
            continue;
        }
        let Some((_, board)) = &engine.design().board else { break };
        let vias: Vec<String> = board
            .tracks
            .iter()
            .filter_map(|track| match track {
                BoardTrack::Via(via) if via.padstack.copper_layer(F_CU).shape.size.x == came_in && via.padstack.drill.size.x == drill => Some(via.uuid.to_string()),
                _ => None,
            })
            .collect();
        if !vias.is_empty() {
            let mm = |value: i32| f64::from(value) / 1e6;
            told.push(json!(format!("{} vias of {name}: pad {} mm as in the source, not the {} mm clearance ring of its planes", vias.len(), mm(own), mm(came_in))));
            calls.push(Call { command: "board_item.set_track_via_properties".to_owned(), args: json!({ "selection": vias, "diameter": own }) });
        }
    }
    if !calls.is_empty() {
        engine.apply_without_undo(&calls).map_err(|error| error.error.to_string())?;
        engine.save().map_err(|error| error.to_string())?;
    }
    Ok(told)
}
