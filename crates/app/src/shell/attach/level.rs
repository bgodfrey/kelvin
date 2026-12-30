use std::sync::PoisonError;

use kelvin_ax::access::{Access, Level};
use kelvin_ax::attach::tool_name;
use kelvin_ax::ax::TOOLS;
use kelvin_engine::core::QUERIES;
use kelvin_plugins::Failure;
use serde_json::{Value, json};

use super::owner::Answer;
use super::{AgentMode, State, calls_of};

impl State {
    pub(crate) fn set_outside_review_mode(&mut self, mode: AgentMode) {
        self.ui.outside_review = mode;
        for parked in self.workspace.parked_mut() {
            parked.ui.outside_review = mode;
        }
    }

    pub(in crate::shell) fn mode_of(&self, session: u64) -> AgentMode {
        match self.agents.owners.get(session) {
            Some(_) if crate::shell::agentbar::serves_run(self, session) => self.doc.agent.mode,
            Some(owner) if owner.run.is_none() => self.ui.outside_review,
            _ => AgentMode::Review,
        }
    }

    pub(in crate::shell) fn outside_agent(&self, session: u64) -> bool {
        self.agents.owners.get(session).is_some() && !crate::shell::agentbar::serves_run(self, session)
    }

    pub(in crate::shell) fn level_of(&mut self, session: u64) -> Level {
        self.access_of(session).map_or(Level::Read, |access| access.level())
    }

    fn access_of(&mut self, session: u64) -> Result<Access, String> {
        let dir = self.engine.as_ref().ok_or("the app has no project open")?.design().dir.clone();
        let owner = self.agents.owners.get(session).ok_or("this call has no agent that is connected now")?;
        let mut entered = owner.entered.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((root, access)) = entered.as_ref()
            && *root == dir
        {
            return Ok(access.clone());
        }
        let configured = self.agent_bar.home.as_ref().map(|home| kelvin_ax::programs::agents::level(&home.config)).transpose().map_err(|error| error.to_string())?.unwrap_or_default();
        let level = owner.asked.map_or(configured, |asked| asked.min(configured));
        let access = Access::new(level).entering(&dir).map_err(|failure| failure.to_string())?;
        *entered = Some((dir, access.clone()));
        Ok(access)
    }

    pub(super) fn admit_agent(&mut self, session: u64, tool: &str, args: &mut Value) -> Result<(), String> {
        let access = self.access_of(session)?;
        let engine = self.engine.as_mut().ok_or("the app has no project open")?;
        let admitted = if let Some(def) = QUERIES.iter().find(|def| tool_name(def.name) == tool) {
            access.admit(Some(engine), "query", &mut json!({ "name": def.name, "args": args }))
        } else if !TOOLS.iter().any(|def| def.name == tool)
            && let Ok(Some(mut calls)) = calls_of(tool, args)
        {
            access.calls(engine, &mut calls, tool == "preview_batch")
        } else {
            access.admit(Some(engine), tool, args)
        };
        admitted.map_err(|failure| self.level_refusal(session, failure))
    }

