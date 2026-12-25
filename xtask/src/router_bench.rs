use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;
use std::{env, fs};

use serde_json::{Value, json};

use self::ledger::{Ledger, Stage, State};
use self::record::{Identity, Machine, Record, SCHEMA};
use self::rows::{ROWS, Row};

pub(crate) mod arena;
pub(crate) mod child;
mod compare;
mod contract;
mod gate;
mod intent_truth;
mod ledger;
mod probe;
mod protect;
mod reasons;
mod record;
pub(crate) mod rows;
pub(crate) mod score;
mod geometry;
pub(crate) mod strip;

const USAGE: &str = "usage: route-bench whole|partial|synthetic [--set small|medium|large|xl|stop|nudge|reroute-part|repair|repair-paired|power]... [--row NAME] [--board SUBSTRING] [--repeat N] [--timeout SECONDS] [--args JSON] [--direction-factor N] [--turn-factor N] [--shove-first] [--force-rebuild|--compare-rebuild] [--cancel-after S] [--discard-after S] [--keep DIR] [--out-dir DIR] [--no-kicad-drc] [--determinism] [--threads N] [--require-release]
       route-bench window --out-dir DIR
       route-bench check|record --stage A|B --from RUN.jsonl [--ledger FILE] [--close]
       route-bench check-ledger --base REV [--ledger FILE]
       route-bench contract
       route-bench --probe refill|area|protect|margin --board SLUG
       route-bench intent-truth (--board SLUG | --split SPLIT) [--sample-labels COUNT --seed N]
       route-bench compare A.jsonl B.jsonl [--board SUBSTRING]";

pub(super) struct Options {
    sets: Vec<String>,
    row: Option<String>,
    board: Option<String>,
    repeat: u32,
    timeout: Option<u64>,
    args: Option<Value>,
    cancel_after: Option<Duration>,
    discard_after: Option<Duration>,
    keep: Option<PathBuf>,
    out_dir: PathBuf,
    kicad_drc: bool,
    determinism: bool,
    threads: Option<u32>,
    require_release: bool,
    direction: u8,
    turns: u8,
    shove_first: bool,
    force_rebuild: bool,
    compare_rebuild: bool,
}

fn seconds(text: &str) -> Result<Duration, String> {
    text.parse::<f64>().ok().and_then(|s| Duration::try_from_secs_f64(s).ok()).ok_or_else(|| format!("{text} is not a number of seconds"))
}

fn surcharge(value: &str) -> Result<u8, String> {
    let factor = value.parse::<f64>().ok().filter(|f| (1.0..=2.0).contains(f)).ok_or("expected a factor between 1 and 2")?;
    Ok(((factor - 1.0) * 100.0).round() as u8)
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut options = Options { sets: Vec::new(), row: None, board: None, repeat: 1, timeout: None, args: None, cancel_after: None, discard_after: None, keep: None, out_dir: env::temp_dir().join("router-bench"), kicad_drc: true, determinism: false, threads: None, require_release: false, direction: 0, turns: 0, shove_first: false, force_rebuild: false, compare_rebuild: false };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| iter.next().map(std::string::ToString::to_string).ok_or_else(|| format!("{name} needs a value"));
        match *arg {
            "--set" => options.sets.push(value("--set")?),
            "--row" => options.row = Some(value("--row")?),
            "--board" => options.board = Some(value("--board")?),
            "--repeat" => options.repeat = value("--repeat")?.parse::<u32>().ok().filter(|n| *n > 0).ok_or("--repeat is a number of at least 1")?,
            "--timeout" => options.timeout = Some(value("--timeout")?.parse().map_err(|_| "--timeout is a whole number of seconds")?),
            "--args" => options.args = Some(serde_json::from_str(&value("--args")?).map_err(|e| format!("--args: {e}"))?),
            "--direction-factor" => options.direction = surcharge(&value("--direction-factor")?)?,
            "--turn-factor" => options.turns = surcharge(&value("--turn-factor")?)?,
            "--compare-rebuild" => options.compare_rebuild = true,
            "--force-rebuild" => options.force_rebuild = true,
            "--shove-first" => options.shove_first = true,
            "--cancel-after" => options.cancel_after = Some(seconds(&value("--cancel-after")?)?),
            "--discard-after" => options.discard_after = Some(seconds(&value("--discard-after")?)?),
            "--keep" => options.keep = Some(PathBuf::from(value("--keep")?)),
            "--out-dir" => options.out_dir = PathBuf::from(value("--out-dir")?),
            "--no-kicad-drc" => options.kicad_drc = false,
            "--determinism" => options.determinism = true,
            "--threads" => options.threads = Some(value("--threads")?.parse().map_err(|_| "--threads is a number")?),
            "--require-release" => options.require_release = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    if options.compare_rebuild && (options.repeat != 1 || options.force_rebuild || options.determinism) {
        return Err("--compare-rebuild runs exactly one normal and one forced trial".into());
    }
    Ok(options)
}

fn selected(command: &str, options: &Options) -> Vec<&'static Row> {
    let sets: Vec<&str> = match command {
        "whole" if options.sets.is_empty() => vec!["small"],
        "whole" => options.sets.iter().map(String::as_str).collect(),
        other => vec![other],
    };
    ROWS.iter()
        .filter(|row| options.row.as_ref().map_or_else(|| sets.contains(&row.set), |name| row.name == name))
        .filter(|row| options.board.as_ref().is_none_or(|filter| row.board.contains(filter.as_str())))
        .collect()
}

