use std::path::{Path, PathBuf};

use kelvin_engine::ax::Intent;
use kelvin_engine::core::Engine;
use serde_json::Value;

use crate::error::Failure;
use crate::outputs::{Outputs, Reach, project_dir};
use crate::policy::{Permission, Permissions};

const OP: &str = "kelvin.intent";
const FOLDER: &str = ".kelvin";
const FILE: &str = "intent.toml";
const HEADER: &str = "# Kelvin project intent. Agents read it when a session starts; edit it by hand or through kelvin.intent(). Comments here are not kept when kelvin.intent() writes.\n";
const MAX_FILE_BYTES: u64 = 8 * 1024;
const MAX_ITEMS: usize = 48;
const MAX_ITEM_CHARS: usize = 64;
const MAX_NOTES_CHARS: usize = 600;

pub(crate) fn file_of(project: &Path) -> PathBuf {
    project.join(FOLDER).join(FILE)
}

fn clean(field: &str, text: &str, limit: usize) -> Result<(), String> {
    if text.chars().count() > limit {
        return Err(format!("{field} has an entry of more than {limit} characters"));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') || (limit == MAX_ITEM_CHARS && text.contains('\n')) {
        return Err(format!("{field} holds a control character"));
    }
    Ok(())
}

fn checked(intent: &Intent) -> Result<(), String> {
    clean("fab", &intent.fab, MAX_ITEM_CHARS)?;
    clean("notes", &intent.notes, MAX_NOTES_CHARS)?;
    for (field, list) in [("rails", &intent.rails), ("critical_nets", &intent.critical_nets), ("high_speed_nets", &intent.high_speed_nets), ("locked_parts", &intent.locked_parts)] {
        if list.len() > MAX_ITEMS {
            return Err(format!("{field} lists {} entries; at most {MAX_ITEMS}", list.len()));
        }
        for item in list {
            clean(field, item, MAX_ITEM_CHARS)?;
        }
    }
    Ok(())
}

pub fn read(project: &Path) -> Result<Option<Intent>, String> {
    let file = file_of(project);
    let meta = match std::fs::symlink_metadata(&file) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", file.display())),
    };
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(format!("{} is not a plain file of at most {MAX_FILE_BYTES} bytes", file.display()));
    }
    let text = std::fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    let intent: Intent = toml::from_str(&text).map_err(|error| format!("{}: {}", file.display(), error.to_string().replace('\n', " ").trim()))?;
    checked(&intent).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(Some(intent))
}

pub fn shown(project: &Path, summary: &mut kelvin_engine::ax::Summary) {
    match read(project) {
        Ok(intent) => summary.intent = intent,
        Err(problem) => summary.intent_problem = Some(problem),
    }
}

