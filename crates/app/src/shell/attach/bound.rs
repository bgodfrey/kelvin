use std::path::PathBuf;

use serde_json::{Value, json};

use super::{State, observe, stale};
use crate::shell::Opening;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Design {
    name: String,
    path: PathBuf,
}

#[derive(Clone, Debug)]
pub(super) struct Binding {
    pub(super) design: Design,
    pub(super) busy: f64,
    pub(super) followed: bool,
}

impl Design {
    fn shown(&self) -> Value {
        json!({ "project": self.name, "path": self.path.display().to_string() })
    }

    fn words(&self) -> String {
        format!("`{}` ({})", self.name, self.path.display())
    }
}

const CHANGED: &str = "open {} reads the design that is open in the app now; then repeat the call. Nothing was changed.";
const FOLLOWED: &str = "You were idle, so this session moved to the design that the person has in front of them. Nothing was done; repeat the call and it works on the open design.";

fn writes_or_saves(tool: &str, args: &Value) -> bool {
    stale::writes(tool, args) || matches!(tool, "save" | "vcs" | "project") || tool == "render" && args["save"].is_string()
}

fn reads_the_digest(tool: &str, args: &Value) -> bool {
    observe::steps(tool, args).iter().any(|(tool, args)| *tool == "summary" && args["of"].is_null() && args["format"] != "json")
}

impl State {
    fn active_design(&self) -> Option<Design> {
        let engine = self.engine.as_ref()?;
        let design = engine.design();
        let path = engine.project.as_ref().map(|project| project.path.clone()).or_else(|| design.board.as_ref().map(|(path, _)| path.clone())).unwrap_or_else(|| design.dir.clone());
        let name = engine.project.as_ref().map_or_else(|| design.dir.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()), |project| project.name.clone());
        Some(Design { name, path })
    }

    pub(in crate::shell) fn app_facts(&self) -> Value {
        let mut app = json!({ "pid": std::process::id(), "port": self.agents.port });
        if let Some(design) = self.active_design() {
            app["project"] = json!(design.path.display().to_string());
        }
        app
    }

    pub(super) fn no_design_refusal(&self, session: u64) -> String {
        if let Opening::Loading { path, .. } = &self.opening {
            return format!("the app is opening `{}`; repeat the call", path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned()));
        }
        if let Some(title) = self.confirm.asking() {
            return format!("the app has no project open; Kelvin is asking '{title}', and the person must answer it in the app first");
        }
        match self.agents.bound.get(&session) {
            Some(bound) => format!("the app has no project open; this session last served {}. Ask the person to open a project: calls follow the design that is open", bound.design.words()),
            None => "the app has no project open".to_owned(),
        }
    }

    pub(super) fn design_refusal(&mut self, session: u64, tool: &str, args: &Value) -> Option<String> {
        let active = self.active_design()?;
        let now = self.agents.now.max(self.ui.now);
        let held = self.agents.bound.get(&session);
        let moved = held.is_some_and(|binding| binding.followed);
        let was = held.map(|binding| binding.design.clone()).filter(|design| *design != active);
        let rebinds = moved || held.is_none() || reads_the_digest(tool, args);
        let refusal = was.filter(|_| moved || writes_or_saves(tool, args)).map(|bound| {
            let next = if moved { FOLLOWED } else { CHANGED };
            json!({ "error": "design_changed", "applied": false, "moved": moved, "bound": bound.shown(), "active": active.shown(), "next": next }).to_string()
        });
        let binding = self.agents.bound.entry(session).or_insert_with(|| Binding { design: active.clone(), busy: now, followed: false });
        binding.busy = now;
        if rebinds {
            binding.design = active;
            binding.followed = false;
        }
        refusal
    }
}
