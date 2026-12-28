use kelvin_engine::core::Engine;
use kelvin_engine::parts::plan::{Connection, Part, Plan};
use kelvin_engine::xray::{self, Load, PinRef, Setup, Supply};
use kelvin_plugins::{Caller, Level, Mode, Script};
use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Value, json};

use super::Check;

const VOLTS: f64 = 5.0;
const SENSOR_VOLTS: f64 = 3.3;
const SENSOR_AMPS: f64 = 0.0005;
const TOLERANCE: f64 = 0.01;

#[derive(Serialize)]
pub(crate) struct LoadBank {
    pub setup: Setup,
    pub volts: f64,
    nominal_amps: f64,
    netlist: String,
    hottest_high_c: Option<f64>,
    part_watts: Option<f64>,
    operating_points: Vec<Value>,
}

fn terminals(part: &Part) -> Option<(PinRef, PinRef)> {
    let pin = |net: &str| {
        let pin = part.pins.iter().find(|p| matches!(&p.connection, Connection::Net(name) if name == net))?;
        Some(PinRef::new(&part.reference, &pin.number))
    };
    Some((pin("+5V")?, pin("GND").or_else(|| pin("/GND"))?))
}

fn net_of(part: &Part, pad: &str) -> Option<String> {
    part.pins.iter().find(|p| p.number == pad).and_then(|p| match &p.connection {
        Connection::Net(name) => Some(name.trim_start_matches('/').to_string()),
        _ => None,
    })
}

impl LoadBank {
    pub fn from_plan(plan: &Plan, power: &str) -> Option<Self> {
        Self::bank_5v(plan, power).or_else(|| Self::sensor_bus(plan, power))
    }

    fn bank_5v(plan: &Plan, power: &str) -> Option<Self> {
        let mut setup = Setup::default();
        let mut nominal_amps = 0.0;
        let mut netlist = format!("Resistive load at nominal voltage\nV1 feed 0 DC {VOLTS}\n");
        for part in &plan.parts {
            let (positive, ground) = terminals(part)?;
            let ohms = match part.mpn.as_str() {
                "KH-2.54PH180-1X2P-L11.5" => {
                    if !setup.supplies.is_empty() || positive.pad != "1" || ground.pad != "2" {
                        return None;
                    }
                    let stated = power.trim();
                    if !matches!(stated, "5 V" | "5V" | "5 V DC" | "5V DC")
                        && stated != format!("5 V DC, {} pin 1 positive, pin 2 ground", part.reference) {
                        return None;
                    }
                    for (pin, volts) in [(positive, VOLTS), (ground, 0.0)] {
                        setup.supplies.push(Supply {
                            pins: vec![pin], volts, return_pins: Vec::new(), sense: None,
                            guessed: None, source: stated.into(),
                        });
                    }
                    continue;
                }
                "0603WAF1001T5E" => 1000.0,
                "0603WAF4701T5E" => 4700.0,
                _ => return None,
            };
            let amps = VOLTS / (ohms * (1.0 - TOLERANCE));
            nominal_amps += VOLTS / ohms;
            netlist.push_str(&format!("R{} feed 0 {ohms}\n", setup.loads.len() / 2 + 1));
            for (pin, amps) in [(positive, amps), (ground, -amps)] {
                setup.loads.push(Load {
                    pin, amps, peak_amps: None, guessed: None,
                    source: format!("{} at {VOLTS} V, {ohms} Ω minus 1%, 100 mW at 70 °C", part.mpn),
                });
            }
        }
        if setup.supplies.is_empty() || setup.loads.is_empty() {
            return None;
        }
        netlist.push_str(".op\n.end\n");
        Some(Self { setup, volts: VOLTS, nominal_amps, netlist, hottest_high_c: None, part_watts: None, operating_points: Vec::new() })
    }

