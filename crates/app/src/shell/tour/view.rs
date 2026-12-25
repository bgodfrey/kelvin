use kelvin_engine::geom::V2;
use rune::{Cursor, El, LineCap, Shape, canvas, col, el, row, text};

use super::super::chrome::{self, Weight};
use super::super::frame::Frame;
use super::super::keymap::Action;
use super::super::{BOARD, SHEET, State, View, agentbar, stage};
use super::facts::{self, Check, Link};
use super::review::Review;
use super::reveal::{self, Reveal};
use crate::theme::{motion, radius, space, step, text as ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Agent,
    Request,
    Drawing,
    Probe,
    Review,
    Return,
    Declined,
    Cleanup,
    Verify,
    Search,
    Gap,
    Locate,
    Armed,
    Routing,
    Prove,
    Remaining,
    Done,
    Unexpected,
    Unknown,
}

pub(super) fn phase(s: &State) -> Phase {
    if s.tour_agent_intro() {
        return if s.agent_bar.open { Phase::Request } else { Phase::Agent };
    }
    if s.tour.as_ref().is_some_and(|tour| tour.review.is_some()) {
        if s.ui.view == View::Schematic {
            return Phase::Return;
        }
        if s.reviewing_sample() || s.agents.proposing.is_some() {
            return Phase::Review;
        }
        if let Some(facts) = s.tour_facts().filter(|f| !f.routing && !f.armed) {
            return match facts.link {
                Link::Open => Phase::Declined,
                Link::Unknown => Phase::Unknown,
                Link::Joined if s.tour_detour() => Phase::Cleanup,
                Link::Joined => match facts.check {
                    Check::Fresh { errors: 0, warnings: 0 } => Phase::Done,
                    Check::Fresh { .. } => Phase::Remaining,
                    _ => Phase::Verify,
                }
            };
        }
    }
    if s.ui.view == View::Schematic && (!s.selected.is_empty() || s.tour.as_ref().is_some_and(|t| t.checks_shown)) {
        return Phase::Probe;
    }
    let Some(facts) = s.tour_facts().filter(|_| s.ui.view == View::Board) else { return Phase::Drawing };
    match (facts.link, facts.routing, facts.armed, facts.check) {
        (_, true, ..) => Phase::Routing,
        (_, _, true, ..) => Phase::Armed,
        (Link::Unknown, ..) => Phase::Unknown,
        (Link::Joined, _, _, Check::Fresh { errors: 0, warnings: 0 }) if facts.seen => Phase::Done,
        (Link::Joined, _, _, Check::Fresh { errors: 0, warnings: 0 }) => Phase::Unexpected,
        (Link::Joined, _, _, Check::Fresh { .. }) => Phase::Remaining,
        (Link::Joined, ..) => Phase::Prove,
        (Link::Open, _, _, Check::Never) => Phase::Search,
        (Link::Open, _, _, Check::Fresh { .. }) if facts.expected => Phase::Locate,
        (Link::Open, _, _, Check::Fresh { .. }) => Phase::Unexpected,
        (Link::Open, ..) => Phase::Gap,
    }
}

