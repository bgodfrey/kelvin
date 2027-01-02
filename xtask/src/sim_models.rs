use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Duration;
use std::{env, fs};

use kelvin_engine::project::env_vars::stock_data_dir;
use kelvin_engine::sch::connectivity::items::expand_stacked_pin_notation;
use kelvin_engine::sch::parse_symbol_lib;
use kelvin_engine::sch::lib_symbol::{LibItem, SymbolLib};
use kelvin_engine::sim::Reporter;
use kelvin_engine::sim::common_models::{LIBRARY, LIBRARY_FILE, Part, PartPin, Supply, reference_prefix, supply};
use kelvin_engine::sim::generator::{SpiceGenerator, SpiceItem};
use kelvin_engine::sim::lib_mgr::{SimLibMgr, sim_environment};
use kelvin_engine::sim::model::SimField;
use kelvin_engine::sim::simulator::ngspice::{CompatibilityMode, Ngspice, Session, SimResults};
use kelvin_engine::sim::spice_value::SpiceValue;

const ROWS: &str = include_str!("../checks/sim-models.tsv");
const TIMEOUT: Duration = Duration::from_secs(60);

struct Device {
    line: String,
    model: String,
    includes: String,
    sign: f64,
}

fn amount(text: &str) -> f64 {
    SpiceValue::parse(text).to_double()
}

fn device(libraries: &mut BTreeMap<String, SymbolLib>, symbol: &str, value: &str) -> Result<Device, String> {
    let (library, name) = symbol.split_once(':').ok_or("a symbol is LIBRARY:NAME")?;
    if !libraries.contains_key(library) {
        let path = stock_data_dir().ok_or("KICAD_STOCK_DATA_HOME is not set")?.join("symbols").join(format!("{library}.kicad_sym"));
        let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        libraries.insert(library.to_owned(), parse_symbol_lib(&text).map_err(|error| error.to_string())?);
    }
    let library = &libraries[library];
    let symbol = library.flatten(library.symbol(name).ok_or_else(|| format!("{name} is not in the stock library"))?);
    let field = |name: &str| symbol.fields.iter().find(|field| field.display_name() == name).map(|field| field.text.text.clone()).unwrap_or_default();
    let reference = format!("{}1", reference_prefix(&field("Reference")));
    let pins = symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some(pin),
            _ => None,
        })
        .flat_map(|pin| expand_stacked_pin_notation(&pin.number).0.into_iter().map(|number| PartPin { unit: pin.unit, number, name: pin.name.clone(), net: Some(pin.name.clone()) }))
        .collect();
    let part = Part { reference: reference.clone(), symbol: name.to_owned(), value: value.to_owned(), device: field("Sim.Device"), hints: String::new(), pins };
    let Some(Supply::Model { fields, .. }) = supply(&part) else { return Err(format!("no model is supplied: {:?}", supply(&part))) };
    let pin_map = fields.iter().find(|(name, _)| *name == "Sim.Pins").map(|(_, text)| text.clone()).unwrap_or_default();
    let (numbers, nets): (Vec<String>, Vec<String>) = pin_map.split(' ').filter_map(|pair| pair.split_once('=')).map(|(number, name)| (number.to_owned(), name.to_lowercase())).unzip();
    let fields: Vec<SimField> = std::iter::once(SimField::new("Reference", &reference)).chain(fields.iter().map(|(name, text)| SimField::new(name, text))).collect();
    let folder = env::temp_dir();
    let mut manager = SimLibMgr::new(Some(folder.clone()), sim_environment(&BTreeMap::new(), Some(&folder)));
    manager.add_embedded_file(LIBRARY_FILE, LIBRARY.as_bytes().to_vec());
    let mut reporter = Reporter::default();
    let built = manager.create_model_from_fields(&fields, None, 0, &numbers, &mut reporter).map_err(|error| error.to_string())?;
    if reporter.has_message() {
        return Err(reporter.text());
    }
    let mut item = SpiceItem { ref_name: reference, pin_numbers: numbers, pin_net_names: nets, base_model_name: built.name, ..SpiceItem::default() };
    let generator = SpiceGenerator::new(&built.model);
    item.model_name = generator.model_name(&item);
    let model = generator.model_line(&item);
    Ok(Device {
        line: generator.item_line(&item),
        sign: if model.contains("PNP") || model.contains("PCHAN") { -1.0 } else { 1.0 },
        model,
        includes: manager.libraries.keys().map(|path| format!(".include \"{}\"\n", path.replace('\\', "/"))).collect(),
    })
}

fn run(ngspice: &Ngspice, device: &Device, circuit: &str, command: &str) -> Result<SimResults, String> {
    let netlist = format!("model check\n{}{}{}{circuit}\n{command}\n.end\n", device.includes, device.model, device.line);
    let session = Session { before: CompatibilityMode::LtPspice.setting_commands(), netlist: netlist.clone(), timeout: Some(TIMEOUT), ..Session::default() };
    let results = ngspice.run(&session).map_err(|error| error.to_string())?;
    if results.plot(&results.current_plot).is_none_or(|plot| plot.name == "const" || plot.raw.vectors.iter().all(|vector| vector.data.is_empty())) {
        return Err(format!("no result\n{netlist}\n{}", results.log));
    }
    Ok(results)
}

