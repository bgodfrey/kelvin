use std::collections::BTreeMap;

use kelvin_ax::attach::tool_name;
use kelvin_engine::ax::{Since, changes_since};
use kelvin_engine::core::{COMMANDS, QUERIES};
use serde_json::{Value, json};

use super::{AgentMode, ProjectKey, State};

pub(super) struct Seen {
    project: Option<ProjectKey>,
    revision: u64,
}

pub(super) type SeenBy = BTreeMap<u64, Seen>;

pub(super) fn writes(tool: &str, args: &Value) -> bool {
    let previewing = args["preview"] == true;
    match tool {
        "execute" | "edit" => !previewing,
        "plugin" => args["action"] == "run" && !previewing,
        "apply_batch" => true,
        _ => COMMANDS.iter().any(|def| tool_name(def.name) == tool),
    }
}

fn shows_the_design(tool: &str, args: &Value) -> bool {
    match tool {
        "summary" => args["format"] != "json",
        "render" => true,
        _ => QUERIES.iter().any(|def| tool_name(def.name) == tool),
    }
}

fn stale(since: &Since, saw: u64, now: u64) -> String {
    let mut refusal = json!({ "error": "stale_revision", "applied": false, "you_saw": saw, "now": now, "changed": since.changes });
    if since.earlier > 0 {
        refusal["earlier_changes"] = json!(since.earlier);
    }
    if !since.complete {
        refusal["changed_unknown"] = json!(true);
    }
    refusal["next"] = json!("open {} reads the design as it is now; then repeat the edit. Nothing was changed.");
    refusal.to_string()
}

fn dragging() -> String {
    json!({ "error": "user_is_dragging", "applied": false, "next": "The user holds an item in a drag. Wait a moment, open {} to read the design, then repeat the edit. Nothing was changed." }).to_string()
}

impl State {
    pub(super) fn stale_refusal(&mut self, session: u64, tool: &str, args: &mut Value) -> Option<String> {
        let asked = args.as_object_mut().and_then(|fields| fields.remove("if_revision")).and_then(|value| value.as_u64());
        let engine = self.engine.as_ref()?;
        let (revision, project) = (engine.revision(), self.project_key());
        if !writes(tool, args) {
            if shows_the_design(tool, args) {
                self.agents.seen.insert(session, Seen { project, revision });
            }
            return None;
        }
        let guarding = self.mode_of(session) == AgentMode::TrustedLive;
        let refusal = if (guarding || asked.is_some()) && crate::shell::tools::gesture_active(self) {
            Some(dragging())
        } else if let Some(saw) = asked {
            let since = changes_since(engine, saw, None);
            (saw != revision).then(|| stale(&since, saw, revision))
        } else if guarding && let Some(seen) = self.agents.seen.get(&session).filter(|seen| seen.project == project && seen.revision != revision) {
            let since = changes_since(engine, seen.revision, Some(&self.agent_name(session)));
            since.moved().then(|| stale(&since, seen.revision, revision))
        } else {
            None
        };
        if refusal.is_none() {
            self.agents.seen.insert(session, Seen { project, revision });
        }
        refusal
    }
}
