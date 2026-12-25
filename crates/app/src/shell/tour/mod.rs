mod align;
mod cue;
mod entry;
mod facts;
mod guard;
mod lamp;
mod pad;
mod reveal;
mod review;
pub(super) mod search;
pub(super) mod scenes;
mod view;
#[cfg(test)]
mod tests;

use super::frame;
use kelvin_engine::geom::V2;
use kelvin_engine::threads::drop_later;

use super::{End, State, View, dock, workspace};

pub(crate) use entry::arm_invitation;
pub(super) use cue::Cue;
pub use entry::Entry;
pub(super) use view::{review as review_example, leave_button, leave_over, margin, reveal_stage, title};
pub(super) use pad::trim_into;

const TOP_ROOM: f64 = 96.0;
const SIDE_ROOM: f64 = 24.0;
pub(super) const MENU_WIDTH: f32 = 136.0;

type Disclosed = [bool; 6];

struct Restore {
    disclosed: Disclosed,
    window: [f32; 2],
    view: View,
    docks: [dock::Layout; 6],
    manager_shown: bool,
    panels: bool,
    pcbnew: Box<kelvin_engine::settings::pcbnew_settings::PcbnewSettings>,
    eeschema: Box<kelvin_engine::settings::eeschema_settings::EeschemaSettings>,
}

pub struct Tour {
    origin: Box<State>,
    restore: Restore,
    scratch: lamp::Scratch,
    anchors: align::Anchors,
    layout: align::Layout,
    sized: [f32; 2],
    reveal: Option<reveal::Reveal>,
    edge: facts::Edge,
    note: Option<(facts::Note, facts::Facts)>,
    keys: Option<bool>,
    held: Option<[f32; 2]>,
    keyboard: bool,
    found: Option<u64>,
    revealed: bool,
    completed: bool,
    checks_shown: bool,
    outcomes: Vec<&'static str>,
    slip: Option<String>,
    proving: bool,
    agent_intro: bool,
    review: Option<review::Review>,
    pub(super) compared: bool,
}

