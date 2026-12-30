// Port of KiCad 10.0.8 common/api/api_plugin_manager.cpp (ReloadPlugins, GetAction, InvokeAction, GetActionsForScope; the job queue is in jobs.rs).

mod jobs;
mod manifest;
mod python;
pub mod setup;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use kelvin_engine::json_schema::JsonSchemaValidator;
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::project::pcm::{third_party_path, user_cache_path};
use kelvin_engine::project::platform::user_document_path;

use jobs::{State, lock, system_root};

pub use manifest::{ApiPlugin, PluginAction, PluginActionScope, PluginRuntimeType};
pub use python::{Killer, MAX_OUTPUT_LEN, Spawned, drain, spawn_initialized};

pub struct ActionHandle {
    pub thread: JoinHandle<()>,
    kill: Killer,
}

impl ActionHandle {
    pub fn kill(&self) {
        self.kill.kill();
    }

    pub fn join(self) -> std::thread::Result<()> {
        self.thread.join()
    }
}

pub struct PluginManager {
    validator: JsonSchemaValidator,
    plugins: BTreeMap<String, ApiPlugin>,
    cached: BTreeSet<String>,
    actions: BTreeMap<String, (String, usize)>,
    held: Vec<PathBuf>,
    state: State,
}

pub fn user_plugins_path() -> Option<PathBuf> {
    Some(user_document_path()?.join("plugins"))
}

pub fn setup_log_path(environments: &Path, identifier: &str) -> PathBuf {
    environments.join(format!("{identifier}.log"))
}

pub fn python_environments_path() -> Option<PathBuf> {
    Some(user_cache_path()?.join("python-environments"))
}

pub fn plugin_directories(stock_plugins: Option<PathBuf>) -> Vec<PathBuf> {
    let third_party = third_party_path(&Environment::from_process()).map(|root| root.join("plugins"));
    stock_plugins.into_iter().chain(third_party).chain(user_plugins_path()).collect()
}

fn find_plugin_files(directory: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else { return };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            find_plugin_files(&path, found);
        } else if entry.file_name() == "plugin.json" {
            found.push(path);
        }
    }
}

fn normalize_dots(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push("..");
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn is_file_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| ["exe", "bat", "cmd", "com"].iter().any(|executable| extension.eq_ignore_ascii_case(executable)))
    }
}

fn action_message(action: &str, message: &str) -> Option<String> {
    (!message.is_empty()).then(|| format!("Plugin action '{action}': {message}"))
}

fn plot_profile(environment: &mut Vec<(String, String)>, home: &Path) -> std::io::Result<()> {
    let profile = home.join("plot-profile");
    let (root, settings) = if cfg!(windows) {
        ("APPDATA", profile.join("kicad"))
    } else if cfg!(target_os = "macos") {
        ("HOME", profile.join("Library/Preferences/kicad"))
    } else {
        ("HOME", profile.join(".config/kicad"))
    };
    fs::create_dir_all(&settings)?;
    environment.retain(|(key, _)| !key.eq_ignore_ascii_case(root) && !key.eq_ignore_ascii_case("KICAD_CONFIG_HOME"));
    environment.push((root.to_owned(), profile.to_string_lossy().into_owned()));
    environment.push(("KICAD_CONFIG_HOME".to_owned(), settings.to_string_lossy().into_owned()));
    environment.push(("KELVIN_PLOT_COMPAT".to_owned(), "1".to_owned()));
    Ok(())
}

fn process_environment() -> Vec<(String, String)> {
    std::env::vars().collect()
}

impl PluginManager {
    pub fn new(schema_file: &Path, interpreter: &Path, environments: &Path) -> Result<PluginManager, kelvin_engine::json_schema::SchemaError> {
        Ok(PluginManager {
            validator: JsonSchemaValidator::from_file(schema_file)?,
            plugins: BTreeMap::new(),
            cached: BTreeSet::new(),
            actions: BTreeMap::new(),
            held: Vec::new(),
            state: Arc::new(Mutex::new(jobs::Shared::new(interpreter, environments))),
        })
    }

