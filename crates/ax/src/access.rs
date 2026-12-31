use std::path::{Component, Path, PathBuf};

use kelvin_engine::core::{Call, Engine};
pub use kelvin_plugins::{Job, Level};
pub use kelvin_plugins::project_needs;
pub use kelvin_plugins::conflicts::note as conflict_note;
use kelvin_plugins::{Failure, level_for, operation};
use serde::Deserialize;
use serde_json::Value;

const PIN: &str = ".kelvin/agent-level";

#[derive(Debug, Clone, Default)]
pub struct Access {
    level: Level,
    root: Option<PathBuf>,
    settings: bool,
}

pub fn asked_level(flag: Option<&str>, variable: Option<&str>) -> Result<Option<Level>, String> {
    let given = [flag, variable].into_iter().flatten().map(Level::parse).collect::<Result<Vec<_>, _>>()?;
    Ok(given.into_iter().min())
}

pub fn shell_allows_programs(target: &str) -> Result<(), String> {
    let word = std::env::var("KELVIN_LEVEL").ok().filter(|word| !word.is_empty());
    match asked_level(None, word.as_deref())? {
        Some(level) if level < Level::All => Err(Failure::new("needs level all", target, format!("KELVIN_LEVEL is {}", level.name()), "run it in a shell without KELVIN_LEVEL, or with KELVIN_LEVEL=all").to_string()),
        _ => Ok(()),
    }
}

impl Access {
    pub fn new(level: Level) -> Access {
        Access { level, root: None, settings: false }
    }

    pub fn for_job(self, job: Option<Job>) -> Access {
        Access { settings: job.is_some_and(Job::sets_project), ..self }
    }

    pub fn level(&self) -> Level {
        self.level
    }

    pub fn entering(&self, design: &Path) -> Result<Access, Failure> {
        let folder = folder_of(design);
        if let Some(root) = &self.root
            && !folder.starts_with(root)
        {
            self.level.require(Level::All, &design.display().to_string()).map_err(|failure| Failure { cause: format!("{} and works in {}", failure.cause, root.display()), ..failure })?;
        }
        let mut level = pinned(&folder)?.map_or(self.level, |pin| pin.min(self.level));
        if crate::assembly::is_file(design) && let Ok(model) = kelvin_engine::assembly::read(design) {
            crate::assembly::validate(&folder, &model).map_err(|cause| Failure::new("assembly link", "open", cause, "choose a project in the assembly folder"))?;
            for link in model.boards {
                if let Some(pin) = pinned(&folder_of(&folder.join(link.project)))? { level = level.min(pin); }
            }
        }
        let root = self.root.clone().or_else(|| start_folder().filter(|start| folder.starts_with(start)));
        Ok(Access { level, root: Some(root.unwrap_or(folder)), settings: self.settings })
    }

    pub fn operation(&self, name: &str, args: &Value) -> Result<(), Failure> {
        operation(name).map_or(Ok(()), |op| self.level.require(level_for(&op, args), name))
    }

    pub fn preflight(&self, plan: &[Value], project: &Path, preview: bool) -> Result<(), String> {
        for (index, step) in plan.iter().enumerate() {
            let Some(name) = step["command"].as_str() else { continue };
            let args = &step["args"];
            let needed = if kelvin_engine::core::project::find_project_op(name).is_some() {
                project_needs(name, args, project)
            } else if !preview && crate::dsn_file::names_file(name, args) {
                Level::Project
            } else if let Some(op) = operation(name) {
                let level = level_for(&op, args);
                if preview && level <= Level::Design {
                    continue;
                }
                level
            } else {
                continue;
            };
            self.level.require(needed, name).map_err(|error| format!("plan[{}] {name} needs more access. No step ran. {error}", index))?;
        }
        Ok(())
    }

    pub fn save(&self, engine: Option<&Engine>) -> Result<(), Failure> {
        let project = !self.settings && engine.is_some_and(|engine| engine.project_modified() || engine.drc_rules_modified());
        self.level.require(if project { Level::Project } else { Level::Design }, "save")
    }

    pub fn calls(&self, engine: &mut Engine, calls: &mut [Call], preview: bool) -> Result<(), Failure> {
        if self.level == Level::All {
            return Ok(());
        }
        for call in calls.iter() {
            let Some(op) = operation(&call.command) else { continue };
            let needed = level_for(&op, &call.args);
            if !(preview && needed <= Level::Design) {
                self.level.require(needed, &call.command)?;
            }
        }
        self.inside(engine, calls)?;
        if !preview && self.level == Level::Design {
            let planned = engine.preview_batch(calls);
            if let Ok(diff) = planned {
                self.level.permissions().require_writes(engine, "edit", &diff)?;
            }
        }
        Ok(())
    }

