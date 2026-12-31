mod check;
mod finish;
mod measure;
mod plan;
mod product;
mod tools;

pub(crate) mod script;

pub use check::{case_hits, check_models};
pub use finish::{Material, Process, finishes};
pub use measure::{Candidate, Dimensions, Edge, Hole, Measurements, Outline, Part, dimensions, measure};
pub use plan::{Join, Opening, OpeningAsk, Plan, Request, Shell};
pub use tools::{install_tools, tools_ready};

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{fmt, fs};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const RELEASE: &str = "text-to-cad-505e299a1bfe506a31c20a655f677c1bed951533";
const RECIPE: &str = concat!(include_str!("enclosure/snap.py"), "\n", include_str!("enclosure/recipe.py"));
const FONT: &[u8] = include_bytes!("../../app/assets/fonts/Inter-SemiBold.ttf");
const PATIENCE: Duration = Duration::from_secs(90);
pub const SAVED: &str = "case.json";

#[derive(Debug)]
pub enum Error {
    Measure(String),
    Tool(&'static str),
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Measure(s) => f.write_str(s),
            Self::Tool(s) => f.write_str(s),
            Self::Io(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Deserialize)]
pub struct Piece {
    #[serde(rename = "box")]
    pub bounds: [f64; 6],
    pub grams: f64,
    #[serde(default)]
    pub copies: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct Report {
    pub pieces: BTreeMap<String, Piece>,
    pub levels: Option<BTreeMap<String, f64>>,
    #[serde(default)]
    pub hooks: Vec<Value>,
    #[serde(default)]
    hardware: Vec<(usize, f64, f64, f64, f64, f64)>,
    #[serde(default)]
    pub screws: Vec<String>,
    pub notes: Vec<String>,
    pub problems: Vec<String>,
    files: Vec<(String, usize)>,
}

#[derive(Debug)]
pub struct Built {
    pub report: Report,
    pub files: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Saved {
    pub request: Value,
    pub board: Value,
    pub files: Vec<String>,
    #[serde(default)]
    pub pieces: BTreeMap<String, [f64; 6]>,
}

pub fn saved(project: &Path) -> Option<Saved> {
    serde_json::from_slice(&fs::read(project.join("case").join(SAVED)).ok()?).ok()
}

pub fn models(project: &Path) -> Vec<PathBuf> {
    let Some(saved) = saved(project) else { return Vec::new() };
    saved.pieces.keys().filter(|name| plan::piece_name(name)).map(|name| project.join("case").join(format!("{name}.step"))).filter(|file| file.is_file()).collect()
}

pub fn opened(project: &Path) -> Option<Vec<(PathBuf, f64)>> {
    let saved = saved(project)?;
    let deepest = saved.pieces.values().map(|bounds| (bounds[3] - bounds[0]).max(bounds[4] - bounds[1])).fold(0.0, f64::max);
    let tallest = saved.pieces.values().map(|bounds| bounds[5]).fold(0.0, f64::max);
    let lift = tallest + (deepest * 0.45).max(12.0);
    let apart: Option<Vec<String>> = saved.request.get("apart").and_then(|names| serde_json::from_value(names.clone()).ok());
    let whole = saved.request["shell"] == false;
    let files: Vec<_> = models(project).into_iter().map(|file| {
        if apart.is_some() || whole {
            let lifted = file.file_stem().is_some_and(|name| apart.iter().flatten().any(|one| *one == *name.to_string_lossy()));
            return (file, if lifted { lift } else { 0.0 });
        }
        let above = file.file_stem().and_then(|name| saved.pieces.get(&*name.to_string_lossy())).is_some_and(|bounds| bounds[2] > 0.0);
        let lid = file.file_stem().is_some_and(|name| name == "lid");
        (file, if above || lid { lift } else { 0.0 })
    }).collect();
    (!files.is_empty()).then_some(files)
}

const INCOMPLETE: Error = Error::Tool("The case tools returned incomplete files. Try again.");

fn answer(bytes: &[u8]) -> Result<Built, Error> {
    let (size, rest) = bytes.split_first_chunk::<4>().ok_or(INCOMPLETE)?;
    let size = u32::from_le_bytes(*size) as usize;
    if size == 0 {
        let said: Value = serde_json::from_slice(rest).map_err(|_| INCOMPLETE)?;
        return Err(Error::Measure(said["error"].as_str().unwrap_or("The case cannot be made.").to_owned()));
    }
    let (head, mut rest) = rest.split_at_checked(size).ok_or(INCOMPLETE)?;
    let report: Report = serde_json::from_slice(head).map_err(|_| INCOMPLETE)?;
    let mut files = Vec::new();
    for (name, size) in &report.files {
        let (data, tail) = rest.split_at_checked(*size).ok_or(INCOMPLETE)?;
        if data.len() < 84 || name.ends_with(".step") && !data.starts_with(b"ISO-10303-21") {
            return Err(INCOMPLETE);
        }
        files.push((name.clone(), data.to_vec()));
        rest = tail;
    }
    if rest.is_empty() { Ok(Built { report, files }) } else { Err(INCOMPLETE) }
}

static WAITING: Mutex<Option<Child>> = Mutex::new(None);

fn start() -> Result<Child, Error> {
    let tools = tools::locate().ok_or(Error::Tool("Install the case tools before building a case."))?;
    let mut cmd = Command::new(tools.join(tools::PYTHON));
    cmd.env_clear()
        .current_dir(&tools)
        .args(["-I", "-S", "-B", "-c", "import sys; exec(sys.stdin.buffer.read(int(sys.stdin.buffer.readline())))"])
        .env("CAD_NO_UPDATE", "1")
        .env("DO_NOT_TRACK", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
    }
    let mut child = cmd.spawn()?;
    if let Some(stdin) = &mut child.stdin {
        write!(stdin, "{}\n{RECIPE}", RECIPE.len())?;
    }
    Ok(child)
}

fn started_early() -> Option<Child> {
    let mut child = WAITING.lock().unwrap_or_else(PoisonError::into_inner).take()?;
    matches!(child.try_wait(), Ok(None)).then_some(child)
}

pub(crate) fn start_early() {
    let Ok(child) = started_early().map_or_else(start, Ok) else { return };
    *WAITING.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
}

pub fn build(plan: &Plan, stop: &AtomicBool) -> Result<Built, Error> {
    let mut child = started_early().map_or_else(start, Ok)?;
    let mut input = serde_json::to_vec(plan).expect("a plan serializes");
    input.push(b'\n');
    if plan.font > 0 { input.extend_from_slice(FONT); }
    let sent = child.stdin.take().expect("piped stdin").write_all(&input);
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let late = started.elapsed() > PATIENCE;
        if late || stop.load(Ordering::Relaxed) {
            child.kill()?;
            child.wait()?;
            return Err(Error::Tool(if late { "The case took longer than 90 seconds. Use fewer or simpler shapes." } else { "Stopped." }));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let bytes = reader.join().map_err(|_| INCOMPLETE)??;
    if status.code() == Some(78) {
        return Err(Error::Tool("The case tools are damaged. Remove Kelvin's tools folder from its cache and try again."));
    }
    if !status.success() {
        return Err(Error::Tool("The case could not be built from these sizes. Change the last thing you added."));
    }
    sent?;
    start_early();
    answer(&bytes)
}

pub fn make(measured: &Measurements, request: &Request, folder: &Path) -> Result<PathBuf, Error> {
    let built = build(&measured.plan(request)?, &AtomicBool::new(false))?;
    if let Some(problem) = built.report.problems.first() {
        return Err(Error::Measure(format!("The case needs a change first: {problem}.")));
    }
    let saved = measured.saved(request, &built);
    fs::create_dir_all(folder)?;
    let mut dir = folder.join("case");
    for n in 2.. {
        match fs::create_dir(&dir) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => dir = folder.join(format!("case-{n}")),
            Err(e) => return Err(e.into()),
        }
    }
    for (name, data) in &built.files {
        fs::File::create_new(dir.join(name))?.write_all(data)?;
    }
    fs::File::create_new(dir.join(SAVED))?.write_all(json!(saved).to_string().as_bytes())?;
    Ok(dir)
}
