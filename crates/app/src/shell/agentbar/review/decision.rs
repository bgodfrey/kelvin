use super::*;
use crate::shell::{agentbar, chrome, feedback};

#[derive(Clone, Copy, PartialEq)]
enum Decision {
    Ready,
    Checking,
    Review(usize),
    Refresh,
    Stale,
}

pub(in crate::shell) fn reset_review(s: &mut State) {
    s.agent_bar.issue_at = None;
    s.agent_bar.preview_off = None;
    if agentbar::edits_open(s) {
        s.agent_bar.menu = None;
    }
}

fn decision(s: &State) -> Decision {
    if s.proposal_stale() {
        return Decision::Stale;
    }
    let Some(pending) = &s.agents.pending else { return Decision::Ready };
    if pending.project != s.project_key() {
        return Decision::Stale;
    }
    if matches!(pending.change, Change::Calls(_) | Change::File(..)) && s.engine.as_ref().is_none_or(|e| e.revision() != pending.revision) {
        return if s.engine.is_some() && matches!(pending.change, Change::Calls(_)) { Decision::Refresh } else { Decision::Stale };
    }
    if kind(s) != Kind::Edits {
        return Decision::Ready;
    }
    if s.agents.ghost_job.is_some() || s.agents.proposing.is_some() {
        return Decision::Checking;
    }
    match s.agents.ghost.as_ref().map(|g| &g.drc) {
        Some(Drc::Checking) => Decision::Checking,
        Some(Drc::Delta { new, .. }) if !new.is_empty() => Decision::Review(new.len()),
        Some(Drc::Unavailable(_)) => Decision::Review(0),
        _ => Decision::Ready,
    }
}

pub(in crate::shell) fn accept_or_review(s: &mut State) {
    match decision(s) {
        Decision::Checking => s.say(feedback::Kind::Info, "Checking the proposal", "Review the result before accepting."),
        Decision::Stale => s.say(feedback::Kind::Refusal { near: None }, "The design changed", "Dismiss this proposal and request a new one."),
        Decision::Review(_) if !agentbar::edits_open(s) => toggle_menu(s, Menu::Edits),
        Decision::Refresh | Decision::Ready | Decision::Review(_) => s.settle_proposal(true),
    }
}

pub(super) fn after_review(s: &State) -> Option<El> {
    if !matches!(decision(s), Decision::Review(_)) || !agentbar::edits_open(s) {
        return None;
    }
    let action = Action::AcceptProposal;
    let accept = action_button_if(s, "agent-accept", "Accept", action, false, true, !s.view_only());
    Some(if s.view_only() { accept.help(kelvin_engine::core::VIEW_ONLY) } else { accept.help("Accept this change").help_keys(s.keymap.caps(action)) })
}

pub(super) fn primary(s: &State, compact: bool) -> El {
    let state = decision(s);
    let button = |key: &'static str, label: &str| chrome::button(&s.theme.kit, key, label, chrome::Weight::Primary).on_press(|s: &mut State| s.run(Action::AcceptProposal));
    match state {
        Decision::Review(n) => {
            let words = match n {
                0 => "Review change".to_owned(),
                1 => "Review 1 issue".to_owned(),
                _ => format!("Review {n} issues"),
            };
            if !agentbar::edits_open(s) {
                return chrome::button(&s.theme.kit, "agent-review-issues", &words, chrome::Weight::Primary)
                    .on_press(|s: &mut State| {
                        if !agentbar::edits_open(s) { toggle_menu(s, Menu::Edits); }
                    })
                    .help("Review the change before accepting").help_keys(s.keymap.caps(Action::AcceptProposal));
            }
            if n == 0 {
                return chrome::button(&s.theme.kit, "agent-hide-details", "Hide details", chrome::Weight::Secondary)
                    .on_press(|s: &mut State| toggle_menu(s, Menu::Edits));
            }
            let next = s.agent_bar.issue_at.map_or(0, |index| (index + 1) % n);
            let label = format!("Show issue {} of {n}", next + 1);
            chrome::button(&s.theme.kit, "agent-show-issue", &label, chrome::Weight::Secondary)
                .on_press_tx(move |s: &mut State, tx| reveal(s, tx, next, false))
        }
        Decision::Ready | Decision::Refresh if s.view_only() => {
            action_button_if(s, "agent-accept", "Accept", Action::AcceptProposal, false, compact, false).help(kelvin_engine::core::VIEW_ONLY)
        }
        Decision::Refresh => button("agent-refresh", "Refresh preview"),
        Decision::Checking => action_button_if(s, "agent-checking", "Checking…", Action::AcceptProposal, false, true, false),
        state => action_button_if(
            s,
            "agent-accept",
            if kind(s) == Kind::Operation { "Allow" } else { "Accept" },
            Action::AcceptProposal,
            state == Decision::Ready,
            compact,
            state != Decision::Stale,
        ),
    }
}