pub(crate) fn run(permissions: &Permissions, engine: &Engine, reach: &Reach, written: &mut Outputs, patch: Value) -> Result<Value, Failure> {
    permissions.require(if patch.as_object().is_some_and(|fields| !fields.is_empty()) { Permission::FilesWrite } else { Permission::FilesRead }, OP)?;
    let project = project_dir(engine, OP)?;
    let given = patch.as_object().filter(|fields| !fields.is_empty());
    let current = read(&project).map_err(|cause| Failure::new("the intent file cannot be read", OP, cause, "fix or remove .kelvin/intent.toml"))?.unwrap_or_default();
    let Some(given) = given else {
        return Ok(serde_json::to_value(current).expect("an intent serializes"));
    };
    let mut merged = serde_json::to_value(&current).expect("an intent serializes");
    for (name, value) in given {
        merged[name] = value.clone();
    }
    let next: Intent = serde_json::from_value(merged).map_err(|error| Failure::new("bad intent", OP, error.to_string(), "pass fab (text), rails, critical_nets, high_speed_nets, locked_parts (lists of text) or notes (text)"))?;
    checked(&next).map_err(|cause| Failure::new("bad intent", OP, cause, "shorten the entries"))?;
    if next == current || reach.dry {
        return Ok(serde_json::to_value(next).expect("an intent serializes"));
    }
    let folder = project.join(FOLDER);
    if std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(Failure::new("cannot write the intent file", OP, format!("{} is a link", folder.display()), "replace the link with a folder"));
    }
    let file = file_of(&project);
    written.provisional(OP, &file)?;
    std::fs::create_dir_all(&folder).map_err(|error| Failure::new("cannot write the intent file", OP, format!("{}: {error}", folder.display()), "check that the project folder is writable"))?;
    let body = toml::to_string(&next).expect("an intent is plain text and lists");
    kelvin_engine::atomic_file::write(&file, format!("{HEADER}{body}").as_bytes()).map_err(|error| Failure::new("cannot write the intent file", OP, format!("{}: {error}", file.display()), "check that the project folder is writable"))?;
    Ok(serde_json::to_value(next).expect("an intent serializes"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::tests_agent::{engine, go};

    fn project_of(engine: &Engine) -> PathBuf {
        engine.design().dir.clone()
    }

    fn result(outcome: crate::Outcome) -> Result<Value, String> {
        outcome.result.map(|value| value.unwrap_or(Value::Null)).map_err(|failure| failure.to_string())
    }

    #[test]
    fn a_script_keeps_the_intent_beside_the_project_and_no_kicad_file_changes() {
        let mut engine = engine("intent-write");
        let dir = project_of(&engine);
        let board = std::fs::read(dir.join("t.kicad_pcb")).unwrap();
        let wrote = result(go(&mut engine, "return kelvin.intent({fab: 'JLCPCB 2L', rails: ['+5V', '+3V3'], locked_parts: ['R1']})")).unwrap();
        assert_eq!(wrote, json!({"fab": "JLCPCB 2L", "rails": ["+5V", "+3V3"], "locked_parts": ["R1"]}));
        let text = std::fs::read_to_string(dir.join(".kelvin/intent.toml")).unwrap();
        assert_eq!(text.lines().skip(1).collect::<Vec<_>>(), ["fab = \"JLCPCB 2L\"", "rails = [\"+5V\", \"+3V3\"]", "locked_parts = [\"R1\"]"]);
        let kept = result(go(&mut engine, "return kelvin.intent({critical_nets: ['SW']})")).unwrap();
        assert_eq!(kept["rails"], json!(["+5V", "+3V3"]));
        assert_eq!(kept["critical_nets"], json!(["SW"]));
        assert_eq!(result(go(&mut engine, "return kelvin.intent()")).unwrap(), kept);
        let mut summary = engine.ax().summary();
        shown(&dir, &mut summary);
        assert_eq!(serde_json::to_value(&summary.intent).unwrap(), kept, "open and summary carry the file");
        assert_eq!(std::fs::read(dir.join("t.kicad_pcb")).unwrap(), board);
        let kept: Vec<String> = std::fs::read_dir(dir.join(".kelvin")).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(kept, ["intent.toml"]);
    }

    #[test]
    fn a_broken_file_is_named_not_trusted_and_a_patch_that_would_break_it_is_refused() {
        let mut engine = engine("intent-broken");
        let dir = project_of(&engine);
        std::fs::create_dir_all(dir.join(".kelvin")).unwrap();
        std::fs::write(dir.join(".kelvin/intent.toml"), "colour = \"red\"\n").unwrap();
        let mut summary = engine.ax().summary();
        shown(&dir, &mut summary);
        assert!(summary.intent.is_none() && summary.intent_problem.as_deref().is_some_and(|problem| problem.contains("colour")), "{:?}", summary.intent_problem);
        std::fs::remove_file(dir.join(".kelvin/intent.toml")).unwrap();
        let long = "x".repeat(65);
        let refused = result(go(&mut engine, &format!("return kelvin.intent({{rails: ['{long}']}})"))).unwrap_err();
        assert!(refused.contains("more than 64"), "{refused}");
        let unknown = result(go(&mut engine, "return kelvin.intent({voltage: 5})")).unwrap_err();
        assert!(unknown.contains("voltage"), "{unknown}");
        assert!(!dir.join(".kelvin/intent.toml").exists());
    }

    #[test]
    fn a_throw_after_the_write_puts_the_file_back_and_a_preview_never_writes() {
        let mut engine = engine("intent-undo");
        let dir = project_of(&engine);
        let thrown = result(go(&mut engine, "kelvin.intent({fab: 'x'}); throw new Error('stop')")).unwrap_err();
        assert!(thrown.contains("stop"), "{thrown}");
        assert!(!dir.join(".kelvin/intent.toml").exists(), "the file stays");
        let preview = crate::run(&mut engine, crate::Script::agent("return kelvin.intent({fab: 'y'})", crate::Caller::User), crate::Mode::Preview);
        assert_eq!(result(preview).unwrap()["fab"], "y");
        assert!(!dir.join(".kelvin/intent.toml").exists(), "a preview wrote the file");
    }
}
