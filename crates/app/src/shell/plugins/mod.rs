mod agent;
mod assembly;
mod ghost;
mod panel;
mod params;
mod preview;
mod run;
pub(super) mod scenes;
#[cfg(test)]
mod tests;
mod watch;

use std::path::PathBuf;

use kelvin_plugins::{Broken, Failure, Mount, Plugin, Registry};

pub use ghost::Change;
pub(super) use ghost::{Seen, Settled};
pub use assembly::Facing;

pub(super) fn panel(s: &State) -> Option<rune::El> {
    assembly::view(s).or_else(|| panel::view(s))
}

pub(super) fn overlay(s: &State) -> Vec<rune::El> {
    let mut layers = preview::overlay(s);
    layers.extend(assembly::overlay(s));
    layers
}
pub(super) use params::Panel;
pub(super) use run::Run;

use super::State;
use super::attach::Pending;

#[derive(Default)]
pub struct Native {
    found: Vec<Plugin>,
    broken: Vec<Broken>,
    project: Option<PathBuf>,
    watch: Option<watch::Watch>,
    pub(super) panel: Option<Panel>,
    pub(super) assembly: Option<assembly::Assembly>,
    run: Option<Run>,
    tests: Vec<agent::Testing>,
}

impl Native {
    pub fn listed(&self) -> impl Iterator<Item = &Plugin> {
        self.found.iter().filter(|plugin| plugin.manifest.mounts.iter().any(|mount| matches!(mount, Mount::Palette | Mount::Panel)))
    }

    pub fn broken(&self) -> &[Broken] {
        &self.broken
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    fn plugin(&self, id: &str) -> Option<&Plugin> {
        self.found.iter().find(|plugin| plugin.manifest.id == id)
    }

    fn callable(&self) -> Vec<Plugin> {
        self.found.iter().filter(|plugin| plugin.manifest.mounts.contains(&Mount::Mcp)).cloned().collect()
    }

    fn adopt(&mut self, found: watch::Found) {
        self.found = found.plugins;
        self.broken = found.broken;
        let Some(panel) = &self.panel else { return };
        if !found.changed.contains(&panel.id) && !found.removed.contains(&panel.id) {
            return;
        }
        let id = panel.id.clone();
        let mut reread = Panel::of(self, &id, self.panel.as_ref());
        let gone = found.removed.contains(&id) && self.plugin(&id).is_none() && !self.broken.iter().any(|broken| broken.id == id);
        if gone {
            reread.said = Some(params::Said::failed(Failure::new("plugin removed", &id, "its folder is gone", "close this panel")));
        }
        self.panel = Some(reread);
    }
}

impl State {
    fn opens_programs(&self) -> bool {
        self.waker.is_some() && !rune::is_headless()
    }

    pub(super) fn plugins_opened(&mut self) {
        if let Some(Pending { change: Change::Parked(_), .. }) = &self.agents.pending {
            if let Some(reply) = self.agents.pending.take().and_then(|pending| pending.reply) {
                let _ = reply.send(Err("the user opened another project, so the proposal was dropped".into()));
            }
            self.doc.agent.proposal = None;
        }
        let Some(project) = self.engine.as_ref().map(|engine| engine.design().dir.clone()).filter(|dir| !dir.as_os_str().is_empty()) else {
            self.native = Native::default();
            return;
        };
        let panel = self.native.panel.take().filter(|_| self.native.project.as_ref() == Some(&project));
        self.native = Native { project: Some(project.clone()), panel, ..Native::default() };
        self.read_plugins(Registry::new(Some(&project)));
    }

    fn read_plugins(&mut self, registry: Registry) {
        self.native.adopt(watch::Found::of(&registry, Vec::new(), Vec::new()));
        self.native.watch = self.waker.clone().and_then(|waker| watch::Watch::start(registry, waker));
    }

    pub(super) fn plugin_saved(&mut self, id: &str) {
        let registry = Registry::new(self.native.project.as_deref());
        self.native.watch.iter().for_each(watch::Watch::wake);
        self.native.adopt(watch::Found::of(&registry, vec![id.to_owned()], Vec::new()));
    }

    pub(super) fn plugins_poll(&mut self) -> bool {
        let found: Vec<watch::Found> = self.native.watch.as_ref().map(|watch| watch.found.try_iter().collect()).unwrap_or_default();
        let reread = !found.is_empty();
        for found in found {
            eprintln!("kelvin: plugins read again: {}", found.changed.iter().chain(&found.removed).cloned().collect::<Vec<_>>().join(", "));
            self.native.adopt(found);
        }
        reread | self.drop_stale_proposal() | self.step_plugin() | self.take_plugin_tests() | self.step_preview() | self.reread_assembly()
    }
}
