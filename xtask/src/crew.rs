mod cases;
mod standin;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_ax::access::{Job, Level};
use kelvin_ax::bots::Model;
use kelvin_ax::crew::{self, Listed, Runner, Seat, Setup, Teammate};
use kelvin_ax::programs::agents::{Agent, Like};
use serde_json::Value;

pub(crate) use standin::main as stand_in;

pub(crate) const STAND_IN: &str = "KELVIN_STANDIN";

pub(crate) fn processes(pids: &[u32]) -> Vec<(u32, bool)> {
    if pids.is_empty() {
        return Vec::new();
    }
    let list = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let Ok(output) = Command::new("ps").args(["-o", "pid=,stat=", "-p", &list]).output() else { return Vec::new() };
    String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| {
        let (pid, state) = line.trim().split_once(' ')?;
        Some((pid.parse().ok()?, state.trim().starts_with('Z')))
    }).collect()
}

fn agent(root: &Path) -> Result<Agent, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(Agent { name: "stand-in".into(), like: Like::Claude, program, args: Vec::new(), env: vec![(STAND_IN.into(), root.to_string_lossy().into_owned())], configured: true })
}

fn model(root: &Path) -> Result<Model, String> {
    Ok(Model { account: agent(root)?.key(), model: "haiku".into(), effort: "low".into() })
}

fn kelvin() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(exe.with_file_name(format!("kelvin{}", std::env::consts::EXE_SUFFIX)))
}

fn setup(root: &Path, quiet: u64) -> Result<Setup, String> {
    let env = std::env::vars().collect();
    Ok(Setup { agents: vec![agent(root)?], library: root.join("bots"), kelvin: kelvin()?, level: Level::Design, talk: Default::default(), env, most: crew::MOST_PROCESSES, quiet: Duration::from_secs(quiet), on_change: Arc::new(|| {}) })
}

pub(crate) fn runner(root: &str, quiet: &str) -> ExitCode {
    let root = PathBuf::from(root);
    let work = root.join("work");
    let started = quiet.parse().map_err(|_| "no quiet time".to_owned()).and_then(|quiet| setup(&root, quiet)).and_then(|setup| Runner::start(work.clone(), setup).map_err(|held| held.to_string()));
    let runner = match started {
        Ok(runner) => runner,
        Err(error) => {
            eprintln!("crew runner: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut rested: Option<Instant> = None;
    let limit = Instant::now() + Duration::from_secs(150);
    for listed in crew::list(&work) {
        runner.resume(&listed.id);
    }
    while Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(100));
        let still = crew::list(&work).iter().all(|listed| crew::at_rest(&listed.crew) && listed.crew.for_person().is_none());
        rested = if still { rested.or_else(|| Some(Instant::now())) } else { None };
        if rested.is_some_and(|since| since.elapsed() > Duration::from_millis(600)) {
            return ExitCode::SUCCESS;
        }
    }
    eprintln!("crew runner: not at rest after 150 s");
    ExitCode::FAILURE
}

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0") (general (thickness 1.6) (legacy_teardrops no)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "F.Silkscreen") (1 "F.Mask" user) (25 "Edge.Cuts" user))
(net 0 "") (net 1 "A") (net 2 "B")
(gr_rect (start 100 100) (end 130 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
TRACK)
"#;

const NARROW: &str = r#"(segment (start 105 105) (end 125 125) (width 0.05) (layer "F.Cu") (net 1) (uuid "22222222-2222-2222-2222-222222222222"))"#;

pub(crate) struct World {
    pub(crate) root: PathBuf,
}

impl World {
    pub(crate) fn new(base: &Path, name: &str, broken: bool, scripts: &[(String, Value)]) -> Result<World, String> {
        let root = base.join(name);
        let failed = |error: std::io::Error| error.to_string();
        for folder in ["project", "scripts", "state", "pids", "running", "work"] {
            std::fs::create_dir_all(root.join(folder)).map_err(failed)?;
        }
        std::fs::write(root.join("project/p.kicad_pro"), "{}").map_err(failed)?;
        std::fs::write(root.join("project/p.kicad_pcb"), BOARD.replace("TRACK", if broken { NARROW } else { "" })).map_err(failed)?;
        for (member, script) in scripts {
            std::fs::write(root.join("scripts").join(format!("{member}.json")), script.to_string()).map_err(failed)?;
        }
        Ok(World { root })
    }

    pub(crate) fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub(crate) fn start(&self, team: Vec<Teammate>, checks: Vec<String>) -> Result<String, String> {
        self.begin(team, checks, false)
    }

    pub(crate) fn begin(&self, team: Vec<Teammate>, checks: Vec<String>, full: bool) -> Result<String, String> {
        self.open(Some(self.root.join("project/p.kicad_pro")), team, checks, full)
    }

    pub(crate) fn open(&self, project: Option<PathBuf>, team: Vec<Teammate>, checks: Vec<String>, full: bool) -> Result<String, String> {
        let model = model(&self.root)?;
        let seat = Seat { name: "lead".into(), bot: "projects".into(), run: String::new(), job: String::new(), done: Vec::new(), checks, access: Job::Design, model: model.clone(), project, tokens: 10_000_000, seconds: 3600, helpers: vec![model], team, give: Vec::new(), part: None, full, makes: false, projects: Vec::new() };
        crew::start(&self.work(), seat, "Do the job.")
    }

    pub(crate) fn run(&self, quiet: u64) -> Result<Child, String> {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        Command::new(exe).args(["crew-runner", &self.root.to_string_lossy(), &quiet.to_string()]).stdin(Stdio::null()).spawn().map_err(|error| error.to_string())
    }

    pub(crate) fn crew(&self) -> Result<Listed, String> {
        crew::list(&self.work()).into_iter().next().ok_or_else(|| "there is no crew".to_owned())
    }

    pub(crate) fn lines(&self, file: &str) -> Vec<String> {
        std::fs::read_to_string(self.root.join(file)).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    pub(crate) fn journal_lines(&self) -> usize {
        crew::list(&self.work()).first().map_or(0, |listed| std::fs::read(crew::crews(&self.work()).join(&listed.id).join("journal")).map_or(0, |bytes| bytes.iter().filter(|&&byte| byte == b'\n').count()))
    }

    pub(crate) fn copy(&self, member: &str) -> String {
        let Ok(listed) = self.crew() else { return String::new() };
        let Some(member) = listed.crew.member(member) else { return String::new() };
        board_in(&self.work().join("tasks").join(&member.seat.run).join("design")).and_then(|board| std::fs::read_to_string(board).ok()).unwrap_or_default()
    }
}

pub(crate) fn board_in(folder: &Path) -> Option<PathBuf> {
    std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|extension| extension == "kicad_pcb"))
}

pub(crate) fn run(only: Option<&str>) -> ExitCode {
    match cases::all(only) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("xtask crew: {error}");
            ExitCode::FAILURE
        }
    }
}
