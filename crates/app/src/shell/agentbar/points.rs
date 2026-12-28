use rune::{Cursor, El, TextEdit, col, icon, row, text};
use rune_kit::glyphs;
use serde::{Deserialize, Serialize};

use super::{State, store::{Outcome, Turn}};
use crate::shell::chrome::{Weight, button, disclosure};
use crate::theme::{radius, space, step, text as ty};

const MARKER: &str = "~~~kelvin-checks";
const INSTRUCTION: &str = r#"Answer the user first. For the numbered requests below, append one evidence record per number at the end. Use true only when the tools or files establish the whole point. Use false for omissions, impossible conditions and anything you could not check. Give the specific fact or blocker in one short sentence. A change on your copy is a proposal until accepted.
~~~kelvin-checks
[[1,true,"evidence"],[2,false,"reason"]]
~~~
Requests in order"#;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Point {
    request: String,
    evidence: Option<(bool, String)>,
}

fn unnumber(line: &str) -> &str {
    let line = line.trim();
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    for (s, prefix) in [(line, "- "), (line, "* "), (line, "• "), (number, ". "), (number, ") ")] {
        if let Some(item) = s.strip_prefix(prefix) { return item.trim(); }
    }
    line
}

pub(super) fn ask(request: &str, prompt: &mut String) -> Vec<Point> {
    let mut items = Vec::new();
    for line in request.split(['\n', ';']).map(unnumber) {
        if line.is_empty() || line.ends_with(':') { continue; }
        let mut start = 0;
        for (i, _) in line.match_indices(['.', '?', '!']) {
            if line[i+1..].starts_with(char::is_whitespace) {
                items.push(line[start..=i].trim());
                start = i + 1;
            }
        }
        if !line[start..].trim().is_empty() { items.push(line[start..].trim()); }
    }
    if items.len() < 2 || items.len() > 64 || request.len() > 16000 { return Vec::new(); }
    let numbered = items.iter().enumerate().map(|(i, item)| format!("{}. {item}", i + 1)).collect::<Vec<_>>();
    prompt.push_str(&format!("\n\n{INSTRUCTION}\n{}", serde_json::json!(numbered)));
    items.into_iter().map(|item| Point { request: item.to_owned(), evidence: None }).collect()
}

pub(super) fn visible(reply: &str) -> &str {
    reply.split_once(MARKER).map_or(reply, |(answer, _)| answer.trim_end())
}

pub(super) fn receive(turn: &mut Turn, reply: &str) {
    if turn.points.is_empty() { return; }
    let Some((_, rest)) = reply.split_once(MARKER) else { return };
    let Some(data) = rest.trim().strip_suffix("~~~") else { return };
    let Ok(rows) = serde_json::from_str::<Vec<(usize, bool, String)>>(data.trim()) else { return };
    for (index, point) in turn.points.iter_mut().enumerate() {
        let mut found = rows.iter().filter(|(i, _, _)| *i == index + 1);
        let Some((_, met, evidence)) = found.next() else { continue };
        let reason = evidence.trim();
        if !reason.is_empty() && reason.len() <= 1800 && found.next().is_none() {
            point.evidence = Some((*met, reason.to_owned()));
        }
    }
}

fn open(point: &Point) -> bool {
    !matches!(point.evidence, Some((true, _)))
}

pub(super) fn outstanding(turn: &Turn) -> Option<&str> {
    if turn.outcome != Outcome::Answered { return None; }
    turn.points.iter().find(|p| open(p)).map(|p| p.request.as_str())
}

fn follow_up(s: &mut State, index: usize, position: usize, tx: &mut rune::Tx) {
    let bar = &mut s.agent_bar;
    let Some(point) = bar.history.active.turns.get(index).and_then(|turn| turn.points.get(position)) else { return };
    let question = format!("What would it take to resolve this request?\n{}", point.request);
    let draft = if bar.edit.text.is_empty() { question } else { format!("{}\n{question}", bar.edit.text) };
    bar.edit = TextEdit::new(&draft);
    tx.focus_when_shown("agent-input", true);
}

pub(super) fn view(s: &State, index: usize, turn: &Turn) -> Option<El> {
    if turn.points.is_empty() || turn.outcome != Outcome::Answered { return None; }
    let c = &s.theme.c;
    let expanded = s.agent_bar.shown_points.contains(&index);
    let count = turn.points.len();
    let missing = turn.points.iter().filter(|point| open(point)).count();
    let summary = match missing {
        0 => format!("Bot report · {count} answered"),
        _ => format!("Bot report · {missing} of {count} still open"),
    };
    let title = row().key(format!("report-{index}")).min_h(space::FIELD_H).items_center().gap(step::S1)
        .cursor(Cursor::Pointer).radius(radius::ROW).hover(c.hover).press(c.pressed).focusable(true)
        .role("button").label(format!("{summary}. {} evidence", if expanded { "Hide" } else { "Show" }))
        .child(text(summary).font(ty::LABEL_STRONG).color(c.ink))
        .child(disclosure(c, expanded))
        .on_press(move |s: &mut State| {
            let visible = &mut s.agent_bar.shown_points;
            if !visible.remove(&index) { visible.insert(index); }
        });
    let lines = turn.points.iter().enumerate().filter(|(_, point)| expanded || open(point)).map(|(position, point)| {
        let unresolved = open(point);
        let evidence = point.evidence.as_ref().map(|(_, why)| why.as_str()).unwrap_or("The bot didn’t supply evidence for this point.");
        let label = if unresolved { "Open" } else { "Answered" };
        let marker = if unresolved { &glyphs::CIRCLE_X } else { &glyphs::CHECK_SMALL };
        let mut body = col().min_w(0.0).grow(1.0).gap(step::HALF)
            .child(text(&point.request).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere().selectable(true))
            .child(text(evidence).font(ty::BODY).color(c.ink_muted).wrap_anywhere().selectable(true));
        if unresolved && !s.agent_bar.busy() {
            let follow = button(&s.theme.kit, format!("report-ask-{index}-{position}"), "Ask about this", Weight::Secondary)
                .label(format!("Ask about {}", point.request)).mt(step::S1H)
                .on_press_tx(move |s: &mut State, tx| follow_up(s, index, position, tx));
            body = body.child(row().child(follow));
        }
        row().min_w(0.0).gap(step::S2).role("group").label(format!("{label}. {}", point.request))
            .child(icon(marker, 15.0).color(if unresolved { c.accent } else { c.ink_muted }).mt(step::HALF)).child(body)
    });
    Some(col().min_w(0.0).gap(step::S2).child(row().child(title)).children(lines))
}