pub(super) fn byline(s: &State) -> String {
    let Some(pending) = &s.agents.pending else { return String::new() };
    let authority = match kind(s) {
        Kind::Plugin => "Plugin",
        Kind::Operation => "One-time request",
        Kind::Edits => agentbar::view::mode_name(s.doc.agent.mode),
    };
    format!("{} · {authority} · Rev {}", pending.author, pending.revision)
}

pub(in crate::shell) fn inspector(s: &State) -> Option<El> {
    use crate::theme::space;
    let proposal = s.doc.agent.proposal.as_ref()?;
    if kind(s) != Kind::Edits || !matches!(s.ui.view, crate::shell::View::Board | crate::shell::View::Schematic) {
        return None;
    }
    let c = &s.theme.c;
    let ghost = s.agents.ghost.as_ref();
    let title = stale_words(s).or_else(|| ghost.and_then(moved_part)).unwrap_or_else(|| proposal.title.clone());
    let mut out = col()
        .key("proposal-inspector")
        .gap(8.0)
        .padding(space::DIALOG_PAD)
        .min_h(0.0)
        .grow(1.0)
        .child(text(title).font(ty::CONTACT).color(c.ink).wrap_anywhere())
        .child(text(byline(s)).font(ty::LABEL).color(c.ink_muted).wrap())
        .child(text(&proposal.summary).font(ty::LABEL).color(c.ink_muted).wrap());
    if previewable(s) {
        let label = if preview_hidden(s) { "Show proposal" } else { "Show original" };
        out = out.child(
            row()
                .gap(4.0)
                .items_center()
                .flex_wrap()
                .child(chrome::button(&s.theme.kit, "review-original", label, chrome::Weight::Secondary).on_press(toggle_preview))
                .child(chrome::button(&s.theme.kit, "review-focus", "Show change", chrome::Weight::Secondary).on_press(State::reveal_proposal)),
        );
    }
    if let Some((words, tone)) = check(s) {
        out = out.child(el().h(1.0).fill(c.rule));
        if ghost.is_some_and(|g| matches!(g.drc, Drc::Delta { .. })) {
            out = out.child(text("Checks near the change").font(ty::LABEL).color(c.ink_muted).help("Run full board checks for unconnected items and whole-board rules."));
        }
        out = out.child(text(words).font(ty::LABEL_STRONG).color(tone_color(c, tone)).wrap());
    }
    if matches!(decision(s), Decision::Review(_))
        && let Some(ghost) = ghost
    {
        match &ghost.drc {
            Drc::Delta { new, .. } if !new.is_empty() => {
                let mut counts = std::collections::BTreeMap::new();
                for issue in new {
                    *counts.entry(issue.rule).or_insert(0usize) += 1;
                }
                for (rule, count) in counts {
                    let mut label = rule.replace('_', " ");
                    if let Some(first) = label.get_mut(..1) {
                        first.make_ascii_uppercase();
                    }
                    out = out.child(
                        row()
                            .gap(4.0)
                            .items_center()
                            .child(text(label).font(ty::LABEL).color(c.ink_muted).min_w(0.0).grow(1.0).wrap())
                            .child(text(count.to_string()).font(ty::FIGURE).color(c.ink)),
                    );
                }
                let index = s.agent_bar.issue_at.unwrap_or(0).min(new.len() - 1);
                let issue = &new[index];
                out = out
                    .child(el().h(1.0).fill(c.rule))
                    .child(text(format!("Issue {} of {}", index + 1, new.len())).font(ty::LABEL).color(c.ink))
                    .child(text(issue.label()).font(ty::LABEL_STRONG).color(c.ink).wrap_anywhere())
                    .child(text(&issue.detail).font(ty::LABEL).color(c.ink_muted).wrap_anywhere())
                    .child(
                        row()
                            .gap(4.0)
                            .flex_wrap()
                            .child(chrome::button(&s.theme.kit, "review-locate", "Show issue", chrome::Weight::Secondary).on_press(|s: &mut State| locate(s, false)))
                            .children(
                                (new.len() > 1).then(|| chrome::button(&s.theme.kit, "review-next", "Show next", chrome::Weight::Secondary).on_press(|s: &mut State| locate(s, true))),
                            ),
                    );
            }
            Drc::Unavailable(reason) => out = out.child(text(reason).font(ty::LABEL).color(c.warning).wrap_anywhere()),
            _ => {}
        }
    }
    Some(chrome::scrolled(out))
}

