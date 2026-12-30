use std::collections::HashSet;

use kelvin_engine::core::{Call, Design, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::eeschema_settings::EeschemaSettings;
use kelvin_render::sch::SheetScene;
use kelvin_render::{Emphasis, Handle, Scene};

use super::super::plugins::Change;
use super::super::sheets::{Sheets, box_of};
use super::super::work::Work;
use super::super::{SHEET, State, View};
use crate::theme::schematic::sheet_colors;

const STACK: usize = 8 << 20;

#[derive(Default)]
pub struct SheetGhost {
    of: Option<Of>,
    shown: bool,
    nothing: bool,
    again: bool,
    job: Option<Job>,
}

#[derive(Clone, Copy, PartialEq)]
struct Of {
    project: u64,
    revision: u64,
    sheet: usize,
}

struct Job {
    of: Of,
    frame: bool,
    run: Work<Option<Built>>,
}

struct Built {
    scene: Scene,
    page_size: V2,
    bounds: Option<(V2, V2)>,
    was: Option<Option<(V2, V2)>>,
}

enum Proposed {
    Calls(Box<Engine>, Vec<Call>),
    Parked(Box<Design>),
}

fn build(sheets: &Sheets, proposed: Proposed, colors: Vec<(i32, Color4d)>, eeschema: &EeschemaSettings, changed: &HashSet<Kiid>, first: bool) -> Option<Built> {
    let draw = |design: &Design| design.schematic.as_ref().map(|schematic| sheets.scene_of(schematic, colors.clone(), eeschema));
    let lit = |built: &SheetScene| -> Vec<Handle> { built.items.iter().filter(|item| changed.contains(&item.uuid)).flat_map(|item| item.handles.iter().copied()).collect() };
    let (was, built) = match proposed {
        Proposed::Calls(mut aside, calls) => {
            let was = first.then(|| draw(aside.design()).and_then(|built| box_of(&built.scene, &lit(&built))));
            (was, aside.preview_batch_with(&calls, |design, _| draw(design)).ok().and_then(|(_, built)| built))
        }
        Proposed::Parked(design) => (None, draw(&design)),
    };
    let mut built = built?;
    built.scene.dim_normal = true;
    let lit = lit(&built);
    for &handle in lit.iter().filter(|handle| !built.backgrounds.contains(handle)) {
        built.scene.set_emphasis(handle, Emphasis::Highlight);
    }
    let bounds = box_of(&built.scene, &lit);
    Some(Built { scene: built.scene, page_size: built.page_size, bounds, was })
}

impl State {
    pub(in crate::shell) fn reveal_proposal(&mut self) {
        let Some(pending) = self.agents.pending.as_ref() else { return };
        self.agent_bar.preview_off = None;
        let sheet = self.schematic().zip(self.sheets.as_ref()).and_then(|(design, sheets)| sheets.holding(design, &pending.changed));
        if let Some(index) = sheet {
            self.set_view(View::Schematic);
            if self.sheets.as_ref().is_some_and(|sheets| sheets.current != index) { self.go_to_sheet(index); }
            self.frame_sheet_ghost();
        } else if let Some(area) = self.agents.ghost.as_ref().and_then(|ghost| ghost.bounds()) {
            self.set_view(View::Board);
            self.go_to(area.origin(), area.end(), true);
        }
    }

    pub fn ghost(&mut self) -> bool {
        if !self.pending_here() {
            self.agents.sheet_ghost = SheetGhost::default();
            return false;
        }
        let Some(of) = self.sheet_ghost_of() else { return false };
        if self.agents.sheet_ghost.of != Some(of) {
            let frame = self.agents.sheet_ghost.job.as_ref().is_some_and(|job| job.frame);
            self.agents.sheet_ghost = SheetGhost { of: Some(of), ..SheetGhost::default() };
            if let Some(pending) = self.agents.pending.as_mut() {
                pending.bounds = None;
            }
            self.start_sheet_ghost(frame);
        } else if self.agents.sheet_ghost.job.is_some() {
            self.agents.sheet_ghost.again = true;
        } else if !self.agents.sheet_ghost.nothing {
            self.start_sheet_ghost(false);
        }
        if rune::is_headless() {
            self.take_sheet_ghost(true);
        }
        self.agents.sheet_ghost.shown
    }

    pub(crate) fn sheet_ghost_shown(&self) -> bool {
        self.agents.sheet_ghost.shown && self.pending_here()
    }

    pub(super) fn frame_sheet_ghost(&mut self) {
        let bounds = self.agents.pending.as_ref().and_then(|pending| pending.bounds);
        match (self.agents.sheet_ghost.job.as_mut(), bounds) {
            (_, Some((lo, hi))) => self.probe_to(lo, hi, true),
            (Some(job), None) => job.frame = true,
            (None, None) => {}
        }
    }

    pub(super) fn sheet_ghost_tick(&mut self) -> bool {
        if !self.pending_here() {
            self.agents.sheet_ghost = SheetGhost::default();
            return false;
        }
        let took = self.take_sheet_ghost(false);
        let moved = self.sheet_ghost_of().is_some_and(|of| self.agents.sheet_ghost.of.is_some_and(|built_for| built_for != of));
        if moved {
            self.rebuild_sheet();
        }
        took || moved
    }

    fn sheet_ghost_of(&self) -> Option<Of> {
        let engine = self.engine.as_ref()?;
        engine.design().schematic.as_ref()?;
        Some(Of { project: self.engine_nonce, revision: engine.revision(), sheet: self.sheets.as_ref()?.current })
    }

    fn start_sheet_ghost(&mut self, frame: bool) {
        let Some(of) = self.agents.sheet_ghost.of else { return };
        let colors = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
        let (Some(pending), Some(engine), Some(sheets)) = (self.agents.pending.as_mut(), self.engine.as_mut(), self.sheets.as_ref()) else { return };
        let proposed = match &mut pending.change {
            Change::Calls(calls) => Some(Proposed::Calls(Box::new(engine.aside()), calls.clone())),
            Change::Parked(change) => engine
                .inspect_parked(&mut change.parked, |design, diff| {
                    let drawn = diff.added.iter().chain(&diff.modified).chain(&diff.removed).any(|c| c.document.ends_with(".kicad_sch"));
                    drawn.then(|| Proposed::Parked(Box::new(design.snapshot())))
                })
                .ok()
                .flatten(),
            Change::File(..) | Change::Write => None,
        };
        let Some(proposed) = proposed else {
            self.agents.sheet_ghost.nothing = true;
            return;
        };
        let (sheets, eeschema, changed, first) = (sheets.detached(), self.ui.eeschema.clone(), pending.changed.clone(), pending.was.is_none());
        let waker = self.waker.clone().or_else(|| self.agents.wake_window.clone());
        let run = Work::start(std::thread::Builder::new().name("kelvin-sheet-ghost".into()).stack_size(STACK), waker, move || build(&sheets, proposed, colors, &eeschema, &changed, first))
            .expect("the sheet ghost thread starts");
        self.agents.sheet_ghost.job = Some(Job { of, frame, run });
    }

    fn take_sheet_ghost(&mut self, wait: bool) -> bool {
        let Some(now) = self.sheet_ghost_of() else { return false };
        let Some(Job { of, frame, run }) = self.agents.sheet_ghost.job.take_if(|job| wait || job.run.is_finished()) else { return false };
        let built = run.join().ok().flatten();
        if of != now {
            return false;
        }
        let again = std::mem::take(&mut self.agents.sheet_ghost.again);
        let Some(Built { scene, page_size, bounds, was }) = built else {
            self.agents.sheet_ghost.nothing = true;
            let held = std::mem::take(&mut self.agents.sheet_ghost.shown);
            if held {
                self.rebuild_sheet();
            }
            return held;
        };
        if let Some(sheets) = self.sheets.as_mut() {
            sheets.page_size = page_size;
        }
        if let Some(pending) = self.agents.pending.as_mut() {
            pending.bounds = bounds;
            pending.was = pending.was.or(was);
        }
        self.canvases[SHEET].scene = scene;
        crate::shell::tools::hover::clear(self);
        self.agents.sheet_ghost.shown = true;
        if let (true, View::Schematic, Some((lo, hi))) = (frame, self.ui.view, bounds) {
            self.probe_to(lo, hi, true);
        }
        if again {
            self.start_sheet_ghost(false);
        }
        true
    }
}

