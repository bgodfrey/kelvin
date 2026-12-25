use rune::{Cursor, El, LineCap, Shadow, Shape, canvas, el, row, text};

use super::super::{State, View, agentbar, dock, keymap::Action};
use super::review::Review;
use crate::theme::{motion, radius, space, step, stroke, text as ty};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::shell) enum Cue {
    Ask,
    Send,
    Summary,
    Segment,
    Eye,
    Search,
    Board,
    Checks,
    Finding(u32),
    Run,
}

impl State {
    pub(in crate::shell) fn review_cue(&self) -> Option<Cue> {
        let tour = self.tour.as_ref()?;
        if self.ui.view != View::Board || !self.reviewing_sample() || self.proposal_stale() {
            return None;
        }
        if agentbar::preview_hidden(self) {
            return Some(Cue::Eye);
        }
        if tour.compared {
            return None;
        }
        Some(match tour.review? {
            Review::Route if self.agent_bar.edit_at == 0 && !agentbar::edits_open(self) => Cue::Summary,
            Review::Route if self.agent_bar.edit_at == 0 => Cue::Segment,
            _ => Cue::Eye,
        })
    }
}

impl Cue {
    pub(in crate::shell) fn mark(self, s: &State) -> Option<El> {
        if s.tour.is_none() || s.ui.palette_open {
            return None;
        }
        let active = match self {
            Self::Ask => s.tour_agent_intro() && !s.agent_bar.open,
            Self::Send => s.tour_agent_intro() && s.agent_bar.open,
            Self::Summary | Self::Segment | Self::Eye => s.review_cue() == Some(self),
            Self::Search => s.tour_search_primary(),
            Self::Board => s.ui.view == View::Schematic && !s.tour_search_primary(),
            Self::Checks => !dock::checks_open(s) && s.tour_run_primary(),
            Self::Finding(id) => s.ui.selected_violation.is_none()
                && super::view::phase(s) == super::view::Phase::Locate
                && s.checks.node(id).is_some_and(|node| s.tour.as_ref().is_some_and(|t| {
                    t.anchors.pads.iter().all(|pad| node.items.iter().any(|(item, _)| item == pad))
                })),
            Self::Run => s.checks.running.is_none() && s.tour_run_primary(),
        };
        if !active {
            return None;
        }
        let c = &s.theme.c;
        let edge = if matches!(self, Self::Segment | Self::Finding(_)) { 0.0 } else { -step::HALF };
        let mut ring = el().key("tour-cue").pin(Some(edge), Some(edge), Some(edge), Some(edge))
            .radius(if matches!(self, Self::Ask | Self::Send | Self::Summary | Self::Eye) { radius::FULL } else { radius::CHIP })
            .border(stroke::RING, c.accent)
            .fill(c.accent.alpha(0.07))
            .transition(motion::at_once()).inert().a11y_hidden();
        if matches!(self, Self::Summary | Self::Ask | Self::Send) || (self == Self::Run && s.ui.selected_violation.is_none()) {
            let mut arrow = Shape::new();
            for (width, color) in [(6.0, c.panel), (3.0, c.accent)] {
                for end in [[10.0, 3.0], [3.0, 12.0], [17.0, 12.0]] {
                    arrow = arrow.line([10.0, 19.0], end, width, LineCap::Round, color);
                }
            }
            ring = ring.child(row().pin(Some(0.0), Some(-28.0), Some(0.0), None).justify_center()
                .child(canvas(arrow).size(20.0, 22.0)));
        }
        Some(ring)
    }
}

pub(super) fn shortcut(s: &State, action: Action) -> El {
    let c = &s.theme.c;
    let (id, name) = if action == Action::AgentBar { ("tour-agent", "agent bar") } else { ("tour-search", "Search") };
    let caps = s.keymap.caps(action);
    let label = if caps.is_empty() { format!("Open {name}") } else { format!("Open {name}, {}", caps.join(" ")) };
    let mut button = row().key(id).items_center().gap(step::S1H)
        .label(label).role("button").focusable(true).autofocus().cursor(Cursor::Pointer)
        .radius(radius::CHIP).hover(c.hover).press(c.pressed).focus_ring(stroke::RING, step::S1, c.focus_ring)
        .help(format!("Open {name}")).help_keys(&caps)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.run(action);
        });
    for key in if caps.is_empty() { vec![format!("Open {name}")] } else { caps } {
        let font = if key.chars().count() == 1 { ty::TITLE } else { ty::HEADING };
        button = button.child(el().h(space::CONTROL + step::S1).min_w(space::CONTROL + step::S1)
            .px(step::S2).center().radius(radius::CHIP).fill(c.overlay)
            .border(1.0, c.edge)
            .box_shadow(Shadow { y: step::HALF, color: c.ink.alpha(0.2), ..Shadow::default() })
            .child(text(key).font(font).color(c.ink)).a11y_hidden());
    }
    button
}