    pub fn set_held(&mut self, folders: Vec<PathBuf>) {
        self.held = folders;
    }

    pub fn reload_plugins(&mut self, directories: &[PathBuf]) -> Vec<String> {
        let messages = self.discover(directories);
        lock(&self.state).process_plugin_dependencies(&self.plugins);
        messages
    }

    pub fn restore_plugins(&mut self, directories: &[PathBuf]) -> Vec<String> {
        let messages = self.discover(directories);
        lock(&self.state).restore_ready_plugins(&self.plugins);
        messages
    }

    fn discover(&mut self, directories: &[PathBuf]) -> Vec<String> {
        self.plugins.clear();
        self.cached.clear();
        self.actions.clear();
        {
            let mut state = lock(&self.state);
            state.ready.clear();
            state.clear_busy_without_a_job();
        }
        let mut messages = Vec::new();
        for directory in directories {
            let mut files = Vec::new();
            find_plugin_files(directory, &mut files);
            for file in files.into_iter().filter(|file| !self.held.iter().any(|held| file.starts_with(held))) {
                let plugin = ApiPlugin::load(&file, &self.validator);
                if !plugin.valid {
                    if !plugin.error_message.is_empty() {
                        messages.push(format!("Plugin '{}': {}", file.display(), plugin.error_message));
                    }
                    continue;
                }
                let identifier = plugin.identifier.clone();
                if self.cached.remove(&identifier) {
                    continue;
                }
                if self.plugins.contains_key(&identifier) {
                    continue;
                }
                self.cached.insert(identifier.clone());
                for (index, action) in plugin.actions.iter().enumerate() {
                    self.actions.insert(action.identifier.clone(), (identifier.clone(), index));
                }
                self.plugins.insert(identifier, plugin);
            }
        }
        messages
    }

    pub fn set_offline(&mut self, offline: bool) {
        lock(&self.state).offline = offline;
    }

    pub fn recreate_plugin_environment(&mut self, identifier: &str) -> bool {
        lock(&self.state).recreate_plugin_environment(identifier)
    }

    pub fn handle_python_interpreter_changed(&mut self, interpreter: &Path) -> bool {
        lock(&self.state).handle_python_interpreter_changed(interpreter)
    }

    pub fn run_jobs(&mut self) -> Vec<String> {
        jobs::run_queue(&self.state);
        self.take_messages()
    }

