use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{TryRecvError, channel};

use kelvin_api::plugin::{python_environments_path, setup, setup_log_path};
use kelvin_engine::project::{archiver::Report, pcm::write_install_log};

use super::preflight::{Installed, Probe};
use super::{Kind, Pcm, panel};
use crate::shell::State;
use crate::shell::feedback;

pub enum Working {
    Trust,
    Load,
    Python(&'static str, Arc<AtomicBool>),
    Save,
    Repositories,
    Pin,
    Download(Arc<AtomicBool>),
}

impl Working {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Trust => "Saving trust…",
            Self::Load => "Loading plugins…",
            Self::Python(_, cancel) if cancel.load(Ordering::Relaxed) => "Cancelling…",
            Self::Python(label, _) => label,
            Self::Repositories => "Saving repositories…",
            Self::Pin => "Saving pin…",
            Self::Download(cancel) if cancel.load(Ordering::Relaxed) => "Cancelling…",
            Self::Download(_) => "Downloading package…",
            Self::Save => "Saving Python settings…",
        }
    }
}

pub enum Side {
    Repositories(Result<super::manage::Sources, String>),
    Pin { id: String, pinned: bool, result: Result<Option<String>, String> },
    Download { path: PathBuf, result: Result<Option<String>, String> },
    Probe(Probe, Option<u32>, bool),
    Trust { enabled: bool, result: Result<BTreeSet<String>, String> },
    Fetched(Arc<str>, Result<String, String>),
    Phase(&'static str),
    Installed(Result<Probe, (String, Option<PathBuf>)>),
    Saved(Result<Probe, String>),
    Setup(Vec<(String, Installed)>),
}

pub fn saving(pcm: &Pcm) -> bool {
    !matches!(pcm.working, None | Some(Working::Load))
}

pub(super) fn background(pcm: &mut Pcm, job: impl FnOnce() -> Side + Send + 'static) {
    with_progress(pcm, move |_| job());
}

fn with_progress(pcm: &mut Pcm, job: impl FnOnce(&dyn Fn(&'static str)) -> Side + Send + 'static) {
    let (tx, rx) = channel();
    pcm.side.push(rx);
    let wake = pcm.wake.clone();
    let run = move || {
        let send = |message| {
            if tx.send(message).is_ok() && let Some(wake) = &wake { wake(); }
        };
        send(job(&|label| send(Side::Phase(label))));
    };
    if host_is_live() {
        kelvin_engine::threads::run_on_thread_or_here("kelvin-pcm-setup", run);
    } else {
        run();
    }
}

fn host_is_live() -> bool {
    !rune::is_headless() && !cfg!(test)
}

pub fn start_probe(pcm: &mut Pcm, interpreter: PathBuf) {
    if host_is_live() {
        background(pcm, move || Side::Probe(setup::probe(&interpreter, kelvin_plugins::python_package_folder().as_deref()), setup::java_major_version(),
            std::env::var_os("KELVIN_PYTHON").is_none() && kelvin_plugins::can_install_plugin_python()));
    }
}

pub fn drain(s: &mut State) -> bool {
    let Some(pcm) = s.pcm.as_mut() else { return false };
    let mut changed = false;
    let mut reload = false;
    let mut read_sources = false;
    let mut prune = false;
    let mut install = false;
    let mut save = None;
    let mut interpreter = None;
    let mut inboxes = std::mem::take(&mut pcm.side);
    inboxes.retain(|side| loop {
        let result = side.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) { return true; }
        changed = true;
        match result {
            Ok(Side::Repositories(result)) => {
                pcm.working = None;
                match result {
                    Ok(sources) => {
                        sources.apply(pcm);
                        read_sources = true;
                    }
                    Err(why) => {
                        let message = format!("Could not save the repository. {why}");
                        if let Some(m) = &mut pcm.manage {
                            m.error = Some(message);
                        } else {
                            pcm.status = Some((message, true));
                        }
                    }
                }
            }
            Ok(Side::Pin { id, pinned, result }) => {
                pcm.working = None;
                if let Ok(revision) = result {
                    pcm.installed.revision = revision;
                    for row in pcm.repository_rows.iter_mut().chain(&mut pcm.installed.rows).filter(|row| row.package.identifier == id) {
                        row.pinned = pinned;
                    }
                    pcm.status = None;
                } else if let Err(why) = result {
                    pcm.status = Some((format!("Could not save this pin. {why}"), true));
                }
            }
            Ok(Side::Download { path, result }) => {
                pcm.working = None;
                pcm.status = Some(match result {
                    Ok(warning) => {
                        pcm.download_dir = path.parent().map(Path::to_owned);
                        let message = format!("Saved {}.", path.display());
                        match warning {
                            None => (message, false),
                            Some(why) => (format!("{message} Could not remember this folder. {why}"), true),
                        }
                    }
                    Err(why) => (why, true),
                });
            }
            Ok(Side::Probe(probe, java, supported)) => {
                pcm.offer_python = supported;
                pcm.probe = Some(probe);
                pcm.java = java;
            }
            Ok(Side::Trust { enabled, result: Ok(held) }) => {
                pcm.installed.trust = Some(Ok(held));
                pcm.status = Some((if enabled { "Plugin trusted." } else { "Plugin disabled." }.into(), false));
                pcm.working = None;
                pcm.versions_open = false;
                reload = enabled && host_is_live();
                prune = !enabled;
            }
            Ok(Side::Trust { result: Err(error), .. }) => {
                pcm.working = None;
                pcm.status = Some((format!("Could not save trust. {error}"), true));
            }
            Ok(Side::Fetched(url, result)) => super::manage::fetched(pcm, url, result),
            Ok(Side::Phase(step)) => {
                if let Some(Working::Python(label, _)) = &mut pcm.working { *label = step; }
                continue;
            }
            Ok(Side::Installed(result)) => {
                let cancelled = matches!(&pcm.working, Some(Working::Python(_, cancel)) if cancel.load(Ordering::Relaxed));
                pcm.working = None;
                if cancelled {
                    pcm.status = Some(("Setup cancelled. Your Python settings are unchanged.".to_owned(), false));
                } else {
                    match result {
                        Ok(probe) => {
                            pcm.working = Some(Working::Save);
                            save = Some(probe);
                        }
                        Err((why, log)) => {
                            pcm.failed_log = log;
                            pcm.status = Some((why, true));
                        }
                    }
                }
            }
            Ok(Side::Saved(result)) => {
                pcm.working = None;
                pcm.status = Some(match result {
                    Ok(probe) => {
                        interpreter = Some(probe.interpreter.to_string_lossy().into_owned());
                        pcm.probe = Some(probe);
                        if let Some(next) = pcm.install_after_setup.take() {
                            pcm.pending.push(next);
                            install = true;
                        }
                        reload = pcm.installed.plugins.keys().any(|id| !pcm.installed.held(id));
                        ("Python is ready for plugins.".to_owned(), false)
                    }
                    Err(why) => (format!("Could not select Kelvin Python. {why}"), true),
                });
            }
            Ok(Side::Setup(plugins)) => {
                if matches!(pcm.working, Some(Working::Load)) { pcm.working = None; }
                for (identifier, installed) in plugins {
                    if let Some(entry) = pcm.installed.plugins.get_mut(&identifier) {
                        *entry = installed;
                    }
                }
            }
            Err(_) => {
                pcm.working = None;
                pcm.status = Some(("Setup stopped unexpectedly. Try again.".into(), true));
            }
        }
        return false;
    });
    pcm.side = inboxes;
    if !matches!(pcm.working, Some(Working::Python(..) | Working::Save)) {
        pcm.install_after_setup = None;
    }
    if let Some(probe) = save {
        let dir = pcm.setup.settings_dir.clone();
        let previous = s.ui.common.api_interpreter_path.clone();
        background(pcm, move || Side::Saved(save_interpreter(&dir, &previous, probe)));
    }
    if reload { pcm.working = Some(Working::Load); }
    if let Some(path) = interpreter {
        if let Some(preferences) = &mut s.preferences {
            preferences.interpreter_before = path.clone();
            s.preferences_set_interpreter(path.clone());
        }
        s.ui.common.api_interpreter_path = path;
    }
    if prune { s.prune_pcm_actions(); }
    if reload { s.refresh_plugins(); }
    if read_sources { s.pcm_load(false); }
    if install { s.pcm_apply(); }
    changed
}

fn save_interpreter(dir: &Path, previous: &str, probe: Probe) -> Result<Probe, String> {
    let path = probe.interpreter.to_str().ok_or("The interpreter path is not valid UTF-8.")?;
    kelvin_engine::settings::session_values::save_python_interpreter(dir, previous, path).map_err(|e| e.to_string())?;
    Ok(probe)
}

impl State {
    pub fn pcm_plugins_loaded(&mut self) {
        let Some(pcm) = self.pcm.as_mut() else { return };
        let root = pcm.setup.third_party.clone();
        let plugins: Vec<_> = pcm.installed.plugins.keys().cloned().collect();
        background(pcm, move || Side::Setup(plugins.into_iter().filter_map(|id| {
            setup::scan(&root, &id).map(|plugin| (id, plugin))
        }).collect()));
    }

    pub fn pcm_trust(&mut self) {
        self.pcm_enable(true);
    }

    pub fn pcm_disable(&mut self) {
        self.pcm_enable(false);
    }

    fn pcm_enable(&mut self, enabled: bool) {
        let pcm = panel(self);
        let Some(id) = pcm.selected.clone() else { return };
        if pcm.working.is_some() || pcm.installed.held(&id) != enabled || pcm.installed_plugin().is_none() || pcm.installed.trust_error().is_some() { return; }
        let revision = pcm.installed.revision.clone();
        let setup = pcm.setup.clone();
        pcm.working = Some(Working::Trust);
        background(pcm, move || Side::Trust {
            enabled,
            result: setup.manager().0.set_plugin_enabled(&id, revision.as_deref(), enabled).map_err(|e| e.to_string()),
        });
        drain(self);
    }

    pub fn pcm_view_files(&mut self) {
        if let Some(installed) = panel(self).installed_plugin() {
            crate::project_manager::files::launch(&installed.folder);
        }
    }

    pub fn pcm_open_log(&mut self) {
        if let Some(log) = &panel(self).failed_log {
            crate::project_manager::files::launch(log);
        }
    }

    pub fn pcm_open_setup_log(&mut self) {
        let identifier = panel(self).installed_plugin().and_then(|installed| installed.ipc_identifier.clone());
        match identifier.zip(python_environments_path()) {
            Some((identifier, environments)) => crate::project_manager::files::launch(&setup_log_path(&environments, &identifier)),
            None => self.say(feedback::Kind::Refusal { near: None }, super::TITLE, "There is no setup log for this plugin."),
        }
    }

    pub fn pcm_repair(&mut self) {
        let pcm = panel(self);
        let Some(row) = pcm.selected_row().cloned() else { return };
        if !row.current.is_empty() {
            let version = row.current.clone();
            self.pcm_queue(&row, Kind::Update, &version);
        }
    }

    pub fn pcm_install_with_python(&mut self) {
        let pcm = panel(self);
        if pcm.working.is_some() || !pcm.offer_python || !host_is_live() || !pcm.pending.is_empty() { return; }
        if !pcm.selected_row().is_some_and(|row| row.state == kelvin_engine::project::pcm::PackageState::Available && super::preflight::is_plugin(&row.package)) { return; }
        self.pcm_run_action(false);
        let pcm = panel(self);
        let Some(action) = pcm.pending.pop() else { return };
        pcm.install_after_setup = Some(action);
        self.pcm_install_python();
    }

    pub fn pcm_install_python(&mut self) {
        let pcm = panel(self);
        if pcm.working.is_some() || !pcm.offer_python || !host_is_live() { return; }
        let cancel = Arc::new(AtomicBool::new(false));
        pcm.working = Some(Working::Python("Preparing Python…", cancel.clone()));
        pcm.failed_log = None;
        pcm.status = None;
        let settings_dir = pcm.setup.settings_dir.clone();
        with_progress(pcm, move |report| {
            let installed = kelvin_plugins::install_plugin_python(&cancel, report).and_then(|program| {
                let probe = setup::probe(&program, kelvin_plugins::python_package_folder().as_deref());
                if probe.wx && probe.bridge { Ok(probe) } else { Err(std::io::Error::other("Kelvin could not load its plugin libraries.")) }
            });
            Side::Installed(installed.map_err(|error| {
                let details = error.to_string();
                let last = details.lines().last().unwrap_or("Try again.");
                if cancel.load(Ordering::Relaxed) { return (details, None); }
                let message = format!("Python setup failed. {last}");
                match write_install_log(&settings_dir, &[Report::Error(details)]) {
                    Ok(log) => (message, Some(log)),
                    Err(e) => (format!("{message} Could not save the log. {e}"), None),
                }
            }))
        });
    }

    pub fn pcm_cancel_setup(&mut self) {
        if let Some(Working::Python(_, cancel) | Working::Download(cancel)) = &panel(self).working {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn pcm_retry_setup(&mut self) {
        let pcm = panel(self);
        if pcm.working.is_some() || !host_is_live() || !matches!(&pcm.installed.trust, Some(Ok(held)) if pcm.selected.as_ref().is_some_and(|id| !held.contains(id))) {
            return;
        }
        pcm.working = Some(Working::Load);
        self.refresh_plugins();
    }
}
