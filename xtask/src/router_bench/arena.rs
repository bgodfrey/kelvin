use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

use serde_json::{Value, json};

use self::copper::Variant;
use self::entrant::{Program, Router};
use self::input::{make_dir, read, write};
use self::trial::Trial;

mod blind;
mod boards;
mod copper;
mod entrant;
mod freerouting;
mod input;
mod joins;
mod liberties;
mod lines;
mod looks;
mod pairs;
mod picture;
mod referee;
mod return_path;
mod self_check;
mod table;
mod trial;

const USAGE: &str = "usage: router-arena --set loop|core|open|sealed [--board NAME,NAME] [--router kelvin|freerouting] [--variant all|signals|half]
                    [--limit SECONDS] [--jobs N] [--cores N] [--repeat-cores 1,4,16] [--no-pictures] [--kelvin PROGRAM] [--out DIR] [--from DIR] [-- ROUTER ARGUMENTS]
       router-arena table DIR
       router-arena compare DIR DIR
       router-arena blind OUT DIR [DIR DIR]
       router-arena check-judge

Strips each board, lets the router route it, puts only the router's tracks and vias on the judge's own copy, and has KiCad fill the zones and check it.
--from judges the boards of an earlier run again and routes nothing.
The results stand in DIR: records.jsonl, table.md, and one folder per board with the judged board, KiCad's report and the pictures.";

struct Options {
    set: String,
    boards: Vec<String>,
    router: Router,
    variant: Variant,
    limit: Option<u64>,
    jobs: usize,
    cores: Vec<usize>,
    pictures: bool,
    program: PathBuf,
    args: Vec<String>,
    out: PathBuf,
    from: Option<PathBuf>,
}

fn number(text: &str) -> Result<usize, String> {
    text.parse().ok().filter(|number| *number > 0).ok_or_else(|| format!("{text} is not a number of at least 1"))
}

