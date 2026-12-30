// Port of KiCad 10.0.8 pcbnew/python/scripting/pcb_scripting_tool.cpp (SCRIPTING_TOOL::reloadPlugins, the External Plugins menu) and pcbnew/action_plugin.cpp (ACTION_PLUGINS::register_action, GetActionByMenu).

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use kelvin_api::plugin::{ActionHandle, Killer, MAX_OUTPUT_LEN, PluginActionScope, PluginManager, PluginRuntimeType, Spawned, drain, plugin_directories as api_plugin_directories, python_environments_path};
use kelvin_engine::core::Author;
use kelvin_engine::project::env_vars::{Environment, stock_data_dir};
use kelvin_engine::project::pcm::{held_plugin_folders, third_party_path};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::project::platform::user_document_path;
use serde_json::Value;

use super::State;
use crate::shell::feedback::Kind;

const REFRESH_TITLE: &str = "Plugins";

pub use kelvin_plugins::python_actions::Entry;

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
    refresh: Option<Receiver<Refresh>>,
    refresh_again: bool,
    restore_started: bool,
    restoring: Option<Receiver<Listing>>,
    api: Option<Box<PluginManager>>,
    api_actions: BTreeMap<usize, String>,
    icons: Option<Box<HashMap<String, rune::Pixels>>>,
    api_run: Option<Box<ApiRun>>,
    pub(crate) lingering: Vec<Killer>,
    pub(crate) window_edits: Option<(PathBuf, usize)>,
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

    fn command_path<'a>(&'a self, entry: &'a Entry) -> Option<&'a Path> {
        match self.api_actions.get(&entry.index) {
            Some(id) => self.api.as_ref()?.get_action(id).map(|(plugin, _)| plugin.base_path()),
            None => Some(Path::new(&entry.path)),
        }
    }

    pub(crate) fn commands_for<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(move |entry| self.command_path(entry).is_some_and(|path| path.starts_with(folder)))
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

fn held_folders() -> Vec<PathBuf> {
    let third_party = third_party_path(&Environment::from_process());
    let Some(root) = third_party else { return Vec::new() };
    match user_settings_dir() {
        Some(settings) => held_plugin_folders(&settings, &root),
        None => vec![root.join("plugins")],
    }
}

fn plugin_directories() -> [String; 3] {
    let text = |path: Option<PathBuf>| path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let documents = user_document_path();
    [
        text(stock_data_dir().map(|stock| stock.join("scripting")).filter(|path| path.is_dir())),
        text(documents.as_ref().map(|documents| documents.join("scripting"))),
        text(third_party_path(&Environment::from_process()).map(|third| third.join("plugins"))),
    ]
}

impl State {
    fn runner(&self, arguments: &[&str]) -> Result<Command, String> {
        Self::plugin_command(&self.python_interpreter(), arguments, self.plugin_folder_override().as_deref())
    }

    fn plugin_folder_override(&self) -> Option<PathBuf> {
        #[cfg(test)]
        { self.plugins.third_party.clone() }
        #[cfg(not(test))]
        { None }
    }

