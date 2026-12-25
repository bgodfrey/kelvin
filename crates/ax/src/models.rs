use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::stock::{self, megabytes, Plan, Source, LIBRARY_TAG};

use crate::cli::Outcome;

const USAGE: &str = "usage: kelvin pcb models BOARD [--fetch]\n\
       kelvin pcb models --cache [--clear | --forget-missing]\n\
\n\
Lists the 3D models that BOARD names and that are not on this machine, and which of them KiCad's\n\
model library (kicad-packages3D 10.0.8 on gitlab.com) holds. A model outside KiCad's library is\n\
matched by its file name to the stock footprint of that name.\n\
--fetch downloads exactly those models into Kelvin's model cache. Each one is checked against\n\
the library's SHA-256 and size and loaded once before it is kept. The 3D view, studio renders\n\
and the glb and pcb3d exports use them; KiCad's own commands and the board file do not change.\n\
A model that the library does not hold is remembered and left out of the next plan.\n\
--cache prints the cache folder and its size; --clear deletes it; --forget-missing forgets the\n\
remembered misses and keeps the models.";

const LISTED: usize = 40;

fn cache_dir() -> Result<PathBuf, String> {
    stock::cache_dir().ok_or_else(|| "this machine has no user cache folder (HOME is not set)".to_owned())
}

fn cache(clear: bool, forget_missing: bool) -> Outcome {
    let dir = match cache_dir() {
        Ok(dir) => dir,
        Err(message) => return Outcome::failed(3, message),
    };
    if clear {
        return match stock::clear(&dir) {
            Ok(freed) => Outcome::said(format!("Cleared {} ({} freed)\n", dir.display(), megabytes(freed))),
            Err(error) => Outcome::failed(1, format!("{}: {error}", dir.display())),
        };
    }
    if forget_missing {
        return match stock::forget_absent(&dir) {
            Ok(forgotten) => Outcome::said(format!("Forgot {forgotten} models that KiCad's library {LIBRARY_TAG} did not hold\n")),
            Err(error) => Outcome::failed(1, format!("{}: {error}", dir.display())),
        };
    }
    let manifest = stock::read_manifest(&dir);
    let stdout = format!("{}\n{} in {} models, {} names matched to stock models, {} not in the library\n", dir.display(), megabytes(stock::cache_size(&dir)), manifest.files.len(), manifest.names.len(), manifest.absent.len());
    Outcome::said(stdout)
}

fn describe(plan: &Plan) -> String {
    let mut text = format!("{} models missing for {} parts are in KiCad's library {LIBRARY_TAG}", plan.wanted.len(), plan.part_count());
    if !plan.unmatched.is_empty() {
        text.push_str(&format!("; {} references match no stock model", plan.unmatched.len()));
    }
    text.push('\n');
    for wanted in plan.wanted.iter().take(LISTED) {
        let names = if wanted.names.is_empty() { String::new() } else { format!(" for {}", wanted.names.join(", ")) };
        text.push_str(&format!("  {}{names} ({})\n", wanted.relative, wanted.parts.join(" ")));
    }
    if plan.wanted.len() > LISTED {
        text.push_str(&format!("  and {} more\n", plan.wanted.len() - LISTED));
    }
    let mut unmatched: Vec<&str> = plan.unmatched.iter().map(|(_, file)| stock::file_name(file)).collect();
    unmatched.sort_unstable();
    unmatched.dedup();
    if !unmatched.is_empty() {
        text.push_str(&format!("not in KiCad's library: {}\n", unmatched.join(", ")));
    }
    text
}

fn board_plan(board: &Path) -> Result<(Plan, ModelCache), Outcome> {
    let engine = Engine::open(board).map_err(|error| Outcome::failed(3, format!("{}: {error}", board.display())))?;
    let design = engine.design();
    let (path, board) = design.board.as_ref().ok_or_else(|| Outcome::failed(3, format!("{} holds no board", board.display())))?;
    let cache = ModelCache::new(engine.project.as_ref(), path.parent().unwrap_or(Path::new("."))).with_installed_libraries();
    let plan = stock::plan(board, &cache, stock::stock_footprint_dir().as_deref());
    Ok((plan, cache))
}

pub fn run(args: &[String]) -> Outcome {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") || args.is_empty() {
        return Outcome { stdout: format!("{USAGE}\n"), code: if args.is_empty() { 1 } else { 0 }, ..Outcome::default() };
    }
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    if let Some(unknown) = args.iter().find(|arg| arg.starts_with('-') && !matches!(arg.as_str(), "--fetch" | "--cache" | "--clear" | "--forget-missing")) {
        return Outcome::failed(1, format!("unknown argument {unknown}\n{USAGE}"));
    }
    if flag("--cache") {
        return cache(flag("--clear"), flag("--forget-missing"));
    }
    let boards: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
    let [board] = boards.as_slice() else { return Outcome::failed(1, format!("name one board\n{USAGE}")) };
    let (plan, model_cache) = match board_plan(Path::new(board.as_str())) {
        Ok(found) => found,
        Err(outcome) => return outcome,
    };
    let mut stdout = describe(&plan);
    if !flag("--fetch") || plan.wanted.is_empty() {
        if !plan.wanted.is_empty() {
            stdout.push_str(&format!("next: kelvin pcb models {board} --fetch\n"));
        }
        return Outcome::said(stdout);
    }
    let dir = match cache_dir() {
        Ok(dir) => dir,
        Err(message) => return Outcome::failed(3, message),
    };
    let outcome = stock::fetch(&plan, &Source::kicad(), &dir, model_cache.installed_dirs(), &std::sync::atomic::AtomicBool::new(false), &|done, total| eprint!("\rfetched {done} of {total}"));
    eprintln!();
    stdout.push_str(&format!("fetched {} models ({}) in {:.1} s, {} already on this machine\n", outcome.fetched.len(), megabytes(outcome.bytes()), outcome.seconds, outcome.present));
    for (relative, reason) in &outcome.failed {
        stdout.push_str(&format!("  not fetched: {relative}: {reason}\n"));
    }
    stdout.push_str(&format!("cache: {} in {}\n", megabytes(stock::cache_size(&dir)), dir.display()));
    let code = if outcome.offline() {
        stdout.push_str("offline: nothing was fetched; the 3D view keeps the stand-ins\n");
        2
    } else if outcome.failed.is_empty() {
        0
    } else {
        1
    };
    Outcome { stdout, code, ..Outcome::default() }
}
