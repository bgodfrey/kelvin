use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};

use kelvin_engine::core::Stamp;
use kelvin_engine::core::focus_lens::{self, LensSet};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::project::Project;
use kelvin_render::model3d::synth;

use super::State;
use super::pcb::Pcb;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lens {
    PowerRails,
    HighSpeedPairs,
    UnroutedNets,
    Missing3dModels,
}

impl Lens {
    pub fn title(self) -> &'static str {
        match self {
            Lens::PowerRails => "Power rails",
            Lens::HighSpeedPairs => "High-speed pairs",
            Lens::UnroutedNets => "Unrouted nets",
            Lens::Missing3dModels => "Missing 3D models",
        }
    }
}

#[derive(Default)]
pub struct LensState {
    active: Option<Active>,
}

struct Active {
    lens: Lens,
    stamp: Option<Stamp>,
    set: LensSet,
    pending: Option<Receiver<Vec<Kiid>>>,
}

impl LensState {
    pub(super) fn lit(&self) -> Option<&LensSet> {
        self.active.as_ref().map(|active| &active.set).filter(|set| !set.nets.is_empty() || !set.footprints.is_empty())
    }
}

fn unrouted_nets(pcb: &Pcb) -> BTreeSet<i32> {
    pcb.edges.iter().map(|edge| edge.net).collect()
}

pub fn missing_models(board: &Board, directory: &Path, project: Option<&Project>) -> Vec<Kiid> {
    let cache = ModelCache::new(project, directory).with_installed_libraries();
    board.footprints.iter().filter(|footprint| lacks_model(board, footprint, &cache)).map(|footprint| footprint.uuid).collect()
}

fn lacks_model(board: &Board, footprint: &Footprint, cache: &ModelCache) -> bool {
    let origin = cache.origin(board, footprint);
    let names_a_missing_file = footprint.models.iter().any(|model| model.show && !model.filename.is_empty() && cache.not_found(&model.filename, &origin).is_some());
    names_a_missing_file || synth::unresolved(board, footprint, cache).is_some()
}

impl State {
    pub fn lens_active(&self) -> bool {
        self.lens.active.is_some()
    }

    pub fn set_lens(&mut self, lens: Lens) {
        if self.lens.active.as_ref().is_some_and(|active| active.lens == lens) {
            self.clear_lens();
            return;
        }
        if !self.board_drawn() {
            return;
        }
        self.lens.active = Some(Active { lens, stamp: None, set: LensSet::default(), pending: None });
        self.refresh_lens();
        self.emphasize();
    }

    pub fn clear_lens(&mut self) {
        if self.lens.active.take().is_some() {
            self.emphasize();
        }
    }

    pub(super) fn lens_chip(&self) -> Option<String> {
        let active = self.lens.active.as_ref()?;
        let note = if active.pending.is_some() {
            ", checking"
        } else if self.lens.lit().is_none() {
            ", none found"
        } else {
            ""
        };
        Some(format!("Focus: {}{note}", active.lens.title()))
    }

    pub(super) fn poll_lens(&mut self) -> bool {
        let Some(active) = self.lens.active.as_mut() else { return false };
        let Some(engine) = self.engine.as_ref() else {
            self.lens.active = None;
            return true;
        };
        let mut changed = false;
        if let Some(pending) = &active.pending {
            match pending.try_recv() {
                Ok(found) => {
                    active.set.footprints = found;
                    active.pending = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => active.pending = None,
            }
        }
        if active.lens == Lens::UnroutedNets {
            let nets = self.pcb.as_ref().map(|pcb| unrouted_nets(pcb)).unwrap_or_default();
            if nets != active.set.nets {
                active.set.nets = nets;
                changed = true;
            }
        } else if active.stamp.as_ref() != Some(&engine.stamp()) && !super::tools::gesture_active(self) {
            self.refresh_lens();
            changed = true;
        }
        if changed {
            self.emphasize();
        }
        changed
    }

    fn refresh_lens(&mut self) {
        let Some(lens) = self.lens.active.as_ref().map(|active| active.lens) else { return };
        let (Some(engine), Some(pcb)) = (self.engine.as_ref(), self.pcb.as_ref()) else { return };
        let board = pcb.board().clone();
        let stamp = engine.stamp();
        let mut pending = None;
        let set = match lens {
            Lens::PowerRails => focus_lens::power_rails(engine.design(), &board),
            Lens::HighSpeedPairs => focus_lens::high_speed_pairs(engine.design(), engine.project.as_ref(), &board),
            Lens::UnroutedNets => LensSet { nets: unrouted_nets(pcb), footprints: Vec::new() },
            Lens::Missing3dModels => {
                let directory = engine.design().board.as_ref().and_then(|(path, _)| path.parent()).unwrap_or(Path::new("")).to_path_buf();
                let project = engine.project.clone();
                let (send, receive) = std::sync::mpsc::channel();
                let waker = self.waker.clone();
                kelvin_engine::threads::run_on_thread_or_here("kelvin-focus-lens", move || {
                    let _ = send.send(missing_models(&board, &directory, project.as_ref()));
                    if let Some(waker) = waker {
                        waker();
                    }
                });
                pending = Some(receive);
                LensSet::default()
            }
        };
        if let Some(active) = self.lens.active.as_mut() {
            *active = Active { lens, stamp: Some(stamp), set, pending };
        }
    }
}