fn lesson(s: &State, phase: Phase) -> (usize, &'static str, &'static str) {
    match phase {
        Phase::Agent => (1, "Open the agent bar", "Click the sparkle in the bottom toolbar or use the shortcut to request a route."),
        Phase::Request => (1, "Preview a route in Review mode", "Press Return or click the arrow. This local example shows the edits before you accept them."),
        Phase::Drawing => (1, "Find a part across views", "Open Search and type @R1. Select the symbol to follow it into the layout."),
        Phase::Probe if s.selected.is_empty() => (1, "Follow a net across views", "Return to Board to see the same net highlighted in the layout."),
        Phase::Probe => (1, "Follow the selection to the board", "Switch to Board to locate the footprint. Checks opens beside the layout."),
        Phase::Return => (if s.tour_detour() { 3 } else { 2 }, "Cross-probe the same net", "Kelvin keeps the net highlighted across views. Switch back to Board to continue."),
        Phase::Review if s.tour.as_ref().and_then(|t| t.review) == Some(Review::Optimize) => (3, "Compare the copper", ""),
        Phase::Review if s.tour.as_ref().is_some_and(|tour| tour.compared) => (2, "Decide on the batch", ""),
        Phase::Review if agentbar::edits_open(s) || s.review_cue() == Some(super::Cue::Eye) => (2, "Inspect edits in place", ""),
        Phase::Review if s.ui.ai => (2, "Review an agent’s routing proposal", ""),
        Phase::Review => (2, "Review a routing proposal", ""),
        Phase::Declined => (2, "The net is still open", "Replay the local proposal or route the same net from a finding in Checks."),
        Phase::Cleanup => (3, "Optimize the route", ""),
        Phase::Verify => (4, "Check the whole board", ""),
        Phase::Done if s.tour.as_ref().is_some_and(|tour| tour.review.is_some()) => (4, "No errors or warnings", ""),
        Phase::Search => (2, "Find the open connection", "Type drc in Search and run Design Rules Checker. Results appear beside the layout."),
        Phase::Gap => (2, "Refresh the findings", "Choose Run DRC in Checks to see what changed."),
        Phase::Locate if s.ui.selected_violation.is_none() && super::super::dock::checks_open(s) =>
            (3, "Locate a finding on the board", "Select the missing connection in Checks to see both pads, or start routing from R1."),
        Phase::Locate if s.tour.as_ref().is_some_and(|tour| tour.keyboard) => (3, "Route from Checks", "Route from R1 picks up the net at the flagged pad. The finding stays open for comparison."),
        Phase::Locate => (3, "Keep the finding in view", "Right-click pad 2 on R1 and choose Route. Finish on pad 2 of D1."),
        Phase::Armed => (3, "Route from the finding", "R1.2 → D1.2 · F.Cu"),
        Phase::Routing => (3, "Preview the route", match s.tour_keys() {
            Some(false) => "R1.2 → D1.2 · F.Cu · Preview only",
            Some(true) => "R1.2 → D1.2 · F.Cu · Ready to commit",
            None => "R1.2 → D1.2 · F.Cu · Checks retains the previous result until you rerun DRC.",
        }),
        Phase::Prove => (4, "Compare against the last run", "Checks flags the result as stale after edits. Rerun DRC to update it in place."),
        Phase::Remaining => (4, "Inspect the remaining findings", "Select a finding in Checks to locate it on the board."),
        Phase::Done => (4, "The open connection is resolved", "Checks now shows the new result. Undo the route to see how Kelvin marks an outdated check."),
        Phase::Unexpected if s.tour_facts().is_some_and(|facts| facts.link == Link::Open) =>
            (2, "Check the open net", "The last check missed the gap. Run DRC again."),
        Phase::Unexpected => (3, "Restore the missing connection", "Undo the route and run DRC before placing the track."),
        Phase::Unknown => (3, "Can’t read the net", "Try reading the connection again or leave the tour."),
    }
}

fn progress(s: &State, current: usize, done: bool) -> El {
    let c = &s.theme.c;
    let mut line = Shape::new();
    for index in 1..=4 {
        let x = 6.0 + (index - 1) as f32 * 21.0;
        let ink = if index <= current { c.accent } else { c.ink.alpha(0.26) };
        if index > 1 {
            line = line.line([x - 17.0, 7.0], [x - 4.0, 7.0], 1.5, LineCap::Butt, ink);
        }
        let dot = |size, color, shape: Shape| shape.line([x, 7.0], [x + 0.05, 7.0], size, LineCap::Round, color);
        line = dot(if index == current { 11.0 } else { 8.0 }, ink, line);
        if index > current || (index == current && !done) {
            line = dot(if index == current { 5.0 } else { 4.0 }, c.panel, line);
        }
    }
    canvas(line).size(75.0, 14.0).role("img").label(format!("Step {current} of 4"))
}

