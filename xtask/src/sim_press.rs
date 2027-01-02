use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{env, fs};

use kelvin_engine::sch::netlist::spice::{OPTION_SAVE_ALL_CURRENTS, OPTION_SAVE_ALL_DISSIPATIONS};
use kelvin_engine::sch::netlist::with_netlist;
use kelvin_engine::sim::simulator::frame::{Simulation, project_compatibility_mode, simulate};
use kelvin_engine::sim::simulator::measure::RunExtras;
use kelvin_engine::sim::simulator::ngspice::{Ngspice, SimResults};
use kelvin_engine::sim::simulator::raw::{Data, RawPlot, Vector, read_raw};
use kelvin_engine::sim::simulator::workbook::init_workbook;

use crate::fs_util::{copy_tree, kicad_ref};
use crate::oracle_run::run_logged;

const LIMIT: Duration = Duration::from_secs(900);
const FULL_SCALE_ERROR: f64 = 1e-3;
const ANALYSES: [&str; 11] = [".ac", ".dc", ".tran", ".op", ".disto", ".noise", ".pz", ".sens", ".tf", ".sp", ".end"];

fn demo_projects() -> Vec<PathBuf> {
    let mut queue = vec![kicad_ref().join("demos/simulation")];
    let mut found = Vec::new();
    while let Some(folder) = queue.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                queue.push(path);
            } else if path.extension().is_some_and(|extension| extension == "kicad_pro") && path.with_extension("kicad_sch").is_file() {
                found.push(path.with_extension("kicad_sch"));
            }
        }
    }
    found.sort();
    found
}

struct Press {
    simulation: Simulation,
    options: u32,
    mode: Option<String>,
    origin: &'static str,
}

fn press(ngspice: &Ngspice, root: &Path) -> Result<Press, String> {
    with_netlist(root, |netlist| {
        let (workbook, _) = init_workbook(netlist);
        let named = netlist.loaded.project.as_ref().and_then(|project| project.get("schematic.ngspice.workbook_filename")).and_then(|name| name.as_str().map(str::to_owned)).unwrap_or_default();
        let (command, options, origin) = match workbook.tabs.first() {
            Some(tab) => (tab.sim_command.clone(), tab.sim_options, if named.is_empty() { "schematic" } else { "workbook" }),
            None => (String::new(), 2544, "sources"),
        };
        let mode = project_compatibility_mode(netlist).setting_commands().first().and_then(|command| command.strip_prefix("set ngbehavior=").map(str::to_owned));
        let simulation = simulate(netlist, ngspice, &command, options, &RunExtras::default(), Some(LIMIT))?;
        Ok(Press { simulation, options, mode, origin })
    })
    .map_err(|error| error.to_string())
}

fn kicad_deck(root: &Path, press: &Press) -> Result<PathBuf, String> {
    let folder = root.parent().ok_or("a schematic has a folder")?;
    let output = folder.join("kicad-netlist.cir");
    flatten_nested_braces(folder).map_err(|error| error.to_string())?;
    let mut command = crate::kicad_cli::command();
    command.args(["sch", "export", "netlist", "--format", "spice", "--output"]).arg(&output).arg(root).current_dir(folder);
    run_logged(&mut command, &folder.join("kicad-cli.log"), LIMIT)?;
    let text = fs::read_to_string(&output).map_err(|error| error.to_string())?;
    let mut control = false;
    let mut kept: Vec<&str> = Vec::new();
    for line in text.lines() {
        let low = line.trim().to_lowercase();
        control = (control || low.starts_with(".control")) && !low.starts_with(".endc");
        let first = low.split_whitespace().next().unwrap_or_default();
        if control || low.starts_with(".endc") || !ANALYSES.contains(&first) {
            kept.push(line);
        }
    }
    let mut deck = kept.join("\n");
    deck.push_str("\n.save all\n");
    if press.options & OPTION_SAVE_ALL_CURRENTS != 0 {
        deck.push_str(".probe alli\n");
    }
    if press.options & OPTION_SAVE_ALL_DISSIPATIONS != 0 {
        for line in press.simulation.netlist.lines().filter(|line| line.starts_with(".probe p(")) {
            deck.push_str(&format!("{line}\n"));
        }
    }
    deck.push_str(&format!("{}\n.end\n", press.simulation.command.replace("\r\n", "\n")));
    fs::write(&output, deck).map_err(|error| error.to_string())?;
    Ok(output)
}

