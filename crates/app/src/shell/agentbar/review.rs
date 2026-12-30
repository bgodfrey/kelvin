use kelvin_engine::core::describe;
use rune::{El, ScrollSpec, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::super::State;
use super::super::tour::Cue;
use super::super::attach::Pending;
use super::super::chrome::Cut;
use super::super::ghost_diff::fields::Edit;
use super::super::ghost_diff::{Drc, Ghost};
use super::super::icons;
use super::super::keymap::Action;
use super::super::plugins::Change;
use kelvin_ax::programs::agents::Like;
use super::menus::card;
use super::view::{action_button, action_button_if, divider, mark_icon, pill, soft, SEG_H};
use super::{Menu, toggle_menu, waiting};
use crate::theme::{Colors, radius, text as ty};

mod decision;
pub(in crate::shell) use decision::{accept_or_review, inspector, reset_review, review_marker};

pub(super) const DETAILS_W: f32 = 480.0;
const CAPS_FROM: f32 = 400.0;
const DETAILS_CHROME: f32 = 194.0;
const DETAILS_MAX_H: f32 = 320.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Edits,
    Plugin,
    Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Quiet,
    Warn,
    Bad,
}

pub(super) fn kind(s: &State) -> Kind {
    match s.agents.pending.as_ref().map(|pending| &pending.change) {
        Some(Change::Parked(_)) if !s.agent_bar.reviewing() => Kind::Plugin,
        Some(Change::File(..) | Change::Write) => Kind::Operation,
        _ => Kind::Edits,
    }
}

pub(super) fn like_named(name: &str) -> Option<Like> {
    let lower = name.to_lowercase();
    Like::ALL.into_iter().find(|like| lower.contains(&like.shown().to_lowercase()))
}

fn author_like(s: &State, author: &str) -> Option<Like> {
    s.agent_bar.agents.iter().find(|agent| agent.name == author).map(|agent| agent.like).or_else(|| like_named(author))
}

pub(super) fn edit_lines(s: &State) -> Vec<String> {
    let Some(proposal) = s.doc.agent.proposal.as_ref() else { return Vec::new() };
    if let Some(lines) = s.sample_edits() {
        return lines;
    }
    match s.agents.pending.as_ref().map(|pending| (&pending.change, &pending.asked)) {
        Some((Change::Calls(calls), asked)) => {
            let shown = if asked.len() == calls.len() { asked } else { calls };
            shown.iter().map(|call| describe(std::slice::from_ref(call))).collect()
        }
        _ => proposal.commands.clone(),
    }
}

fn preview_key(pending: &Pending) -> u64 {
    pending.revision.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ pending.session
}

pub fn preview_hidden(s: &State) -> bool {
    s.agents.pending.as_ref().is_some_and(|pending| s.agent_bar.preview_off == Some(preview_key(pending)))
}

fn toggle_preview(s: &mut State) {
    let Some(key) = s.agents.pending.as_ref().map(preview_key) else { return };
    if preview_hidden(s) && let Some(tour) = &mut s.tour {
        tour.compared = true;
    }
    s.agent_bar.preview_off = if s.agent_bar.preview_off == Some(key) { None } else { Some(key) };
}

fn previewable(s: &State) -> bool {
    kind(s) == Kind::Edits && !s.proposal_stale() && (s.agents.ghost.as_ref().is_some_and(|ghost| !ghost.draws_nothing()) || s.agents.pending.as_ref().is_some_and(|pending| pending.bounds.is_some()))
}

