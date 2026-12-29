// Port of KiCad 10.0.8 pcbnew/python/scripting/pcb_scripting_tool.cpp (SCRIPTING_TOOL::reloadPlugins, the External Plugins menu) and pcbnew/action_plugin.cpp (ACTION_PLUGINS::register_action, GetActionByMenu).

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use kelvin_api::plugin::{ActionHandle, Killer, MAX_OUTPUT_LEN, PluginActionScope, PluginManager, PluginRuntimeType, Spawned, drain, plugin_directories as api_plugin_directories, python_environments_path};
use kelvin_engine::project::env_vars::stock_data_dir;
use kelvin_engine::project::platform::user_document_path;
use serde_json::Value;

use super::State;
use crate::shell::feedback::Kind;

const REFRESH_TITLE: &str = "Plugins";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub index: usize,
    pub name: String,
    pub category: String,
    pub class_name: String,
    pub description: String,
    pub path: String,
    pub show_toolbar_button: bool,
}

struct Running {
    name: String,
    receiver: Receiver<Result<(), String>>,
    lingering_receiver: Option<Receiver<Killer>>,
    killer: Option<Killer>,
    stopped: bool,
    live_from_undo_depth: Option<usize>,
}

struct ApiRun {
    name: String,
    handle: ActionHandle,
    reports: Receiver<String>,
    reported: bool,
    stopped: bool,
}

#[derive(Default)]
pub struct Plugins {
    pub entries: Vec<Entry>,
    pub trace: String,
    running: Option<Running>,
    api: Option<Box<PluginManager>>,
    api_actions: BTreeMap<usize, String>,
    icons: Option<Box<HashMap<String, rune::Pixels>>>,
    api_run: Option<Box<ApiRun>>,
    pub(crate) lingering: Vec<Killer>,
    #[cfg(test)]
    pub(crate) third_party: Option<PathBuf>,
}

pub fn parse_entries(text: &str) -> Vec<Entry> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text.trim().lines().last().unwrap_or_default()) else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            Some(Entry {
                index: item["index"].as_u64()? as usize,
                name: item["name"].as_str()?.to_owned(),
                category: item["category"].as_str().unwrap_or_default().to_owned(),
                class_name: item["class_name"].as_str().unwrap_or_default().to_owned(),
                description: item["description"].as_str().unwrap_or_default().to_owned(),
                path: item["path"].as_str().unwrap_or_default().to_owned(),
                show_toolbar_button: item["show_toolbar_button"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

pub fn parse_icons(text: &str) -> Vec<(String, PathBuf)> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text.trim().lines().last().unwrap_or_default()) else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let path = item["path"].as_str()?;
            let icon = item["icon"].as_str().filter(|icon| !icon.is_empty())?;
            let file = Path::new(icon);
            let file = if file.is_absolute() { file.to_path_buf() } else { Path::new(path).parent().unwrap_or(Path::new("")).join(file) };
            Some((path.to_owned(), file))
        })
        .collect()
}

pub fn decode_icon(file: &Path) -> Option<rune::Pixels> {
    let image = image::open(file).ok()?.to_rgba8();
    let pixels = rune::Pixels::new();
    pixels.set(image.width(), image.height(), image.into_raw());
    Some(pixels)
}

const AUTOROUTE_LOCK: &str = "An autoroute is running: the board is locked until it ends. Esc stops it.";

impl Plugins {
    pub fn set_icons(&mut self, files: Vec<(String, PathBuf)>) {
        self.icons = Some(Box::new(files.into_iter().filter_map(|(path, file)| Some((path, decode_icon(&file)?))).collect()));
    }

    pub fn icon(&self, path: &str) -> Option<&rune::Pixels> {
        self.icons.as_ref()?.get(path)
    }

    pub fn icons(&self) -> HashMap<String, rune::Pixels> {
        self.icons.as_deref().cloned().unwrap_or_default()
    }

    pub fn has_python_environment(&self, path: &str) -> bool {
        self.api.as_ref().and_then(|manager| manager.get_action(path)).is_some_and(|(plugin, _)| plugin.runtime == PluginRuntimeType::Python)
    }