impl State {
    fn tour_entry_refusal(&self) -> Option<&'static str> {
        workspace::why_busy(self).or_else(|| {
            if self.tools.active.is_some() || self.ui.marquee.is_some() {
                Some("Finish the tool in use before starting the tour.")
            } else if self.editing_object().is_some() {
                Some("Finish the edit in the open dialog before starting the tour.")
            } else if self.ui.inspect.row.is_some() {
                Some("Finish the field you are editing before starting the tour.")
            } else if self.agents.pending.is_some() || self.workspace.parked().any(|tab| tab.agents.pending.is_some()) {
                Some("Review the agent's proposal before starting the tour.")
            } else {
                None
            }
        })
    }

    pub(super) fn begin_tour(&mut self) -> Result<(), String> {
        if let Some(reason) = self.tour_entry_refusal() {
            return Err(reason.to_owned());
        }
        let (scratch, opened) = entry::open_scratch(self.look())?;
        self.enter_tour(scratch, opened)
    }

    fn enter_tour(&mut self, scratch: lamp::Scratch, opened: super::open::Opened) -> Result<(), String> {
        let restore = Restore { disclosed: self.disclosures(), window: self.ui.window_size, view: self.ui.view, docks: *self.ui.docks, manager_shown: self.manager.shown, panels: self.ui.panels, pcbnew: std::mem::take(&mut self.ui.pcbnew), eeschema: std::mem::take(&mut self.ui.eeschema) };
        self.retire_agents(|_| true, End::Practice);
        let origin = workspace::park_for_tour(self);
        crate::dialogs::set_practice(true);
        self.manager.shown = false;
        self.install(opened);
        self.api_practice(true);
        self.tour_quiet();
        self.set_view(View::Schematic);
        match self.tour_posed() {
            Ok((anchors, layout)) => {
                self.apply_layout(&anchors, &layout);
                self.tour = Some(Box::new(Tour { origin, restore, scratch, anchors, layout, sized: self.ui.window_size, reveal: None, edge: facts::Edge::default(), note: None, keys: None, held: None, keyboard: false, found: None, revealed: false, completed: false, checks_shown: false, outcomes: Vec::new(), slip: None, proving: false, agent_intro: false, review: None, compared: false }));
                let discs = self.tour_pad_discs();
                self.pcb.as_mut().iter_mut().for_each(|pcb| pcb.ratsnest_trim = discs.clone());
                self.apply_board_display();
                self.tour_highlight();
                self.tour_entered();
                Ok(())
            }
            Err(error) => {
                self.give_back(origin, scratch, restore);
                Err(format!("Couldn't open the practice board. {error}"))
            }
        }
    }

    fn disclosures(&self) -> Disclosed {
        let ui = &self.ui;
        [ui.layers_open, ui.inspector_open, ui.show_empty_fields, ui.library_tree_open, ui.hierarchy_open, ui.technical_open]
    }

    fn disclose(&mut self, [layers, inspector, empty_fields, library_tree, hierarchy, technical]: Disclosed) {
        let ui = &mut self.ui;
        (ui.layers_open, ui.inspector_open, ui.show_empty_fields, ui.library_tree_open, ui.hierarchy_open, ui.technical_open) = (layers, inspector, empty_fields, library_tree, hierarchy, technical);
    }

    pub(in crate::shell) fn state_behind_tour(&mut self) -> Option<&mut State> {
        self.tour.as_mut().map(|tour| &mut *tour.origin)
    }

    fn tour_quiet(&mut self) {
        if self.ui.window_size[0] < 1100.0 {
            for view in [View::Board, View::Schematic] {
                self.ui.docks[dock::kind_of(view)].sidebar = false;
            }
        }
        for layer in &mut self.doc.layers {
            if matches!(layer.name.as_str(), "F.Fab" | "B.Fab" | "F.CrtYd" | "B.CrtYd" | "F.Courtyard" | "B.Courtyard") {
                layer.visible = false;
            }
        }
        self.show_layers();
    }

    fn tour_posed(&self) -> Result<(align::Anchors, align::Layout), String> {
        let anchors = align::resolve(self)?;
        let (board, sheet) = self.tour_extents().ok_or("the practice board has no extent")?;
        let extent = align::union_extent(&anchors, board, sheet);
        let layout = self.tour_layout(&anchors, extent);
        Ok((anchors, layout))
    }

    pub(super) fn tour_leaves(&mut self, tx: &mut rune::Tx) {
        self.leave_tour();
        if let Some(canvas) = super::canvas_key(self) {
            tx.focus_when_shown(canvas, tx.by_keys());
        }
    }

    pub(super) fn leave_tour(&mut self) {
        let Some(tour) = self.tour.take() else { return };
        let Tour { origin, scratch, restore, completed, outcomes, .. } = *tour;
        self.give_back(origin, scratch, restore);
        entry::record_outcomes(&outcomes, completed);
    }

    fn give_back(&mut self, origin: Box<State>, scratch: lamp::Scratch, restore: Restore) {
        self.api_practice(false);
        self.agents.owners.end_practice();
        crate::dialogs::set_practice(false);
        let resized = restore.window != self.ui.window_size;
        let mut gone = workspace::unpark_from_tour(self, origin, resized);
        (self.ui.pcbnew, self.ui.eeschema) = (restore.pcbnew, restore.eeschema);
        *self.ui.docks = restore.docks;
        self.manager.shown = restore.manager_shown;
        self.ui.panels = restore.panels;
        self.disclose(restore.disclosed);
        self.set_view(restore.view);
        dock::reflect(self);
        if resized && self.split.on {
            workspace::split::pane_viewports(self);
        }
        let (engine, pcb) = (gone.engine.take(), gone.pcb.take());
        drop(gone);
        drop_later((engine, pcb, scratch));
    }

    fn tour_slots(&self) -> ([f64; 2], [f64; 2]) {
        let size = |checks| {
            let [width, height] = super::dock::free_with_checks(self, self.ui.window_size, checks);
            [f64::from(width), f64::from(height)]
        };
        let (closed, open) = (size(false), size(true));
        (closed, [open[0].min(closed[0]), open[1].min(closed[1])])
    }

    fn tour_top(&self) -> f64 {
        if self.ui.window_size[0] < 880.0 { TOP_ROOM + 48.0 } else { TOP_ROOM }
    }

    pub(in crate::shell) fn tour_reference_pads(&self) -> Vec<kelvin_engine::kiid::Kiid> {
        self.tour.as_ref().map(|tour| tour.anchors.pads.to_vec()).unwrap_or_default()
    }

    pub(in crate::shell) fn tour_pads(&self) -> Option<[V2; 2]> {
        let anchors = &self.tour.as_ref()?.anchors;
        Some(anchors.board.map(|[at_x, at_y]| V2::new(at_x as i32, at_y as i32)))
    }

    pub(in crate::shell) fn tour_over_margin(&self, local: [f32; 2]) -> bool {
        self.tour.is_some() && f64::from(local[1]) < self.tour_top()
    }

    fn tour_layout(&self, anchors: &align::Anchors, extent: [f64; 4]) -> align::Layout {
        let (slot, docked) = self.tour_slots();
        let side = if self.ui.window_size[0] < 1100.0 { 16.0 } else { SIDE_ROOM };
        let top = self.tour_top();
        let bottom = f64::from(frame::fit_margins()[3]) + if self.ui.window_size[0] < 1100.0 { 0.0 } else { 32.0 };
        align::fit(anchors, extent, slot, docked, align::Insets { left: side, top: top + side, right: side, bottom })
    }

    pub(super) fn tour_refit(&mut self) {
        let Some(anchors) = self.tour.as_ref().map(|tour| tour.anchors.clone()) else { return };
        let Some((board, sheet)) = self.tour_extents() else { return };
        let layout = self.tour_layout(&anchors, align::union_extent(&anchors, board, sheet));
        self.apply_layout(&anchors, &layout);
        if let Some(tour) = self.tour.as_mut() {
            tour.layout = layout;
            tour.sized = self.ui.window_size;
            tour.reveal = None;
        }
    }

    #[cfg(test)]
    pub(in crate::shell) fn tour_commit_repair(&mut self) {
        self.tour_observe();
        self.tour_route_from_r1(true);
        self.tour_preview_to_d1();
        self.tour_connect_to_d1();
    }

}

