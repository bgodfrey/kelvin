use std::io::Write;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_plugins::Failure;
use serde_json::{Value, json};

pub const NAME: &str = "board.export_specctra_dsn";
pub const CHECK: &str = "check";
pub const NEW: &str = "new";

pub fn names_file(command: &str, args: &Value) -> bool {
    command == NAME && args["path"].is_string()
}

fn refused(cause: String, hint: &str) -> Failure {
    Failure::new("export refused", NAME, cause, hint)
}

pub fn check(engine: &Engine, args: &Value) -> Result<PathBuf, Failure> {
    let path = args["path"].as_str().unwrap_or_default();
    if !Path::new(path).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dsn")) {
        return Err(refused(format!("{path} does not end in .dsn"), "name a .dsn file inside the project folder"));
    }
    let full = kelvin_plugins::inside(engine, NAME, path)?;
    if full.exists() {
        return Err(refused(format!("{} exists", full.display()), "an existing file is never replaced; name a new one"));
    }
    Ok(full)
}

pub fn write(engine: &Engine, args: &Value, answer: &Value) -> Result<Value, Failure> {
    let full = check(engine, args)?;
    let failed = |error: std::io::Error| refused(format!("{} was not written: {error}", full.display()), "an existing file is never replaced; name a new one");
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut file = std::fs::File::create_new(&full).map_err(failed)?;
    if let Err(error) = file.write_all(answer["text"].as_str().unwrap_or_default().as_bytes()) {
        drop(file);
        std::fs::remove_file(&full).map_err(failed)?;
        return Err(failed(error));
    }
    Ok(json!({ "path": full, "errors": answer["errors"] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::{Syntax, Views, call};

    const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)))"#;

    #[test]
    fn an_attached_agent_is_refused_the_file_and_still_reads_the_text() {
        let dir = std::env::temp_dir().join(format!("kelvin-dsn-attached-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
        let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
        let mut ask = |write: Option<&str>| {
            let mut args = json!({ "name": NAME, "args": { "path": "t.dsn" } });
            if let Some(write) = write {
                args["write"] = json!(write);
            }
            call(Some(&mut engine), &mut Views::default(), &[], "query", args, Syntax::Mcp).map(|reply| reply.text)
        };
        for write in [CHECK, NEW] {
            let error = ask(Some(write)).unwrap_err();
            assert!(error.contains("desktop app"), "{write}: {error}");
        }
        assert!(ask(None).unwrap().contains("(pcb "));
        assert!(!dir.join("t.dsn").exists());
        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