fn check(s: &State) -> Option<(String, Tone)> {
    if kind(s) != Kind::Edits || s.proposal_stale() {
        return None;
    }
    let Some(ghost) = s.agents.ghost.as_ref() else {
        return (s.agents.ghost_job.is_some() || s.agents.proposing.is_some()).then(|| ("Previewing\u{2026}".to_owned(), Tone::Quiet));
    };
    if s.engine.as_ref().is_some_and(|engine| engine.revision() != ghost.revision) {
        return Some(("Updating the preview\u{2026}".to_owned(), Tone::Warn));
    }
    Some(match &ghost.drc {
        Drc::Checking => ("Checking\u{2026}".to_owned(), Tone::Quiet),
        Drc::Delta { new, .. } if !new.is_empty() => (format!("{} new violation{}", new.len(), if new.len() == 1 { "" } else { "s" }), Tone::Bad),
        Drc::Delta { cleared, .. } if *cleared != 0 => (format!("{cleared} cleared"), Tone::Quiet),
        Drc::Delta { .. } => ("No new violations".to_owned(), Tone::Quiet),
        Drc::Unavailable(_) => ("Check did not run".to_owned(), Tone::Warn),
        Drc::NotRun => ("Not checked".to_owned(), Tone::Warn),
    })
}

fn tone_color(c: &Colors, tone: Tone) -> rune::Color {
    match tone {
        Tone::Quiet => c.ink_muted,
        Tone::Warn => c.warning,
        Tone::Bad => c.error,
    }
}

fn stale_words(s: &State) -> Option<String> {
    s.agents.ghost.as_ref().and_then(|ghost| ghost.stale.as_ref()).filter(|_| s.proposal_stale()).map(|reason| format!("No longer applies: {reason}"))
}

struct Parts {
    mark: El,
    summary: El,
    eye: Option<El>,
    stop: Option<El>,
    reject: El,
    accept: El,
}

fn parts(s: &State, compact: bool) -> Option<Parts> {
    let c = &s.theme.c;
    let proposal = s.doc.agent.proposal.as_ref()?;
    let stale = stale_words(s);
    let operation = kind(s) == Kind::Operation;
    let count = edit_lines(s).len();
    let words = stale.clone().or_else(|| s.agents.ghost.as_ref().and_then(moved_part)).unwrap_or_else(|| proposal.title.clone());
    let status = check(s);
    let hidden = preview_hidden(s);
    let byline = decision::byline(s);
    let label = format!("{byline}. {words}. Show details");
    let summary = soft(c, "agent-summary", label)
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .gap(8.0)
        .child(col().min_w(0.0).grow(1.0)
            .child(Cut::Tail.text(words.clone()).key("agent-summary-text").font(ty::LABEL_STRONG).color(if stale.is_some() { c.error } else { c.ink }).max_lines(1).help(words))
            .child(Cut::Tail.text(byline.clone()).key("agent-review-author").font(ty::MICRO).color(c.ink_muted).max_lines(1).help(byline)))
        .children((count > 1 && !compact).then(|| text(format!("{count} edits")).font(ty::LABEL).color(c.ink_muted).max_lines(1)))
        .children(status.map(|(words, tone)| {
            let color = tone_color(c, tone);
            let short = match tone {
                Tone::Bad if !super::edits_open(s) => None,
                Tone::Bad => words.split_whitespace().next().map(|count| format!("{count} new")),
                Tone::Warn => Some("Not checked".to_owned()),
                Tone::Quiet => (!compact && !words.starts_with("Checking")).then(|| words.clone()),
            };
            row().key("agent-check").gap(4.0).items_center()
                .child(el().size(6.0, 6.0).radius(radius::FULL).fill(color).a11y_hidden())
                .children(short.map(|label| text(label).font(ty::LABEL).color(color).max_lines(1)))
                .label(&words).help(words)
        }))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .children(Cue::Summary.mark(s))
        .on_press(|s: &mut State| toggle_menu(s, Menu::Edits));
    let eye = previewable(s).then(|| {
        soft(c, "agent-preview", if hidden { "Show the change on the design" } else { "Hide the change on the design" })
            .w(SEG_H)
            .justify_center()
            .help(if hidden { "Show the change on the design" } else { "Hide the change on the design" })
            .child(icon(if hidden { &glyphs::EYE_OFF } else { &glyphs::EYE }, 16.0).color(if hidden { c.ink_muted } else { c.ink }))
            .children(Cue::Eye.mark(s))
            .on_press(toggle_preview)
    });
    let compact = compact || waiting(s) || check(s).is_some_and(|(_, tone)| tone != Tone::Quiet);
    let reject = action_button(s, "agent-reject", if stale.is_some() { "Dismiss" } else if operation { "Don't allow" } else { "Reject" }, Action::RejectProposal, false, compact);
    let accept = decision::primary(s, compact);
    let stop = waiting(s).then(|| action_button(s, "agent-stop-run", "Stop", Action::StopAgent, false, true));
    let mark = el().w(SEG_H).h(SEG_H).items_center().justify_center().a11y_hidden().child(mark_icon(c, author_like(s, &proposal.author), 16.0));
    Some(Parts { mark, summary, eye, stop, reject, accept })
}