fn flatten_nested_braces(folder: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)?.flatten().filter(|entry| entry.path().extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lib"))) {
        let Ok(text) = fs::read_to_string(entry.path()) else { continue };
        let (mut depth, mut flat) = (0, String::with_capacity(text.len()));
        for letter in text.chars() {
            depth -= i32::from(letter == '}');
            flat.push(match letter {
                '{' if depth > 0 => '(',
                '}' if depth > 0 => ')',
                other => other,
            });
            depth += i32::from(letter == '{');
        }
        if depth == 0 && flat != text {
            println!("     KiCad 10 cannot read nested braces: {} gets round ones for its export", entry.path().file_name().unwrap_or_default().to_string_lossy());
            fs::write(entry.path(), flat)?;
        }
    }
    Ok(())
}

fn separate_ngspice(deck: &Path, mode: Option<&str>, seed: u32) -> Result<RawPlot, String> {
    let raw = deck.with_extension(format!("{seed}.raw"));
    let mut command = Command::new(env::var_os("KELVIN_NGSPICE_CONSOLE").unwrap_or_else(|| "ngspice".into()));
    command.current_dir(deck.parent().ok_or("a netlist has a folder")?);
    if let Some(mode) = mode {
        command.arg("-D").arg(format!("ngbehavior={mode}"));
    }
    command.arg("-D").arg(format!("rndseed={seed}")).arg("-b").arg("-r").arg(&raw).arg(deck);
    let log = run_logged(&mut command, &deck.with_extension("log"), LIMIT)?;
    let bytes = fs::read(&raw).map_err(|_| format!("ngspice wrote no result: {}", log))?;
    read_raw(&bytes).map_err(|error| error.to_string())?.into_iter().last().ok_or_else(|| "ngspice wrote an empty result".to_owned())
}

fn magnitudes(data: &Data) -> Vec<f64> {
    match data {
        Data::Real(values) => values.clone(),
        Data::Complex(values) => values.iter().map(|(re, im)| re.hypot(*im)).collect(),
    }
}

fn value_at(x: &[f64], y: &[f64], point: f64) -> f64 {
    let after = x.partition_point(|value| *value < point);
    match after {
        0 => y[0],
        _ if after >= x.len() => y[y.len() - 1],
        _ if x[after] == x[after - 1] => y[after],
        _ => y[after - 1] + (point - x[after - 1]) / (x[after] - x[after - 1]) * (y[after] - y[after - 1]),
    }
}

struct Agreement {
    vectors: usize,
    identical: usize,
    points: usize,
    worst: f64,
    worst_name: String,
    missing: Vec<String>,
}

fn random_vectors(first: &RawPlot, second: &RawPlot) -> Vec<String> {
    let differs = |vector: &&Vector| second.vectors.iter().find(|other| other.name == vector.name).is_none_or(|other| magnitudes(&other.data) != magnitudes(&vector.data));
    first.vectors.iter().filter(differs).map(|vector| vector.name.clone()).collect()
}

