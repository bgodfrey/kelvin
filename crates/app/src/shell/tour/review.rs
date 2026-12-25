use kelvin_engine::core::Call;
use kelvin_engine::pcb::drc::describe::track_length;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::json;

use super::super::ghost_diff::Drc;
use super::super::keymap::Action;
use super::super::model::AgentMode;
use super::super::{State, agentbar};
use super::facts::{Check, NET};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Review {
    Route,
    Optimize,
}

impl State {
    pub(super) fn start_agent_intro(&mut self) {
        if !self.ui.ai { return; }
        if let Some(tour) = self.tour.as_mut() {
            tour.agent_intro = true;
            tour.checks_shown = true;
            self.tour_show_board(true);
        }
    }

    pub(crate) fn tour_agent_intro(&self) -> bool {
        self.ui.ai && self.tour.as_ref().is_some_and(|tour| tour.agent_intro)
    }

    pub(super) fn end_agent_intro(&mut self) {
        if let Some(tour) = self.tour.as_mut().filter(|tour| tour.agent_intro) {
            tour.agent_intro = false;
            tour.checks_shown = false;
            agentbar::close(self);
        }
    }

    pub(crate) fn reviewing_sample(&self) -> bool {
        self.tour.as_ref().is_some_and(|tour| tour.review.is_some()) && self.agents.pending.is_some()
    }

    pub(in crate::shell) fn sample_title(&self) -> Option<&'static str> {
        match self.tour.as_ref()?.review? {
            Review::Route => Some("R1 → D1"),
            Review::Optimize => Some("Optimize tracks"),
        }
    }

    pub(in crate::shell) fn sample_edits(&self) -> Option<Vec<String>> {
        if self.tour.as_ref()?.review != Some(Review::Route) { return None; }
        let [a, b] = self.tour_pads()?;
        let bend = (b.x - a.x) / 4;
        let leg = mm((f64::from(bend) * std::f64::consts::SQRT_2).round() as i64);
        Some(vec![format!("R1.2 to first bend · {leg} mm"), format!("Horizontal segment · {} mm", mm(i64::from(b.x - a.x - bend * 2))), format!("Last bend to D1.2 · {leg} mm")])
    }

    pub(super) fn review_sample(&mut self, review: Review) {
        if self.tools.active.is_some() || self.agents.pending.is_some() || self.agents.proposing.is_some() {
            return;
        }
        let Some([a, b]) = self.tour_pads() else { return };
        let calls = match review {
            Review::Route => {
                let bend = (b.x - a.x) / 4;
                let points = [[a.x, a.y], [a.x + bend, a.y + bend], [b.x - bend, b.y + bend], [b.x, b.y]];
                points.windows(2).map(|pair| Call {
                    command: "board.add_track".into(),
                    args: json!({"layer": "F.Cu", "width": 500_000, "start": pair[0], "end": pair[1]}),
                }).collect()
            }
            Review::Optimize => vec![Call { command: "board.optimize_tracks".into(), args: json!({"nets": [NET]}) }],
        };
        self.end_agent_intro();
        let Some(tour) = self.tour.as_mut() else { return };
        tour.review = Some(review);
        tour.compared = false;
        tour.checks_shown = true;
        tour.note = None;
        self.tour_show_board(true);
        self.doc.agent.mode = AgentMode::Review;
        self.agent_bar.edit_at = 0;
        self.agent_bar.preview_off = None;
        let (reply, _) = std::sync::mpsc::channel();
        self.propose(0, calls, None, None, reply.into());
    }

    pub(super) fn tour_copper(&self) -> (usize, i64) {
        let Some(net) = self.doc.nets.iter().find(|net| net.name == NET) else { return (0, 0) };
        let Some(engine) = self.engine.as_ref() else { return (0, 0) };
        let mut length = 0.0;
        let mut count = 0;
        for item in &engine.design().pcb().tracks {
            if let BoardTrack::Track(track) = item && track.net == net.code {
                count += 1;
                length += track_length(track);
            }
        }
        (count, length.round() as i64)
    }

    pub(super) fn tour_detour(&self) -> bool {
        self.tour_pads().is_some_and(|[a, b]| self.tour_copper().1 > i64::from(b.x - a.x))
    }

    pub(super) fn sample_status(&self) -> String {
        if agentbar::preview_hidden(self) {
            return "You’re looking at the original copper. Click the eye again to bring back the proposal.".into();
        }
        let Some(ghost) = &self.agents.ghost else { return "Building the preview on a copy of the board…".into() };
        match &ghost.drc {
            Drc::Checking => "Checking the proposed copper against the current board…".into(),
            Drc::Delta { new, .. } if !new.is_empty() => format!("{} new DRC findings. Open the review bar for details before you decide.", new.len()),
            Drc::Delta { .. } => match self.review_cue() {
                Some(super::Cue::Summary) => "Open R1 → D1 in the review bar to inspect each segment and check for new DRC violations.".into(),
                Some(super::Cue::Segment) => "Select the horizontal segment in the list. Kelvin highlights just that edit on the board.".into(),
                Some(super::Cue::Eye) if self.tour.as_ref().and_then(|t| t.review) == Some(Review::Optimize) =>
                    "Red marks the tracks to remove. Click the eye in the review bar to compare the original route.".into(),
                Some(super::Cue::Eye) => "Click the eye to hide the entire proposal. The board stays untouched until you accept.".into(),
                _ if self.tour.as_ref().and_then(|t| t.review) == Some(Review::Route) =>
                    "Accept to try Optimize tracks next, or reject to route from Checks. You can undo all three edits together.".into(),
                _ => "Accept to check the full board. Reject keeps the original route.".into(),
            },
            _ => "The local DRC comparison is unavailable. Run a full check after applying the change.".into(),
        }
    }

    pub(super) fn copper_status(&self) -> String {
        let (_, length) = self.tour_copper();
        let current = mm(length);
        if self.tour_pads().is_some_and(|[a, b]| length > i64::from(b.x - a.x)) {
            return format!("Open Search and choose Optimize tracks to preview a shorter path for this {current} mm route.");
        }
        if let Some(facts) = self.tour_facts() && matches!(facts.check, Check::Fresh { errors: 0, warnings: 0 }) {
            if self.ui.ai && !self.keymap.caps(Action::AgentBar).is_empty() {
                return "On your own board, open the agent bar and choose Review to inspect changes before they land.".into();
            }
            return "Find Optimize Tracks in Search. Scope it to named nets or run it across the board. One Undo restores the original routing.".into();
        }
        format!("{current} mm on F.Cu. The preview checked the edited area. Run DRC in Checks for the whole board.")
    }
}

fn mm(nm: i64) -> String {
    kelvin_engine::plot::fmt::fixed(nm as f64 / 1e6, 2)
}