fn locate(s: &mut State, advance: bool) {
    if !matches!(decision(s), Decision::Review(_)) {
        return;
    }
    let Some(Drc::Delta { new, .. }) = s.agents.ghost.as_ref().map(|g| &g.drc) else { return };
    if new.is_empty() {
        return;
    }
    let index = (s.agent_bar.issue_at.unwrap_or(0) + usize::from(advance)) % new.len();
    show_issue(s, index);
}

pub(in crate::shell) fn review_marker(s: &State) -> Option<kelvin_engine::geom::V2> {
    let index = s.agent_bar.issue_at?;
    if !matches!(decision(s), Decision::Review(_)) {
        return None;
    }
    let Drc::Delta { new, .. } = &s.agents.ghost.as_ref()?.drc else { return None };
    Some(new.get(index)?.at)
}

pub(super) fn keys(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    use rune::Key;
    if ev.key == Key::Escape {
        return agentbar::view::escape(s, tx);
    }
    if ev.mods != rune::Mods::default() || !tx.focused().is_some_and(|key| key == "proposal-lines" || key.starts_with("review-locate-")) {
        return false;
    }
    let Decision::Review(n) = decision(s) else { return false };
    if n == 0 { return false; }
    let current = s.agent_bar.issue_at.unwrap_or(0).min(n - 1);
    let index = match ev.key {
        Key::Up => current.saturating_sub(1),
        Key::Down => (current + 1).min(n - 1),
        Key::Home => 0,
        Key::End => n - 1,
        _ => return false,
    };
    reveal(s, tx, index, true);
    true
}

pub(super) fn reveal(s: &mut State, tx: &mut rune::Tx, index: usize, focus: bool) {
    show_issue(s, index);
    let key = format!("review-locate-{index}");
    if focus { tx.focus(key.clone(), tx.by_keys()); }
    tx.scroll_into_view(key);
}

fn show_issue(s: &mut State, index: usize) {
    if !matches!(decision(s), Decision::Review(_)) {
        return;
    }
    let Some(Drc::Delta { new, .. }) = s.agents.ghost.as_ref().map(|g| &g.drc) else { return };
    let Some(issue) = new.get(index) else { return };
    let at = issue.at;
    s.agent_bar.issue_at = Some(index);
    s.agent_bar.preview_off = None;
    s.set_view(crate::shell::View::Board);
    let radius = kelvin_engine::geom::V2::new(2_000_000, 2_000_000);
    s.go_to(at - radius, at + radius, true);
}