fn git(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git").args(args).output().map_err(|e| format!("git: {e}"))?;
    if !output.status.success() {
        return Err(format!("git {args:?} failed"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn commit_of_tree() -> Result<(String, bool), String> {
    let head = git(&["rev-parse", "HEAD"])?;
    let pending = !git(&["status", "--porcelain"])?.is_empty();
    if !git(&["log", "-1", "--format=%s"])?.starts_with("snapshot ") {
        return Ok((head, pending));
    }
    let parent = git(&["rev-parse", "HEAD^"])?;
    let carried = git(&["rev-parse", "HEAD^{tree}"])? != git(&["rev-parse", "HEAD^^{tree}"])?;
    Ok((parent, pending || carried))
}

fn ram_gb() -> Option<u64> {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("powershell", &["-NoProfile", "-Command", "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory"])
    } else {
        ("sysctl", &["-n", "hw.memsize"])
    };
    let output = Command::new(program).args(args).output().ok()?;
    let bytes: u64 = String::from_utf8_lossy(&output.stdout).trim().parse().ok()?;
    Some((bytes + (1 << 29)) >> 30)
}

fn load_average_1m() -> f64 {
    if let Ok(text) = fs::read_to_string("/proc/loadavg")
        && let Some(load) = text.split_whitespace().next().and_then(|first| first.parse::<f64>().ok())
    {
        return load;
    }
    if cfg!(target_os = "macos")
        && let Ok(output) = Command::new("sysctl").args(["-n", "vm.loadavg"]).output()
        && let Some(load) = String::from_utf8_lossy(&output.stdout).split_whitespace().nth(1).and_then(|text| text.parse::<f64>().ok())
    {
        return load;
    }
    0.0
}

fn other_seats(dir: &Path, own: &str) -> std::io::Result<u32> {
    let mut count = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(seat) = name.to_string_lossy().strip_prefix("lock-")
            && seat.starts_with("seat-") && seat != own && entry.file_type()?.is_dir()
        {
            count += 1;
        }
    }
    Ok(count)
}

fn slots_in_use() -> u32 {
    if cfg!(windows) {
        let cwd = env::current_dir().ok();
        let seat = cwd.as_deref().and_then(Path::file_name).and_then(|name| name.to_str()).and_then(|s| s.strip_prefix("v02-"));
        return other_seats(Path::new("C:/kelvin-build/pc-sh-run"), seat.unwrap_or("")).unwrap_or(u32::MAX);
    }
    let Some(home) = env::var_os("HOME") else { return u32::MAX };
    match fs::read_dir(PathBuf::from(home).join("kelvin-build").join("slots")) {
        Ok(entries) => u32::try_from(entries.count()).unwrap_or(u32::MAX),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => u32::MAX,
    }
}

fn sample_load(id: &mut Identity) {
    id.slots_in_use = id.slots_in_use.max(slots_in_use());
    id.load_average_1m = id.load_average_1m.max(load_average_1m());
    id.quiet &= id.slots_in_use == 0 && id.machine.cpus > 0 && id.load_average_1m < id.machine.cpus as f64;
}

fn identity(options: &Options) -> Result<Identity, String> {
    let (commit, dirty) = commit_of_tree()?;
    let build = if cfg!(debug_assertions) { "debug" } else { "optimised" };
    if options.require_release && (dirty || cfg!(debug_assertions)) {
        return Err(format!("numbers from a debug build or a dirty tree are indicative only (build {build}, dirty {dirty})"));
    }
    let mut kicad_cli_version = String::new();
    if options.kicad_drc {
        let output = crate::kicad_cli::command().arg("version").output().map_err(|e| format!("kicad-cli version: {e}"))?;
        kicad_cli_version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    }
    let machine = Machine { os: env::consts::OS.to_string(), arch: env::consts::ARCH.to_string(), cpus: std::thread::available_parallelism().map_or(0, usize::from), ram_gb: ram_gb() };
    Ok(Identity { schema: SCHEMA, commit, dirty, build: build.to_string(), machine, kicad_cli_version, quiet: !dirty && !cfg!(debug_assertions), ..Identity::default() })
}

fn corpus() -> Result<PathBuf, String> {
    Ok(PathBuf::from(env::var("KELVIN_REF").map_err(|_| "KELVIN_REF is not set")?).join("kicad/demos"))
}

fn child_run(args: &[&str]) -> Result<(), String> {
    let [name, dir, repeat, identity, expected_input, rest @ ..] = args else { return Err("child takes a row, a folder, a repeat, an identity and an input digest".to_string()) };
    let options = parse(rest)?;
    let row = rows::named(name).ok_or_else(|| format!("no row {name}"))?;
    let mut identity: Identity = serde_json::from_str(identity).map_err(|e| e.to_string())?;
    identity.row = row.name.to_string();
    identity.board = row.board.to_string();
    identity.set = row.set.to_string();
    identity.repeat = repeat.parse().map_err(|_| "the repeat is a number")?;
    identity.args = serde_json::from_str(row.args).map_err(|e| e.to_string())?;
    let source = child::source_of(row, &corpus()?);
    let run = child::Run { row, options: &options, source, dir: PathBuf::from(dir), cache: options.out_dir.join("designer"), expected_input };
    let mut record = Record { identity, ..Record::default() };
    sample_load(&mut record.identity);
    let outcome = child::run(&run, &mut record);
    sample_load(&mut record.identity);
    child::finish(&run, record, outcome)
}

fn spawn(row: &Row, repeat: u32, identity: &str, rest: &[&str], options: &Options, threads: Option<u32>, expected_input: &str) -> Value {
    let dir = options.out_dir.join(row.name).join(repeat.to_string());
    let route = Duration::from_secs(options.timeout.unwrap_or(row.timeout_s));
    let limit = route + route.max(Duration::from_secs(900)) * 3 + Duration::from_secs(900);
    let failed = |error: String| json!({ "identity": { "row": row.name, "board": row.board, "set": row.set, "repeat": repeat }, "error": error });
    if let Err(e) = fs::remove_dir_all(&dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return failed(format!("empty {}: {e}", dir.display()));
    }
    if let Err(e) = fs::create_dir_all(&dir) {
        return failed(format!("create {}: {e}", dir.display()));
    }
    let exe = match env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return failed(format!("own program: {e}")),
    };
    let mut command = Command::new(exe);
    command.args(["route-bench", "child", row.name]).arg(&dir).arg(repeat.to_string()).arg(identity).arg(expected_input).args(rest);
    if let Some(threads) = threads {
        command.env("RAYON_NUM_THREADS", threads.to_string());
    }
    let ended = crate::oracle_run::run_child(&mut command, limit);
    let record = fs::read_to_string(dir.join("record.json")).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    match (record, ended) {
        (Some(mut record), Err(e)) => {
            record["error"] = json!(e);
            record
        }
        (Some(mut record), Ok(code)) => {
            if code != 0 && record["error"].is_null() {
                record["error"] = json!(format!("the run ended with exit code {code}"));
            }
            record
        }
        (None, Ok(code)) => failed(format!("the run ended with exit code {code} and wrote no record")),
        (None, Err(e)) => failed(e),
    }
}

fn same(records: &[Value], key: &str) -> Option<bool> {
    let values: Vec<&str> = records.iter().filter_map(|record| record["repeat"][key].as_str()).collect();
    (values.len() == records.len() && values.len() > 1).then(|| values.iter().all(|value| *value == values[0]))
}

fn compare_repeats(records: &mut [Value], threads_run: Option<usize>) {
    let deterministic = same(records, "result_hash").zip(same(records, "file_sha256")).map(|(geometry, file)| geometry && file);
    let threads_equal = threads_run.and_then(|at| Some(records.get(at)?["repeat"]["file_sha256"].as_str()? == records.first()?["repeat"]["file_sha256"].as_str()?));
    for record in records.iter_mut().filter(|record| record["repeat"].is_object()) {
        record["repeat"]["deterministic"] = json!(deterministic);
        record["repeat"]["threads_equal"] = json!(threads_equal);
    }
}

fn summary(record: &Value) -> String {
    let row = record["identity"]["row"].as_str().unwrap_or("?");
    let repeat = &record["identity"]["repeat"];
    let quality = record["quality"]["result"].as_object().into_iter().flatten().map(|(name, _)| name.as_str());
    let measured: Vec<&str> = ledger::metric_names().collect();
    measured.into_iter().chain(quality).filter_map(|metric| Some(format!("{row}\t{repeat}\t{metric}\t{}\n", ledger::value_of(record, metric)?))).collect()
}

fn append(path: &Path, text: &str) -> Result<(), String> {
    fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut file| file.write_all(text.as_bytes())).map_err(|e| format!("write {}: {e}", path.display()))
}