    pub fn interpreter_changed(&mut self, interpreter: &Path) -> bool {
        let Some(manager) = self.api.as_mut() else { return false };
        let queued = manager.handle_python_interpreter_changed(interpreter);
        if queued {
            drop(manager.start_jobs());
        }
        queued
    }

    pub fn recreate_environment(&mut self, path: &str) -> bool {
        let Some(manager) = self.api.as_mut() else { return false };
        let Some(identifier) = manager.get_action(path).filter(|(plugin, _)| plugin.runtime == PluginRuntimeType::Python).map(|(plugin, _)| plugin.identifier.clone()) else { return false };
        let queued = manager.recreate_plugin_environment(&identifier);
        if queued {
            drop(manager.start_jobs());
        }
        queued
    }
}

pub fn parse_trace(text: &str) -> String {
    text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).find_map(|value| value.get("trace")?.as_str().map(str::to_owned)).unwrap_or_default()
}

pub fn ordered(entries: &[Entry], saved: &Value) -> Vec<(Entry, bool)> {
    let mut rows: Vec<(Entry, bool)> = Vec::new();
    for pair in saved.as_array().into_iter().flatten().filter_map(Value::as_object).flat_map(|object| object.iter()) {
        let (Some(visible), Some(entry)) = (pair.1.as_bool(), entries.iter().find(|entry| entry.path == *pair.0)) else { continue };
        if !rows.iter().any(|(listed, _)| listed.path == entry.path) {
            rows.push((entry.clone(), visible));
        }
    }
    for entry in entries {
        if !rows.iter().any(|(listed, _)| listed.path == entry.path) {
            rows.push((entry.clone(), entry.show_toolbar_button));
        }
    }
    rows
}

pub(super) fn package_folder() -> Option<PathBuf> {
    kelvin_plugins::python_package_folder()
}

pub(super) fn python_program() -> PathBuf {
    kelvin_plugins::python_program()
}

fn plugin_directories() -> [String; 3] {
    let text = |path: Option<PathBuf>| path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let documents = user_document_path();
    [
        text(stock_data_dir().map(|stock| stock.join("scripting")).filter(|path| path.is_dir())),
        text(documents.as_ref().map(|documents| documents.join("scripting"))),
        text(documents.map(|documents| documents.join("3rdparty").join("plugins"))),
    ]
}

impl State {
    fn runner(&self, arguments: &[&str]) -> Result<Command, String> {
        let package = package_folder().ok_or("Python plugins need the pcbnew package of Kelvin, and this installation does not have it.")?;
        let [bundle, user, third_party] = plugin_directories();
        #[cfg(test)]
        let third_party = self.plugins.third_party.as_ref().map_or(third_party, |folder| folder.to_string_lossy().into_owned());
        let mut command = Command::new(self.python_interpreter());
        command
            .args(["-m", "pcbnew._runner"])
            .args(["--bundle", &bundle, "--user", &user, "--thirdparty", &third_party])
            .args(arguments)
            .env("PYTHONPATH", &package)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        kelvin_engine::offline::tell_child(&mut command);
        if let Some(program) = kelvin_plugins::kelvin_program() {
            command.env("KELVIN_BINARY", program);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        Ok(command)
    }
}

fn last_lines(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(4)..].join(" | ")
}

enum StderrEvent {
    Returned,
    Done(String),
}