    pub fn pending_jobs(&self) -> impl FnOnce() + Send + 'static {
        let state = Arc::clone(&self.state);
        move || jobs::run_queue(&state)
    }

    pub fn start_jobs(&self) -> JoinHandle<()> {
        std::thread::spawn(self.pending_jobs())
    }

    pub fn take_messages(&self) -> Vec<String> {
        lock(&self.state).take_messages()
    }

    pub fn plugin(&self, identifier: &str) -> Option<&ApiPlugin> {
        self.plugins.get(identifier)
    }

    pub fn plugins(&self) -> impl Iterator<Item = &ApiPlugin> {
        self.plugins.values()
    }

    pub fn is_ready(&self, identifier: &str) -> bool {
        lock(&self.state).ready.contains(identifier)
    }

    pub fn get_action(&self, identifier: &str) -> Option<(&ApiPlugin, &PluginAction)> {
        let (plugin, index) = self.actions.get(identifier)?;
        let plugin = self.plugins.get(plugin)?;
        Some((plugin, &plugin.actions[*index]))
    }

    pub fn get_actions_for_scope(&self, scope: PluginActionScope) -> Vec<&PluginAction> {
        let state = lock(&self.state);
        self.actions
            .keys()
            .filter_map(|identifier| self.get_action(identifier))
            .filter(|(plugin, action)| state.ready.contains(&plugin.identifier) && action.scopes.contains(&scope))
            .map(|(_, action)| action)
            .collect()
    }

    pub fn invoke_action(&self, identifier: &str, socket_path: &str, token: &str, report: Arc<dyn Fn(String) + Send + Sync>) -> Option<ActionHandle> {
        let (plugin, action) = self.get_action(identifier)?;
        let (environments, ready) = {
            let state = lock(&self.state);
            (state.environments().to_path_buf(), state.ready.contains(&plugin.identifier))
        };
        if !ready {
            return None;
        }
        let entrypoint = normalize_dots(&plugin.base_path().join(&action.entrypoint));
        let name = action.name.clone();
        let mut environment = process_environment();
        environment.retain(|(key, _)| key != "KICAD_API_SOCKET" && key != "KICAD_API_TOKEN");
        environment.push(("KICAD_API_SOCKET".to_owned(), socket_path.to_owned()));
        environment.push(("KICAD_API_TOKEN".to_owned(), token.to_owned()));
        match plugin.runtime {
            PluginRuntimeType::Python => {
                let Some(interpreter) = python::virtual_python(&environments, &plugin.identifier) else {
                    report(format!("Plugin action '{name}': missing plugin environment"));
                    return None;
                };
                if fs::read(&entrypoint).is_err() {
                    report(format!("Plugin action '{name}': entrypoint '{}' could not be read", entrypoint.display()));
                    return None;
                }
                if let Some(home) = python::python_environment(&environments, &plugin.identifier) {
                    if plugin.identifier == "com.gitlab.dennevi.Board2Pdf"
                        && let Err(error) = plot_profile(&mut environment, &home)
                    {
                        report(format!("Plugin action '{name}' could not prepare its private plot settings. {error}"));
                        return None;
                    }
                    environment.retain(|(key, _)| key != "VIRTUAL_ENV");
                    environment.push(("VIRTUAL_ENV".to_owned(), home.to_string_lossy().into_owned()));
                }
                if let Some((key, value)) = system_root() {
                    environment.retain(|(existing, _)| *existing != key);
                    environment.push((key, value));
                }
                let args = [entrypoint.to_string_lossy().into_owned()];
                let directory = entrypoint.parent().map(Path::to_path_buf);
                match python::spawn(&interpreter, &args, &environment, directory.as_deref()) {
                    Ok(spawned) => {
                        let kill = spawned.killer();
                        let thread = std::thread::spawn(move || {
                            let result = spawned.finish();
                            report_result(&name, &result, &*report);
                        });
                        Some(ActionHandle { thread, kill })
                    }
                    Err(_) => {
                        report(format!("Plugin action '{name}': process could not be created"));
                        None
                    }
                }
            }
            PluginRuntimeType::Exec => {
                if !is_file_executable(&entrypoint) {
                    report(format!("Plugin action '{name}': entrypoint '{}' is not executable", entrypoint.display()));
                    return None;
                }
                let mut command = Command::new(&entrypoint);
                command.args(&action.args).env_clear().envs(environment).stdout(Stdio::piped()).stderr(Stdio::piped());
                kelvin_engine::offline::tell_child(&mut command);
                if let Some(directory) = entrypoint.parent() {
                    command.current_dir(directory);
                }
                match python::spawn_initialized(&mut command) {
                    Ok(spawned) => {
                        let kill = spawned.killer();
                        let thread = std::thread::spawn(move || {
                            let result = spawned.finish();
                            report_result(&name, &result, &*report);
                        });
                        Some(ActionHandle { thread, kill })
                    }
                    Err(_) => {
                        report(format!("Plugin action '{name}': could not launch plugin"));
                        None
                    }
                }
            }
            PluginRuntimeType::Invalid => None,
        }
    }
}

fn report_result(name: &str, result: &python::ProcessResult, report: &dyn Fn(String)) {
    if result.stopped {
        report(format!("Plugin action '{name}': stopped."));
        return;
    }
    if result.code != 0 {
        report(format!("Plugin action '{name}': exited with code {}", result.code));
    }
    if let Some(message) = action_message(name, result.error.trim()) {
        report(message);
    }
}

impl PluginManager {
    pub fn shutdown_jobs(&self) {
        if let Ok(mut shared) = self.state.lock() {
            let pids = shared.shutdown();
            drop(shared);
            for pid in pids {
                python::kill_tree(pid);
            }
        }
    }
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        self.shutdown_jobs();
    }
}

#[cfg(test)]
mod tests;
