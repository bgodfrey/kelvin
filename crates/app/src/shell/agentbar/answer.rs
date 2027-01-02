use rune::{El, ScrollSpec, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::super::State;
use super::super::agent::presence_dot;
use super::super::chrome::{Cut, Weight, button_caps, chat_markdown};
use super::menus::card;
use super::store::{Outcome, Turn};
use super::view::soft;
use super::{new_conversation, retry};
use crate::theme::{Colors, radius, size, space, text as ty};

const SHOWN_TURNS: usize = 3;
const REPLY_LINES: usize = 8;
const SHOWN_STEPS: usize = 6;
const SPEAKER: f32 = 64.0;
const INDENT: f32 = SPEAKER + 8.0;
const TURN_GAP: f32 = 14.0;
pub(super) const HISTORY_W: f32 = 560.0;
const HISTORY_CHROME: f32 = 90.0;

fn step_row(c: &Colors, key: String, words: &str, current: bool) -> El {
    let mark = if current { el().w(14.0).h(16.0).items_center().justify_center().child(presence_dot(c, true)) } else { el().w(14.0).h(16.0).items_center().justify_center().child(icon(&glyphs::CHECK_SMALL, 14.0).color(c.ink_muted)) };
    row().key(key).gap(8.0).items_center().child(mark).child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted).max_lines(1).shrink())
}

fn turn_view(s: &State, k: usize, turn: &Turn, last: bool) -> El {
    let c = &s.theme.c;
    let running = turn.outcome == Outcome::Running;
    let hidden = turn.steps.len().saturating_sub(SHOWN_STEPS);
    let steps = col().gap(crate::theme::step::HALF).children((hidden > 0).then(|| text(format!("{hidden} earlier steps")).font(ty::LABEL).color(c.ink_muted).pl(crate::theme::step::S3H + crate::theme::step::S2))).children(
        turn.steps.iter().enumerate().skip(hidden).map(|(n, words)| step_row(c, format!("agent-step-{k}-{n}"), words, running && last && n + 1 == turn.steps.len())),
    );
    let thinking = running && turn.steps.is_empty() && turn.reply.is_empty();
    let answer = match &turn.outcome {
        Outcome::Failed(cause) => Some(text(format!("{} stopped with an error: {cause}", turn.agent)).font(ty::BODY).color(c.error).wrap().max_lines(REPLY_LINES)),
        Outcome::Stopped if turn.reply.is_empty() => Some(text("Stopped. The design is as the accepted proposals left it.").font(ty::BODY).color(c.ink_muted).wrap()),
        _ if thinking => Some(text(format!("{} is reading the design\u{2026}", turn.agent)).font(ty::BODY).color(c.ink).wrap()),
        _ if turn.reply.is_empty() => None,
        _ => {
            let style = super::chat::reply_style(s, false).text(if running { c.ink_muted } else { c.ink });
            Some(chat_markdown(format!("history-reply-{k}"), &turn.reply, &style).grow(1.0))
        }
    };
    col().key(format!("agent-turn-{k}"))
        .gap(crate::theme::step::S1H)
        .child(row().gap(8.0).items_start().child(text("You").font(ty::LABEL_STRONG).color(c.ink_muted).w(SPEAKER).min_w(SPEAKER).pt(crate::theme::step::HALF)).child(
            col().min_w(0.0).shrink().gap(crate::theme::step::S1H)
                .children(super::gallery::strip(s, k, turn))
                .children((!turn.prompt.is_empty() || turn.attachments.is_empty()).then(|| text(turn.shown()).font(ty::BODY_MEDIUM).color(c.ink).wrap().max_lines(4)))))
        .children((!turn.steps.is_empty()).then(|| steps.pl(INDENT)))
        .children(answer.map(|answer| row().gap(8.0).items_start().child(Cut::Middle.text(&turn.agent).font(ty::LABEL_STRONG).color(c.ink_muted).max_lines(1).w(SPEAKER).min_w(SPEAKER).pt(crate::theme::step::HALF)).child(answer.shrink())))
        .children(super::save::view(s, k, turn).map(|save| save.pl(INDENT)))
}

pub(super) fn history(s: &State, width: f32, room: f32) -> El {
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let turns = &bar.history.active.turns;
    let earlier = turns.len().saturating_sub(SHOWN_TURNS);
    let failed_last = turns.last().is_some_and(|turn| matches!(turn.outcome, Outcome::Failed(_) | Outcome::Stopped));
    let header = row()
        .gap(8.0)
        .items_center()
        .child(soft(c, "history-chat-open", "Open full chat in the sidebar").gap(crate::theme::step::S1H).px(crate::theme::step::S1H).h(24.0)
            .child(icon(&super::glyph::CHAT, 16.0).color(c.ink_muted))
            .child(text("Full chat").font(ty::LABEL_STRONG).color(c.ink))
            .on_press(|s: &mut State| super::chat::move_to(s, true)))
        .child(spacer())
        .children((failed_last && !bar.busy()).then(|| soft(c, "agent-retry", "Ask the last request again").px(8.0).h(24.0).child(text("Try again").font(ty::LABEL).color(c.ink_muted)).on_press(retry)))
        .children((bar.running.is_none() && !turns.is_empty()).then(|| soft(c, "agent-new", "Start a new conversation").px(8.0).h(24.0).child(text("New conversation").font(ty::LABEL).color(c.ink_muted)).on_press(new_conversation)));
    let body = if turns.is_empty() {
        col().key("agent-turns").child(text("Nothing asked in this project yet.").font(ty::LABEL).color(c.ink_muted))
    } else {
        col()
            .key("agent-turns")
            .max_h((room - HISTORY_CHROME).clamp(size::TRANSCRIPT_REVIEW_MIN_H, size::TRANSCRIPT_H))
            .min_h(0.0)
            .gap(TURN_GAP)
            .scroll(ScrollSpec { stick_bottom: true })
            .scroll_edge_fade(2.0 * space::ROW_PAD)
            .focusable(true)
            .role("region")
            .label("Conversation")
            .children(turns.iter().enumerate().skip(earlier).map(|(k, turn)| turn_view(s, k, turn, k + 1 == turns.len())))
    };
    card(c, "agent-history-card", width.min(HISTORY_W))
        .w(width.min(HISTORY_W))
        .child(col().key("agent-transcript").px(8.0).pt(8.0).pb(8.0).gap(TURN_GAP).child(header).child(body))
}

pub(super) fn problem(s: &State, width: f32) -> Option<El> {
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let retry = bar.journal.problem.is_some();
    let words = bar.journal.problem.as_ref().or(bar.problem.as_ref()).filter(|_| s.engine.is_some() || super::tasks::shown(s))?;
    Some(
        card(c, "agent-problem-card", width.min(HISTORY_W))
            .w(width.min(HISTORY_W))
            .child(
                row().key("agent-problem")
                    .gap(8.0)
                    .items_start()
                    .px(space::ROW_PAD)
                    .py(crate::theme::step::S1H)
                    .child(icon(&glyphs::CIRCLE_X, 14.0).color(c.warning).mt(crate::theme::step::HAIR))
                    .child(text(words).font(ty::LABEL).color(c.ink).wrap().max_lines(4).shrink())
                    .child(button_caps(&s.theme.kit, c, "agent-problem-dismiss", if retry { "Retry" } else { "Dismiss" }, Vec::new(), Weight::Secondary).on_press(move |s: &mut State| {
                        if retry { s.agent_bar.journal.retry(true); } else { s.agent_bar.problem = None; }
                    })),
            )
            .radius(radius::PANEL),
    )
}