fn one(results: &SimResults, vector: &str) -> Result<f64, String> {
    results.get_real_vector(vector, None).last().copied().ok_or_else(|| format!("no vector {vector}"))
}

fn crossing(x: &[f64], y: &[f64], level: f64) -> Option<f64> {
    (1..x.len().min(y.len())).find(|&at| (y[at - 1] - level) * (y[at] - level) <= 0.0 && y[at] != y[at - 1]).map(|at| x[at - 1] + (level - y[at - 1]) / (y[at] - y[at - 1]) * (x[at] - x[at - 1]))
}

fn at(x: &[f64], y: &[f64], point: f64) -> Option<f64> {
    (1..x.len().min(y.len())).find(|&i| (x[i - 1] - point) * (x[i] - point) <= 0.0).map(|i| y[i - 1] + (point - x[i - 1]) / (x[i] - x[i - 1]) * (y[i] - y[i - 1]))
}

fn measure(ngspice: &Ngspice, device: &Device, words: &[&str]) -> Result<f64, String> {
    let sign = device.sign;
    let number = |index: usize| words.get(index).map(|text| amount(text)).ok_or_else(|| "a number is missing".to_owned());
    let second = if device.line.contains("inp1") { "Vp2 inp2 0 0\nVn2 inn2 0 0\n" } else { "" };
    let more = if device.line.contains("inp4") { "Vp3 inp3 0 0\nVn3 inn3 0 0\nVp4 inp4 0 0\nVn4 inn4 0 0\n" } else { "" };
    let channel = if device.line.contains("inp1") { "1" } else { "" };
    let (plus, minus, out) = (format!("inp{channel}"), format!("inn{channel}"), format!("out{channel}"));
    let powered = |volts: f64| format!("Vcc vcc 0 {volts}\nVee vee 0 0\n{second}{more}");
    match words[0] {
        "vf" => one(&run(ngspice, device, &format!("I1 0 a {}\nVk k 0 0", number(1)?), ".op")?, "a"),
        "vz" => one(&run(ngspice, device, &format!("I1 0 k {}\nVa a 0 0", number(1)?), ".op")?, "k"),
        "ir" => one(&run(ngspice, device, &format!("Vk k 0 {}\nVa a 0 0", number(1)?), ".op")?, "i(vk)").map(|amps| -amps),
        "hfe" | "vbe" => {
            let results = run(ngspice, device, &format!("Vc c 0 {}\nVe e 0 0\nVb b 0 0", sign * number(2)?), &format!(".dc Vb 0 {} {}", sign * 1.4, sign * 0.001))?;
            let base: Vec<f64> = results.get_real_vector("i(vb)", None).iter().map(|amps| -amps * sign).collect();
            let collector: Vec<f64> = results.get_real_vector("i(vc)", None).iter().map(|amps| -amps * sign).collect();
            let volts: Vec<f64> = results.get_real_vector("b", None).iter().map(|volts| volts * sign).collect();
            let bias = crossing(&volts, &collector, number(1)?).ok_or("the collector never reaches this current")?;
            if words[0] == "vbe" { Ok(bias) } else { Ok(number(1)? / at(&volts, &base, bias).ok_or("no base current")?) }
        }
        "vcesat" | "vbesat" => {
            let results = run(ngspice, device, &format!("Ic 0 c {}\nIb 0 b {}\nVe e 0 0", sign * number(1)?, sign * number(2)?), ".op")?;
            one(&results, if words[0] == "vcesat" { "c" } else { "b" }).map(|volts| volts * sign)
        }
        "vth" => one(&run(ngspice, device, &format!("Id 0 d {}\nVgd g d 0\nVs s 0 0", sign * number(1)?), ".op")?, "d").map(|volts| volts * sign),
        "rds" => one(&run(ngspice, device, &format!("Id 0 d {}\nVg g 0 {}\nVs s 0 0", sign * number(2)?, sign * number(1)?), ".op")?, "d").map(|volts| volts * sign / amount(words[2])),
        "gain" | "unity" => {
            let volts = number(if words[0] == "gain" { 2 } else { 1 })?;
            let circuit = format!("{}Vin {plus} 0 DC {} AC 1\nLfb {out} {minus} 1e9\nCfb {minus} 0 1e9\nRl {out} 0 100k", powered(volts), volts / 2.0);
            let results = run(ngspice, device, &circuit, if words[0] == "gain" { ".ac dec 10 0.01 1" } else { ".ac dec 50 1k 100Meg" })?;
            let gain = results.get_gain_vector(&out, None);
            if words[0] == "gain" { gain.first().copied().ok_or_else(|| "no gain".to_owned()) } else { crossing(&results.get_real_vector("frequency", None), &gain, 1.0).ok_or_else(|| "the gain never reaches 1".to_owned()) }
        }
        "slew" => {
            let volts = number(1)?;
            let (low, high) = (volts * 0.3, volts * 0.6);
            let circuit = format!("{}Vin {plus} 0 PULSE({low} {high} 1u 1n 1n 1 2)\nVfb {minus} {out} 0\nRl {out} 0 10k", powered(volts));
            let results = run(ngspice, device, &circuit, ".tran 10n 60u")?;
            let (time, value) = (results.get_real_vector("time", None), results.get_real_vector(&out, None));
            let level = |part: f64| crossing(&time, &value, low + part * (high - low)).ok_or("the output does not follow the step");
            Ok(0.6 * (high - low) / (level(0.8)? - level(0.2)?))
        }
        "high" | "low" | "short" => {
            let volts = number(1)?;
            let (p, n) = if words[0] == "low" { (0.0, 1.0) } else { (1.0, 0.0) };
            let load = if words[0] == "short" { format!("Vl {out} 0 0") } else { format!("Rl {out} 0 {}", number(2)?) };
            let results = run(ngspice, device, &format!("{}Vp {plus} 0 {p}\nVn {minus} 0 {n}\n{load}", powered(volts)), ".op")?;
            one(&results, if words[0] == "short" { "i(vl)" } else { &out })
        }
        "supply" => {
            let volts = number(1)?;
            one(&run(ngspice, device, &format!("{}Vp {plus} 0 {}\nVfb {minus} {out} 0\nRl {out} 0 1Meg", powered(volts), volts / 3.0), ".op")?, "i(vcc)").map(|amps| -amps)
        }
        "vol" => one(&run(ngspice, device, &format!("{}Vp {plus} 0 1\nVn {minus} 0 2\nIl 0 {out} {}", powered(number(1)?), number(2)?), ".op")?, &out),
        "off" => one(&run(ngspice, device, &format!("{}Vp {plus} 0 2\nVn {minus} 0 1\nVl {out} 0 {}", powered(number(1)?), number(1)?), ".op")?, "i(vl)").map(|amps| -amps),
        "vout" | "adjusted" => {
            let (volts, amps) = (number(1)?, number(2)?);
            let divider = if words[0] == "adjusted" { "R1 out adj 240\nR2 adj 0 720\n" } else { "" };
            one(&run(ngspice, device, &format!("Vi in 0 {volts}\nVc com 0 0\n{divider}Il out 0 {}", amps * volts.signum()), ".op")?, "out")
        }
        "shunt" => one(&run(ngspice, device, &format!("Ik 0 k {}\nVr ref k 0\nVa a 0 0", number(1)?), ".op")?, "k"),
        "astable" => {
            let volts = number(1)?;
            let circuit = format!("Vcc vcc 0 {volts}\nVc com 0 0\nVrst rst vcc 0\nRa vcc disch 1k\nRb disch thres 10k\nVt trig thres 0\nC1 thres 0 10n\nCcv cont 0 10n\nRl out 0 10k");
            let results = run(ngspice, device, &circuit, ".tran 0.2u 2m 0 0.2u")?;
            let (time, value) = (results.get_real_vector("time", None), results.get_real_vector("out", None));
            let middle = volts / 2.0;
            let rises: Vec<f64> = (1..time.len()).filter(|&i| value[i - 1] < middle && value[i] >= middle).map(|i| time[i]).collect();
            let [.., first, last] = rises[..] else { return Err("the timer does not oscillate".to_owned()) };
            Ok(1.0 / (last - first))
        }
        other => Err(format!("unknown measure {other}")),
    }
}

