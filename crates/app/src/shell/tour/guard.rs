use super::super::feedback::Kind;
use super::super::keymap::Action;
use rune::{Key, KeyEvent};

use super::super::{State, modal_open};

fn permits(a: Action) -> bool {
    matches!(
        a,
        Action::Palette
            | Action::ToggleChecks
            | Action::RunDrc
            | Action::CancelCheck
            | Action::PrevMarker
            | Action::NextMarker
            | Action::ViewBoard
            | Action::ViewSchematic
            | Action::ClearSelection
            | Action::UnselectAll
            | Action::SelectionTool
            | Action::Undo
            | Action::Redo
            | Action::ZoomSelection
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ZoomRedraw
            | Action::PanUp
            | Action::PanDown
            | Action::PanLeft
            | Action::PanRight
            | Action::CursorStep(..)
            | Action::CursorClick
            | Action::RouteSingleTrack
            | Action::RouteCancelItem
            | Action::RouteUndoSegment
            | Action::RouteSwitchPosture
            | Action::RouteCornerNext
            | Action::RouteCorner45
            | Action::RouteCorner90
            | Action::RouteCornerArc45
            | Action::RouteCornerArc90
            | Action::RouteModeShove
            | Action::RouteModeHug
            | Action::RouteModeWalkaround
            | Action::RouteModeHighlight
            | Action::RouteModeCycle
    )
}

impl State {
    pub(in crate::shell) fn tour_refuses(&mut self, a: Action) -> bool {
        let Some(tour) = self.tour.as_mut() else { return false };
        tour.reveal = None;
        if matches!(a, Action::ZoomFit | Action::ZoomFitObjects) {
            self.tour_refit();
            return true;
        }
        if a == Action::AgentBar && self.tour_agent_intro() { return false; }
        if self.reviewing_sample() && matches!(a, Action::AcceptProposal | Action::RejectProposal) {
            return false;
        }
        if permits(a) {
            return false;
        }
        let words = match self.keymap.binds.iter().find(|bind| bind.action == a) {
            Some(bind) => format!("Leave the tour to {}.", self.tr(&bind.name)),
            None => "Leave the tour to do that.".to_owned(),
        };
        self.say(Kind::Info, "Practice board", words);
        true
    }
}

impl State {
    pub(crate) fn tour_closed(&mut self) -> bool {
        if self.tour.is_none() {
            return false;
        }
        self.say(Kind::Info, "Practice board", "Leave the tour to do that.");
        true
    }

    pub(in crate::shell) fn tour_escapes(&mut self, ev: &KeyEvent, tx: &mut rune::Tx) -> bool {
        if ev.key == Key::Escape && self.tour_cancel_prep() {
            return true;
        }
        if let Some(tour) = self.tour.as_mut() {
            tour.reveal = None;
            tour.keyboard |= matches!(ev.key, Key::Tab | Key::Enter) && !self.ui.palette_open;
        }
        let at_root = ev.key == Key::Escape
            && self.tour.is_some()
            && !modal_open(self)
            && !self.confirm.is_open()
            && !self.ui.palette_open
            && self.palette.menu.is_none()
            && !self.ui.feedback.history_open
            && self.tools.active.is_none();
        if at_root && self.tour_agent_intro() && self.agent_bar.open {
            super::super::agentbar::close(self);
            tx.focus_when_shown("agent-ask", true);
            return true;
        }
        if at_root {
            self.tour_leaves(tx);
        }
        at_root
    }
}