fn primary(s: &State, key: &str, label: &str) -> El {
    chrome::button(&s.theme.kit, key, label, Weight::Primary).h(32.0)
}

fn secondary(s: &State, key: &str, label: &str) -> El {
    chrome::button(&s.theme.kit, key, label, Weight::Secondary).h(28.0)
}

fn cancel_route(s: &State) -> El {
    secondary(s, "tour-cancel-route", "Cancel route").on_press_tx(|s: &mut State, tx| {
        tx.instant();
        super::super::tools::selection_tool(s);
    })
}

fn undo(s: &State) -> El {
    secondary(s, "tour-undo", "Undo").on_press_tx(|s: &mut State, tx| {
        tx.instant();
        s.run(Action::Undo);
        tx.focus_when_shown("checks-run", tx.by_keys());
    })
}

pub(super) fn run_is_primary(s: &State) -> bool {
    matches!(phase(s), Phase::Gap | Phase::Prove | Phase::Verify | Phase::Remaining | Phase::Unexpected)
}

pub(super) fn search_is_primary(s: &State) -> bool {
    matches!(phase(s), Phase::Drawing | Phase::Search | Phase::Cleanup)
}

pub(in crate::shell) fn review(s: &mut State, tx: &mut rune::Tx) {
    tx.instant();
    s.review_sample(Review::Route);
    tx.focus_when_shown("agent-summary", tx.by_keys());
}

fn action(s: &State, phase: Phase) -> Vec<El> {
    match (phase, s.tour_keys()) {
        (Phase::Agent, _) => vec![
            super::cue::shortcut(s, Action::AgentBar),
            el().w(1.0).h(space::DIVIDER_H).mx(step::S1).fill(s.theme.c.rule).a11y_hidden(),
            secondary(s, "tour-layout", "Layout tour").on_press_tx(|s: &mut State, tx| {
                tx.instant();
                s.end_agent_intro();
                s.set_view(View::Schematic);
                tx.focus_when_shown("tour-search", tx.by_keys());
            }),
        ],
        (Phase::Request, _) => vec![secondary(s, "tour-close-agent", "Close bar").on_press(|s: &mut State| agentbar::close(s))],
        (Phase::Drawing, _) => vec![
            super::cue::shortcut(s, Action::Palette),
            el().w(1.0).h(space::DIVIDER_H).mx(step::S1).fill(s.theme.c.rule).a11y_hidden(),
            secondary(s, "tour-review", "Review & optimize").on_press_tx(review),
        ],
        (Phase::Declined, _) => vec![
            primary(s, "tour-review", "Review again").autofocus().on_press_tx(review),
            secondary(s, "tour-show-board", "Route manually").on_press_tx(|s: &mut State, tx| {
                if let Some(tour) = s.tour.as_mut() {
                    tour.review = None;
                    tour.checks_shown = false;
                }
                tx.instant();
                s.tour_show_board(tx.by_keys());
                tx.focus_when_shown("search", tx.by_keys());
            }),
        ],
        (Phase::Probe | Phase::Return, _) => vec![chrome::button_caps(&s.theme.kit, &s.theme.c, "tour-return-board", "Board", s.keymap.caps(Action::ViewBoard), Weight::Primary)
            .autofocus().on_press_tx(|s: &mut State, tx| {
                s.tour_show_board(tx.by_keys());
                tx.focus_when_shown("search", tx.by_keys());
            })],
        (Phase::Cleanup | Phase::Search, _) => vec![super::cue::shortcut(s, Action::Palette)],
        (Phase::Verify, _) => vec![undo(s)],
        (Phase::Locate, _) => vec![primary(s, "tour-route-from", "Route from R1").label("Route from R1, pad 2").autofocus().on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.tour_route_from_r1(tx.by_keys());
        })],
        (Phase::Routing, Some(false)) => vec![
            primary(s, "tour-preview", "Preview to D1").label("Preview the track to D1, pad 2").autofocus().on_press_tx(|s: &mut State, tx| {
                tx.instant();
                s.tour_preview_to_d1();
            }),
            cancel_route(s),
        ],
        (Phase::Routing, Some(true)) if s.tour_preview_ready() => vec![
            primary(s, "tour-connect", "Connect to D1").label("Connect the track to D1, pad 2").autofocus().on_press_tx(|s: &mut State, tx| {
                tx.instant();
                s.tour_connect_to_d1();
                tx.focus_when_shown("checks-run", true);
            }),
            cancel_route(s),
        ],
        (Phase::Routing, Some(true)) => vec![chrome::button_if(&s.theme.kit, "tour-connect-wait", "Connect to D1", Weight::Primary, false).h(32.0), cancel_route(s)],
        (Phase::Armed | Phase::Routing, _) => vec![cancel_route(s)],
        (Phase::Prove, _) => vec![undo(s)],
        (Phase::Unexpected, _) if s.tour_facts().is_some_and(|facts| facts.link == Link::Joined) => vec![primary(s, "tour-undo-gap", "Undo").autofocus().on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.run(Action::Undo);
            tx.focus_when_shown("checks-run", tx.by_keys());
        })],
        (Phase::Done, _) => vec![
            primary(s, "tour-back", &s.tour_back_label()).autofocus().on_press_tx(|s: &mut State, tx| {
                tx.instant();
                s.tour_leaves(tx);
            }),
            undo(s),
        ],
        (Phase::Unknown, _) => vec![primary(s, "tour-retry", "Try again").autofocus().on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.tour_retry();
        })],
        _ => Vec::new(),
    }
}