fn agreement(kicad: &RawPlot, kelvin: &SimResults, random: &[String]) -> Result<Agreement, String> {
    let own = &kelvin.plot(&kelvin.current_plot).ok_or("Kelvin has no plot")?.raw;
    let axis = |plot: &RawPlot| plot.vectors.iter().find(|vector| matches!(vector.name.as_str(), "time" | "frequency")).map(|vector| magnitudes(&vector.data));
    let (their_axis, our_axis) = (axis(kicad), axis(own));
    let voltages: Vec<&Vector> = kicad.vectors.iter().filter(|vector| vector.kind == "voltage" && !vector.name.contains('#') && !vector.name.contains("probe_int") && !random.contains(&vector.name)).collect();
    let mut result = Agreement { vectors: 0, identical: 0, points: 0, worst: 0.0, worst_name: String::new(), missing: Vec::new() };
    for vector in voltages {
        let Some(ours) = own.vectors.iter().find(|other| other.name.eq_ignore_ascii_case(&vector.name)) else {
            result.missing.push(vector.name.clone());
            continue;
        };
        let (theirs, ours) = (magnitudes(&vector.data), magnitudes(&ours.data));
        if theirs.is_empty() || ours.is_empty() {
            return Err(format!("{} has no points", vector.name));
        }
        result.vectors += 1;
        result.points = result.points.max(theirs.len());
        if theirs.len() == ours.len() && theirs.iter().zip(&ours).all(|(a, b)| a.to_bits() == b.to_bits()) {
            result.identical += 1;
            continue;
        }
        let (low, high) = theirs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(*value), high.max(*value)));
        let scale = (high - low).max(low.abs().max(high.abs()) * 1e-3).max(1e-6);
        let worst = match (&their_axis, &our_axis) {
            (Some(their_axis), Some(our_axis)) => their_axis.iter().zip(&theirs).map(|(x, y)| (value_at(our_axis, &ours, *x) - y).abs()).fold(0.0, f64::max),
            _ => (theirs[0] - ours[0]).abs(),
        } / scale;
        if worst > result.worst {
            result.worst = worst;
            result.worst_name = vector.name.clone();
        }
    }
    Ok(result)
}

pub fn gate(filter: Option<&str>) -> ExitCode {
    let ngspice = Ngspice::locate().unwrap_or_else(|error| panic!("{error}"));
    println!("Kelvin runs {}; KiCad's netlist runs in a separate ngspice process", ngspice.library.display());
    let work = env::temp_dir().join(format!("kelvin-sim-press-{}", std::process::id()));
    fs::create_dir(&work).expect("create a private simulation folder");
    let (mut ran, mut matched, mut total) = (0, 0, 0);
    for source in demo_projects().into_iter().filter(|path| filter.is_none_or(|filter| path.to_string_lossy().contains(filter))) {
        total += 1;
        let name = source.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let folder = work.join(format!("{total}-{name}"));
        copy_tree(source.parent().expect("a schematic has a folder"), &folder).expect("the demo copies");
        let root = folder.join(source.file_name().expect("a schematic has a name"));
        let started = Instant::now();
        let press = match press(&ngspice, &root) {
            Ok(press) => press,
            Err(error) => {
                println!("FAIL {name}: the press gives no result: {error}");
                continue;
            }
        };
        let took = started.elapsed().as_secs_f64();
        if let Some(problem) = &press.simulation.failure {
            println!("FAIL {name}: {} {}", problem.title, problem.cause);
            continue;
        }
        ran += 1;
        let command = press.simulation.command.lines().next().unwrap_or_default().to_owned();
        let compared = kicad_deck(&root, &press).and_then(|deck| {
            let plot = separate_ngspice(&deck, press.mode.as_deref(), 1)?;
            let found = agreement(&plot, &press.simulation.results, &[])?;
            if found.worst <= FULL_SCALE_ERROR {
                return Ok(found);
            }
            let random = random_vectors(&plot, &separate_ngspice(&deck, press.mode.as_deref(), 2)?);
            println!("     {name}: two seeds of KiCad's netlist differ at {}", random.join(", "));
            agreement(&plot, &press.simulation.results, &random)
        });
        match compared {
            Ok(found) if found.vectors > 0 && found.missing.is_empty() && found.worst <= FULL_SCALE_ERROR => {
                matched += 1;
                println!("PASS {name}: {command} from the {}, {took:.1} s, {} voltages over {} points, {} identical, largest difference {:.2e} of full scale", press.origin, found.vectors, found.points, found.identical, found.worst);
            }
            Ok(found) => println!("DIFF {name}: {command}: {} voltages, {} identical, largest difference {:.2e} of full scale at {}, missing {:?}", found.vectors, found.identical, found.worst, found.worst_name, found.missing),
            Err(error) => println!("DIFF {name}: {command}: {error}"),
        }
        for warning in &press.simulation.warnings {
            println!("     {name} warns: {}", warning.title);
        }
    }
    let _ = fs::remove_dir_all(&work);
    println!("one press: {ran} of {total} simulation demos give a result, {matched} match KiCad's netlist in ngspice");
    if total > 0 && matched == total { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