fn window(dir: &str) -> Result<bool, String> {
    let mut id = identity(&parse(&["--no-kicad-drc"])?)?;
    id.row = "window".into();
    let dir = Path::new(dir);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let evidence = dir.canonicalize().map_err(|e| e.to_string())?;
    let mut command = Command::new("cargo");
    command.args(["test", "-p", "kelvin-engine", "--lib"]);
    if !cfg!(debug_assertions) {
        command.args(["--profile", "perf"]);
    }
    command.args(["--", "--exact", "core::pcb_route_verify::window::tests::a_window_check_equals_the_full_check_inside_the_window"]);
    let path = evidence.join("window.jsonl");
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("{} already exists, use a fresh evidence directory", path.display()));
    }
    sample_load(&mut id);
    let status = command.env("KELVIN_ROUTE_EVIDENCE", &evidence).status().map_err(|e| e.to_string())?;
    sample_load(&mut id);
    if !status.success() {
        return Ok(false);
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut row: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    row["identity"] = json!(id);
    append(&dir.join("run.jsonl"), &format!("{row}\n"))?;
    println!("{row}");
    Ok(true)
}

fn suite(command: &str, rest: &[&str]) -> Result<bool, String> {
    let options = parse(rest)?;
    let rows = selected(command, &options);
    if rows.is_empty() {
        return Err("no row matches".to_string());
    }
    let identity = serde_json::to_string(&identity(&options)?).map_err(|e| e.to_string())?;
    fs::create_dir_all(&options.out_dir).map_err(|e| e.to_string())?;
    let (run_file, summary_file) = (options.out_dir.join("run.jsonl"), options.out_dir.join("summary.tsv"));
    let mut forwarded: Vec<&str> = rest.iter().copied().filter(|arg| *arg != "--compare-rebuild").collect();
    let out_dir = options.out_dir.to_string_lossy().into_owned();
    if !rest.contains(&"--out-dir") {
        forwarded.extend(["--out-dir", &out_dir]);
    }
    let mut clean = true;
    for row in rows {
        let source = child::source_of(row, &corpus()?);
        if !source.exists() {
            eprintln!("route-bench {}: {} does not exist", row.name, source.display());
            clean = false;
            continue;
        }
        let runs = options.repeat.max(if options.determinism || options.compare_rebuild { 2 } else { 1 });
        let threads_run = (options.determinism && options.threads.is_some()).then_some(1);
        let mut records = Vec::<Value>::new();
        for repeat in 0..runs {
            let threads = options.threads.filter(|_| threads_run.is_none_or(|at| at == repeat as usize));
            let expected = records.first().and_then(|record| record["input"]["project_sha256"].as_str()).unwrap_or("-");
            if repeat != 0 && expected == "-" {
                clean = false;
                break;
            }
            let mut args = forwarded.clone();
            if options.compare_rebuild && repeat == 1 {
                args.push("--force-rebuild");
            }
            let record = spawn(row, repeat, &identity, &args, &options, threads, expected);
            records.push(record);
        }
        compare_repeats(&mut records, threads_run);
        for record in &records {
            let line = record.to_string();
            println!("{line}");
            append(&run_file, &format!("{line}\n"))?;
            append(&summary_file, &summary(record))?;
            clean &= record["error"].is_null() && (runs == 1 || record["repeat"]["deterministic"] == true);
        }
    }
    eprintln!("route-bench: records in {}", run_file.display());
    Ok(clean)
}