pub fn margin(s: &State, frame: &Frame) -> Option<El> {
    if s.tour.is_none() {
        return super::entry::line(s, frame);
    }
    if s.ui.palette_open || !matches!(s.ui.view, View::Schematic | View::Board) {
        return None;
    }
    let phase = phase(s);
    let c = &s.theme.c;
    let (number, heading, instruction) = lesson(s, phase);
    let words = s.tour_noted().map_or_else(|| match phase {
        Phase::Review => s.sample_status(),
        Phase::Verify | Phase::Cleanup => s.copper_status(),
        Phase::Done if s.tour.as_ref().is_some_and(|tour| tour.review.is_some()) => s.copper_status(),
        _ => instruction.to_owned(),
    }, |note| {
        match s.tour.as_ref().and_then(|tour| tour.slip.as_ref()) {
            Some(slip) => format!("{slip} {}", note.words()),
            None => note.words().to_owned(),
        }
    });
    let width = (frame.focus_rect(s)[2] - step::S6).min(644.0);
    let heading = row().gap(step::S3).items_center()
        .child(progress(s, number, phase == Phase::Done))
        .child(text(heading).font(ty::HEADING).color(c.ink).wrap());
    let agent_keys = (phase == Phase::Done && s.ui.ai && s.tour_noted().is_none() && s.tour.as_ref()?.review.is_some())
        .then(|| s.keymap.caps(Action::AgentBar)).filter(|keys| !keys.is_empty());
    let message = text(words).font(ty::BODY).color(c.ink_muted).wrap();
    let copy = col().min_w(0.0).grow(1.0).gap(step::S1)
        .child(heading)
        .child(match agent_keys {
            Some(keys) => row().items_center().gap(step::S2).role("group").label(format!("Agent bar, {}", keys.join(" ")))
                .child(chrome::caps(c, &keys)).child(message.min_w(0.0).grow(1.0)),
            None => message,
        });
    let buttons = action(s, phase);
    let actions = (!buttons.is_empty()).then(|| row().gap(step::S2).items_center().children(buttons));
    let layout = if width < 520.0 { col().items_start() } else { row().items_center() };
    let guide = chrome::surface(c).key(format!("tour-margin-{phase:?}"))
        .role("group").label(format!("Kelvin tour, step {number} of 4"))
        .w(width).px(step::S4).py(step::S3).transition(motion::at_once())
        .child(layout.gap(step::S4).child(copy).children(actions));
    let left = ((frame.focus_rect(s)[2] - width) * 0.5).round();
    Some(frame.pin_in_focus(s, guide, Some(step::S3), None, None, Some(left)))
}