pub fn gate(filter: Option<&str>) -> ExitCode {
    let ngspice = Ngspice::locate().unwrap_or_else(|error| panic!("{error}"));
    let mut libraries = BTreeMap::new();
    let (mut passed, mut failed) = (0, 0);
    for row in ROWS.lines().filter(|row| !row.starts_with('#') && filter.is_none_or(|filter| row.contains(filter))) {
        let columns: Vec<&str> = row.split('\t').collect();
        let [symbol, value, wanted, min, max, source] = columns[..] else { panic!("a row of sim-models.tsv has 6 columns: {row}") };
        let words: Vec<&str> = wanted.split(' ').collect();
        let measured = device(&mut libraries, symbol, value).and_then(|device| measure(&ngspice, &device, &words));
        match measured {
            Ok(found) if (amount(min)..=amount(max)).contains(&found) => {
                passed += 1;
                println!("PASS {value} {wanted}: {found:.5e} in {min}..{max}");
            }
            Ok(found) => {
                failed += 1;
                println!("FAIL {value} {wanted}: {found:.5e} is outside {min}..{max} ({source})");
            }
            Err(error) => {
                failed += 1;
                println!("FAIL {value} {wanted}: {error}");
            }
        }
    }
    println!("common models: {passed} figures inside their datasheet limits, {failed} outside");
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
