// Port of KiCad 10.0.8 qa/tests/spice/test_netlist_exporter_spice.cpp, test_netlist_exporter_spice.h and
// test_sim_regressions.cpp as a gate, with a corpus comparison of simulation results.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;
use std::{env, fs};

use kelvin_engine::sch::netlist::spice::{
    OPTION_ADJUST_INCLUDE_PATHS, OPTION_SAVE_ALL_CURRENTS, OPTION_SAVE_ALL_DISSIPATIONS, OPTION_SAVE_ALL_EVENTS,
    OPTION_SAVE_ALL_VOLTAGES, OPTION_SIM_COMMAND, SpiceExporter,
};
use crate::fs_util::{kicad_ref, oracle_root};
use crate::oracle_run::run_logged;
use kelvin_engine::project::json;
use kelvin_engine::sch::netlist::{Netlist, with_netlist};
use kelvin_engine::sim::simulator::frame::project_compatibility_mode;
use kelvin_engine::sim::simulator::ngspice::{Ngspice, Session, SimResults};
use kelvin_engine::sim::simulator::raw::Data;
use kelvin_engine::sim::simulator::type_to_name;
use kelvin_engine::sim::simulator::workbook::{Workbook, init_workbook};

const MAX_DEFAULT_REL_ERROR: f64 = 2e-2;
const TIMEOUT: Duration = Duration::from_secs(300);

const EXPORTER_OPTIONS: u32 = OPTION_SAVE_ALL_VOLTAGES
    | OPTION_SAVE_ALL_CURRENTS
    | OPTION_SAVE_ALL_DISSIPATIONS
    | OPTION_SAVE_ALL_EVENTS
    | OPTION_ADJUST_INCLUDE_PATHS
    | OPTION_SIM_COMMAND;

const REGRESSION_OPTIONS: u32 = OPTION_ADJUST_INCLUDE_PATHS | OPTION_SAVE_ALL_EVENTS | OPTION_SIM_COMMAND | OPTION_SAVE_ALL_CURRENTS | OPTION_SAVE_ALL_VOLTAGES;