fn stamp() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let beside = env::current_exe().map_err(|e| e.to_string())?.with_file_name(format!("kelvin{}", env::consts::EXE_SUFFIX));
    let cores = if cfg!(target_os = "linux") { 4 } else { trial::cores() };
    let mut options = Options {
        set: String::new(), boards: Vec::new(), router: Router::Kelvin, variant: Variant::All, limit: Some(1800), jobs: 0, cores: vec![cores],
        pictures: true, program: beside, args: Vec::new(), out: boards::home("runs")?.join(stamp().to_string()), from: None,
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().copied().ok_or_else(|| format!("{word} needs a value"));
        match *word {
            "--set" => options.set = value()?.to_string(),
            "--board" => options.boards = value()?.split(',').map(str::to_string).collect(),
            "--router" => options.router = value().and_then(|name| Router::named(name).ok_or_else(|| format!("no router {name}")))?,
            "--variant" => options.variant = value().and_then(|name| Variant::named(name).ok_or_else(|| format!("no variant {name}")))?,
            "--limit" => options.limit = value()?.parse().map(|limit| (limit > 0).then_some(limit)).map_err(|_| "--limit takes whole seconds, 0 for none")?,
            "--jobs" => options.jobs = number(value()?)?,
            "--cores" => options.cores = vec![number(value()?)?],
            "--repeat-cores" => options.cores = value()?.split(',').map(number).collect::<Result<_, _>>()?,
            "--no-pictures" => options.pictures = false,
            "--kelvin" => options.program = PathBuf::from(value()?),
            "--from" => options.from = Some(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            "--out" => options.out = PathBuf::from(value()?),
            "--" => options.args = words.by_ref().map(|word| word.to_string()).collect(),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if options.router == Router::Freerouting {
        options.program = boards::home("freerouting")?.join(freerouting::JAR);
    }
    options.out = std::path::absolute(&options.out).map_err(|e| e.to_string())?;
    Ok(options)
}

struct Cores {
    turn: PathBuf,
    each: Vec<PathBuf>,
}

fn open_lock(file: &Path) -> Result<fs::File, String> {
    fs::File::options().create(true).truncate(false).write(true).open(file).map_err(|e| format!("open {}: {e}", file.display()))
}

impl Cores {
    fn of_machine(count: usize) -> Result<Cores, String> {
        let dir = boards::home("cores")?;
        make_dir(&dir)?;
        Ok(Cores { turn: dir.join("turn"), each: (0..count).map(|core| dir.join(core.to_string())).collect() })
    }

    fn take(&self, count: usize) -> Result<Vec<(usize, fs::File)>, String> {
        let turn = open_lock(&self.turn)?;
        turn.lock().map_err(|e| format!("wait for a turn: {e}"))?;
        let mut taken: Vec<(usize, fs::File)> = Vec::new();
        while taken.len() < count {
            for (core, file) in self.each.iter().enumerate() {
                if taken.len() < count && taken.iter().all(|(held, _)| *held != core) {
                    let lock = open_lock(file)?;
                    if lock.try_lock().is_ok() {
                        taken.push((core, lock));
                    }
                }
            }
            if taken.len() < count {
                thread::sleep(Duration::from_millis(200));
            }
        }
        Ok(taken)
    }
}

fn own_kicad_config(dir: &Path) -> Result<PathBuf, String> {
    let [(_, shared), _] = crate::kicad_cli::private_environment();
    let own = dir.join("kicad-config");
    crate::fs_util::copy_tree(&shared, &own).map_err(|e| format!("copy KiCad's settings from {}: {e}", shared.display()))?;
    Ok(own)
}

fn no_score(trial: &Trial, error: String) -> Value {
    json!({ "identity": { "board": trial.board, "variant": trial.variant.name(), "router": trial.router.name() }, "judge_error": error })
}

fn run_one(trial: &Trial, judge: &Path, cores: &[(usize, fs::File)]) -> Value {
    let started = || -> Result<Value, String> {
        make_dir(&trial.dir)?;
        let scratch = trial.dir.join("scratch");
        make_dir(&scratch)?;
        let config = own_kicad_config(&scratch)?;
        let log = fs::File::create(trial.dir.join("judge.log")).map_err(|e| format!("create the log: {e}"))?;
        let mut command = if cfg!(target_os = "linux") {
            let list = cores.iter().map(|(core, _)| core.to_string()).collect::<Vec<_>>().join(",");
            let mut wrapped = Command::new(if cores.is_empty() { "nice" } else { "taskset" });
            wrapped.args(if cores.is_empty() { ["-n", "19"] } else { ["-c", &list] }).arg(judge);
            wrapped
        } else {
            Command::new(judge)
        };
        command.args(["router-arena", "one"]).arg(serde_json::to_string(trial).map_err(|e| e.to_string())?);
        command.env("KICAD_CONFIG_HOME", config).env("TMPDIR", &scratch).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
        let limit = Duration::from_secs(trial.program.limit_s.unwrap_or(86_400) * 2 + 14_400);
        let code = crate::oracle_run::run_child(&mut command, limit)?;
        fs::remove_dir_all(&scratch).map_err(|e| format!("empty the scratch folder: {e}"))?;
        let record = trial.dir.join("record.json");
        if code != 0 || !record.is_file() {
            return Err(format!("the judge ended with exit code {code}, see {}", trial.dir.join("judge.log").display()));
        }
        serde_json::from_str(&read(&record)?).map_err(|e| format!("the record: {e}"))
    };
    started().unwrap_or_else(|error| no_score(trial, error))
}

fn compare_repeats(records: &mut [Value]) {
    let digests: Vec<Value> = records.iter().map(|record| record["copper_sha256"].clone()).collect();
    if digests.len() < 2 {
        return;
    }
    let same = digests.iter().all(|digest| digest.is_string() && *digest == digests[0]);
    let cores: Vec<Value> = records.iter().map(|record| record["identity"]["cores"].clone()).collect();
    for record in records {
        record["repeats"] = json!({ "cores": cores, "same_copper": same });
    }
}

fn run_all(options: &Options) -> Result<bool, String> {
    let mut entries = boards::of_set(&options.set)?;
    if let Some(unknown) = options.boards.iter().find(|name| !entries.iter().any(|entry| entry.name == **name)) {
        return Err(format!("no board {unknown} in set {}", options.set));
    }
    entries.retain(|entry| options.boards.is_empty() || options.boards.contains(&entry.name));
    let cpus = trial::cores();
    if !cfg!(target_os = "linux") && options.from.is_none() && options.cores.iter().any(|&n| n != cpus) {
        return Err(format!("this platform runs with all {cpus} available cores. Selecting a subset requires Linux taskset"));
    }
    let widest = options.cores.iter().copied().max().unwrap_or(1);
    if widest > cpus {
        return Err(format!("this machine has {cpus} cores"));
    }
    make_dir(&options.out)?;
    let cache = boards::home("prepared")?;
    make_dir(&cache)?;
    let programs = options.out.join("programs");
    make_dir(&programs)?;
    let frozen = |program: &Path, name: &str| {
        let copy = programs.join(format!("{name}{}", env::consts::EXE_SUFFIX));
        fs::copy(program, &copy).map(|_| copy).map_err(|e| format!("copy {}: {e}", program.display()))
    };
    let judge = frozen(&env::current_exe().map_err(|e| e.to_string())?, "judge")?;
    let router = if options.from.is_some() { options.program.clone() } else { frozen(&options.program, options.router.name())? };
    let version = crate::kicad_cli::command().arg("version").output().map_err(|e| format!("ask KiCad for its version: {e}"))?;
    let kicad = String::from_utf8_lossy(&version.stdout).trim().to_string();
    let (commit, dirty) = super::commit_of_tree()?;
    let order: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    let mut trials = VecDeque::new();
    for entry in entries {
        for (at, &cores) in options.cores.iter().enumerate() {
            let dir = options.out.join(&entry.name);
            trials.push_back((cores, Trial {
                board: entry.name.clone(), source: entry.source.clone(), set: options.set.clone(), variant: options.variant, router: options.router,
                program: Program { file: router.clone(), args: options.args.clone(), limit_s: options.limit },
                dir: if options.cores.len() == 1 { dir } else { dir.join(format!("{cores}-cores-{at}")) },
                cache: cache.clone(), kicad: kicad.clone(), pictures: options.pictures && at == 0,
                from: options.from.as_ref().map(|from| from.join(&entry.name)),
            }));
        }
    }
    let workers = if options.jobs > 0 { options.jobs } else { (cpus / widest).max(1) };
    let pool = Cores::of_machine(cpus)?;
    let (trials, records) = (Mutex::new(trials), Mutex::new(Vec::<Value>::new()));
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let next = trials.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
                let Some((count, trial)) = next else { break };
                let reserved = if trial.from.is_some() { Ok(Vec::new()) } else { pool.take(count) };
                let mut record = reserved.map_or_else(|error| no_score(&trial, error), |cores| run_one(&trial, &judge, &cores));
                record["identity"]["commit"] = json!(commit);
                record["identity"]["dirty"] = json!(dirty);
                eprintln!("{}: {}", table::name(&record), table::line(&record));
                records.lock().unwrap_or_else(PoisonError::into_inner).push(record);
            });
        }
    });
    fs::remove_dir_all(&programs).map_err(|e| format!("remove {}: {e}", programs.display()))?;
    let mut records = records.into_inner().unwrap_or_else(PoisonError::into_inner);
    let mut kept = Vec::new();
    for board in &order {
        let mut group: Vec<Value> = records.extract_if(.., |record| record["identity"]["board"] == **board).collect();
        group.sort_by_key(|record| record["identity"]["cores"].as_u64());
        compare_repeats(&mut group);
        kept.append(&mut group);
    }
    write(&options.out.join("records.jsonl"), &kept.iter().map(|record| format!("{record}\n")).collect::<String>())?;
    let table = table::table(&kept);
    write(&options.out.join("table.md"), &table)?;
    println!("{table}\nresults in {}", options.out.display());
    Ok(kept.iter().all(|record| record["judge_error"].is_null()))
}

