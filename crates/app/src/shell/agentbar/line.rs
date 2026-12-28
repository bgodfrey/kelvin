use super::super::State;
use super::super::open::Opening;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Off,
    Ask,
    Working,
    Review,
    NoProject,
    Opening,
    NoAgent,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Facts {
    pub ai: bool,
    pub first_run: bool,
    pub proposal: bool,
    pub open: bool,
    pub project: bool,
    pub loading: bool,
    pub agents: bool,
    pub running: bool,
}

fn facts(s: &State) -> Facts {
    Facts {
        ai: crate::ai_switch::on(s),
        first_run: s.first_run.is_some(),
        proposal: s.doc.agent.proposal.is_some(),
        open: s.agent_bar.open,
        project: s.engine.is_some() || s.first_run.is_some() || super::tasks::shown(s),
        loading: matches!(s.opening, Opening::Loading { .. }),
        agents: !s.agent_bar.agents.is_empty(),
        running: s.agent_bar.busy(),
    }
}

pub(super) fn line_of(f: Facts) -> Line {
    if f.ai && f.proposal {
        return Line::Review;
    }
    if !f.open || (!f.ai && !f.first_run) {
        return Line::Off;
    }
    match (f.project, f.loading, f.agents, f.running) {
        (false, true, _, _) => Line::Opening,
        (false, false, _, _) => Line::NoProject,
        (true, _, false, _) => Line::NoAgent,
        (true, _, true, true) => Line::Working,
        (true, _, true, false) => Line::Ask,
    }
}

pub(super) fn of(s: &State) -> Line {
    if s.reviewing_sample() { return Line::Review; }
    if s.tour_agent_intro() && s.agent_bar.open { return Line::Ask; }
    line_of(facts(s))
}

pub(super) fn mode_menu_blocked(s: &State) -> Option<&'static str> {
    match line_of(Facts { open: true, ..facts(s) }) {
        Line::Ask => None,
        Line::Review => Some("Finish reviewing the agent's edits first."),
        Line::Working => Some("Wait for the agent to finish its run."),
        Line::NoAgent => Some("No agent is connected."),
        Line::NoProject | Line::Opening => Some("Open a project first."),
        Line::Off => Some("AI is off. Turn it on first."),
    }
}
