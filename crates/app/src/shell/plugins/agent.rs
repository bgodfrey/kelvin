use std::sync::mpsc::{Receiver, channel};

use kelvin_ax::ax::{Out, base64};
use kelvin_ax::codemode::{self, Action, ExecuteArgs, PluginArgs, TESTS_AT_ONCE};
use kelvin_engine::core::Author;
use kelvin_plugins::{Caller, Invocation, Level, Limits, Mode, Plugin, Registry, Runner, Script};
use serde_json::{Map, Value, json};

use super::super::State;
use super::super::attach::owner::{Answer, End};
use super::run::Origin;

pub(in crate::shell) struct Testing {
    session: u64,
    done: Receiver<Result<Value, String>>,
    reply: Answer,
    answered: bool,
}

impl Testing {
    fn answer(&mut self, result: Result<Value, String>) {
        if !std::mem::replace(&mut self.answered, true) && !self.reply.refused() {
            let _ = self.reply.send(result);
        }
    }
}

impl Drop for Testing {
    fn drop(&mut self) {
        self.reply.ending.end(End::Project);
    }
}

pub(super) fn text(text: String) -> Value {
    json!({ "text": text })
}

impl State {
    pub(in crate::shell) fn plugin_agent_call(&mut self, session: u64, tool: &str, args: &Value, reply: Answer) {
        let answered = match tool {
            "execute" => codemode::parse::<ExecuteArgs>(tool, args.clone()).and_then(|(args, out)| self.agent_execute(session, args, out, &reply)),
            _ => codemode::parse::<PluginArgs>(tool, args.clone()).and_then(|(args, out)| self.agent_plugin(session, args, out, &reply)),
        };
        if let Err(message) = answered {
            let _ = reply.send(Err(message));
        }
    }

    fn author_of(&self, session: u64) -> String {
        self.agents.sessions.iter().find(|s| s.0 == session).map_or_else(|| "Agent".into(), |s| s.1.clone())
    }

    fn agent_busy(&self) -> Result<(), String> {
        match (self.native.running(), self.agents.pending.is_some() || self.agents.proposing.is_some()) {
            (true, _) => Err("another script runs; try again when it ends".to_string()),
            (_, true) => Err("another proposal waits for the user's review; try again when it is settled".to_string()),
            _ => Ok(()),
        }
    }

    fn agent_params(&self, plugin: &Plugin, given: &Map<String, Value>, out: Out) -> Result<Map<String, Value>, String> {
        let project = self.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
        kelvin_plugins::files_of_project(plugin, given, &project).map_err(|failure| codemode::failed(&failure, &[], out))
    }

    fn agent_selection(&self, given: &[String]) -> Vec<String> {
        if given.is_empty() { self.selected_references() } else { given.to_vec() }
    }

    fn agent_execute(&mut self, session: u64, args: ExecuteArgs, mut out: Out, reply: &Answer) -> Result<(), String> {
        self.agent_busy()?;
        if args.keep_build {
            out.syntax = kelvin_ax::ax::Syntax::Do;
        }
        let author = self.author_of(session);
        let mut script = Script::agent(args.code, Caller::Attached(self.level_of(session)));
        script.shell_docs = Some(kelvin_ax::codemode::external_docs);
        if let Some(value) = args.snapshot { script.params = serde_json::json!({"snapshot":value}); }
        script.author = Author::Agent { name: author.clone() };
        script.callable = self.native.callable();
        script.selection = self.selected_references();
        script.limits = Limits::agent();
        script.app = Some(self.app_facts());
        script.stop = reply.ending.stopper();
        self.settle_tools();
        let engine = self.engine.as_mut().ok_or("the app has no project open")?;
        let run = kelvin_plugins::Session::start(engine, script, if args.preview { Mode::Preview } else { Mode::Park }).map_err(|failure| codemode::failed(&failure, &[], out))?;
        self.run_session(run, Origin::Agent { session, reply: reply.clone(), out, preview: args.preview, reach: false }, "Agent script".to_string(), author);
        Ok(())
    }

    pub(in crate::shell) fn python_plugin(&self, args: &Value) -> bool {
        let registry = Registry::new(self.native.project.as_deref());
        codemode::parse::<PluginArgs>("plugin", args.clone())
            .and_then(|(args, out)| codemode::runnable(&registry, &args, out))
            .is_ok_and(|plugin| plugin.manifest.runtime == kelvin_plugins::Runtime::Python)
    }