pub(super) fn bar_row(s: &State, width: f32, compact: bool) -> El {
    let c = &s.theme.c;
    let Some(Parts { mark, summary, eye, stop, reject, accept }) = parts(s, compact) else { return pill(c, "agent-bar", width) };
    let header = row().gap(4.0).items_center().h(SEG_H).child(mark).child(divider(c)).child(summary).children(eye);
    let bar = pill(c, "agent-bar", width).label("Review proposal");
    if compact {
        bar.radius(radius::PANEL).gap(4.0).child(header)
            .child(row().items_center().gap(4.0).children(stop).child(spacer()).child(reject).child(accept))
    } else {
        bar.child(header.children(stop).child(reject).child(accept))
    }
}

pub(super) fn chat_card(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let card = rune::col().key("agent-bar").padding(crate::theme::step::S1H).gap(crate::theme::step::S1H).fill(c.panel).border(1.0, c.edge).radius(radius::PANEL).role("region").label("Proposed edit");
    let Some(Parts { mark, summary, eye, reject, accept, .. }) = parts(s, width < CAPS_FROM) else { return card };
    let stop = waiting(s).then(|| action_button(s, "agent-stop-run", "Stop", Action::StopAgent, false, true));
    card.child(row().items_center().h(SEG_H).child(mark).child(summary).children(eye))
        .child(row().gap(crate::theme::step::S1H).items_center().children(stop).child(spacer()).child(reject).child(accept))
}

fn note(s: &State, count: usize) -> String {
    match kind(s) {
        Kind::Edits if count > 1 => format!("Accept applies all {count} edits together. Undo reverts them in one step."),
        Kind::Edits => "You can undo this edit.".to_owned(),
        Kind::Plugin => "Accept applies everything this plugin changed as one step.".to_owned(),
        Kind::Operation => "Allow runs this operation once.".to_owned(),
    }
}

fn step_button(c: &Colors, key: &'static str, label: &'static str, glyph: &'static rune::Icon, delta: isize, count: usize) -> El {
    soft(c, key, label).w(SEG_H).justify_center().help(label).child(icon(glyph, 14.0).color(c.ink_muted)).on_press(move |s: &mut State| {
        let at = s.agent_bar.edit_at as isize + delta;
        s.agent_bar.edit_at = at.rem_euclid(count as isize) as usize;
    })
}

