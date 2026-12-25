use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::prng::Rng;
use super::spec::{Draft, Expect, Seeding};

#[derive(Serialize, Deserialize, Clone)]
pub struct PartRule {
    pub class: String,
    pub min: usize,
    pub any_of: Vec<String>,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub enum Pin {
    Any,
    PowerOut,
    Ground,
    Named(Vec<String>),
}

#[derive(Serialize, Deserialize)]
pub struct NetRule {
    pub name: String,
    pub each: String,
    pub pin: Pin,
    pub with: Vec<(String, Pin)>,
}

#[derive(Serialize, Deserialize)]
pub struct Wanted {
    pub parts: Vec<PartRule>,
    pub nets: Vec<NetRule>,
    pub max_mm: [f64; 2],
    pub layers: u32,
    pub holes_min: u32,
}

impl Wanted {
    pub fn rule(&self, class: &str) -> Option<&PartRule> {
        self.parts.iter().find(|rule| rule.class == class)
    }
}

pub struct Stock {
    pub say: &'static str,
    pub symbol: &'static str,
    pub footprint: &'static str,
}

const fn stock(say: &'static str, symbol: &'static str, footprint: &'static str) -> Stock {
    Stock { say, symbol, footprint }
}

struct Module {
    part: Stock,
    volts: u32,
    supply_pins: &'static [&'static str],
    radio: bool,
}

const fn module(say: &'static str, symbol: &'static str, footprint: &'static str, supply_pins: &'static [&'static str]) -> Module {
    Module { part: stock(say, symbol, footprint), volts: 33, supply_pins, radio: true }
}

const MODULES: [Module; 9] = [
    module("ESP32-C3-WROOM-02", "RF_Module:ESP32-C3-WROOM-02", "RF_Module:ESP32-C3-WROOM-02", &["3V3"]),
    module("ESP32-C6-MINI-1", "RF_Module:ESP32-C6-MINI-1", "RF_Module:ESP32-C6-MINI-1", &["3V3"]),
    module("ESP32-S2-WROVER", "RF_Module:ESP32-S2-WROVER", "RF_Module:ESP32-S2-WROVER", &["3V3"]),
    module("ESP32-S3-MINI-1", "RF_Module:ESP32-S3-MINI-1", "RF_Module:ESP32-S2-MINI-1", &["3V3"]),
    module("ESP32-S3-WROOM-1", "RF_Module:ESP32-S3-WROOM-1", "RF_Module:ESP32-S3-WROOM-1", &["3V3"]),
    module("ESP32-WROOM-32E", "RF_Module:ESP32-WROOM-32E", "RF_Module:ESP32-WROOM-32E", &["VDD"]),
    module("ESP-12F", "RF_Module:ESP-12F", "RF_Module:ESP-12E", &["VCC"]),
    module("RAK3172", "RF_Module:RAK3172-xx-8-SM-xI", "RF_Module:RAK3172", &["VDD"]),
    Module { part: stock("Arduino Nano", "MCU_Module:Arduino_Nano_v3.x", "Module:Arduino_Nano"), volts: 50, supply_pins: &["+5V"], radio: false },
];

pub(super) fn module_source(pattern: &str) -> Option<&'static str> {
    let label = pattern.strip_prefix('*')?.strip_suffix('*')?;
    MODULES.iter().find(|module| module.part.say == label).map(|module| module.part.symbol)
}

const REGULATORS_3V3: [Stock; 4] = [
    stock("AMS1117-3.3", "Regulator_Linear:AMS1117-3.3", "Package_TO_SOT_SMD:SOT-223-3_TabPin2"),
    stock("AP2112K-3.3", "Regulator_Linear:AP2112K-3.3", "Package_TO_SOT_SMD:SOT-23-5"),
    stock("LP5907MFX-3.3", "Regulator_Linear:LP5907MFX-3.3", "Package_TO_SOT_SMD:SOT-23-5"),
    stock("AP7361C-33E", "Regulator_Linear:AP7361C-33E", "Package_TO_SOT_SMD:SOT-223-3_TabPin2"),
];

