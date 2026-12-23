use std::path::PathBuf;

use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use super::{Mode, go, project, value};

fn slash_project(name: &str) -> (PathBuf, Engine) {
    let (dir, _) = project(name);
    let pin = |number: &str, pin_name: &str, row: usize| format!("(pin passive line (at -5.08 {:.2} 0) (length 2.54) (name \"{pin_name}\") (number \"{number}\"))", 40.0 - 2.54 * row as f64);
    let body = |name: &str, unit: usize, rows: &[(&str, &str)]| {
        let pins: Vec<String> = rows.iter().enumerate().map(|(row, (number, pin_name))| pin(number, pin_name, row)).collect();
        format!("(symbol \"{name}_{unit}_1\" {})", pins.join(" "))
    };
    let head = |name: &str| format!("(property \"Reference\" \"U\" (at 0 7.62 0)) (property \"Value\" \"{name}\" (at 0 -7.62 0))");
    let slash = [("1", "~{RST}/PC6"), ("2", "XI/PB6"), ("3", "XO/PB7"), ("4", "ADC/PA0"), ("5", "ADC/PA1"), ("6", "SCK/PB5/D13"), ("7", "VCC"), ("8", "PB6"), ("[9-10]", "GNDX")];
    let library = format!(
        "(kicad_symbol_lib (version 20251024) (generator \"kicad_symbol_editor\") (symbol \"Slash\" {} {}) (symbol \"Dual\" {} {} {}))\n",
        head("Slash"),
        body("Slash", 1, &slash),
        head("Dual"),
        body("Dual", 1, &[("1", "IN1/A"), ("2", "OUT1/X")]),
        body("Dual", 2, &[("3", "IN2/A"), ("4", "OUT2/X")]),
    );
    std::fs::write(dir.join("slash.kicad_sym"), library).unwrap();
    std::fs::write(dir.join("sym-lib-table"), "(sym_lib_table (version 7) (lib (name \"Slash\") (type \"KiCad\") (uri \"${KIPRJMOD}/slash.kicad_sym\") (options \"\") (descr \"\")))\n").unwrap();
    let engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    (dir, engine)
}

fn spec(parts: &str, nets: &str) -> String {
    format!("return kelvin.build({{parts: [{parts}], rails: [\"X\", \"Y\"], unused: \"leave\", nets: {nets}}})")
}

const SLASH: &str = r#"{ref: "U1", symbol: "Slash:Slash"}"#;
const DUAL: &str = r#"{ref: "U2", symbol: "Slash:Dual"}"#;
const ATMEGA: &str = r#"{ref: "U2", symbol: "MCU_Microchip_ATmega:ATmega328P-A"}"#;

fn problems(reply: &Value) -> Vec<(String, String)> {
    assert_eq!(reply["error"], json!("spec"), "{reply}");
    reply["problems"].as_array().unwrap().iter().map(|row| (row["why"].as_str().unwrap_or_default().to_owned(), row["fix"].as_str().unwrap_or_default().to_owned())).collect()
}

fn refused(engine: &mut Engine, parts: &str, nets: &str) -> Vec<(String, String)> {
    let reply = value(go(engine, &spec(parts, nets), Mode::Apply));
    assert!(!engine.can_undo(), "a refused spec changes nothing: {reply}");
    problems(&reply)
}

#[test]
fn a_slash_part_shared_by_two_pins_or_two_units_is_refused_with_every_pin_named() {
    let (_dir, mut engine) = slash_project("pin-names-ambiguous");
    let shared = refused(&mut engine, SLASH, r#"{X: ["U1.ADC"]}"#);
    assert!(shared[0].0.contains("U1.ADC matches pins 4 (ADC/PA0), 5 (ADC/PA1) of Slash:Slash"), "{shared:?}");
    assert!(shared[0].1.contains("U1.4") && !shared[0].1.contains("[*]"), "{shared:?}");
    let units = refused(&mut engine, DUAL, r#"{X: ["U2.A"]}"#);
    assert!(units[0].0.contains("U2.A matches pins 1 (IN1/A), 3 (IN2/A) of Slash:Dual"), "{units:?}");
    let script = format!(r#"return kelvin.build({{parts: [{SLASH}], rails: ["X"], unused: "leave", nets: {{X: ["U1.1", "U1.2"]}}, ignore: ["U1.ADC", "U1.XO"]}})"#);
    let ignored = problems(&value(go(&mut engine, &script, Mode::Apply)));
    assert!(ignored.iter().any(|(why, _)| why.contains("U1.ADC in ignore matches pins 4 (ADC/PA0), 5 (ADC/PA1)")), "{ignored:?}");
    assert!(ignored.iter().all(|(why, _)| !why.contains("XO")), "XO is one pin and is ignored by its slash part: {ignored:?}");
}

#[test]
fn a_missed_pin_names_the_closest_pins_with_numbers_and_never_picks_one() {
    let (_dir, mut engine) = project("pin-names-closest");
    let reply = value(go(&mut engine, &spec(ATMEGA, r#"{X: ["U2.XTAL3", "U2.RESET", "U2.33", "U2.QQ"]}"#), Mode::Apply));
    let found = problems(&reply);
    let fix = |token: &str| found.iter().find(|(why, _)| why.contains(&format!("U2 has no pin {token}"))).unwrap_or_else(|| panic!("{token}: {found:?}")).1.clone();
    assert!(fix("XTAL3").contains("the closest pins of MCU_Microchip_ATmega:ATmega328P-A are U2.7 (XTAL1/PB6), U2.8 (XTAL2/PB7);"), "{found:?}");
    assert!(fix("RESET").contains("are U2.29 (~{RESET}/PC6);"), "{found:?}");
    assert!(fix("33").contains("are U2.32 (PD2), U2.31 (PD1), U2.30 (PD0);"), "{found:?}");
    assert!(fix("QQ").contains("such as U2.1 (pins: 1 PD3, 2 PD4, 3 GND, 4 VCC, 5 GND, 6 VCC, 7 XTAL1/PB6, 8 XTAL2/PB7, ... 32 in all)"), "{found:?}");
    assert!(!engine.can_undo(), "a refused spec changes nothing");
}