fn records(dir: &str) -> Result<Vec<Value>, String> {
    let whole = Path::new(dir).join("records.jsonl");
    if whole.is_file() {
        return super::read_runs(&whole.to_string_lossy());
    }
    let mut done: Vec<PathBuf> = fs::read_dir(dir).map_err(|e| format!("read {dir}: {e}"))?.flatten().map(|entry| entry.path().join("record.json")).filter(|record| record.is_file()).collect();
    done.sort();
    eprintln!("{dir} is not finished: {} boards so far", done.len());
    done.iter().map(|record| serde_json::from_str(&read(record)?).map_err(|e| format!("{}: {e}", record.display()))).collect()
}

pub(crate) fn run(args: &[&str]) -> ExitCode {
    let outcome = match args {
        ["one", trial] => serde_json::from_str::<Trial>(trial).map_err(|e| e.to_string()).and_then(|trial| trial.run()).map(|()| true),
        ["table", dir] => records(dir).map(|records| print!("{}", table::table(&records))).map(|()| true),
        ["compare", a, b] => records(a).and_then(|a| Ok((a, records(b)?))).map(|(a, b)| print!("{}", table::compare(&a, &b))).map(|()| true),
        ["blind", out, runs @ ..] => boards::home("prepared").and_then(|cache| blind::run(out, runs, &cache)),
        ["check-judge"] => self_check::run(),
        ["--set", ..] => parse(args).and_then(|options| run_all(&options)),
        _ => Err("nothing to do".to_string()),
    };
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("router-arena: {message}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}