    fn agent_plugin(&mut self, session: u64, args: PluginArgs, out: Out, reply: &Answer) -> Result<(), String> {
        self.native.watch.iter().for_each(super::watch::Watch::wake);
        let project = self.native.project.clone();
        let registry = Registry::new(project.as_deref());
        match args.action {
            Action::List | Action::Reload => {
                let listed = codemode::listing(&registry, out);
                self.native.adopt(super::watch::Found::of(&registry, Vec::new(), Vec::new()));
                let _ = reply.send(Ok(text(listed)));
            }
            Action::Scaffold => {
                self.level_of(session).require(Level::Project, "plugin scaffold").map_err(|failure| codemode::failed(&failure, &[], out))?;
                let made = codemode::scaffold(project.as_deref(), &args, out)?;
                let registry = Registry::new(project.as_deref());
                self.native.adopt(super::watch::Found::of(&registry, args.id.iter().cloned().collect(), Vec::new()));
                let _ = reply.send(Ok(text(made)));
            }
            Action::Run => {
                self.agent_busy()?;
                let plugin = codemode::runnable(&registry, &args, out)?;
                let params = self.agent_params(&plugin, &args.params, out)?;
                let level = self.level_of(session);
                let author = self.author_of(session);
                let selection = self.agent_selection(&args.selection);
                let callable = self.native.callable();
                self.settle_tools();
                let external = self.opens_programs() && kelvin_plugins::asks_to_open(&args.params);
                let engine = self.engine.as_mut().ok_or("the app has no project open")?;
                let invocation = Invocation { params: &params, selection: &selection, callable, mode: args.mode(Mode::Park), limits: None, external };
                let run = Runner::stopped_by(Caller::Attached(level), reply.ending.stopper()).start(engine, &plugin, invocation).map_err(|failure| codemode::failed(&failure, &[], out))?;
                let reach = plugin.manifest.runtime == kelvin_plugins::Runtime::Python || plugin.manifest.permissions.iter().any(|permission| matches!(permission, kelvin_plugins::Permission::FilesWrite | kelvin_plugins::Permission::Network | kelvin_plugins::Permission::ProgramsOpen));
                self.run_session(run, Origin::Agent { session, reply: reply.clone(), out, preview: args.preview, reach }, plugin.manifest.name, author);
            }
            Action::Test => {
                if self.native.tests.len() >= TESTS_AT_ONCE {
                    return Err(format!("{TESTS_AT_ONCE} tests run; try again when one ends"));
                }
                let found = codemode::runnable(&registry, &args, out)?;
                let (board, unsaved) = match &args.board {
                    Some(board) => (board.clone(), false),
                    None => codemode::open_design(self.engine.as_ref(), out)?,
                };
                let selection = self.agent_selection(&args.selection);
                let params = self.agent_params(&found, &args.params, out)?;
                let args = PluginArgs { selection, params, ..args };
                let level = self.level_of(session);
                let (send, done) = channel();
                let wake = self.waker.clone().or_else(|| self.agents.wake_window.clone());
                let runner = Runner::stopped_by(Caller::Attached(level), reply.ending.stopper());
                std::thread::Builder::new()
                    .name("kelvin-plugin-test".into())
                    .spawn(move || {
                        let tested = codemode::test(&runner, &found, &board, unsaved, &args, out)
                            .map(|reply| json!({ "text": reply.text, "png_base64": reply.images.iter().map(|png| base64(png)).collect::<Vec<_>>() }));
                        let _ = send.send(tested);
                        if let Some(wake) = wake {
                            wake();
                        }
                    })
                    .map_err(|error| error.to_string())?;
                self.native.tests.push(Testing { session, done, reply: reply.clone(), answered: false });
            }
        }
        Ok(())
    }

    fn runs_script_of(&self, session: u64) -> bool {
        self.native.run.as_ref().is_some_and(|run| matches!(run.origin, Origin::Agent { session: by, .. } if by == session))
    }

    pub(in crate::shell) fn runs_plugin_for(&self, session: u64) -> bool {
        self.runs_script_of(session) || self.native.tests.iter().any(|test| test.session == session)
    }

    pub(in crate::shell) fn answer_ended_tests(&mut self) -> bool {
        let ended = self.native.tests.iter_mut().filter(|test| !test.answered && test.reply.refused());
        ended.map(|test| test.answered = true).count() != 0
    }

    pub(in crate::shell) fn take_plugin_tests(&mut self) -> bool {
        let before = self.native.tests.len();
        self.native.tests.retain_mut(|test| match test.done.try_recv() {
            Ok(result) => {
                test.answer(result);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                test.answer(Err("the test stopped without a result".to_string()));
                false
            }
        });
        before != self.native.tests.len()
    }
}