pub(super) fn poll(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    let entered = s.tour_entry_poll(now);
    if s.tour.is_none() {
        return entered;
    }
    if s.tour.as_ref().is_some_and(|tour| tour.agent_intro)
        && (s.ui.view != View::Board || s.tools.active.is_some() || s.checks.running.is_some())
    {
        s.end_agent_intro();
    }
    if s.tour.as_ref().is_some_and(|tour| tour.sized != s.ui.window_size) {
        s.tour_refit();
    }
    if s.net.is_none() && s.tools.active.is_none() {
        s.tour_highlight();
    }
    s.tour_observe();
    if s.tour.as_ref().is_some_and(|tour| !tour.completed) && view::phase(s) == view::Phase::Done {
        if let Some(tour) = s.tour.as_mut() {
            tour.completed = true;
        }
        s.tour_completed();
    }
    let playing = s.tour.as_ref().is_some_and(|tour| tour.reveal.as_ref().is_some_and(|reveal| !reveal.finished(now)));
    if s.ui.view == View::Board && !playing && s.tour.as_ref().is_some_and(|tour| !tour.checks_shown) {
        if let Some(tour) = s.tour.as_mut() {
            tour.checks_shown = true;
        }
        if !dock::checks_open(s) {
            dock::toggle_checks(s);
        }
    }
    let proving = s.ui.view == View::Board && matches!(view::phase(s), view::Phase::Prove | view::Phase::Verify);
    let entering = s.tour.as_mut().is_some_and(|tour| !std::mem::replace(&mut tour.proving, proving) && proving);
    if entering {
        if !dock::checks_open(s) {
            dock::toggle_checks(s);
        }
        if s.tour.as_ref().is_some_and(|tour| tour.review.is_some()) {
            tx.focus_when_shown("checks-run", tx.by_keys());
        }
    }
    let connected = s.tour_facts().is_some_and(|facts| facts.armed && !facts.routing && facts.link == facts::Link::Joined);
    if connected {
        super::tools::selection_tool(s);
    }
    let Some(tour) = s.tour.as_mut() else { return connected | entered };
    let Some(reveal) = tour.reveal.as_mut() else { return connected | entered };
    let started = *reveal.started.get_or_insert(now);
    tx.wake_at(started + f64::from(crate::theme::motion::TOUR_REVEAL_SECS) + 0.01);
    if reveal.stalled(now) || reveal.finished(now) || crate::theme::motion::reduced() || s.ui.view != View::Board {
        tour.reveal = None;
    }
    true
}