pub fn reveal_stage(s: &State, frame: &Frame, scale: f32) -> Option<El> {
    let reveal = s.tour.as_ref()?.reveal;
    let warm = reveal.is_none();
    if warm && s.ui.view != View::Schematic {
        return None;
    }
    let [_, _, width, height] = frame.free();
    let edge = reveal.map_or(1.0 / scale, |reveal| (reveal.edge(s.ui.now, width) * scale).round() / scale);
    let under = stage::slot(s, SHEET).pin(Some(0.0), Some(0.0), None, None).size(width, height);
    let under = if warm { under.secondary_on_down(stage::menu_on_press(s)) } else { under.inert() };
    let over = stage::slot(s, BOARD).pin(Some(0.0), Some(0.0), None, None).size(width, height);
    let over = if warm { over.inert() } else { over.secondary_on_down(stage::menu_on_press(s)) };
    let grids = |view| (!warm).then(|| super::super::tools::grid_of(s, view)).flatten();
    let clip = el().key("tour-reveal").pin(Some(0.0), Some(0.0), None, Some(0.0)).w(edge).clip_rounded(0.0).transition(motion::at_once()).child(over).children(grids(View::Board));
    Some(el().key("tour-stage").w_full().h_full().transition(motion::at_once()).child(under).children(grids(View::Schematic)).child(clip))
}

pub fn title(s: &State, room: f32) -> El {
    let c = &s.theme.c;
    let edited = super::super::hud::unsaved(s);
    let compact = s.ui.window_size[0] < super::super::titlebar::NARROW;
    row()
        .key("tour-title")
        .h(space::ROW_H)
        .max_w(room)
        .gap(8.0)
        .items_center()
        .child(text(if compact { "Tour · Local example" } else if s.tour.as_ref().is_some_and(|t| t.agent_intro || t.review.is_some()) { "Tour · Routing review" } else { "Tour · Board layout" }).font(ty::BODY_STRONG).color(c.ink))
        .children((!compact).then(|| text("Temporary copy").font(ty::BODY).color(c.ink_muted)))
        .children(edited.then(|| text("Edited").font(ty::BODY).color(c.ink_muted)))
}

fn leave_el(s: &State, key: &str) -> El {
    let c = &s.theme.c;
    row()
        .key(key)
        .h(space::ROW_H)
        .px(step::S2H)
        .items_center()
        .radius(radius::CHIP)
        .role("button")
        .label("Leave tour")
        .help("Leave the tour and go back to your work")
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.tour_leaves(tx);
        })
        .child(text("Leave tour").font(ty::BODY_MEDIUM).color(c.ink))
}

pub fn leave_button(s: &State) -> Option<El> {
    s.tour.as_ref()?;
    Some(leave_el(s, "tour-leave").opacity(if s.ui.palette_open { 0.0 } else { 1.0 }))
}

pub fn leave_over(s: &State) -> Option<El> {
    s.tour.as_ref().filter(|_| s.ui.palette_open)?;
    Some(leave_el(s, "tour-leave-over").pin(None, Some((super::super::frame::BAR_H - space::ROW_H) / 2.0), Some(space::EDGE), None))
}