fn read_runs(path: &str) -> Result<Vec<Value>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    text.lines().filter(|line| !line.trim().is_empty()).map(|line| serde_json::from_str(line).map_err(|e| format!("{path}: {e}"))).collect()
}

fn ledger_command(command: &str, rest: &[&str]) -> Result<bool, String> {
    let (mut stage, mut from, mut file, mut close) = (None, None, Path::new(env!("CARGO_MANIFEST_DIR")).join("checks/router-targets.tsv"), false);
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match *arg {
            "--stage" => {
                stage = match iter.next() {
                    Some(&"A") => Some(Stage::A),
                    Some(&"B") => Some(Stage::B),
                    _ => return Err("--stage is A or B".to_string()),
                }
            }
            "--from" => from = iter.next(),
            "--ledger" => file = PathBuf::from(iter.next().ok_or("--ledger needs a file")?),
            "--close" => close = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let stage = stage.ok_or("--stage A or B is required")?;
    let runs = read_runs(from.ok_or("--from RUN.jsonl is required")?)?;
    let text = fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
    let mut ledger = Ledger::parse(&text)?;
    let report = ledger.check(&runs, stage);
    for verdict in &report.verdicts {
        let state = match verdict.state {
            State::Green => "green",
            State::Red => "red",
            State::NotMeasured => "n/a",
            State::NotCalibrated => "uncalibrated",
            State::Indicative => "indicative",
        };
        if command == "check" {
            println!("{state}\t{}\t{}\t{}{}", verdict.row_id, verdict.measured.map_or_else(|| "-".to_string(), |v| v.to_string()), verdict.target, if verdict.was_green && verdict.state == State::Red { "\tREGRESSED" } else { "" });
        }
    }
    for (row, reasons) in &report.blockers {
        println!("blocked {row}: {}", reasons.join(", "));
    }
    if command == "record" {
        if report.fails(close) {
            println!("record refused, targets unchanged");
            return Ok(false);
        }
        let raised = ledger.record(&runs, stage);
        fs::write(&file, ledger.format()).map_err(|e| format!("write {}: {e}", file.display()))?;
        println!("record: {raised} last_green values raised in {}", file.display());
        return Ok(true);
    }
    let count = |state| report.verdicts.iter().filter(|v| v.state == state).count();
    println!("check: {} green, {} red, {} n/a, {} indicative", count(State::Green), count(State::Red), count(State::NotMeasured), count(State::Indicative));
    Ok(!report.fails(close))
}

fn check_ledger_command(rest: &[&str]) -> Result<bool, String> {
    let (mut base, mut file) = (None, Path::new(env!("CARGO_MANIFEST_DIR")).join("checks/router-targets.tsv"));
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match *arg {
            "--base" => base = iter.next(),
            "--ledger" => file = PathBuf::from(iter.next().ok_or("--ledger needs a file")?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let base_rev = base.ok_or("--base REV is required")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().ok_or("the manifest folder has no parent")?.to_string_lossy().into_owned();
    let spec = format!("{base_rev}:xtask/checks/router-targets.tsv");
    let base_text = git(&["-C", &root, "show", &spec])?;
    let current_text = fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
    let (lines, loosened) = gate::check(&base_text, &current_text)?;
    for line in &lines {
        println!("{line}");
    }
    println!("check-ledger: {} loosening change(s) against {base_rev}", lines.iter().filter(|line| line.starts_with("loosening:")).count());
    Ok(!loosened)
}

fn compare_command(rest: &[&str]) -> Result<bool, String> {
    let (files, filter) = match rest {
        [a, b] => ((a, b), None),
        [a, b, "--board", filter] => ((a, b), Some(*filter)),
        _ => return Err("compare takes two run files".to_string()),
    };
    print!("{}", compare::report(&read_runs(files.0)?, &read_runs(files.1)?, filter));
    Ok(true)
}

pub fn run(args: &[&str]) -> ExitCode {
    let outcome = match args {
        ["contract"] => contract::run(),
        ["window", "--out-dir", dir] => window(dir),
        ["--probe", kind, "--board", slug] => probe::run(kind, slug),
        ["intent-truth", rest @ ..] => intent_truth::run(rest),
        ["child", rest @ ..] => child_run(rest).map(|()| true),
        [command @ ("whole" | "partial" | "synthetic"), rest @ ..] => suite(command, rest),
        [command @ ("check" | "record"), rest @ ..] => ledger_command(command, rest),
        ["check-ledger", rest @ ..] => check_ledger_command(rest),
        ["compare", rest @ ..] => compare_command(rest),
        _ => Err("unknown command".to_string()),
    };
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("route-bench: {message}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}