enum Check {
    Tran(f64, Vec<(&'static str, f64)>, f64),
    Ac(f64, Vec<(&'static str, f64)>, f64),
    Op(f64, &'static str, f64),
}

struct Case {
    name: &'static str,
    file: String,
    options: u32,
    checks: Vec<Check>,
    enabled_in_kicad: bool,
}

fn tran(time: f64, values: &[(&'static str, f64)]) -> Check {
    Check::Tran(time, values.to_vec(), MAX_DEFAULT_REL_ERROR)
}

fn ac(frequency: f64, values: &[(&'static str, f64)]) -> Check {
    Check::Ac(frequency, values.to_vec(), MAX_DEFAULT_REL_ERROR)
}

fn op(value: f64, vector: &'static str) -> Check {
    Check::Op(value, vector, MAX_DEFAULT_REL_ERROR)
}

fn db(value: f64) -> f64 {
    10f64.powf(value / 20.0)
}

fn spice_case(name: &'static str, checks: Vec<Check>) -> Case {
    let file = format!("spice_netlists/{name}/{name}.kicad_sch");
    Case { name, file, options: EXPORTER_OPTIONS, checks, enabled_in_kicad: true }
}

fn regression_case(name: &'static str, options: u32, checks: Vec<Check>) -> Case {
    let file = format!("{name}.kicad_sch");
    Case { name, file, options, checks, enabled_in_kicad: true }
}

fn disabled(mut case: Case) -> Case {
    case.enabled_in_kicad = false;
    case
}

fn cases() -> Vec<Case> {
    vec![
        spice_case(
            "rectifier",
            vec![tran(0.0, &[("V(/in)", 0.0), ("V(/out)", 0.0)]), tran(9250e-6, &[("V(/in)", 5.0), ("V(/out)", 4.26)]), tran(10e-3, &[("V(/in)", 0.0), ("V(/out)", 4.24)])],
        ),
        disabled(spice_case("chirp", vec![])),
        spice_case(
            "opamp",
            vec![
                tran(0.0, &[("V(/in)", 0.0), ("V(/out)", 0.0)]),
                tran(250e-6, &[("V(/in)", 500e-3), ("V(/out)", 1.0)]),
                tran(500e-6, &[("V(/in)", 0.0), ("V(/out)", 0.0)]),
                tran(750e-6, &[("V(/in)", -500e-3), ("V(/out)", -1.0)]),
                tran(1e-3, &[("V(/in)", 0.0), ("V(/out)", 0.0)]),
            ],
        ),
        spice_case(
            "npn_ce_amp",
            vec![
                tran(900e-6, &[("V(/in)", 0.0), ("V(/out)", 5.32)]),
                tran(925e-6, &[("V(/in)", 10e-3), ("V(/out)", 5.30)]),
                tran(950e-6, &[("V(/in)", 0.0), ("V(/out)", 5.88)]),
                tran(975e-6, &[("V(/in)", -10e-3), ("V(/out)", 5.91)]),
                tran(1e-3, &[("V(/in)", 0.0), ("V(/out)", 5.32)]),
            ],
        ),
        spice_case("rlc", vec![tran(9.43e-3, &[("V(/Vp)", -19e-3), ("I(Rs1)", 19e-3)]), tran(9.74e-3, &[("V(/Vp)", 19e-3), ("I(Rs1)", -19e-3)])]),
        spice_case("potentiometers", vec![op(0.5, "V(/out1)"), op(0.7, "V(/out2)"), op(0.9, "V(/out3)")]),
        spice_case(
            "tlines",
            vec![
                tran(910e-6, &[("V(/z0_in)", 1.0), ("V(/z0_out)", 0.0), ("V(/rlgc_in)", 1.0), ("V(/rlgc_out)", 0.0)]),
                tran(970e-6, &[("V(/z0_in)", 0.0), ("V(/z0_out)", 1.0), ("V(/rlgc_in)", 0.0), ("V(/rlgc_out)", 1.0)]),
            ],
        ),
        disabled(spice_case("sources", vec![])),
        spice_case(
            "cmos_not",
            vec![
                tran(0.0, &[("V(/in)", 2.5), ("V(/out)", 2.64)]),
                tran(250e-6, &[("V(/in)", 5.0), ("V(/out)", 0.013)]),
                tran(500e-6, &[("V(/in)", 2.5), ("V(/out)", 2.64)]),
                tran(750e-6, &[("V(/in)", 0.0), ("V(/out)", 5.0)]),
                tran(1e-3, &[("V(/in)", 2.5), ("V(/out)", 2.64)]),
            ],
        ),
        disabled(spice_case("instance_params", vec![])),
        spice_case(
            "fliege_filter",
            vec![ac(0.8e3, &[("V(/in)", 1.0), ("V(/out)", 1.0)]), ac(1.061e3, &[("V(/in)", 1.0), ("V(/out)", 0.0)]), ac(1.2e3, &[("V(/in)", 1.0), ("V(/out)", 1.0)])],
        ),
        spice_case(
            "switches",
            vec![
                tran(0.5e-3, &[("V(/inswv)", 0.0), ("V(/outswv)", 0.0)]),
                tran(1.5e-3, &[("V(/inswv)", 1.0), ("V(/outswv)", 5.0)]),
                tran(2.5e-3, &[("V(/inswv)", 0.0), ("V(/outswv)", 0.0)]),
            ],
        ),
        disabled(spice_case(
            "directives",
            vec![
                tran(9.25e-3, &[("V(/in)", 1.0), ("V(/out)", -900e-3), ("I(XR1)", 1e-3)]),
                tran(9.50e-3, &[("V(/in)", 0.0), ("V(/out)", 0.0), ("I(XR1)", 1e-3)]),
                tran(9.75e-3, &[("V(/in)", -1.0), ("V(/out)", 900e-3), ("I(XR1)", 1e-3)]),
                tran(10e-3, &[("V(/in)", 0.0), ("V(/out)", 0.0), ("I(XR1)", 1e-3)]),
            ],
        )),
        disabled(spice_case(
            "legacy_laser_driver",
            vec![tran(95e-9, &[("I(D1)", 0.0)]), Check::Tran(110e-9, vec![("I(D1)", 0.770)], 0.1), tran(150e-9, &[("I(D1)", 0.0)])],
        )),
        spice_case("legacy_pot", vec![op(0.5, "V(/out1)"), op(0.7, "V(/out2)"), op(0.9, "V(/out3)")]),
        spice_case("legacy_pspice", vec![ac(190.0, &[("V(/VIN)", db(-186e-3)), ("V(VOUT)", db(87e-3))])]),
        spice_case("legacy_rectifier", vec![tran(0.0, &[("V(/signal_in)", 0.0), ("V(/rect_out)", 0.0)]), tran(9.75e-3, &[("V(/signal_in)", 1.5), ("V(/rect_out)", 823e-3)])]),
        spice_case("legacy_sallen_key", vec![ac(1.0, &[("V(/lowpass)", db(0.0))]), ac(1e3, &[("V(/lowpass)", db(-2.9))])]),
        disabled(spice_case("legacy_sources", vec![])),
        spice_case(
            "legacy_opamp",
            vec![
                tran(0.0, &[("V(/in)", 0.0), ("V(/out)", 0.0)]),
                tran(250e-6, &[("V(/in)", 500e-3), ("V(/out)", 1.0)]),
                tran(500e-6, &[("V(/in)", 0.0), ("V(/out)", 0.0)]),
                tran(750e-6, &[("V(/in)", -500e-3), ("V(/out)", -1.0)]),
                tran(1e-3, &[("V(/in)", 0.0), ("V(/out)", 0.0)]),
            ],
        ),
        regression_case(
            "issue13591",
            REGRESSION_OPTIONS,
            vec![Check::Tran(100e-6, vec![("I(R1)", 0.0), ("I(R2)", 0.0)], 0.00001), Check::Tran(500e-6, vec![("I(R1)", 0.0), ("I(R2)", 0.0)], 0.00001)],
        ),
        regression_case(
            "issue13431",
            REGRESSION_OPTIONS & !OPTION_SAVE_ALL_CURRENTS,
            vec![tran(0.005, &[("V(/soft_start)", 2.489)]), tran(0.012, &[("V(/soft_start)", 5.100)])],
        ),
        disabled(regression_case("issue13112", REGRESSION_OPTIONS, vec![tran(0.01, &[("V(out)", -0.060)]), tran(0.02, &[("V(out)", 0.856)])])),
        regression_case("issue13162", REGRESSION_OPTIONS, vec![tran(0.030, &[("V(out)", 0.000829682)]), tran(0.035, &[("V(out)", -0.000829692)])]),
        regression_case("issue12505", REGRESSION_OPTIONS, vec![tran(0.015, &[("V(Net-_R1-Pad2_)", -311.0)]), tran(0.025, &[("V(Net-_R1-Pad2_)", 311.0)])]),
        regression_case("issue16223", REGRESSION_OPTIONS, vec![tran(0.0, &[("V(PRBS_OUTPUT)", 5.114)]), tran(1e-6, &[("V(PRBS_OUTPUT)", -0.1144)])]),
    ]
}

fn eeschema_data() -> PathBuf {
    kicad_ref().join("qa/data/eeschema")
}

fn ngspice() -> Ngspice {
    Ngspice::locate().unwrap_or_else(|error| panic!("{error}"))
}

fn write_netlist(file: &Path, options: u32) -> Result<String, String> {
    let previous = env::current_dir().map_err(|e| e.to_string())?;
    if !file.with_extension("kicad_pro").exists() {
        env::set_current_dir(file.parent().ok_or("a schematic has a directory")?).map_err(|e| e.to_string())?;
    }
    let result = with_netlist(file, |netlist| {
        let mut exporter = SpiceExporter::new(netlist, false);
        let text = exporter.write_netlist(options);
        if exporter.reporter.has_message() { Err(exporter.reporter.text()) } else { Ok(text) }
    });
    env::set_current_dir(previous).map_err(|e| e.to_string())?;
    result
}

fn ibis_cache_includes(netlist: &str) -> Vec<PathBuf> {
    netlist
        .lines()
        .filter_map(|line| line.strip_prefix(".include \"")?.strip_suffix('"'))
        .map(PathBuf::from)
        .filter(|path| path.extension().is_some_and(|e| e == "cache") && path.parent().and_then(Path::file_name).is_some_and(|d| d == "ibis"))
        .collect()
}

fn kicad_ibis_cache(root: &Path) -> Result<PathBuf, String> {
    let out = match root.strip_prefix(kicad_ref()) {
        Ok(relative) => oracle_root().join("sim/ibis-cache").join(relative.with_extension("")),
        Err(_) => root.with_file_name("kicad-cache"),
    };
    if out.is_dir() {
        return Ok(out);
    }
    let io = |e: std::io::Error| e.to_string();
    let work = env::temp_dir().join(format!("kelvin-ibis-oracle-{}", std::process::id()));
    let project = work.join("project");
    fs::create_dir_all(&project).map_err(io)?;
    let dir = root.parent().ok_or("a schematic has a directory")?;
    for entry in fs::read_dir(dir).map_err(io)?.flatten() {
        let path = entry.path();
        if path == root || path == root.with_extension("kicad_pro") || path.extension().is_some_and(|e| e == "ibs") {
            fs::copy(&path, project.join(entry.file_name())).map_err(io)?;
        }
    }
    let cache = work.join("cache");
    let mut command = crate::kicad_cli::command();
    command.args(["sch", "export", "netlist", "--format", "spice", "--output"]).arg(work.join("kicad.spice"));
    command.arg(project.join(root.file_name().ok_or("a schematic has a name")?)).env("KICAD_CACHE_HOME", &cache).current_dir(&project);
    let result = export_ibis_cache(&mut command, &work, &cache, &out, IBIS_LIMIT);
    let _ = fs::remove_dir_all(&work);
    result
}

const IBIS_LIMIT: Duration = Duration::from_secs(180);

fn export_ibis_cache(command: &mut Command, work: &Path, cache: &Path, out: &Path, limit: Duration) -> Result<PathBuf, String> {
    let io = |e: std::io::Error| e.to_string();
    run_logged(command, &work.join("kicad.log"), limit).map_err(|reason| format!("kicad-cli sch export netlist {reason}"))?;
    let produced = cache.join(if cfg!(any(windows, target_os = "macos")) { "KiCad" } else { "kicad" }).join("10.0/ibis");
    if !produced.is_dir() {
        return Err(format!("kicad-cli ended with exit code 0 and wrote no {}", produced.display()));
    }
    let copied = fs::create_dir_all(out).map_err(io).and_then(|()| {
        for entry in fs::read_dir(&produced).map_err(io)?.flatten() {
            fs::copy(entry.path(), out.join(entry.file_name())).map_err(io)?;
        }
        Ok(out.to_path_buf())
    });
    if copied.is_err() {
        let _ = fs::remove_dir_all(out);
    }
    copied
}

fn ibis_writers_project() -> Result<PathBuf, String> {
    let dir = oracle_root().join("sim/ibis-writers");
    let root = dir.join("ibis.kicad_sch");
    if root.exists() {
        return Ok(root);
    }
    let io = |e: std::io::Error| e.to_string();
    let demo = kicad_ref().join("demos/simulation/ibis");
    let mut text = fs::read_to_string(demo.join("ibis.kicad_sch")).map_err(io)?;
    for (name, old, new) in [
        ("Sim.Library", "ibis_v1_1.ibs", "ibis_v5_1.ibs"),
        ("Sim.Ibis.Pin", "4", "B1"),
        ("Sim.Ibis.Model", "Output", "AC40"),
        ("Sim.Ibis.Pin", "3", "B2"),
        ("Sim.Ibis.Model", "Input", "DQ40_ODT40"),
    ] {
        text = text.replace(&format!("(property \"{name}\" \"{old}\""), &format!("(property \"{name}\" \"{new}\""));
    }
    fs::create_dir_all(&dir).map_err(io)?;
    fs::copy(demo.join("ibis.kicad_pro"), dir.join("ibis.kicad_pro")).map_err(io)?;
    fs::copy(eeschema_data().join("ibis_v5_1.ibs"), dir.join("ibis_v5_1.ibs")).map_err(io)?;
    fs::write(&root, text).map_err(io)?;
    Ok(root)
}

fn with_kicad_ibis_cache(root: &Path, netlist: &str) -> Result<String, String> {
    if ibis_cache_includes(netlist).is_empty() {
        return Ok(netlist.to_string());
    }
    let cache = kicad_ibis_cache(root)?;
    let mut text = String::new();
    for line in netlist.split_inclusive('\n') {
        match ibis_cache_includes(line).first().and_then(|path| path.file_name()) {
            Some(name) => text += &format!(".include \"{}\"\n", cache.join(name).to_string_lossy().replace('\\', "/")),
            None => text += line,
        }
    }
    Ok(text)
}

#[derive(Default)]
struct IbisTally {
    equal: usize,
    different: Vec<String>,
}

impl IbisTally {
    fn compare(&mut self, root: &Path, netlist: &str) {
        let includes = ibis_cache_includes(netlist);
        if includes.is_empty() {
            return;
        }
        let name = crate::fs_util::corpus_name(root);
        let cache = match kicad_ibis_cache(root) {
            Ok(cache) => cache,
            Err(error) => return self.different.push(format!("{name}: {error}")),
        };
        for include in includes {
            let file_name = include.file_name().unwrap_or_default();
            let kelvin = fs::read(&include).unwrap_or_default();
            let kicad = fs::read(cache.join(file_name)).unwrap_or_default();
            if kelvin == kicad && !kicad.is_empty() {
                self.equal += 1;
            } else {
                self.different.push(format!("{name}: {}", file_name.to_string_lossy()));
            }
        }
    }
}

fn run_test_netlist(ngspice: &Ngspice, netlist: &str) -> Result<SimResults, String> {
    let session = Session {
        before: vec!["set ngbehavior=ps".to_string(), "setseed 1".to_string()],
        netlist: netlist.to_string(),
        after_run: vec!["linearize".to_string()],
        timeout: Some(TIMEOUT),
        ..Session::default()
    };
    let results = ngspice.run(&session).map_err(|e| e.to_string())?;
    if results.log.contains("MIF-ERROR") {
        return Err("MIF-ERROR in the ngspice log".to_string());
    }
    if results.log.contains("Error: circuit not parsed") {
        return Err("Error: circuit not parsed".to_string());
    }
    Ok(results)
}

fn test_point(results: &SimResults, x_name: &str, x_value: f64, values: &[(&str, f64)], max_rel_error: f64) -> Vec<String> {
    let x = results.get_real_vector(x_name, None);
    let delta = |i: Option<usize>| i.and_then(|i| x.get(i)).map_or(f64::INFINITY, |&v| (x_value - v).abs());
    let Some(i) = (0..x.len()).find(|&i| delta(Some(i)) <= delta(i.checked_sub(1)) && delta(Some(i)) <= delta(Some(i + 1))) else {
        return vec![format!("no point of '{x_name}' near {x_value}")];
    };
    let mut failures = Vec::new();
    for &(name, reference) in values {
        let y = results.get_gain_vector(name, None);
        if y.len() < i + 1 {
            failures.push(format!("{name}: {} values, needs {}", y.len(), i + 1));
            continue;
        }
        let max_error = match (reference * max_rel_error).abs() {
            0.0 => max_rel_error,
            error => error,
        };
        if (y[i] - reference).abs() > max_error {
            failures.push(format!("{name} at {x_name} = {}: {} against {reference} (tolerance {max_error})", x[i], y[i]));
        }
    }
    failures
}

fn test_op_point(results: &SimResults, reference: f64, name: &str, max_rel_error: f64) -> Vec<String> {
    let vector = results.get_real_vector(name, None);
    if vector.len() != 1 {
        return vec![format!("{name}: {} values, needs 1", vector.len())];
    }
    if (vector[0] - reference).abs() > max_rel_error {
        return vec![format!("{name}: {} against {reference} (tolerance {max_rel_error})", vector[0])];
    }
    Vec::new()
}

fn run_case(ngspice: &Ngspice, case: &Case, ibis: &mut IbisTally) -> Result<usize, Vec<String>> {
    let file = eeschema_data().join(&case.file);
    let netlist = write_netlist(&file, case.options).map_err(|e| vec![format!("export: {e}")])?;
    ibis.compare(&file, &netlist);
    let results = run_test_netlist(ngspice, &netlist).map_err(|e| vec![e])?;
    let mut failures = Vec::new();
    let mut points = 0;
    for check in &case.checks {
        failures.extend(match check {
            Check::Tran(time, values, tolerance) => test_point(&results, "time", *time, values, *tolerance),
            Check::Ac(frequency, values, tolerance) => test_point(&results, "frequency", *frequency, values, *tolerance),
            Check::Op(value, name, tolerance) => test_op_point(&results, *value, name, *tolerance),
        });
        points += match check {
            Check::Tran(_, values, _) | Check::Ac(_, values, _) => values.len(),
            Check::Op(..) => 1,
        };
    }
    if failures.is_empty() {
        return Ok(points);
    }
    failures.push(format!("NGSPICE LOG\n===========\n{}\nOriginal Netlist\n----------------\n{netlist}", results.log));
    Err(failures)
}

fn export_checks() -> Vec<(String, Result<(), String>)> {
    let mut checks = Vec::new();
    for fixture in ["opamp", "npn_ce_amp", "parallel_caps"] {
        let file = eeschema_data().join(format!("spice_netlists/{fixture}/{fixture}.kicad_sch"));
        let result = with_netlist(&file, |netlist| {
            let mut exporter = SpiceExporter::new(netlist, false);
            let first = exporter.write_netlist(EXPORTER_OPTIONS);
            let second = exporter.write_netlist(EXPORTER_OPTIONS);
            if exporter.reporter.has_message() {
                return Err(exporter.reporter.text());
            }
            if first == second { Ok(()) } else { Err(format!("first export:\n{first}\nsecond export:\n{second}")) }
        });
        checks.push((format!("RepeatedExportIsDeterministic {fixture}"), result));
    }
    let shared = write_netlist(&eeschema_data().join("spice_netlists/dual_subckt/dual_subckt.kicad_sch"), EXPORTER_OPTIONS).and_then(|text| {
        if !text.contains("OPA192#1") && text.contains("OPA192") { Ok(()) } else { Err(text) }
    });
    checks.push(("SharedSubcktModelKeepsItsName".to_string(), shared));
    let fft = with_netlist(&eeschema_data().join("issue13591.kicad_sch"), |netlist| {
        let mut exporter = SpiceExporter::new(netlist, false);
        let text = exporter.circuit_netlist("linearize v(/out)\nfft v(/out)", REGRESSION_OPTIONS);
        let mut in_control = false;
        for line in text.split('\n') {
            let line = line.trim().to_lowercase();
            if line == ".control" {
                in_control = true;
            } else if line == ".endc" {
                in_control = false;
            } else if !in_control && (line.starts_with("linearize") || line.starts_with("fft")) {
                return Err(format!("Bare control command leaked into netlist: {line}"));
            }
        }
        Ok(())
    });
    checks.push(("FFTCommandNotBareInNetlist".to_string(), fft));
    checks
}

fn run_workbook(netlist: &Netlist, ngspice: &Ngspice) -> Result<Vec<String>, String> {
    let (mut workbook, message) = init_workbook(netlist);
    if workbook.tabs.is_empty() {
        return Err(message.unwrap_or_else(|| "The schematic has no simulation command and the project has no workbook.".to_string()));
    }
    let mut lines = Vec::new();
    for index in 0..workbook.tabs.len() {
        let run = workbook.run_tab(netlist, ngspice, index, &[], &[], &[], Some(TIMEOUT)).map_err(|error| error.0)?;
        let kept = workbook.tabs[index].plot.as_ref().map_or(0, |plot| plot.traces.len());
        let measurements: Vec<String> = workbook.tabs[index]
            .plot
            .iter()
            .flat_map(|plot| plot.measurements.iter())
            .zip(&run.measurements)
            .map(|((expression, format), value)| format!("{expression} [{format}] = {value}"))
            .collect();
        lines.push(format!(
            "tab {} {}: {} signals, {kept} traces, {} with data{}{}",
            index + 1,
            type_to_name(run.simulation.sim_type, true),
            run.simulation.signals.len(),
            run.traces.len(),
            if measurements.is_empty() { "" } else { "; " },
            measurements.join("; ")
        ));
    }
    Ok(lines)
}

fn workbook_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    entries.sort();
    for entry in entries {
        if entry.is_dir() {
            workbook_files(&entry, found);
        } else if entry.extension().is_some_and(|ext| ext == "wbk") {
            found.push(entry);
        }
    }
}

fn kicad10_workbook(mut value: serde_json::Value) -> Result<serde_json::Value, String> {
    let object = value.as_object_mut().ok_or("the workbook is not an object")?;
    object.insert("version".to_string(), 7.into());
    object.entry("custom_cursors").or_insert(2.into());
    let mut slots: Vec<serde_json::Value> = vec![serde_json::json!({ "x_format": "3~s", "y_format": "3~V" }); 3];
    for tab in object.get("tabs").and_then(|tabs| tabs.as_array()).into_iter().flatten() {
        for trace_js in tab.get("traces").and_then(|t| t.as_array()).into_iter().flatten() {
            for (key, slot) in [("cursorD", 2), ("cursor1", 0), ("cursor2", 1)] {
                if let Some(cursor) = trace_js.get(key) {
                    slots[slot] = serde_json::json!({ "x_format": cursor["x_format"], "y_format": cursor["y_format"] });
                }
            }
        }
    }
    for tab in object.get_mut("tabs").and_then(|tabs| tabs.as_array_mut()).into_iter().flatten() {
        for trace_js in tab.get_mut("traces").and_then(|t| t.as_array_mut()).into_iter().flatten() {
            for (key, slot) in [("cursor1", 1), ("cursor2", 2)] {
                if let Some(cursor) = trace_js.get_mut(key) {
                    cursor["x_format"] = slots[slot]["x_format"].clone();
                    cursor["y_format"] = slots[slot]["y_format"].clone();
                }
            }
        }
    }
    for tab in object.get_mut("tabs").and_then(|tabs| tabs.as_array_mut()).into_iter().flatten() {
        for command in tab.get_mut("commands").and_then(|c| c.as_array_mut()).into_iter().flatten() {
            if let Some(text) = command.as_str() {
                *command = text.trim_end().into();
            }
        }
        let analysis = tab.get("analysis").and_then(|a| a.as_str()).unwrap_or_default().to_string();
        let third_axis = tab.get("fixedY3scale").is_some();
        let Some(traces) = tab.get_mut("traces").and_then(|t| t.as_array_mut()) else { continue };
        let mut power = third_axis;
        for trace_js in traces.iter_mut() {
            let trace_type = trace_js.get("trace_type").and_then(|t| t.as_u64()).unwrap_or_default() as u32;
            power |= trace_type & 0x10 != 0;
            let signal = trace_js.get("signal").and_then(|s| s.as_str()).unwrap_or_default();
            let name = signal.strip_suffix(" (gain)").or_else(|| signal.strip_suffix(" (phase)")).unwrap_or(signal);
            let suffix = if trace_type & 0x08 != 0 { " (gain)" } else if trace_type & 0x04 != 0 { " (phase)" } else { "" };
            trace_js["signal"] = format!("{name}{suffix}").into();
        }
        if !traces.is_empty() && (analysis == "TRAN" || analysis == "DC") {
            tab["margins"] = serde_json::json!({ "top": 30, "right": if power { 160 } else { 70 }, "bottom": 45, "left": 70 });
        }
    }
    Ok(value)
}

fn workbook_check(path: &Path) -> Result<(), String> {
    let original = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value = json::parse(&original).map_err(|e| e.to_string())?;
    if json::dump(&value) != original {
        return Err("the JSON writer does not give the file back".to_string());
    }
    let expected = json::dump(&kicad10_workbook(value)?);
    let mut workbook = Workbook::default();
    workbook.load(&original).map_err(|e| e.0)?;
    let saved = workbook.save();
    if saved != expected {
        let line = saved.lines().zip(expected.lines()).position(|(a, b)| a != b).unwrap_or(saved.lines().count().min(expected.lines().count()));
        return Err(format!(
            "the saved workbook differs at line {}: '{}' against '{}'",
            line + 1,
            saved.lines().nth(line).unwrap_or_default(),
            expected.lines().nth(line).unwrap_or_default()
        ));
    }
    let mut again = Workbook::default();
    again.load(&saved).map_err(|e| e.0)?;
    if again.save() != saved {
        return Err("a second load and save changes the workbook".to_string());
    }
    Ok(())
}

fn corpus_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for dir in [eeschema_data().join("spice_netlists"), kicad_ref().join("demos/simulation")] {
        let mut entries: Vec<PathBuf> = fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        entries.sort();
        for project in entries.into_iter().filter(|p| p.is_dir()) {
            let mut files: Vec<PathBuf> = fs::read_dir(&project).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            files.sort();
            roots.extend(files.into_iter().filter(|f| f.extension().is_some_and(|e| e == "kicad_sch") && f.with_extension("kicad_pro").exists()));
        }
    }
    roots
}

fn kicad_spice_netlist(root: &Path) -> Option<String> {
    let relative = root.strip_prefix(kicad_ref()).ok()?;
    let oracle = oracle_root().join("netlist/spice").join(relative);
    let bytes = fs::read(oracle.with_extension("kicad_sch.spice")).ok()?;
    Some(String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
}

fn run_project_netlist(ngspice: &Ngspice, root: &Path, netlist: &str, compatibility: Vec<String>) -> Result<SimResults, String> {
    let session = Session {
        before: compatibility.into_iter().chain(["setseed 1".to_string()]).collect(),
        netlist: netlist.to_string(),
        after_load: vec!["esave none".to_string()],
        input_dir: root.parent().map(Path::to_path_buf),
        timeout: Some(TIMEOUT),
        ..Session::default()
    };
    ngspice.run(&session).map_err(|e| e.to_string())
}

#[derive(Default)]
struct VectorTally {
    identical: usize,
    close: usize,
    converged: usize,
    unrepeatable: usize,
    different: Vec<String>,
}

impl VectorTally {
    fn add(&mut self, other: VectorTally) {
        self.identical += other.identical;
        self.close += other.close;
        self.converged += other.converged;
        self.unrepeatable += other.unrepeatable;
        self.different.extend(other.different);
    }
}

fn flat(data: &Data) -> Vec<f64> {
    match data {
        Data::Real(values) => values.clone(),
        Data::Complex(values) => values.iter().flat_map(|&(re, im)| [re, im]).collect(),
    }
}

fn unrepeatable_vectors(first: &SimResults, second: &SimResults) -> BTreeSet<String> {
    let (Some(first), Some(second)) = (first.plot(&first.current_plot), second.plot(&second.current_plot)) else {
        return BTreeSet::new();
    };
    first
        .raw
        .vectors
        .iter()
        .filter(|vector| {
            second.raw.vectors.iter().find(|other| other.name == vector.name).is_none_or(|other| {
                let (a, b) = (flat(&vector.data), flat(&other.data));
                a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| x.to_bits() != y.to_bits())
            })
        })
        .map(|vector| vector.name.clone())
        .collect()
}

const NGSPICE_RELTOL: f64 = 1e-3;
const NGSPICE_ABSTOL: f64 = 1e-12;

fn compare_results(kicad: &SimResults, kelvin: &SimResults, unrepeatable: &BTreeSet<String>, tally: &mut VectorTally) -> bool {
    let (Some(expected), Some(actual)) = (kicad.plot(&kicad.current_plot), kelvin.plot(&kelvin.current_plot)) else {
        tally.different.push("no current plot".to_string());
        return false;
    };
    let mut same = true;
    let mut names: Vec<&str> = expected.raw.vectors.iter().map(|v| v.name.as_str()).collect();
    let mut kelvin_names: Vec<&str> = actual.raw.vectors.iter().map(|v| v.name.as_str()).collect();
    names.sort();
    kelvin_names.sort();
    if names != kelvin_names {
        tally.different.push(format!("vector names differ: {names:?} against {kelvin_names:?}"));
        return false;
    }
    for vector in &expected.raw.vectors {
        let other = actual.raw.vectors.iter().find(|v| v.name == vector.name).expect("same names");
        let (a, b) = (flat(&vector.data), flat(&other.data));
        if unrepeatable.contains(&vector.name) {
            tally.unrepeatable += 1;
        } else if a.len() != b.len() {
            tally.different.push(format!("{}: {} points against {}", vector.name, a.len(), b.len()));
            same = false;
        } else if a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()) {
            tally.identical += 1;
        } else if a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= 1e-9 * x.abs().max(y.abs()) + 1e-30) {
            tally.close += 1;
        } else if a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= NGSPICE_RELTOL * x.abs().max(y.abs()) + NGSPICE_ABSTOL) {
            tally.converged += 1;
        } else {
            let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
            tally.different.push(format!("{}: largest difference {worst:e}", vector.name));
            same = false;
        }
    }
    same
}

pub fn compare(args: &[&str]) -> ExitCode {
    let filter = args.first().copied();
    let ngspice = ngspice();
    println!("ngspice: {}", ngspice.library.display());
    let mut gate_failed = false;

    let (mut passed, mut failed, mut points) = (0, 0, 0);
    let (mut disabled_passed, mut disabled_failed) = (0, 0);
    let mut ibis = IbisTally::default();
    for case in cases().iter().filter(|case| filter.is_none_or(|f| case.name.contains(f))) {
        let outcome = run_case(&ngspice, case, &mut ibis);
        match (&outcome, case.enabled_in_kicad) {
            (Ok(count), true) => {
                passed += 1;
                points += count;
            }
            (Ok(_), false) => disabled_passed += 1,
            (Err(_), true) => failed += 1,
            (Err(_), false) => disabled_failed += 1,
        }
        let state = if case.enabled_in_kicad { "" } else { " (disabled in KiCad)" };
        match outcome {
            Ok(count) => println!("PASS {}{state}: {count} values", case.name),
            Err(failures) => {
                println!("FAIL {}{state}:", case.name);
                for failure in &failures {
                    for line in failure.lines() {
                        println!("    {line}");
                    }
                }
            }
        }
    }
    println!("KiCad QA simulation tests: {passed} passed ({points} values), {failed} failed; disabled in KiCad: {disabled_passed} pass, {disabled_failed} fail");
    gate_failed |= failed > 0;

    if filter.is_none() {
        let checks = export_checks();
        let check_failures = checks.iter().filter(|(_, result)| result.is_err()).count();
        for (name, result) in &checks {
            match result {
                Ok(()) => println!("PASS {name}"),
                Err(message) => println!("FAIL {name}: {}", message.lines().next().unwrap_or_default()),
            }
        }
        println!("export checks: {} passed, {check_failures} failed", checks.len() - check_failures);
        gate_failed |= check_failures > 0;
    }

    let mut workbooks = Vec::new();
    workbook_files(&kicad_ref().join("demos"), &mut workbooks);
    let (mut workbooks_equal, mut workbooks_failed) = (0, 0);
    for path in workbooks.iter().filter(|path| filter.is_none_or(|f| path.to_string_lossy().contains(f))) {
        let name = crate::fs_util::corpus_name(path);
        match workbook_check(path) {
            Ok(()) => workbooks_equal += 1,
            Err(error) => {
                workbooks_failed += 1;
                println!("FAIL workbook {name}: {error}");
            }
        }
    }
    println!("workbooks: {workbooks_equal} saved as KiCad 10 saves them, {workbooks_failed} failed");
    gate_failed |= workbooks_failed > 0;

    let mut tally = VectorTally::default();
    let (mut same_runs, mut different_runs, mut no_oracle, mut both_failed, mut simulated) = (0, 0, Vec::new(), Vec::new(), 0);
    let mut frame_failed = Vec::new();
    for root in corpus_roots().iter().filter(|root| filter.is_none_or(|f| root.to_string_lossy().contains(f))) {
        let name = crate::fs_util::corpus_name(root);
        let Some(kicad_netlist) = kicad_spice_netlist(root) else {
            no_oracle.push(name);
            continue;
        };
        let kelvin = with_netlist(root, |netlist| {
            let compatibility = project_compatibility_mode(netlist).setting_commands();
            let mut exporter = SpiceExporter::new(netlist, false);
            let text = exporter.write_netlist(OPTION_SIM_COMMAND);
            Ok((text, compatibility, run_workbook(netlist, &ngspice)))
        });
        let Ok((kelvin_netlist, compatibility, full)) = kelvin else {
            different_runs += 1;
            println!("DIFF {name}: Kelvin export failed: {}", kelvin.err().unwrap_or_default());
            continue;
        };
        ibis.compare(root, &kelvin_netlist);
        let kicad_netlist = match with_kicad_ibis_cache(root, &kicad_netlist) {
            Ok(netlist) => netlist,
            Err(error) => {
                different_runs += 1;
                println!("DIFF {name}: KiCad's IBIS cache: {error}");
                continue;
            }
        };
        match full {
            Ok(lines) => {
                simulated += 1;
                for line in lines {
                    println!("RUN {name}: {line}");
                }
            }
            Err(error) => frame_failed.push(format!("{name}: {}", error.lines().next().unwrap_or_default())),
        }
        let expected = run_project_netlist(&ngspice, root, &kicad_netlist, compatibility.clone());
        let actual = run_project_netlist(&ngspice, root, &kelvin_netlist, compatibility.clone());
        match (expected, actual) {
            (Ok(expected), Ok(actual)) if expected.plots.is_empty() && actual.plots.is_empty() => both_failed.push(name),
            (Ok(expected), Ok(actual)) => {
                let mut project = VectorTally::default();
                let mut same = compare_results(&expected, &actual, &BTreeSet::new(), &mut project);
                if !same && let Ok(again) = run_project_netlist(&ngspice, root, &kicad_netlist, compatibility) {
                    let unrepeatable = unrepeatable_vectors(&expected, &again);
                    if !unrepeatable.is_empty() {
                        println!("UNREPEATABLE {name}: {}", unrepeatable.iter().cloned().collect::<Vec<_>>().join(", "));
                        project = VectorTally::default();
                        same = compare_results(&expected, &actual, &unrepeatable, &mut project);
                    }
                }
                if same {
                    same_runs += 1;
                } else {
                    different_runs += 1;
                    println!("DIFF {name}: {}", project.different.join("; "));
                }
                tally.add(project);
            }
            (Err(e), _) | (_, Err(e)) => {
                different_runs += 1;
                println!("DIFF {name}: run failed: {e}");
            }
        }
    }
    for name in &both_failed {
        println!("NO-PLOT {name}: neither netlist gives a plot");
    }
    for line in &frame_failed {
        println!("SIM-FAIL {line}");
    }
    println!(
        "corpus: {same_runs} projects with equal results ({} vectors identical, {} within 1e-9, {} within ngspice tolerances, \
         {} that two runs of KiCad's netlist give differently), {different_runs} different, {} without a plot from either netlist, {} without a KiCad netlist ({}); simulator on \
         the project's workbook: {simulated} ran every tab, {} failed",
        tally.identical,
        tally.close,
        tally.converged,
        tally.unrepeatable,
        both_failed.len(),
        no_oracle.len(),
        no_oracle.join(", "),
        frame_failed.len()
    );
    gate_failed |= different_runs > 0;
    if filter.is_none_or(|f| "ibis-writers".contains(f)) {
        match ibis_writers_project().and_then(|root| write_netlist(&root, OPTION_SIM_COMMAND).map(|netlist| (root, netlist))) {
            Ok((root, netlist)) => ibis.compare(&root, &netlist),
            Err(error) => ibis.different.push(format!("ibis-writers: {error}")),
        }
    }
    for line in &ibis.different {
        println!("DIFF IBIS cache {line}");
    }
    println!("IBIS cache files: {} equal to KiCad's, {} different", ibis.equal, ibis.different.len());
    gate_failed |= !ibis.different.is_empty();
    println!("{}", crate::oracle_run::child_process_line());
    if gate_failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

