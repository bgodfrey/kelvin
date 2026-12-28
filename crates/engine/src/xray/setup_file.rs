use serde_json::{Value, json};

use crate::pcb::board::Board;

use super::guess::guess_setup_with;
use super::schematic::Schematic;
use super::setup::{Load, Setup};

const SECTIONS: [(&str, &str); 3] = [("supplies", "volts"), ("loads", "amps"), ("links", "ohms")];

fn key_of(section: &str, entry: &Value) -> Value {
    match section {
        "supplies" => entry["pins"][0].clone(),
        "loads" => entry["pin"].clone(),
        _ => entry["part"].clone(),
    }
}

pub fn to_file(setup: &Setup) -> Result<String, serde_json::Error> {
    let mut value = serde_json::to_value(setup)?;
    if let Some(loads) = value["loads"].as_array_mut() {
        loads.retain(|load| !(load["guessed"] == true && load["amps"].as_f64().is_some_and(|amps| amps < 0.0)));
    }
    for (section, unit) in SECTIONS {
        for entry in value[section].as_array_mut().into_iter().flatten() {
            if let Some(object) = entry.as_object_mut()
                && object.remove("guessed").is_some()
            {
                object.remove("reason");
                object.insert(unit.to_string(), Value::Null);
                object.insert("source".to_string(), json!(""));
            }
        }
    }
    Ok(format!("{}\n", serde_json::to_string_pretty(&value)?))
}

pub fn from_file(text: &str, board: &Board, schematic: &Schematic) -> Result<Setup, String> {
    let mut value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let guess = serde_json::to_value(guess_setup_with(board, schematic, &[])?).map_err(|error| error.to_string())?;
    let mut blank = false;
    for (section, unit) in SECTIONS {
        for entry in value.get_mut(section).and_then(Value::as_array_mut).into_iter().flatten() {
            if !entry.get(unit).is_some_and(Value::is_null) {
                continue;
            }
            let key = key_of(section, entry);
            let found = guess[section].as_array().into_iter().flatten().find(|other| key_of(section, other) == key && other["guessed"] == true);
            let found = found.ok_or_else(|| format!("{unit} is blank for {key}, and there is nothing to assume for it"))?;
            blank = true;
            for name in [unit, "guessed", "reason"] {
                entry[name] = found[name].clone();
            }
        }
    }
    let mut setup: Setup = serde_json::from_value(value).map_err(|error| error.to_string())?;
    if blank || setup.loads.iter().all(|load| load.amps >= 0.0) {
        add_returns(&mut setup, &guess_setup_with(board, schematic, &[])?);
    }
    Ok(setup)
}

fn add_returns(setup: &mut Setup, guess: &Setup) {
    let returns: Vec<&Load> = guess.loads.iter().filter(|load| load.amps < 0.0).collect();
    let mut added = Vec::new();
    for back in &returns {
        let part = &back.pin.reference;
        if setup.loads.iter().any(|load| load.pin == back.pin) {
            continue;
        }
        let pins = returns.iter().filter(|other| &other.pin.reference == part).count();
        let drawn: f64 = setup.loads.iter().filter(|load| &load.pin.reference == part && load.amps > 0.0).map(|load| load.amps).sum();
        if drawn > 0.0 {
            added.push(Load { pin: back.pin.clone(), amps: -drawn / pins as f64, peak_amps: None, guessed: None, source: "the current that came in goes back out through ground".to_string() });
        }
    }
    setup.loads.extend(added);
}