    fn sensor_bus(plan: &Plan, power: &str) -> Option<Self> {
        let rail = "+3V3";
        let mut header = None;
        let mut sensor = None;
        let mut pull_ups: Vec<(&Part, String, String, String)> = Vec::new();
        for part in &plan.parts {
            match part.mpn.as_str() {
                "KH-2.54PH180-1X4P-L11.5" => {
                    let reference = &part.reference;
                    let stated = power.trim().strip_prefix("3.3 V DC ").or_else(|| power.trim().strip_prefix("3.3V DC "))?;
                    if header.is_some()
                        || net_of(part, "1").as_deref() != Some("GND")
                        || net_of(part, "2").as_deref() != Some(rail)
                        || stated != format!("from {reference}.2 with return on {reference}.1") {
                        return None;
                    }
                    header = Some(part);
                }
                "SHT40-AD1B-R2" => {
                    if sensor.is_some() || net_of(part, "3").as_deref() != Some(rail) || net_of(part, "4").as_deref() != Some("GND") {
                        return None;
                    }
                    sensor = Some(part);
                }
                "0603WAF4701T5E" => {
                    let rail_pin = part.pins.iter().find(|p| matches!(&p.connection, Connection::Net(n) if n == rail))?;
                    let signal_pin = part.pins.iter().find(|p| p.number != rail_pin.number)?;
                    let signal = match &signal_pin.connection {
                        Connection::Net(n) if n.trim_start_matches('/') != rail && n.trim_start_matches('/') != "GND" => n.trim_start_matches('/').to_string(),
                        _ => return None,
                    };
                    pull_ups.push((part, rail_pin.number.clone(), signal_pin.number.clone(), signal));
                }
                "CC0603KRX7R9BB104" => {
                    let nets: Vec<&str> = part.pins.iter().filter_map(|p| match &p.connection {
                        Connection::Net(n) => Some(n.trim_start_matches('/')),
                        _ => None,
                    }).collect();
                    if nets != [rail, "GND"] && nets != ["GND", rail] {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        let (header, sensor) = (header?, sensor?);
        if pull_ups.len() != 2 || pull_ups[0].3 == pull_ups[1].3 {
            return None;
        }
        let bus: BTreeSet<String> = pull_ups.iter().map(|(_, _, _, signal)| signal.clone()).collect();
        let sensor_pins: BTreeSet<String> = [net_of(sensor, "1")?, net_of(sensor, "2")?].into_iter().collect();
        let header_pins: BTreeSet<String> = [net_of(header, "3")?, net_of(header, "4")?].into_iter().collect();
        if bus != sensor_pins || bus != header_pins {
            return None;
        }
        let mut setup = Setup::default();
        for (pad, volts) in [("2", SENSOR_VOLTS), ("1", 0.0)] {
            setup.supplies.push(Supply {
                pins: vec![PinRef::new(&header.reference, pad)], volts, return_pins: Vec::new(), sense: None,
                guessed: None, source: power.trim().into(),
            });
        }
        let worst = SENSOR_VOLTS / (4700.0 * (1.0 - TOLERANCE));
        let mut nominal_amps = SENSOR_AMPS;
        let mut netlist = format!("I2C sensor bus at nominal voltage\nV1 feed 0 DC {SENSOR_VOLTS}\n");
        let first_signal = net_of(header, "3")?;
        for (index, (part, rail_pad, signal_pad, signal)) in pull_ups.iter().enumerate() {
            nominal_amps += SENSOR_VOLTS / 4700.0;
            netlist.push_str(&format!("R{0} feed bus{0} 4700\nV{1} bus{0} 0 DC 0\n", index + 1, index + 2));
            for (pad, amps) in [(rail_pad, worst), (signal_pad, -worst)] {
                setup.loads.push(Load {
                    pin: PinRef::new(&part.reference, pad), amps, peak_amps: None, guessed: None,
                    source: format!("{} at {SENSOR_VOLTS} V, 4700 Ω minus 1%, 100 mW at 70 °C", part.mpn),
                });
            }
            let pad = if *signal == first_signal { "3" } else { "4" };
            setup.supplies.push(Supply {
                pins: vec![PinRef::new(&header.reference, pad)], volts: 0.0, return_pins: Vec::new(), sense: None,
                guessed: None, source: format!("{signal} held low by an ideal external host at 0 V for this DC load case"),
            });
        }
        netlist.push_str(&format!("I1 feed 0 DC {SENSOR_AMPS}\n.op\n.end\n"));
        for (pad, amps) in [("3", SENSOR_AMPS), ("4", -SENSOR_AMPS)] {
            setup.loads.push(Load {
                pin: PinRef::new(&sensor.reference, pad), amps, peak_amps: None, guessed: None,
                source: "SHT40-AD1B-R2 measuring, heater off, at most 500 µA (datasheet page 9)".into(),
            });
        }
        Some(Self { setup, volts: SENSOR_VOLTS, nominal_amps, netlist, hottest_high_c: None, part_watts: None, operating_points: Vec::new() })
    }

    pub fn thermal(&mut self, report: &xray::Report) -> Result<(), String> {
        let high = report.hottest_high_c.filter(|v| v.is_finite()).ok_or("Missing peak temperature estimate.")?;
        let watts = report.part_watts;
        if !watts.is_finite() || watts <= 0.0 || !report.heat_left_out.is_empty() {
            return Err("The heat estimate does not cover all the parts.".into());
        }
        self.hottest_high_c = Some(high);
        self.part_watts = Some(watts);
        if high > 70.0 {
            return Err("Check resistor derating above 70 °C.".into());
        }
        for load in &self.setup.loads {
            if !report.pins.iter().any(|p| p.pin == load.pin && p.amps == load.amps && p.volts.is_some_and(f64::is_finite)) {
                return Err(format!("No solved current at {}.", load.pin));
            }
            if load.amps > 0.0 && !report.paths.iter().any(|p| p.pins.contains(&load.pin)) {
                return Err(format!("No solved path to {}.", load.pin));
            }
        }
        Ok(())
    }

    pub fn simulate(&mut self, engine: &mut Engine) -> Result<Check, String> {
        let mut script = Script::agent("return kelvin.sim.run(params)", Caller::Server(Level::Project));
        script.params = json!({"netlist": self.netlist, "command": ".op", "timeout": 30});
        let reply = kelvin_plugins::run(engine, script, Mode::Preview).result
            .map_err(|e| format!("{}: {}", e.error, e.cause))?.ok_or("No DC simulation result.")?;
        if reply["ok"] != true || reply["type"] != "OP" || reply["command"] != ".op"
            || !reply["problems"].as_array().is_some_and(Vec::is_empty) {
            return Err(format!("No complete DC operating point. {}", reply["problems"]));
        }
        self.operating_points = reply["operating_points"].as_array().ok_or("Missing DC operating point.")?.clone();
        for (name, unit, expected) in [("V(feed)", "V", self.volts), ("I(v1)", "A", -self.nominal_amps)] {
            let point = self.operating_points.iter().find(|p| p["name"] == name && p["unit"] == unit);
            let value = point.and_then(|p| p["value"].as_f64()).ok_or_else(|| format!("Missing {name}."))?;
            if (value - expected).abs() > 1e-8 {
                return Err(format!("{name} is {value} {unit}, expected {expected} {unit}."));
            }
        }
        Ok(Check::finish(Vec::new(), Vec::new(), Vec::new()))
    }
}