const REGULATORS_5V: [Stock; 3] = [
    stock("AMS1117-5.0", "Regulator_Linear:AMS1117-5.0", "Package_TO_SOT_SMD:SOT-223-3_TabPin2"),
    stock("NCP1117-5.0", "Regulator_Linear:NCP1117-5.0_SOT223", "Package_TO_SOT_SMD:SOT-223-3_TabPin2"),
    stock("LM1117MP-5.0", "Regulator_Linear:LM1117MP-5.0", "Package_TO_SOT_SMD:SOT-223-3_TabPin2"),
];

const SENSORS: [Stock; 11] = [
    stock("SHT31", "Sensor_Humidity:SHT31-DIS", "Sensor_Humidity:Sensirion_DFN-8-1EP_2.5x2.5mm_P0.5mm_EP1.1x1.7mm"),
    stock("SHTC3", "Sensor_Humidity:SHTC3", "Sensor_Humidity:Sensirion_DFN-4-1EP_2x2mm_P1mm_EP0.7x1.6mm"),
    stock("Si7021", "Sensor_Humidity:Si7021-A20", "Package_DFN_QFN:DFN-6-1EP_3x3mm_P1mm_EP1.5x2.4mm"),
    stock("HDC1080", "Sensor_Humidity:HDC1080", "Package_SON:Texas_PWSON-N6"),
    stock("BME280", "Sensor:BME280", "Package_LGA:Bosch_LGA-8_2.5x2.5mm_P0.65mm_ClockwisePinNumbering"),
    stock("BMP280", "Sensor_Pressure:BMP280", "Package_LGA:Bosch_LGA-8_2x2.5mm_P0.65mm_ClockwisePinNumbering"),
    stock("LPS22HB", "Sensor_Pressure:LPS22HB", "Package_LGA:ST_HLGA-10_2x2mm_P0.5mm_LayoutBorder3x2y"),
    stock("TMP117", "Sensor_Temperature:TMP117xxDRV", "Package_SON:WSON-6-1EP_2x2mm_P0.65mm_EP1x1.6mm"),
    stock("ADXL343", "Sensor_Motion:ADXL343", "Package_LGA:LGA-14_3x5mm_P0.8mm_LayoutBorder1x6y"),
    stock("APDS-9301", "Sensor_Optical:APDS-9301", "OptoDevice:Broadcom_APDS-9301"),
    stock("INA219", "Sensor_Energy:INA219AxD", "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm"),
];

#[derive(Clone, Copy)]
enum Power {
    UsbC,
    Barrel,
    Header,
}

const NAMES: [&str; 8] = ["field-logger", "sensor-hub", "room-node", "pump-monitor", "plant-tag", "bench-probe", "door-watch", "air-station"];

fn library(stock_dir: &Path, folder: &str, nickname: &str) -> std::path::PathBuf {
    stock_dir.join(folder).join(nickname)
}

pub fn missing_from_stock(stock_dir: &Path, part: &Stock) -> Option<String> {
    let (lib, name) = part.symbol.split_once(':')?;
    let symbols = fs::read_to_string(library(stock_dir, "symbols", &format!("{lib}.kicad_sym"))).unwrap_or_default();
    let header = format!("\t(symbol \"{name}\"");
    if !symbols.lines().any(|line| line == header) {
        return Some(format!("symbol {}", part.symbol));
    }
    let (lib, name) = part.footprint.split_once(':')?;
    let footprint = library(stock_dir, "footprints", &format!("{lib}.pretty")).join(format!("{name}.kicad_mod"));
    (!footprint.is_file()).then(|| format!("footprint {}", part.footprint))
}

fn checked(stock_dir: &Path, part: &Stock) -> Result<(), String> {
    match missing_from_stock(stock_dir, part) {
        Some(missing) => Err(format!("KiCad's stock library has no {missing}")),
        None => Ok(()),
    }
}

fn rule(class: &str, min: usize, any_of: &[&str]) -> PartRule {
    PartRule { class: class.to_owned(), min, any_of: any_of.iter().map(std::string::ToString::to_string).collect(), values: Vec::new() }
}

fn net(name: String, each: &str, pin: Pin, with: &[(&str, Pin)]) -> NetRule {
    NetRule { name, each: each.to_string(), pin, with: with.iter().map(|(class, pin)| (class.to_string(), pin.clone())).collect() }
}