    pub(super) fn level_refusal(&self, session: u64, mut failure: Failure) -> String {
        if !failure.error.starts_with("needs level") {
            return failure.to_string();
        }
        let configured = self.agent_bar.home.as_ref().and_then(|home| kelvin_ax::programs::agents::level(&home.config).ok()).unwrap_or_default();
        let asked = self.agents.owners.get(session).and_then(|owner| owner.asked);
        let pin = self.engine.as_ref().and_then(|engine| kelvin_ax::access::pinned_level(&engine.design().dir));
        let below_session_access = configured.min(asked.unwrap_or(configured));
        let effective = below_session_access.min(pin.unwrap_or(configured));
        let ask = asked.map_or_else(|| "the MCP server asked for no level".to_owned(), |level| format!("the MCP server asked level {}", level.name()));
        let file = pin.map_or_else(|| "the project has no .kelvin/agent-level file".to_owned(), |level| format!("the project's .kelvin/agent-level is {}", level.name()));
        let (holder, hint) = if pin.is_some_and(|pin| pin < below_session_access) {
            ("the project's .kelvin/agent-level", "edit or remove .kelvin/agent-level in the project folder; it can only lower the level")
        } else if asked.is_some_and(|asked| asked < configured) {
            ("--level or KELVIN_LEVEL of the MCP server", "start the MCP server without the lower --level or KELVIN_LEVEL")
        } else {
            ("the app's Session access", "raise Session access in the app's agent bar; --level, KELVIN_LEVEL and .kelvin/agent-level can only lower it")
        };
        failure.cause = format!("this session runs at level {}: the app's Session access is {}, {ask}, {file}; the cap that holds is {holder}", effective.name(), configured.name());
        failure.hint = hint.to_owned();
        failure.to_string()
    }