fn field_rows(c: &Colors, ghost: &Ghost, at: usize, count: usize) -> Vec<El> {
    let owned = if count > 1 { ghost.owners.as_ref().filter(|owners| owners.len() == count).and_then(|owners| owners.get(at)) } else { None };
    let reliable = count < 2 || owned.is_some();
    let shown: Vec<&Edit> = ghost.fields.iter().filter(|edit| owned.is_none_or(|owned| owned.contains(&edit.id))).collect();
    if shown.is_empty() {
        return Vec::new();
    }
    let mut out = vec![text(if reliable { "Field changes" } else { "Field changes in this proposal" }).key("proposal-fields").font(ty::LABEL_STRONG).color(c.ink).px(8.0).pt(4.0)];
    for (index, edit) in shown.iter().enumerate() {
        out.push(text(&edit.label).key(format!("proposal-field-{index}")).font(ty::LABEL).color(c.ink_muted).px(8.0));
        for (at, row_edit) in edit.rows.iter().enumerate() {
            out.push(
                row()
                    .key(format!("proposal-field-{index}-{at}"))
                    .gap(crate::theme::step::S1H)
                    .items_start()
                    .px(8.0)
                    .label(format!("{}: {} to {}", row_edit.name, row_edit.before, row_edit.after))
                    .child(text(&row_edit.name).font(ty::LABEL).color(c.ink_muted).wrap().w(112.0).min_w(112.0))
                    .child(text(&row_edit.before).font(ty::MONO).color(c.ink_muted).wrap().grow(1.0).min_w(0.0))
                    .child(text("\u{2192}").font(ty::LABEL).color(c.ink_muted))
                    .child(text(&row_edit.after).font(ty::MONO).color(c.ink).wrap().grow(1.0).min_w(0.0)),
            );
        }
    }
    out
}

fn outside(s: &State) -> bool {
    s.agents.pending.as_ref().is_some_and(|pending| pending.reply.is_some() && s.outside_agent(pending.session))
}

pub(in crate::shell) fn review_in_dock(s: &State) -> bool {
    super::edits_open(s)
        && s.doc.agent.proposal.is_some()
        && kind(s) == Kind::Edits
        && matches!(s.ui.view, crate::shell::View::Board | crate::shell::View::Schematic)
        && crate::shell::dock::properties::docked(s)
        && crate::shell::chooser::panel_width(s).is_none()
        && !crate::shell::tools::snap_grid::showing(s)
        && !super::tasks::shown(s)
}

pub(in crate::shell) fn review_panel(s: &State) -> Option<El> {
    details(s, 0.0, 0.0, true)
}