    fn inside(&self, engine: &Engine, calls: &mut [Call]) -> Result<(), Failure> {
        kelvin_plugins::admit(engine, calls).map_err(|failure| Failure { hint: format!("{}; only level all reaches outside the project folder", failure.hint), ..failure })
    }

    pub fn admit(&self, engine: Option<&mut Engine>, tool: &str, args: &mut Value) -> Result<(), Failure> {
        if self.level == Level::All {
            return Ok(());
        }
        match tool {
            "save" => self.save(engine.as_deref()),
            "undo" | "redo" => self.level.require(Level::Design, tool),
            "render" if args["save"].is_string() => self.level.require(Level::Project, "render save"),
            "edit" => {
                let Some(engine) = engine else { return Ok(()) };
                let Ok(mut calls) = Vec::<Call>::deserialize(&args["calls"]) else { return Ok(()) };
                self.calls(engine, &mut calls, args["preview"] == true)?;
                args["calls"] = serde_json::to_value(&calls).expect("calls serialize");
                Ok(())
            }
            "query" => {
                let (Some(engine), Some(name)) = (engine, args["name"].as_str()) else { return Ok(()) };
                let Some(op) = operation(name) else { return Ok(()) };
                let mut calls = [Call { command: name.to_owned(), args: args["args"].clone() }];
                self.level.require(level_for(&op, &calls[0].args), &calls[0].command)?;
                if !args["write"].is_null() {
                    self.level.require(Level::Project, &calls[0].command)?;
                }
                if calls[0].args["copy_models"] == true {
                    self.level.require(Level::All, &calls[0].command)?;
                }
                self.inside(engine, &mut calls)?;
                if !args["args"].is_null() {
                    args["args"] = calls[0].args.take();
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn start_folder() -> Option<PathBuf> {
    let start = std::fs::canonicalize(std::env::current_dir().ok()?).ok()?;
    let home = std::fs::canonicalize(std::env::home_dir()?).ok()?;
    (!home.starts_with(&start)).then_some(start)
}

pub fn pinned_level(design: &Path) -> Option<Level> {
    pinned(&folder_of(design)).ok().flatten()
}

fn pinned(folder: &Path) -> Result<Option<Level>, Failure> {
    let file = folder.join(PIN);
    let unreadable = |cause: String| Failure::new("bad level pin", file.display().to_string(), cause, "the file holds one word: read, design, project or all");
    match std::fs::read_to_string(&file) {
        Ok(word) => Level::parse(word.trim()).map(Some).map_err(unreadable),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(unreadable(error.to_string())),
    }
}

fn folder_of(design: &Path) -> PathBuf {
    let folder = if design.is_dir() { design } else { design.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new(".")) };
    let absolute = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    let existing = absolute.ancestors().find_map(|ancestor| Some((ancestor, std::fs::canonicalize(ancestor).ok()?)));
    let Some((ancestor, mut real)) = existing else { return absolute };
    for part in absolute.strip_prefix(ancestor).expect("an ancestor is a prefix").components() {
        match part {
            Component::ParentDir => {
                real.pop();
            }
            other => real.push(other),
        }
    }
    real
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Access, Level};

    #[test]
    fn the_pin_of_a_project_lowers_the_level_and_never_raises_it() {
        let dir = std::env::temp_dir().join(format!("kelvin-pin-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".kelvin")).unwrap();
        let design = dir.join("t.kicad_pro");
        for (asked, pin, expected) in [(Level::All, "read", Level::Read), (Level::Design, "all", Level::Design), (Level::Project, "design\n", Level::Design)] {
            std::fs::write(dir.join(".kelvin/agent-level"), pin).unwrap();
            assert_eq!(Access::new(asked).entering(&design).unwrap().level(), expected, "pin {pin} under {}", asked.name());
        }
        std::fs::write(dir.join(".kelvin/agent-level"), "everything").unwrap();
        let refused = Access::new(Level::All).entering(&design).unwrap_err();
        assert!(refused.cause.contains("read, design, project and all"), "{refused}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_bare_file_name_is_a_design_of_the_start_folder_and_holds_the_session_in_it() {
        let session = Access::new(Level::Project).entering(Path::new("t.kicad_pro")).unwrap();
        let elsewhere = std::env::temp_dir().join("t.kicad_pro");
        assert_eq!(session.entering(&elsewhere).unwrap_err().error, "needs level all");
        let below = session.entering(Path::new("draft/t.kicad_pro")).unwrap();
        assert!(below.entering(Path::new("t.kicad_pro")).is_ok());
    }
}