    fn written_over_in_a_tab(&self, operation: &str, args: &Value) -> Result<bool, String> {
        for engine in self.engine.iter().chain(self.workspace.parked().filter_map(|tab| tab.engine.as_ref())) {
            if engine.written_over_by(operation, args).map_err(|error| error.to_string())? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn agent_step(&mut self, session: u64, tool: &str, args: &Value, reply: Answer, reviewed: bool) {
        let name = args["name"].as_str().unwrap_or_default().to_owned();
        let sargs = if args["args"].is_null() { json!({}) } else { args["args"].clone() };
        let level = self.level_of(session);
        let folder = self.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
        let replaces = |name: &str| format!("{name} replaces files of the open project; the person does it in Kelvin, or an unattached `kelvin mcp` runs it");
        let checked = match tool {
            "vcs" => match kelvin_engine::core::find_vcs_command(&name) {
                Some(def) if kelvin_engine::core::REWRITES.contains(&def.name) => Err(replaces(def.name)),
                Some(def) => {
                    let needed = kelvin_plugins::operation(def.name).map_or(Level::All, |op| kelvin_plugins::level_for(&op, &sargs));
                    level.require(needed, def.name).map_err(|failure| self.level_refusal(session, failure))
                }
                None => Err(format!("no Git command has this name: {name}")),
            },
            _ => match kelvin_engine::core::project::find_project_op(&name) {
                Some(def) if matches!(def.name, "project.import_schematic" | "project.import_board") => Err(replaces(def.name)),
                Some(def) => level.require(kelvin_plugins::project_needs(def.name, &sargs, &folder), def.name).map_err(|failure| self.level_refusal(session, failure)).and_then(|()| match self.written_over_in_a_tab(def.name, &sargs)? {
                    true => Err(replaces(def.name)),
                    false => Ok(()),
                }),
                None => Err(format!("no project operation has this name: {name}")),
            },
        };
        if let Err(refusal) = checked {
            let _ = reply.send(Err(refusal));
            return;
        }
        let writes = match tool {
            "vcs" => kelvin_plugins::operation(&name).is_some_and(|op| op.command),
            _ => !matches!(name.as_str(), "project.templates" | "project.import_board_layers" | "project.tree" | "project.recent" | "project.lock" | "pcm.repositories" | "pcm.packages" | "pcm.installed"),
        };
        if writes && self.view_only() {
            let _ = reply.send(Err(kelvin_engine::core::VIEW_ONLY.to_owned()));
            return;
        }
        if writes && !reviewed && self.mode_of(session).applies_at_once() {
            return self.propose_file_call(session, tool, args.clone(), reply);
        }
        let answer = {
            let engine = self.engine.as_mut().expect("calls arrive only with a project open");
            match tool {
                "vcs" => kelvin_engine::core::vcs_command(Some(engine), &name, &sargs).map_err(|error| error.to_string()),
                _ => kelvin_engine::core::project_op(&name, &sargs).map_err(|error| error.to_string()),
            }
        };
        let _ = reply.send(answer);
        self.refresh(super::super::BoardChange::None);
    }
}

#[cfg(test)]
pub(in crate::shell) fn allow_every_level(s: &mut State) {
    let folder = crate::test_ref::scratch("agents-level-all");
    std::fs::write(folder.join("agents.json"), r#"{"level": "all"}"#).unwrap();
    s.agent_bar.home = Some(crate::shell::agentbar::Home::in_folder(&folder, Vec::new(), None));
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Level, State};
    use crate::shell::attach::tests::{ask, pic_programmer};
    use crate::shell::open;

    #[test]
    fn an_attached_session_never_replaces_files_of_the_open_project() {
        let project = pic_programmer("project-overwrite");
        let folder = project.parent().unwrap();
        let out = crate::test_ref::scratch("attach-project-overwrite-out");
        let (zip, template) = (out.join("same.zip"), out.join("tpl"));
        kelvin_engine::core::project_op("project.archive", &json!({ "project": project, "output": zip })).unwrap();
        std::fs::create_dir_all(template.join("meta")).unwrap();
        std::fs::write(template.join("meta/info.html"), "<html><head><title>T</title></head></html>").unwrap();
        std::fs::write(template.join("tpl.kicad_pro"), "{}").unwrap();
        let mut s = State::blank();
        s.install(open::open(&project, s.look(), None).unwrap());
        s.agents.seat(1, "Probe");
        super::allow_every_level(&mut s);
        let board = std::fs::read(project.with_extension("kicad_pcb")).unwrap();
        for (name, args) in [
            ("project.unarchive", json!({ "archive": zip, "dest": folder })),
            ("project.from_template", json!({ "template": template, "path": project })),
            ("project.import", json!({ "format": "geda", "input": out.join("none.sch"), "path": folder.join("new.kicad_pro") })),
        ] {
            let answer = ask(&mut s, "project", json!({ "name": name, "args": args })).try_recv().unwrap_or_else(|_| panic!("{name}: no refusal, the call went on"));
            let refused = answer.expect_err(name);
            assert!(refused.contains("replaces files of the open project"), "{name}: {refused}");
        }
        assert!(s.agents.pending.is_none());
        assert_eq!(std::fs::read(project.with_extension("kicad_pcb")).unwrap(), board);
        let elsewhere = ask(&mut s, "project", json!({ "name": "project.unarchive", "args": { "archive": zip, "dest": out.join("elsewhere") } }));
        assert!(elsewhere.try_recv().map_or(true, |answer| answer.is_ok()));
        kelvin_engine::fs_retry::remove_dir_all(&folder).unwrap();
        kelvin_engine::fs_retry::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn an_attached_session_at_level_read_changes_nothing() {
        let project = pic_programmer("level-read");
        let mut s = State::blank();
        s.install(open::open(&project, s.look(), None).unwrap());
        let _agent = s.agents.door()(1, Some(Level::Read));
        s.agent_events();
        let revision = s.engine.as_ref().unwrap().revision();
        let moved = json!({ "ids": ["pcb:U1"], "dx": "1mm" });
        for (tool, args) in [("edit", json!({ "calls": [{ "command": "item.move", "args": moved }] })), ("item_move", moved.clone()), ("save", json!({})), ("undo", json!({}))] {
            let answer = ask(&mut s, tool, args).try_recv().unwrap_or_else(|_| panic!("{tool}: no refusal, the call went on"));
            let refused = answer.expect_err(tool);
            assert!(refused.contains("needs level design"), "{tool}: {refused}");
        }
        assert!(s.agents.pending.is_none() && s.doc.agent.proposal.is_none());
        assert_eq!(s.engine.as_ref().unwrap().revision(), revision);
        kelvin_engine::fs_retry::remove_dir_all(project.parent().unwrap()).unwrap();
    }
}
