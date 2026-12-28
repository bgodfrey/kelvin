mod facts;
mod files;
mod view;

use std::path::PathBuf;

use super::explain::Explained;
use super::feedback::Kind;
use super::keymap::Action;
use super::{State, View};
use facts::Facts;
use files::{Checked, Progress};

pub(super) use view::line;

pub(super) const ROW: f32 = 68.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Parts,
    Wire,
    Footprints,
    Update,
    Arrange,
    Route,
    Check,
    Look,
    Export,
    Done,
}

struct Open {
    project: PathBuf,
    progress: Progress,
    facts: Facts,
    read_at: Option<(u64, u64)>,
    exported: [bool; 2],
    scanned_at: Option<(u64, u64, usize, bool)>,
    step: Step,
}

#[derive(Default)]
pub struct Tutorial {
    open: Option<Box<Open>>,
}

fn step_of(facts: &Facts, progress: &Progress, exported: [bool; 2]) -> Step {
    let checked = progress.checked.is_some_and(|checked| checked.board == facts.board);
    match () {
        () if !facts.missing.is_empty() => Step::Parts,
        () if !facts.wired => Step::Wire,
        () if facts.assigned < facts::PARTS.len() => Step::Footprints,
        () if !facts.on_board => Step::Update,
        () if !facts.arranged => Step::Arrange,
        () if !facts.routed => Step::Route,
        () if !checked => Step::Check,
        () if progress.viewed != Some(facts.board) => Step::Look,
        () if exported != [true, true] => Step::Export,
        () => Step::Done,
    }
}

impl State {
    pub(super) fn start_tutorial(&mut self, fresh: bool) {
        if self.tour_closed() {
            return;
        }
        let started = files::prepare(fresh).and_then(|project| {
            let mut progress = files::read(&project)?;
            progress.paused = false;
            files::write(&project, &progress)?;
            Ok(project)
        });
        match started {
            Ok(project) => {
                self.tutorial.open = None;
                crate::project_manager::open(self, &project, false);
            }
            Err(error) => self.tutorial_failed("Couldn't open the tutorial", &error),
        }
    }

    fn tutorial_failed(&mut self, title: &str, error: &std::io::Error) {
        self.say_error(Explained { title: title.into(), cause: "Check that Kelvin can read and write its settings folder.".into(), next: None, details: error.to_string() });
    }

    fn save_tutorial(&mut self) {
        if self.unsaved_work() {
            self.run(Action::Save);
        }
    }

    pub(super) fn pause_tutorial(&mut self) {
        self.save_tutorial();
        let Some(open) = self.tutorial.open.as_mut() else { return };
        open.progress.paused = true;
        if let Err(error) = files::write(&open.project, &open.progress) {
            self.tutorial_failed("Couldn't pause the tutorial", &error);
            return;
        }
        self.say(Kind::Info, "Tutorial paused", "Choose Help, then Build your first board, to continue.");
    }

    fn tutorial_showing(&self) -> Option<&Open> {
        let open = self.tutorial.open.as_deref()?;
        (!open.progress.paused && !self.manager.shown && self.tour.is_none() && self.manager.project() == Some(open.project.as_path())).then_some(open)
    }

    pub(super) fn tutorial_row(&self) -> f32 {
        if self.tutorial_showing().is_some() { ROW } else { 0.0 }
    }

    fn tutorial_track(&mut self) {
        let Some(project) = self.manager.project().filter(|project| files::belongs(project)) else {
            self.tutorial.open = None;
            return;
        };
        if self.tutorial.open.as_ref().is_some_and(|open| open.project == project) {
            return;
        }
        let project = project.to_path_buf();
        let progress = files::read(&project).unwrap_or_else(|error| {
            self.tutorial_failed("Couldn't read the tutorial progress", &error);
            Progress::default()
        });
        self.tutorial.open = Some(Box::new(Open { project, progress, facts: Facts::default(), read_at: None, exported: [false; 2], scanned_at: None, step: Step::Parts }));
    }

    fn tutorial_refresh(&mut self) -> bool {
        self.tutorial_track();
        let Some(mut open) = self.tutorial.open.take() else { return false };
        let loaded = self.engine.as_ref().filter(|_| self.manager.project() == Some(open.project.as_path()));
        let Some(engine) = loaded else {
            self.tutorial.open = Some(open);
            return false;
        };
        let at = (self.engine_nonce, engine.revision());
        let arrived = open.read_at.is_none();
        if open.read_at != Some(at) {
            open.facts = facts::read(engine);
            open.read_at = Some(at);
        }
        let before = open.progress.clone();
        let board = open.facts.board;
        let clean = *self.checks.ran_at == Some(at.1) && self.checks.drc.as_ref().is_some_and(|drc| !drc.cancelled && drc.markers.errors == 0);
        if open.facts.routed && clean && !open.progress.checked.is_some_and(|checked| checked.board == board) {
            open.progress.checked = Some(Checked { board, at: files::now() });
        }
        if open.facts.routed && self.ui.view == View::Board3d && self.viewer3d.built.is_some() {
            open.progress.viewed = Some(board);
        }
        match open.progress.checked {
            Some(checked) => {
                let at = (checked.at, self.palette.exports_started, self.palette.exports.len(), self.palette.form.is_some());
                if open.scanned_at != Some(at) {
                    open.exported = files::exported(&open.project, checked.at);
                    open.scanned_at = Some(at);
                }
            }
            None => open.exported = [false; 2],
        }
        if open.progress != before && let Err(error) = files::write(&open.project, &open.progress) {
            self.tutorial_failed("Couldn't save the tutorial progress", &error);
        }
        let step = step_of(&open.facts, &open.progress, open.exported);
        let moved = step != open.step;
        open.step = step;
        self.tutorial.open = Some(open);
        if arrived && matches!(step, Step::Parts | Step::Wire | Step::Footprints | Step::Update) && self.tutorial_row() > 0.0 {
            self.set_view(View::Schematic);
        }
        moved
    }
}

pub(super) fn poll(s: &mut State) -> bool {
    let shown = s.tutorial_row();
    let moved = s.tutorial_refresh();
    moved || shown != s.tutorial_row()
}