pub(super) fn details(s: &State, width: f32, room: f32, docked: bool) -> Option<El> {
    let c = &s.theme.c;
    let proposal = s.doc.agent.proposal.as_ref()?;
    let lines = edit_lines(s);
    let count = lines.len();
    let at = s.agent_bar.edit_at.min(count.saturating_sub(1));
    let stale = stale_words(s);
    let ghost = s.agents.ghost.as_ref();
    let status = stale.clone().or_else(|| match (kind(s), ghost) {
        (Kind::Edits, Some(ghost)) if s.engine.as_ref().is_some_and(|engine| engine.revision() != ghost.revision) => Some("Updating the preview\u{2026}".to_owned()),
        (Kind::Edits, Some(ghost)) => Some(ghost.words().unwrap_or_else(|| "DRC near the change: not checked".to_owned())),
        _ => None,
    });
    let files = match s.agents.pending.as_ref().map(|pending| &pending.change) {
        Some(Change::Calls(_)) | None => proposal.files.min(count),
        _ => count,
    };
    let move_title = ghost.and_then(moved_part);
    let body = if docked { col().min_h(0.0).grow(1.0) } else { col().max_h((room - DETAILS_CHROME).clamp(96.0, DETAILS_MAX_H)) };
    let mut body = body.key("proposal-lines").gap(crate::theme::step::HALF).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(18.0).focusable(true).role("region").label("Proposed changes and new violations");
    for (index, line) in lines.iter().enumerate().filter(|_| move_title.is_none() || count > 1) {
        let chosen = count > 1 && index == at;
        let words = if index < files { text(line).font(ty::MONO).color(c.ink).wrap() } else { text(line).font(ty::LABEL).color(c.ink).wrap() };
        let entry = row().key(format!("agent-edit-{index}")).gap(8.0).items_start().px(8.0).py(4.0).radius(radius::ROW).fill(if chosen { c.selected_wash } else { c.panel.alpha(0.0) }).children((count > 1).then(|| text(format!("{}", index + 1)).font(ty::FIGURE).color(c.ink_muted).w(18.0).min_w(18.0))).child(words.grow(1.0).min_w(0.0));
        let entry = if index == 1 { entry.children(Cue::Segment.mark(s)) } else { entry };
        body = body.child(if count > 1 { entry.hover(c.hover).press(c.pressed).focusable(true).role("button").label(format!("Edit {} of {count}: {line}", index + 1)).on_press(move |s: &mut State| s.agent_bar.edit_at = index) } else { entry });
    }
    if let (Some(ghost), None) = (ghost, stale.as_ref()) {
        if s.engine.as_ref().is_some_and(|engine| engine.revision() == ghost.revision) {
            body = body.children(field_rows(c, ghost, at, count));
            if let Drc::Delta { new, .. } = &ghost.drc {
                for (index, finding) in new.iter().enumerate() {
                    let selected = index == s.agent_bar.issue_at.unwrap_or(0);
                    let label = finding.label();
                    let mut entry = col().px(8.0).py(4.0).gap(4.0).radius(radius::ROW)
                        .child(text(label.clone()).key(format!("proposal-risk-{index}")).font(ty::LABEL).color(c.ink).wrap_anywhere());
                    if selected {
                        entry = entry.fill(c.selected_wash).child(text(&finding.detail).font(ty::LABEL).color(c.ink).wrap_anywhere());
                    }
                    body = body.child(entry.key(format!("review-locate-{index}")).role("button").label(format!("Show issue {} of {}. {label}", index + 1, new.len()))
                        .help(finding.detail.clone()).hover(c.hover).press(c.pressed).focusable(true).cursor(rune::Cursor::Pointer)
                        .on_press_tx(move |s: &mut State, tx| decision::reveal(s, tx, index, true)));
                }
            }
        }
    }
    let nothing = stale.is_none() && !previewable(s) && ghost.is_none_or(|ghost| ghost.fields.is_empty()) && kind(s) == Kind::Edits && s.agents.ghost_job.is_none() && s.agents.proposing.is_none();
    let author = if s.reviewing_sample() { "Local example · F.Cu".into() } else { decision::byline(s) };
    let head = row()
        .gap(4.0)
        .items_center()
        .px(8.0)
        .pt(4.0)
        .child(mark_icon(c, author_like(s, &proposal.author), 14.0))
        .child(Cut::Tail.text(&author).font(ty::LABEL).color(c.ink_muted).max_lines(1).grow(1.0).min_w(0.0))
        .children((count > 1).then(|| step_button(c, "agent-edit-prev", "Previous edit", &icons::BACK, -1, count)))
        .children((count > 1).then(|| text(format!("{} of {count}", at + 1)).font(ty::FIGURE).color(c.ink_muted)))
        .children((count > 1).then(|| step_button(c, "agent-edit-next", "Next edit", &icons::FORWARD, 1, count)))
        .children(docked.then(|| crate::shell::chrome::icon_button(c, "review-close".into(), &glyphs::CLOSE, SEG_H, false)
            .label("Close review").help("Close review").on_press(|s: &mut State| toggle_menu(s, Menu::Edits))));
    let show = (previewable(s) && !s.reviewing_sample()).then(|| {
        crate::shell::chrome::button(&s.theme.kit, "proposal-focus", "Show change", crate::shell::chrome::Weight::Secondary).on_press(State::reveal_proposal)
    });
    let accept = decision::after_review(s);
    let actions = (show.is_some() || accept.is_some()).then(|| {
        row().gap(4.0).px(4.0).pb(4.0).items_center().flex_wrap().children(show).child(spacer()).children(accept)
    });
    let panel = if docked {
        col().key("proposal").w_full().grow(1.0).min_h(0.0).min_w(0.0).padding(8.0)
    } else {
        card(c, "proposal", width.min(DETAILS_W)).w(width.min(DETAILS_W))
    };
    Some(
        panel
            .on_key(decision::keys)
            .pb(4.0)
            .role("region")
            .label(author)
            .child(head)
            .child(if let Some(title) = move_title {
                text(title).font(ty::CONTACT).color(c.ink).px(8.0).wrap()
            } else {
                text(&proposal.summary).font(ty::LABEL).color(c.ink_muted).wrap().px(8.0)
            })
            .children(status.map(|words| text(words).key("proposal-status").font(ty::LABEL_STRONG).color(if stale.is_some() { c.error } else { check(s).map_or(c.ink, |(_, tone)| tone_color(c, tone)) }).wrap().px(8.0).py(crate::theme::step::HALF)))
            .child(body)
            .children(nothing.then(|| text("No preview for this change. The list is what will be written.").font(ty::LABEL).color(c.ink_muted).wrap().px(8.0)))
            .child(text(note(s, count)).font(ty::LABEL).color(c.ink_muted).wrap().px(8.0).py(crate::theme::step::HALF))
            .children(outside(s).then(|| row().px(8.0).pb(4.0).child(action_button(s, "agent-outside-review", "Review settings for outside agents\u{2026}", Action::ConnectAgentOutside, false, false))))
            .children(actions),
    )
}