fn run_swig(mut spawned: Spawned, sender: Sender<Result<(), String>>, lingering: Sender<Killer>, waker: Option<rune::Waker>) {
    if let Some(stdout) = spawned.take_stdout() {
        std::thread::spawn(move || {
            drain(stdout, MAX_OUTPUT_LEN);
        });
    }
    let stderr = spawned.take_stderr();
    let (events, event_receiver) = channel();
    std::thread::spawn(move || {
        let mut kept: Vec<u8> = Vec::new();
        let mut discarded: u64 = 0;
        let mut returned = false;
        if let Some(stderr) = stderr {
            let mut reader = BufReader::new(stderr);
            let mut chunk: Vec<u8> = Vec::new();
            loop {
                chunk.clear();
                match reader.by_ref().take(64 * 1024).read_until(b'\n', &mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if !returned && String::from_utf8_lossy(&chunk).trim() == "KELVIN-PLUGIN-RETURNED" {
                            returned = true;
                            for warning in String::from_utf8_lossy(&kept).lines().filter(|line| line.starts_with("pcbnew: ")) {
                                eprintln!("{warning}");
                            }
                            let _ = events.send(StderrEvent::Returned);
                            kept.clear();
                            discarded = 0;
                            continue;
                        }
                        let room = (MAX_OUTPUT_LEN as usize).saturating_sub(kept.len());
                        let taken = room.min(chunk.len());
                        kept.extend_from_slice(&chunk[..taken]);
                        discarded += (chunk.len() - taken) as u64;
                    }
                }
            }
        }
        let mut text = String::from_utf8_lossy(&kept).into_owned();
        if discarded > 0 {
            text.push_str(&format!("\n... {discarded} bytes not shown"));
        }
        let _ = events.send(StderrEvent::Done(text));
    });
    let mut returned = false;
    loop {
        match event_receiver.recv() {
            Ok(StderrEvent::Returned) => {
                returned = true;
                let _ = lingering.send(spawned.killer());
                let _ = sender.send(Ok(()));
                if let Some(waker) = &waker {
                    waker();
                }
            }
            Ok(StderrEvent::Done(text)) => {
                if !returned {
                    let code = spawned.wait_code();
                    let outcome = if code == 0 { Ok(()) } else { Err(last_lines(text.as_bytes())) };
                    let _ = sender.send(outcome);
                    if let Some(waker) = &waker {
                        waker();
                    }
                } else if !text.trim().is_empty() {
                    eprintln!("plugin process output after it returned:\n{text}");
                }
                break;
            }
            Err(_) => break,
        }
    }
    if returned {
        spawned.wait_code();
    }
}

impl Drop for Plugins {
    fn drop(&mut self) {
        if let Some(run) = &self.api_run {
            run.handle.kill();
        }
        if let Some(run) = &self.running {
            if let Some(killer) = &run.killer {
                killer.kill();
            }
        }
        for killer in &self.lingering {
            killer.kill();
        }
    }
}