fn named(words: &[&str]) -> Pin {
    Pin::Named(words.iter().map(std::string::ToString::to_string).collect())
}

struct Choice {
    module: &'static str,
    supply_pins: &'static [&'static str],
    volts: u32,
    power: Power,
    sensors: Vec<&'static str>,
    leds: usize,
    buttons: usize,
    header: usize,
    layers: u32,
    size: [usize; 2],
    holes: u32,
    antenna: bool,
}

fn wanted(choice: &Choice) -> Wanted {
    let module = format!("*{}*", choice.module);
    let mut parts = vec![
        rule("mcu", 1, &[&module]),
        rule("regulator", 1, &["Regulator_*"]),
        rule("resistor", 0, &["Device:R", "Device:R_*"]),
        rule("capacitor", 3 + choice.sensors.len(), &["Device:C", "Device:C_*"]),
        rule("header", 1, &[&format!("Connector*:Conn_01x{:02}*", choice.header)]),
    ];
    let supply = Pin::Named(choice.supply_pins.iter().map(std::string::ToString::to_string).collect());
    let mut nets = vec![
        net("the regulator feeds the module".into(), "regulator", Pin::PowerOut, &[("mcu", supply.clone())]),
        net("the module shares ground with the regulator".into(), "regulator", Pin::Ground, &[("mcu", Pin::Ground)]),
        net("the module supply is decoupled".into(), "mcu", supply, &[("capacitor", Pin::Any)]),
        net("the header carries the supply".into(), "header", Pin::Any, &[("regulator", Pin::PowerOut)]),
        net("the header carries ground".into(), "header", Pin::Any, &[("mcu", Pin::Ground)]),
    ];
    match choice.power {
        Power::UsbC => {
            parts.push(rule("input", 1, &["Connector:USB_C*"]));
            parts.push(PartRule { class: "cc resistor".into(), min: 2, any_of: vec!["Device:R".into(), "Device:R_*".into()], values: ["5.1k*", "5k1*", "5.1 k*"].map(String::from).to_vec() });
            for line in ["CC1", "CC2"] {
                nets.push(net(format!("{line} has a 5.1 k pull-down"), "input", named(&[line]), &[("cc resistor", Pin::Any)]));
            }
        }
        Power::Barrel => parts.push(rule("input", 1, &["Connector:Barrel_Jack*"])),
        Power::Header => parts.push(rule("input", 1, &["Connector*:Conn_01x02*"])),
    }
    for sensor in &choice.sensors {
        let pattern = format!("*{sensor}*");
        parts.push(rule(sensor, 1, &[&pattern]));
        for (line, names) in [("SDA", ["SDA", "SDI"]), ("SCL", ["SCL", "SCK"])] {
            nets.push(net(format!("{sensor} {line} reaches the module"), sensor, named(&names), &[("mcu", Pin::Any)]));
            nets.push(net(format!("{sensor} {line} has a pull-up"), sensor, named(&names), &[("resistor", Pin::Any)]));
        }
        nets.push(net(format!("{sensor} is decoupled"), sensor, named(&["VDD", "VCC", "VS", "V+"]), &[("capacitor", Pin::Any)]));
    }
    if choice.leds > 0 {
        parts.push(rule("led", choice.leds, &["Device:LED*", "LED:*"]));
        nets.push(net("each LED has a series resistor".into(), "led", Pin::Any, &[("resistor", Pin::Any)]));
    }
    if choice.buttons > 0 {
        parts.push(rule("button", choice.buttons, &["Switch:SW_*"]));
        nets.push(net("each button reaches the module".into(), "button", Pin::Any, &[("mcu", Pin::Any)]));
    }
    Wanted { parts, nets, max_mm: choice.size.map(|v| v as f64), layers: choice.layers, holes_min: choice.holes }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn prompt(name: &str, regulator: &str, choice: &Choice) -> String {
    let volts = if choice.volts == 33 { "3.3 V" } else { "5 V" };
    let source = if choice.volts == 33 { "5 V" } else { "9 V" };
    let power = match choice.power {
        Power::UsbC => "a USB-C receptacle used for power only, with the two 5.1 k CC pull-down resistors".to_string(),
        Power::Barrel => format!("a barrel jack that takes {source}"),
        Power::Header => format!("a 2-pin header that takes {source}"),
    };
    let mut lines = vec![
        format!("a power input: {power}"),
        format!("a {volts} linear regulator, such as the {regulator}, with its input and output capacitors"),
        format!("a module: the {}, with its decoupling", choice.module),
    ];
    if !choice.sensors.is_empty() {
        lines.push(format!("these I2C sensors from the stock library, with pull-ups and decoupling: {}", choice.sensors.join(", ")));
    }
    if choice.leds > 0 {
        lines.push(format!("{} on GPIOs, each with its resistor", count(choice.leds, "status LED", "status LEDs")));
    }
    if choice.buttons > 0 {
        lines.push(format!("{} on GPIOs", count(choice.buttons, "push button", "push buttons")));
    }
    lines.push(format!("a {}-pin header that brings out {volts}, ground and GPIOs", choice.header));
    let mut board = format!("{} layers, at most {} mm by {} mm", choice.layers, choice.size[0], choice.size[1]);
    if choice.holes > 0 {
        board.push_str(", four M2 mounting holes");
    }
    if choice.antenna {
        board.push_str(", with the antenna area kept clear");
    }
    lines.push(board);
    format!(
        "Design a small, real, manufacturable board from scratch in this empty folder, as a KiCad-format project named `{name}`. It needs:\n\n- {}\n\nDo the whole job: a schematic with every part and net, ERC clean; footprints from the stock library; the board with its outline, sensible placement, everything routed, a ground pour, DRC clean with no unconnected items; then the files a board house needs (Gerbers, drill files, BOM as CSV, placement as CSV) in `fab/`. Save the project. Finish with a short report of what you built, the board size, the DRC and ERC results, and anything you could not do.",
        lines.join("\n- ")
    )
}

fn draft(name: &str, prompt: String, wanted: Wanted) -> Draft {
    Draft { name: name.to_string(), prompt, expect: Expect::Design(wanted), seeding: Seeding::default() }
}

pub fn generate(rng: &mut Rng) -> Result<Draft, String> {
    let stock_dir = kelvin_engine::project::env_vars::stock_data_dir().ok_or("KiCad's stock libraries are not installed: set KICAD_STOCK_DATA_HOME")?;
    let module = rng.pick(&MODULES);
    let name = *rng.pick(&NAMES);
    let regulators: &[Stock] = if module.volts == 33 { &REGULATORS_3V3 } else { &REGULATORS_5V };
    let regulator = rng.pick(regulators);
    let powers: &[Power] = if module.volts == 33 { &[Power::UsbC, Power::Barrel, Power::Header] } else { &[Power::Barrel, Power::Header] };
    let power = *rng.pick(powers);
    let sensor_count = rng.below(3);
    let sensors = rng.take(SENSORS.iter().collect(), sensor_count);
    for part in [&module.part, regulator].into_iter().chain(sensors.iter().copied()) {
        checked(&stock_dir, part)?;
    }
    let choice = Choice {
        module: module.part.say,
        supply_pins: module.supply_pins,
        volts: module.volts,
        power,
        sensors: sensors.iter().map(|sensor| sensor.say).collect(),
        leds: rng.below(4),
        buttons: rng.below(4),
        header: rng.between(4, 8),
        layers: if rng.flip() { 2 } else { 4 },
        size: [rng.between(6, 10) * 5, rng.between(9, 14) * 5],
        holes: if rng.flip() { 4 } else { 0 },
        antenna: module.radio && rng.flip(),
    };
    let text = prompt(name, regulator.say, &choice);
    Ok(draft(name, text, wanted(&choice)))
}

pub fn frozen() -> Result<Draft, String> {
    let choice = Choice {
        module: "ESP32-C3",
        supply_pins: &["3V3"],
        volts: 33,
        power: Power::UsbC,
        sensors: vec!["SHT"],
        leds: 1,
        buttons: 2,
        header: 4,
        layers: 2,
        size: [30, 45],
        holes: 4,
        antenna: true,
    };
    Ok(draft("sensor-node", include_str!("frozen/j1.txt").trim_end().to_string(), wanted(&choice)))
}
