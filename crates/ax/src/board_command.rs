use std::path::{Path, PathBuf};

use kelvin_engine::core::{Call, DocId, Engine};
use serde_json::{Map, Value};

use crate::claim::{self, Claim};
use crate::cli::{Outcome, gate};

#[derive(Debug, PartialEq)]
pub(crate) struct BoardEdit {
    pub board: PathBuf,
    pub output: Option<PathBuf>,
    pub args: Map<String, Value>,
    pub dry_run: bool,
    pub force: bool,
}

pub(crate) struct Report {
    pub code: i32,
    pub text: String,
    pub changed: bool,
}

pub(crate) fn with_options<O>(args: &[String], usage: &str, options: fn(&[String]) -> Result<O, String>, run: impl FnOnce(O) -> Outcome) -> Outcome {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Outcome::said(format!("{usage}\n"));
    }
    match options(args) {
        Ok(options) => run(options),
        Err(message) => Outcome::failed(1, format!("{message}\n{usage}")),
    }
}

pub(crate) fn open(board: &Path, writes: bool) -> Result<(Option<Claim>, Engine), Outcome> {
    let claim = writes.then(|| claim::take(board)).transpose().map_err(|message| Outcome::failed(1, message))?;
    let engine = Engine::open(board).map_err(|error| Outcome::failed(3, format!("{}: {error}", board.display())))?;
    Ok((claim, engine))
}

pub(crate) fn edit(request: BoardEdit, command: &str, describe: fn(&Value) -> Report) -> Outcome {
    let (_claim, mut engine) = match open(&request.board, !request.dry_run) {
        Ok(opened) => opened,
        Err(outcome) => return outcome,
    };
    let call = Call { command: command.to_string(), args: Value::Object(request.args) };
    let Report { mut code, text: mut stdout, changed } = match gate::board_edit(&mut engine, call) {
        Ok(report) => describe(&report),
        Err(error) => return Outcome::failed(1, error),
    };
    let mut stderr = String::new();
    if changed && !request.dry_run {
        let held = gate::holds(&mut engine).err();
        if let Err(message) = save_unless_held(&mut engine, held, request.force, request.output.as_deref(), &mut stdout) {
            code = 1;
            stderr = format!("{message}\n");
        }
    }
    Outcome { code, stdout, stderr, ..Outcome::default() }
}

fn save_unless_held(engine: &mut Engine, held: Option<String>, force: bool, output: Option<&Path>, stdout: &mut String) -> Result<(), String> {
    if let Some(why) = held {
        if !force {
            return Err(format!("nothing was written: {why}\n--force writes it anyway"));
        }
        stdout.push_str(&format!("Saving because of --force, although {why}\n"));
    }
    for path in save(engine, output)? {
        stdout.push_str(&format!("Saved {}\n", path.display()));
    }
    Ok(())
}

pub(crate) fn save(engine: &mut Engine, output: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let Some(path) = output else { return engine.save().map_err(|error| error.to_string()) };
    if path.extension().is_none_or(|extension| extension != "kicad_pcb") {
        return Err(format!("{}: -o writes a board, so it needs the extension .kicad_pcb", path.display()));
    }
    engine.backup_before_first_save().map_err(|failed| failed.to_string())?;
    kelvin_engine::atomic_file::write_text(path, &engine.design().render(DocId::Board)).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(vec![path.to_path_buf()])
}

pub(crate) fn nanometres(flag: &str, text: &str) -> Result<i64, String> {
    let value: f64 = text.parse().map_err(|_| format!("{flag} takes a length in millimetres, not {text:?}"))?;
    if !(0.0..=1000.0).contains(&value) {
        return Err(format!("{flag} {text} is out of range"));
    }
    Ok((value * 1e6).round() as i64)
}