impl State {
    pub fn refresh_plugins(&mut self) {
        let outcome = self.runner(&["list"]).and_then(|mut command| command.output().map_err(|error| format!("Python did not start: {error}")));
        let swig = match outcome {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout);
                self.plugins.trace = parse_trace(&text);
                Ok((parse_entries(&text), parse_icons(&text)))
            }
            Ok(output) => Err(last_lines(&output.stderr)),
            Err(message) => Err(message),
        };
        let schema = stock_data_dir().map(|stock| stock.join("schemas").join("api.v1.schema.json")).filter(|schema| schema.is_file());
        let directories = api_plugin_directories(stock_data_dir().map(|stock| stock.join("plugins")).filter(|path| path.is_dir()));
        self.install_plugin_lists(swig, schema.as_deref(), &directories);
    }

    fn install_plugin_lists(&mut self, swig: Result<(Vec<Entry>, Vec<(String, PathBuf)>), String>, schema: Option<&Path>, directories: &[PathBuf]) {
        let mut messages = Vec::new();
        let api = schema.map(|schema| self.load_api_plugins(schema, directories, &mut messages)).unwrap_or_default();
        let mut icon_files: Vec<(String, PathBuf)> = Vec::new();
        let mut entries = match swig {
            Ok((entries, icons)) => {
                icon_files = icons;
                entries
            }
            Err(message) if api.is_empty() => {
                self.say(Kind::Refusal { near: None }, REFRESH_TITLE, message);
                return;
            }
            Err(message) => {
                messages.push(message);
                Vec::new()
            }
        };
        self.plugins.api_actions.clear();
        for (identifier, mut entry, icon) in api {
            icon_files.extend(icon.map(|file| (entry.path.clone(), file)));
            entry.index = entries.len();
            self.plugins.api_actions.insert(entry.index, identifier);
            entries.push(entry);
        }
        self.plugins.icons = Some(Box::new(icon_files.into_iter().filter_map(|(path, file)| Some((path, decode_icon(&file)?))).collect()));
        self.plugins.entries = entries;
        let count = self.plugins.entries.len();
        messages.insert(0, format!("{count} action plugin{} found.", if count == 1 { "" } else { "s" }));
        self.say(Kind::Info, REFRESH_TITLE, messages.join(" "));
    }

    fn load_api_plugins(&mut self, schema: &Path, directories: &[PathBuf], messages: &mut Vec<String>) -> Vec<(String, Entry, Option<PathBuf>)> {
        let interpreter = self.python_interpreter();
        let Some(environments) = python_environments_path() else { return Vec::new() };
        let mut manager = match PluginManager::new(schema, &interpreter, &environments) {
            Ok(manager) => manager,
            Err(error) => {
                messages.push(format!("The schema of the plugin files did not load: {error:?}."));
                return Vec::new();
            }
        };
        messages.extend(manager.reload_plugins(directories));
        drop(manager.start_jobs());
        let entries = manager
            .get_actions_for_scope(PluginActionScope::Pcb)
            .into_iter()
            .map(|action| {
                let plugin_name = manager.get_action(&action.identifier).map(|(plugin, _)| plugin.name.clone()).unwrap_or_default();
                let entry = Entry {
                    index: 0,
                    name: action.name.clone(),
                    category: String::new(),
                    class_name: plugin_name,
                    description: action.description.clone(),
                    path: action.identifier.clone(),
                    show_toolbar_button: action.show_button,
                };
                let icon = action.icon_dark.first().or(action.icon_light.first()).cloned();
                (action.identifier.clone(), entry, icon)
            })
            .collect();
        self.plugins.api = Some(Box::new(manager));
        entries
    }

    fn run_api_plugin(&mut self, index: usize, identifier: &str) {
        let name = self.plugins.entries.iter().find(|entry| entry.index == index).map(|entry| entry.name.clone()).unwrap_or_default();
        if self.plugins.api_run.is_some() || self.plugins.running.is_some() {
            self.say(Kind::Refusal { near: None }, name, "Another plugin is running. Run Stop Plugin from the command palette, then start this one.");
            return;
        }
        let (Some(socket), Some(token)) = (self.api_socket(), self.api_token()) else {
            self.say(Kind::Refusal { near: None }, name, "The API server is off: turn it on in the preferences of the plugins.");
            return;
        };
        let (sender, reports) = channel();
        let report = Arc::new(move |message: String| drop(sender.send(message)));
        let Some(manager) = self.plugins.api.as_ref() else { return };
        match manager.invoke_action(identifier, &socket, &token, report) {
            Some(handle) => {
                self.say(Kind::Progress, name.clone(), "Running… Stop Plugin in the command palette ends it.");
                self.plugins.api_run = Some(Box::new(ApiRun { name, handle, reports, reported: false, stopped: false }));
            }
            None => self.say(Kind::Refusal { near: None }, name, "The plugin cannot start: its environment is not ready or its entry point is missing."),
        }
    }

    pub(crate) fn plugin_runs(&self) -> bool {
        self.plugins.running.is_some() || self.plugins.api_run.is_some() || self.native.running()
    }

    pub(crate) fn can_stop_plugin(&self) -> bool {
        self.plugins.running.is_some() || self.plugins.api_run.is_some() || self.plugins.lingering.iter().any(|killer| !killer.exited())
    }

    pub(crate) fn kill_plugin_processes(&mut self) {
        if let Some(run) = &self.plugins.api_run {
            run.handle.kill();
        }
        if let Some(run) = &self.plugins.running {
            if let Some(killer) = &run.killer {
                killer.kill();
            }
        }
        for killer in self.plugins.lingering.drain(..) {
            killer.kill();
        }
    }

    pub(crate) fn shutdown_plugin_processes(&mut self) {
        self.kill_plugin_processes();
        if let Some(manager) = &self.plugins.api {
            manager.shutdown_jobs();
        }
    }

    pub fn stop_plugin(&mut self) -> bool {
        if let Some(run) = &mut self.plugins.api_run {
            run.stopped = true;
            run.handle.kill();
            return true;
        }
        if let Some(run) = &mut self.plugins.running {
            run.stopped = true;
            if let Some(killer) = &run.killer {
                killer.kill();
            }
            return true;
        }
        if !self.plugins.lingering.is_empty() {
            let mut live = false;
            for killer in self.plugins.lingering.drain(..) {
                live |= !killer.exited();
                killer.kill();
            }
            if live {
                self.say(Kind::Info, REFRESH_TITLE, "Stopped.");
                return true;
            }
        }
        false
    }

    pub(crate) fn plugin_locks_board(&self) -> bool {
        self.plugins.running.as_ref().is_some_and(|run| run.live_from_undo_depth.is_some())
    }

    pub(crate) fn autoroute_locks_board(&self) -> bool {
        super::tools::autoroute_running(self) || super::tools::autoroute_review_open(self)
    }

    pub(crate) fn board_lock(&self) -> Option<&'static str> {
        if self.plugin_locks_board() {
            return Some("A plugin is running: the board is locked until it ends.");
        }
        self.autoroute_locks_board().then_some(AUTOROUTE_LOCK)
    }

    pub(crate) fn refused_while_autorouting(&mut self) -> bool {
        let refused = self.autoroute_locks_board();
        if refused {
            self.say(Kind::Refusal { near: None }, "Autoroute", AUTOROUTE_LOCK);
        }
        refused
    }

    pub fn python_interpreter(&self) -> PathBuf {
        let configured = &self.ui.common.api_interpreter_path;
        if configured.is_empty() { python_program() } else { PathBuf::from(configured) }
    }

    pub fn run_plugin(&mut self, index: usize) {
        if self.tour_closed() {
            return;
        }
        let Some(entry) = self.plugins.entries.iter().find(|entry| entry.index == index).cloned() else { return };
        if let Some(identifier) = self.plugins.api_actions.get(&index).cloned() {
            self.run_api_plugin(index, &identifier);
            return;
        }
        if self.plugins.running.is_some() {
            self.say(Kind::Refusal { near: None }, entry.name, "Another plugin is running. Run Stop Plugin from the command palette, then start this one.");
            return;
        }
        let Some(engine) = self.engine.as_ref() else { return };
        let Some((path, _)) = engine.design().board.as_ref() else { return };
        let board = path.clone();
        let undo_depth = engine.undo_depth();
        self.start_api_for_plugin();
        let live = self.api_socket().zip(self.api_token());
        if live.is_none() {
            let Some(engine) = self.engine.as_ref() else { return };
            if super::plot::unsaved(engine) {
                self.say(Kind::Refusal { near: None }, entry.name, "Unsaved changes are not in the file the plugin reads. Save the board, then run the plugin again.");
                return;
            }
            let backup = PathBuf::from(format!("{}.before-plugin", board.to_string_lossy()));
            if let Err(error) = std::fs::copy(&board, &backup) {
                self.say(Kind::Refusal { near: None }, entry.name, format!("The backup of the board did not write: {error}"));
                return;
            }
        }
        let (index_text, board_text) = (index.to_string(), board.to_string_lossy().into_owned());
        let arguments: &[&str] = if live.is_some() { &["run", &index_text] } else { &["run", &index_text, &board_text] };
        let mut command = match self.runner(arguments) {
            Ok(command) => command,
            Err(message) => {
                self.say(Kind::Refusal { near: None }, entry.name, message);
                return;
            }
        };
        if let Some((socket, token)) = &live {
            command.env("KICAD_API_SOCKET", socket).env("KICAD_API_TOKEN", token);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let spawned = match command.spawn() {
            Ok(child) => Spawned::from_child(child),
            Err(error) => {
                self.say(Kind::Refusal { near: None }, entry.name, format!("Python did not start: {error}"));
                return;
            }
        };
        let killer = spawned.killer();
        let (sender, receiver) = channel();
        let (lingering_sender, lingering_receiver) = channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || run_swig(spawned, sender, lingering_sender, waker));
        self.say(Kind::Progress, entry.name.clone(), "Running… Stop Plugin in the command palette ends it.");
        self.plugins.running = Some(Running { name: entry.name, receiver, lingering_receiver: Some(lingering_receiver), killer: Some(killer), stopped: false, live_from_undo_depth: live.map(|_| undo_depth) });
    }

    pub fn take_plugin_run(&mut self) -> bool {
        if let Some(run) = self.plugins.api_run.as_mut() {
            let messages: Vec<String> = run.reports.try_iter().collect();
            let finished = run.handle.thread.is_finished();
            let name = run.name.clone();
            let stopped = run.stopped;
            run.reported |= !messages.is_empty();
            let silent = !run.reported;
            for message in &messages {
                self.say(Kind::Info, name.clone(), message);
            }
            if finished {
                self.plugins.api_run = None;
                if silent {
                    self.say(Kind::Info, name, if stopped { "Stopped." } else { "Finished." });
                }
            }
            return finished || !messages.is_empty();
        }
        let Some(running) = self.plugins.running.as_ref() else { return false };
        if let Some(receiver) = running.lingering_receiver.as_ref() {
            while let Ok(killer) = receiver.try_recv() {
                self.plugins.lingering.push(killer);
            }
        }
        let Ok(outcome) = running.receiver.try_recv() else { return false };
        let Running { name, live_from_undo_depth, stopped, .. } = self.plugins.running.take().expect("a plugin runs");
        if let Some(depth) = live_from_undo_depth {
            if let Some(engine) = self.engine.as_mut() {
                engine.merge_undo_since(depth, "Apply Action Script");
            }
            self.sync_api_server();
            let text = if stopped { "Stopped.".to_owned() } else { outcome.map_or_else(|message| message, |()| "Finished.".to_owned()) };
            self.say(Kind::Info, name, text);
            return true;
        }
        if stopped {
            self.say(Kind::Info, name, "Stopped.");
            return true;
        }
        match outcome {
            Ok(()) => {
                self.say(Kind::Info, name, "Finished. The board is loaded again; the file before the run is kept as .before-plugin.");
                self.reopen();
            }
            Err(message) => self.say(Kind::Refusal { near: None }, name, message),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_api_plugin_is_listed_after_the_swig_plugins_and_runs_with_the_socket_and_the_token_of_the_session() {
        let schema = stock_data_dir().map(|stock| stock.join("schemas").join("api.v1.schema.json")).filter(|schema| schema.is_file()).expect("the stock data holds the API schema");
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("api-plugin");
        s.waker = Some(std::sync::Arc::new(|| {}));
        s.ui.common.api_enable_server = true;
        s.sync_api_server();
        assert!(s.api_socket().is_some(), "the API server of the app starts");
        let root = directory.join("plugins");
        let folder = root.join("a");
        std::fs::create_dir_all(&folder).unwrap();
        let (script_name, script) = if cfg!(windows) {
            ("run.cmd", "@echo off
echo %KICAD_API_SOCKET% %KICAD_API_TOKEN% > out.txt
echo oops 1>&2
exit /b 3
")
        } else {
            ("run.sh", "#!/bin/sh
echo \"$KICAD_API_SOCKET $KICAD_API_TOKEN\" > out.txt
echo oops >&2
exit 3
")
        };
        std::fs::write(folder.join("plugin.json"), format!(r#"{{ "identifier": "org.example.exec", "name": "Test", "description": "A test plugin", "runtime": {{ "type": "exec" }}, "actions": [{{ "identifier": "run", "name": "Run", "description": "Runs", "entrypoint": "{script_name}", "scopes": ["pcb"], "show-button": true }}] }}"#)).unwrap();
        std::fs::write(folder.join(script_name), script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(folder.join(script_name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let swig = vec![Entry { index: 0, name: "Round Tracks".to_owned(), category: String::new(), class_name: String::new(), description: String::new(), path: String::new(), show_toolbar_button: false }];
        s.install_plugin_lists(Ok((swig, Vec::new())), Some(&schema), &[root]);
        assert_eq!(s.plugins.entries.len(), 2);
        let entry = s.plugins.entries[1].clone();
        assert_eq!((entry.index, entry.name.as_str(), entry.description.as_str(), entry.show_toolbar_button), (1, "Run", "Runs", true));
        s.run_plugin(1);
        assert!(s.plugins.api_run.is_some(), "the plugin process runs");
        while s.plugins.api_run.is_some() {
            s.take_plugin_run();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let written = std::fs::read_to_string(folder.join("out.txt")).expect("the script wrote its output");
        let token = s.api_token().expect("the session has a token");
        assert_eq!(written.trim(), format!("{} {token}", s.api_socket().unwrap()));
        assert!(s.ui.toasts.iter().any(|toast| toast.title == "Run" && toast.detail.contains("oops")), "the report of the plugin is shown");
        let _ = std::fs::remove_dir_all(&directory);
    }

    const SELECTION_PROBE: &str = r#"import json
import os

import pcbnew

class SelectionProbe(pcbnew.ActionPlugin):
    def defaults(self):
        self.name = "Selection probe"
        self.category = "Test"
        self.description = "Reports what the open board shows and moves the selection"

    def Run(self):
        board = pcbnew.GetBoard()
        footprints = {f.GetReference(): f for f in board.GetFootprints()}
        selected = sorted(ref for ref, f in footprints.items() if f.IsSelected())
        current = sorted(item.GetReference() for item in pcbnew.GetCurrentSelection())
        seen = {ref: [f.GetPosition().x, f.GetPosition().y] for ref, f in footprints.items()}
        with open(os.path.join(os.path.dirname(__file__), "report.json"), "w") as handle:
            json.dump({"selected": selected, "current": current, "seen": seen}, handle)
        for number, ref in enumerate(selected):
            f = footprints[ref]
            f.SetPosition(pcbnew.VECTOR2I(f.GetPosition().x + 2000000, f.GetPosition().y))
            if number == 0:
                pcbnew.Refresh()
        chosen = next(ref for ref in sorted(footprints) if ref not in selected)
        footprints[selected[1]].ClearSelected()
        footprints[chosen].SetSelected()
        with open(os.path.join(os.path.dirname(__file__), "chosen.json"), "w") as handle:
            json.dump(chosen, handle)

SelectionProbe().register()
"#;

    #[test]
    #[ignore = "needs a plugin Python (KELVIN_PLUGIN_VENV) and the pcbnew package beside the program"]
    fn a_python_plugin_works_on_the_open_board_sees_the_selection_and_the_unsaved_change_and_one_undo_takes_its_edits_back() {
        let venv = PathBuf::from(std::env::var_os("KELVIN_PLUGIN_VENV").expect("KELVIN_PLUGIN_VENV names the plugin Python environment"));
        let python = venv.join(if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" });
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("plugin-live");
        assert!(python.is_file() && package_folder().is_some(), "the plugin Python {} and the pcbnew package are there", python.display());
        s.waker = Some(std::sync::Arc::new(|| {}));
        s.start_api_for_plugin();
        assert!(s.api_socket().is_some(), "the API server of the app starts");
        s.ui.common.api_interpreter_path = python.to_string_lossy().into_owned();
        let folder = directory.join("plugins-live");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("selection_probe.py"), SELECTION_PROBE).unwrap();
        s.plugins.third_party = Some(folder.clone());
        let listed = s.runner(&["list"]).unwrap().output().expect("the plugin Python starts");
        let index = parse_entries(&String::from_utf8_lossy(&listed.stdout)).into_iter().find(|entry| entry.name == "Selection probe").unwrap_or_else(|| panic!("the probe is not listed: {}", String::from_utf8_lossy(&listed.stderr))).index;
        s.plugins.entries = vec![Entry { index, name: "Selection probe".to_owned(), category: String::new(), class_name: String::new(), description: String::new(), path: String::new(), show_toolbar_button: false }];
        let footprints: Vec<_> = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints.iter().take(3).map(|footprint| (footprint.uuid, footprint.reference().to_owned())).collect();
        let position = |s: &State, id| s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| (footprint.pos.x, footprint.pos.y)).unwrap();
        let [(first, first_reference), (second, second_reference), (unsaved, _)]: [_; 3] = footprints.try_into().expect("the board has three footprints");
        s.set_selection([first, second].into_iter().collect());
        s.run_command("item.move", serde_json::json!({ "ids": [unsaved.to_string()], "dx": 1_000_000, "dy": 0 }));
        let (before, depth) = ([position(&s, first), position(&s, second), position(&s, unsaved)], s.engine.as_ref().unwrap().undo_depth());
        s.run_plugin(index);
        assert!(s.plugins.running.is_some(), "the plugin process runs: {:?}", s.ui.toasts.iter().map(|toast| toast.detail.clone()).collect::<Vec<_>>());
        let started = std::time::Instant::now();
        while s.plugins.running.is_some() && started.elapsed() < std::time::Duration::from_secs(120) {
            s.take_api();
            s.take_plugin_run();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let toasts: Vec<_> = s.ui.toasts.iter().map(|toast| toast.detail.clone()).collect();
        let report: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("report.json")).unwrap_or_else(|_| panic!("the plugin wrote no report: {toasts:?}"))).unwrap();
        let mut expected = vec![first_reference.clone(), second_reference.clone()];
        expected.sort();
        assert_eq!(report["selected"], serde_json::json!(expected), "IsSelected shows the selection of the app");
        assert_eq!(report["current"], serde_json::json!(expected), "GetCurrentSelection shows it too");
        assert_eq!(report["seen"][s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints.iter().find(|footprint| footprint.uuid == unsaved).unwrap().reference()], serde_json::json!([before[2].0, before[2].1]), "the plugin sees the change that is not saved");
        assert!(toasts.iter().any(|detail| detail == "Finished."), "the run ends well: {toasts:?}");
        let chosen: String = serde_json::from_str(&std::fs::read_to_string(folder.join("chosen.json")).unwrap()).unwrap();
        let mut in_app: Vec<String> = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints.iter().filter(|footprint| s.selected.contains(&footprint.uuid)).map(|footprint| footprint.reference().to_owned()).collect();
        in_app.sort();
        let mut wanted = vec![expected[0].clone(), chosen];
        wanted.sort();
        assert_eq!(in_app, wanted, "the selection that the plugin leaves is the selection of the app");
        let engine = s.engine.as_ref().unwrap();
        assert_eq!(engine.undo_depth(), depth + 1, "the two commits of the plugin are one undo step");
        assert_eq!(position(&s, first), (before[0].0 + 2_000_000, before[0].1), "the first edit is in the open document");
        assert_eq!(position(&s, second), (before[1].0 + 2_000_000, before[1].1), "the second edit is in the open document");
        let undone = s.engine.as_mut().unwrap().undo().expect("the entry of the run");
        assert_eq!(undone.description, "Undo Apply Action Script");
        assert_eq!([position(&s, first), position(&s, second), position(&s, unsaved)], before, "one undo takes both edits back and keeps the earlier unsaved change");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_python_of_an_offline_run_is_told_that_the_network_is_off() {
        kelvin_engine::offline::forbid_network();
        let command = State::blank().runner(&["list"]).expect("the pcbnew package is there");
        assert!(command.get_envs().any(|(name, value)| name == "KELVIN_OFFLINE" && value == Some(std::ffi::OsStr::new("1"))));
    }

    #[test]
    fn no_tab_switch_while_a_plugin_runs() {
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("plugin-tab");
        crate::shell::workspace::park_and_add(&mut s);
        let (_sender, receiver) = channel();
        s.plugins.running = Some(Running { name: "Plugin".to_owned(), receiver, lingering_receiver: None, killer: None, stopped: false, live_from_undo_depth: None });
        assert!(!crate::shell::workspace::activate(&mut s, 0), "the plugin's requests stay with the tab that started it");
        s.plugins.running = None;
        assert!(crate::shell::workspace::activate(&mut s, 0), "the switch works when the plugin ends");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_board_takes_no_edit_and_no_undo_while_a_plugin_runs_on_the_open_document() {
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("plugin-lock");
        let (_sender, receiver) = channel();
        s.plugins.running = Some(Running { name: "Plugin".to_owned(), receiver, lingering_receiver: None, killer: None, stopped: false, live_from_undo_depth: Some(0) });
        let footprint = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].uuid;
        let depth = s.engine.as_ref().unwrap().undo_depth();
        let call = kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint.to_string()], "dx": 1_000_000, "dy": 0 }) };
        assert!(s.engine_apply(call.clone()).is_err(), "the edit is refused");
        assert!(s.history_apply(false).is_err(), "the undo is refused");
        assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth);
        s.set_view(crate::shell::View::Board);
        s.begin_title_text(crate::shell::inspector::document::TitleText::Title, &mut rune::Tx::default());
        s.title_draft.as_mut().unwrap().text = rune::TextEdit::new("Kept");
        s.set_selection([footprint].into_iter().collect());
        s.run(crate::shell::keymap::Action::Save);
        assert!(s.selected.is_empty() && s.title_draft.as_ref().is_some_and(|draft| draft.error.is_some() && draft.text.text == "Kept"), "a save brings the refused title back into view");
        s.plugins.running = None;
        assert!(s.commit_title_text() && s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.title_block.title == "Kept");
        assert!(s.engine_apply(call).is_ok(), "the edit works again when the plugin ends");
        let _ = std::fs::remove_dir_all(&directory);
    }

}