fn moved_part(ghost: &Ghost) -> Option<String> {
    let [(was, now)] = ghost.moved.as_slice() else { return None };
    if !now.footprint || !ghost.added.is_empty() || !ghost.removed.is_empty() || !ghost.changed.is_empty() {
        return None;
    }
    let dx = i64::from(now.anchor.x) - i64::from(was.anchor.x);
    let dy = i64::from(now.anchor.y) - i64::from(was.anchor.y);
    let direction = match (dx, dy) {
        (0, 1..) => "down",
        (0, ..=-1) => "up",
        (1.., 0) => "right",
        (..=-1, 0) => "left",
        _ => return None,
    };
    let distance = super::super::model::field_length((dx + dy).abs(), super::super::model::Units::Mm);
    Some(format!("Move {} {distance} mm {direction}", now.label))
}

pub(super) fn result(s: &State) -> El {
    use crate::theme::step;
    use super::tasks;
    let c = &s.theme.c;
    let Some(proposal) = &s.doc.agent.proposal else { return el() };
    if kind(s) == Kind::Operation { return chat_card(s, 360.0); }
    let stale = stale_words(s);
    let title = stale.clone().or_else(|| s.agents.ghost.as_ref().and_then(moved_part)).unwrap_or_else(|| proposal.title.clone());
    let (status, tone) = check(s).unwrap_or_else(|| ("Review changes".into(), Tone::Quiet));
    let bad = tone == Tone::Bad;
    let status_line = soft(c, "agent-summary", format!("Show details. {status}")).px(step::S1H).ml(-step::S1H).gap(step::S1H)
        .child(icon(&icons::CHECKS, 14.0).color(tone_color(c, tone)))
        .child(text(&status).font(ty::BODY_MEDIUM).color(tone_color(c, tone)))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .on_press(|s: &mut State| toggle_menu(s, Menu::Edits));
    let inspect_label = if tasks::inspecting(s) { "Close design" } else { "Show change" };
    let inspect = soft(c, "agent-preview", inspect_label).gap(step::S1H).px(step::S2).ml(-step::S2).help(inspect_label)
        .child(icon(&icons::LAYERS, 16.0).color(c.ink))
        .child(text(inspect_label).font(ty::BODY_MEDIUM).color(c.ink)).on_press(tasks::inspect);
    let controls = row().items_center().flex_wrap().gap(step::S2)
        .child(inspect)
        .child(spacer())
        .child(action_button(s, "agent-reject", if stale.is_some() { "Dismiss" } else { "Reject" }, Action::RejectProposal, bad || stale.is_some(), true))
        .children(stale.is_none().then(|| decision::primary(s, true)));
    row().key("bot-proposal").role("region").label("Proposed change")
        .child(col().min_w(0.0).max_w(472.0).grow(1.0).radius(radius::PANEL).border(1.0, c.edge).padding(step::S4).gap(step::HALF)
            .child(text(title).font(ty::CONTACT).color(c.ink).wrap_anywhere())
            .child(row().child(status_line))
            .child(controls.mt(step::S2)))
}