    fn plugin_command(interpreter: &Path, arguments: &[&str], third: Option<&Path>) -> Result<Command, String> {
        let package = package_folder().ok_or("Python plugins need the pcbnew package of Kelvin, and this installation does not have it.")?;
        let [bundle, user, third_party] = plugin_directories();
        let third_party = third.map_or(third_party, |folder| folder.to_string_lossy().into_owned());
        let mut command = Command::new(interpreter);
        command
            .args(["-m", "pcbnew._runner"])
            .args(["--bundle", &bundle, "--user", &user, "--thirdparty", &third_party])
            .args(arguments)
            .env("PYTHONPATH", &package)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        kelvin_engine::offline::tell_child(&mut command);
        let held = serde_json::to_string(&held_folders()).map_err(|error| format!("Could not read plugin trust. {error}"))?;
        command.env("KELVIN_HELD_PLUGINS", held);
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

enum Refresh {
    Listed(Listing),
    Ready,
}

#[derive(Default)]
struct Listing {
    entries: Vec<Entry>,
    trace: String,
    icons: HashMap<String, rune::Pixels>,
    api: Option<Box<PluginManager>>,
    messages: Vec<String>,
}

impl Listing {
    fn scan(mut command: Command) -> Result<Self, String> {
        let child = kelvin_api::plugin::spawn_initialized(&mut command).map_err(|error| format!("Python did not start. {error}"))?;
        let (status, text) = child.output_timeout(std::time::Duration::from_secs(60));
        if status.timed_out {
            return Err("Plugin discovery timed out. Check the interpreter in Preferences.".into());
        }
        if status.code != 0 {
            return Err(last_lines(status.error.as_bytes()));
        }
        if !text.trim_end().ends_with(']') {
            return Err("Python did not return a complete plugin list.".into());
        }
        let icons = parse_icons(&text).into_iter().filter_map(|(path, file)| Some((path, decode_icon(&file)?))).collect();
        Ok(Self { trace: parse_trace(&text), entries: parse_entries(&text), icons, ..Self::default() })
    }

    fn load_api(&mut self, schema: &Path, interpreter: &Path, directories: &[PathBuf], restore: bool) {
        let Some(environments) = python_environments_path() else { return };
        let mut manager = match PluginManager::new(schema, interpreter, &environments) {
            Ok(manager) => manager,
            Err(error) => {
                self.messages.push(format!("Could not load the plugin schema. {error:?}"));
                return;
            }
        };
        manager.set_held(held_folders());
        self.messages.extend(if restore { manager.restore_plugins(directories) } else { manager.reload_plugins(directories) });
        for action in manager.plugins().flat_map(|plugin| &plugin.actions) {
            if let Some(icon) = action.icon_dark.first().or(action.icon_light.first()).and_then(|file| decode_icon(file)) {
                self.icons.insert(action.identifier.clone(), icon);
            }
        }
        self.api = Some(Box::new(manager));
    }
}

impl State {
    fn restore_commands(&mut self) -> bool {
        if !self.plugins.restore_started && self.waker.is_some() && self.first_run.is_none()
            && !cfg!(test) && !rune::is_headless() && self.engine.as_ref().is_some_and(|engine| engine.design().board.is_some())
        {
            self.plugins.restore_started = true;
            let (tx, rx) = channel();
            self.plugins.restoring = Some(rx);
            let wake = self.waker.clone();
            let interpreter = self.python_interpreter();
            kelvin_engine::threads::run_on_thread_or_here("kelvin-plugin-commands", move || {
                let mut list = Listing::default();
                match kelvin_plugins::python_actions::restore() {
                    Ok((entries, directories)) => {
                        list.entries = entries;
                        if !directories.is_empty() && let Some(stock) = stock_data_dir() {
                            let schema = stock.join("schemas").join("api.v1.schema.json");
                            list.load_api(&schema, &interpreter, &directories, true);
                        }
                    }
                    Err(why) => list.messages.push(format!("Could not restore commands. Reload plugins to try again. {why}")),
                }
                if tx.send(list).is_ok() && let Some(wake) = wake { wake(); }
            });
        }
        let Some(receiver) = &self.plugins.restoring else { return false };
        match receiver.try_recv() {
            Err(TryRecvError::Empty) => false,
            result => {
                self.plugins.restoring = None;
                let Ok(list) = result else { return false };
                if list.entries.is_empty() && list.api.is_none() && list.messages.is_empty() { return false; }
                self.install_plugin_lists(list);
                true
            }
        }
    }

    pub fn refresh_plugins(&mut self) {
        self.plugins.restore_started = true;
        self.plugins.restoring = None;
        if self.plugins.refresh.is_some() {
            self.plugins.refresh_again = true;
            return;
        }
        let (tx, rx) = channel();
        self.plugins.refresh = Some(rx);
        let interpreter = self.python_interpreter();
        let third = self.plugin_folder_override();
        let remember = !rune::is_headless() && !cfg!(test);
        let wake = self.waker.clone();
        let scan = move || {
            let command = Self::plugin_command(&interpreter, &["list"], third.as_deref());
            let mut list = command.and_then(Listing::scan).unwrap_or_else(|message| Listing { messages: vec![message], ..Listing::default() });
            if let Some(stock) = stock_data_dir() {
                let schema = stock.join("schemas").join("api.v1.schema.json");
                if schema.is_file() {
                    let directories = api_plugin_directories(Some(stock.join("plugins")));
                    list.load_api(&schema, &interpreter, &directories, false);
                }
            }
            if remember {
                let roots: Vec<_> = list.api.iter().flat_map(|manager| manager.plugins()).map(|plugin| plugin.base_path()).collect();
                if let Err(why) = kelvin_plugins::python_actions::remember(&list.entries, &roots) {
                    list.messages.push(format!("Could not save the plugin commands for next time. {why}"));
                }
            }
            let jobs = list.api.as_ref().map(|manager| manager.pending_jobs());
            if tx.send(Refresh::Listed(list)).is_err() { return; }
            if let Some(wake) = &wake { wake(); }
            if let Some(jobs) = jobs { jobs(); }
            if tx.send(Refresh::Ready).is_ok() && let Some(wake) = wake { wake(); }
        };
        if rune::is_headless() || cfg!(test) {
            scan();
            self.take_plugin_refresh();
        } else {
            kelvin_engine::threads::run_on_thread_or_here("kelvin-plugin-list", scan);
        }
    }

    pub(super) fn take_plugin_refresh(&mut self) -> bool {
        let mut changed = self.restore_commands();
        while let Some(refresh) = &self.plugins.refresh {
            match refresh.try_recv() {
                Err(TryRecvError::Empty) => break,
                Ok(Refresh::Listed(list)) => {
                    self.install_plugin_lists(list);
                    changed = true;
                }
                ready => {
                    self.plugins.refresh = None;
                    if std::mem::take(&mut self.plugins.refresh_again) {
                        self.refresh_plugins();
                        return true;
                    }
                    if !matches!(ready, Ok(Refresh::Ready)) {
                        self.say(Kind::Refusal { near: None }, REFRESH_TITLE, "Plugin setup stopped. Reload plugins to retry.");
                    } else {
                        self.add_api_actions();
                        if self.pcm.as_ref().is_some_and(|p| p.installed.trust.is_some()) { self.prune_pcm_actions(); }
                        let count = self.plugins.entries.len();
                        let messages = self.plugins.api.as_ref().map(|api| api.take_messages()).unwrap_or_default();
                        if !messages.is_empty() {
                            self.plugins.trace.push_str(&messages.join("\n"));
                        }
                        let detail = if self.plugins.trace.is_empty() { "" } else { " See Preferences for details." };
                        self.say(Kind::Info, REFRESH_TITLE, format!("{count} action plugin{} found.{detail}", if count == 1 { "" } else { "s" }));
                    }
                    self.sync_plugin_list();
                    self.pcm_plugins_loaded();
                    return true;
                }
            }
        }
        changed
    }

    pub(crate) fn prune_pcm_actions(&mut self) {
        let Some(pcm) = self.pcm.as_ref() else { return };
        let root = pcm.setup.third_party.join("plugins");
        let keep = |path: &Path| {
            !path.starts_with(&root) || (pcm.installed.trust_error().is_none() && pcm.installed.plugins.iter()
                .any(|(id, p)| !pcm.installed.held(id) && path.starts_with(&p.folder)))
        };
        let removed: Vec<_> = self.plugins.entries.iter().filter(|e| self.plugins.command_path(e).is_none_or(|path| !keep(path))).map(|e| e.index).collect();
        if removed.is_empty() { return; }
        self.plugins.entries.retain(|e| !removed.contains(&e.index));
        self.plugins.api_actions.retain(|id, _| !removed.contains(id));
        self.sync_plugin_list();
    }

    fn install_plugin_lists(&mut self, list: Listing) {
        self.plugins.trace = list.trace;
        if !list.messages.is_empty() {
            self.plugins.trace.push_str(&list.messages.join("\n"));
        }
        self.palette.recent.retain(|t| !matches!(t, super::palette::Target::Plugin(_)));
        self.plugins.api_actions.clear();
        self.plugins.entries = list.entries;
        self.plugins.icons = Some(Box::new(list.icons));
        self.plugins.api = list.api;
        self.add_api_actions();
        if self.pcm.as_ref().is_some_and(|p| p.installed.trust.is_some()) { self.prune_pcm_actions(); }
        self.sync_plugin_list();
    }

    fn add_api_actions(&mut self) {
        let Some(api) = self.plugins.api.as_ref() else { return };
        let mut next = self.plugins.entries.iter().map(|entry| entry.index + 1).max().unwrap_or(0);
        for action in api.get_actions_for_scope(PluginActionScope::Pcb) {
            if self.plugins.api_actions.values().any(|id| *id == action.identifier) { continue; }
            let Some((plugin, _)) = api.get_action(&action.identifier) else { continue };
            self.plugins.api_actions.insert(next, action.identifier.clone());
            self.plugins.entries.push(Entry {
                index: next,
                name: action.name.clone(),
                category: String::new(),
                class_name: plugin.name.clone(),
                description: action.description.clone(),
                path: action.identifier.clone(),
                show_toolbar_button: action.show_button,
            });
            next += 1;
        }
    }

    fn run_api_plugin(&mut self, index: usize, identifier: &str) {
        let name = self.plugins.entries.iter().find(|entry| entry.index == index).map(|entry| entry.name.clone()).unwrap_or_default();
        if self.plugins.api_run.is_some() || self.plugins.running.is_some() {
            self.say(Kind::Refusal { near: None }, name, "Another plugin is running. Run Stop Plugin from the command palette, then start this one.");
            return;
        }
        let Some((plugin, _)) = self.plugins.api.as_ref().and_then(|manager| manager.get_action(identifier)) else { return };
        if held_folders().iter().any(|folder| plugin.base_path().starts_with(folder)) {
            self.say(Kind::Refusal { near: None }, name, "This plugin is disabled. Check it in Plugin and Content Manager.");
            return;
        }
        self.start_api_for_plugin();
        let (Some(socket), Some(token)) = (self.api_socket(), self.api_token()) else {
            self.say(Kind::Refusal { near: None }, name, "The plugin could not connect to the board. Check the API settings in Preferences.");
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

    fn fold_window_edits(&mut self) {
        let ended = self.plugins.lingering.iter().all(Killer::exited);
        let Some((file, from)) = &mut self.plugins.window_edits else { return };
        if let Some(engine) = self.engine.as_mut().filter(|engine| engine.design().board.as_ref().is_some_and(|(open, _)| open == file)) {
            let depth = engine.undo_depth();
            let own = engine.history_entries().take(depth).enumerate().filter(|(_, (_, author, _))| matches!(author, Author::Human)).last().map_or(0, |(at, _)| at + 1);
            *from = (*from).min(depth).max(own);
            if ended {
                engine.settle_nets_since(*from);
            }
            engine.merge_undo_since(*from, "Apply Action Script");
        }
        if ended {
            self.plugins.window_edits = None;
        }
    }

    pub(crate) fn live_undo_start(&self) -> Option<usize> {
        self.plugins.running.as_ref().and_then(|run| run.live_from_undo_depth)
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
        if self.refused_view_only(&entry.name) {
            return;
        }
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
        if !entry.path.is_empty() {
            command.env("KELVIN_ACTION_PLUGIN", serde_json::json!([entry.path, entry.class_name, entry.name]).to_string());
        }
        if let Some((socket, token)) = &live {
            command.env("KICAD_API_SOCKET", socket).env("KICAD_API_TOKEN", token);
        }
        if let Some(step) = self.ui.grids[super::BOARD].get(self.ui.grid[super::BOARD]).filter(|&&step| step > 0) {
            command.arg("--grid-nm").arg(step.to_string());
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
        self.fold_window_edits();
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
                engine.settle_nets_since(depth);
                engine.merge_undo_since(depth, "Apply Action Script");
                self.plugins.window_edits = engine.design().board.as_ref().map(|(file, _)| (file.clone(), depth));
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
        let mut list = Listing { entries: swig, ..Listing::default() };
        list.load_api(&schema, &s.python_interpreter(), &[root], false);
        s.install_plugin_lists(list);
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