impl State {
    pub(in crate::shell) fn tour_show_board(&mut self, by_keys: bool) {
        let from = self.ui.view;
        self.set_view(View::Board);
        self.tour_highlight();
        let [_, _, width, _] = Frame::of(self, self.ui.window_size).free();
        let ready = self.ui.habits.smooth_motion && self.canvases[BOARD].drawn_whole;
        let Some(tour) = self.tour.as_mut() else { return };
        let middle = (tour.layout.window[0][0] + tour.layout.window[1][0]) as f32 / 2.0;
        if from == View::Schematic && !by_keys && ready && !tour.revealed && !crate::theme::motion::reduced() && reveal::middle_is_safe(middle, width) {
            tour.reveal = Some(Reveal::new(middle));
            tour.revealed = true;
        }
    }

    pub(in crate::shell) fn tour_revealing(&self) -> bool {
        self.tour.as_ref().is_some_and(|tour| tour.reveal.is_some())
    }

    pub(super) fn tour_highlight(&mut self) {
        if let Some(code) = self.doc.nets.iter().find(|net| net.name == facts::NET).map(|net| net.code) {
            self.set_net(Some(code));
        }
    }

    pub(super) fn tour_route_from_r1(&mut self, by_keys: bool) {
        let held = self.ui.pointer;
        let Some(tour) = self.tour.as_mut() else { return };
        tour.note = None;
        tour.keys = by_keys.then_some(false);
        tour.held = held.filter(|_| by_keys);
        let pad = tour.anchors.pads[0];
        super::super::tools::route::route_from_pad(self, pad);
    }

    pub(in crate::shell) fn tour_keyboard_holds(&mut self, point: [f32; 2]) -> bool {
        let Some(tour) = self.tour.as_mut().filter(|tour| tour.keys.is_some()) else { return false };
        let held = *tour.held.get_or_insert(point);
        if (point[0] - held[0]).hypot(point[1] - held[1]) < 4.0 {
            return true;
        }
        self.tour_pointer_takes_over();
        false
    }

    pub(in crate::shell) fn tour_keyboard_owns(&self) -> bool {
        self.tour.as_ref().is_some_and(|tour| tour.keys.is_some())
    }

    pub(in crate::shell) fn tour_pointer_takes_over(&mut self) {
        if let Some(tour) = self.tour.as_mut() {
            (tour.keys, tour.held, tour.keyboard, tour.reveal) = (None, None, false, None);
        }
    }

    pub(super) fn tour_keys(&self) -> Option<bool> {
        let tour = self.tour.as_ref()?;
        self.tour_facts().filter(|facts| facts.routing)?;
        tour.keys
    }

    pub(super) fn tour_preview_to_d1(&mut self) {
        let Some(tour) = self.tour.as_ref() else { return };
        let target = tour.anchors.board[1];
        if super::super::tools::route::tour_move_to(self, V2::new(target[0] as i32, target[1] as i32))
            && let Some(tour) = self.tour.as_mut()
        {
            tour.keys = Some(true);
        }
    }

    pub(super) fn tour_preview_ready(&self) -> bool {
        let Some(tour) = self.tour.as_ref() else { return false };
        let target = tour.anchors.board[1];
        super::super::tools::route::tour_head_at(self, V2::new(target[0] as i32, target[1] as i32))
    }

    pub(super) fn tour_connect_to_d1(&mut self) {
        let Some(tour) = self.tour.as_ref() else { return };
        let target = tour.anchors.board[1];
        super::super::tools::route::tour_fix_at(self, V2::new(target[0] as i32, target[1] as i32));
    }

    pub(super) fn tour_retry(&mut self) {
        if let Some(tour) = self.tour.as_mut() {
            tour.edge.retry();
            tour.note = None;
        }
    }

    pub(in crate::shell) fn tour_run_primary(&self) -> bool {
        self.tour.is_some() && run_is_primary(self)
    }

    pub(in crate::shell) fn tour_search_primary(&self) -> bool {
        self.tour.is_some() && search_is_primary(self)
    }

    pub(super) fn tour_back_label(&self) -> String {
        match self.tour.as_ref().map(|tour| tour.origin.doc.project.as_str()) {
            Some(project) if !project.is_empty() => format!("Back to {project}"),
            _ => "Back to projects".to_owned(),
        }
    }
}
