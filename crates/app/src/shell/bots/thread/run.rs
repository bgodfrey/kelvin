use kelvin_ax::crew::{Entry, Member, Phase};
use rune::{Color, Cursor, El, LineCap, Sequence, Shape, canvas, col, el, icon, row, text};
use rune_kit::glyphs;

use super::super::super::chrome::{Cut, disclosure, pressable};
use super::super::{State, act, busy, crew_map, faces, works};
use super::{faces_of, listed, who};
use crate::theme::{marks, motion, radius, space, step, stroke, text as ty};

const FACE: f32 = 20.0;
const RAIL: f32 = FACE / 2.0;
const WORDS: f32 = FACE + step::S2;
const STEP_H: f32 = 26.0;
const HELPER_H: f32 = 34.0;
const BRANCH: f32 = 8.0;
const PAD: f32 = 3.0;
const COPPER: f32 = 2.0;
const MARK: f32 = 16.0;
const KEPT: usize = 5;
const MOST_FACES: usize = 5;
const TIMES_FROM: f32 = 420.0;

enum What<'a> {
    Did(&'a str),
    Parts(Vec<&'a Member>),
    Helper(&'a Member),
    Took(&'a str, usize),
}

struct Step<'a> {
    at: u64,
    entry: usize,
    what: What<'a>,
}

pub(super) fn length(entries: &[(u64, Entry)]) -> usize {
    entries.iter().take_while(|(_, entry)| matches!(entry, Entry::Did(_) | Entry::Started(_) | Entry::Returned(_) | Entry::Took { .. })).count()
}

fn steps<'a>(s: &'a State, member: &'a Member, first: usize, until: usize) -> Vec<Step<'a>> {
    let Some(chat) = s.bots.chat() else { return Vec::new() };
    let mut out: Vec<Step> = Vec::new();
    for (index, (at, entry)) in member.entries[first..until].iter().enumerate() {
        let what = match entry {
            Entry::Did(words) => What::Did(words),
            Entry::Took { from, items } => What::Took(from, items.len()),
            Entry::Started(name) => {
                let Some(helper) = chat.crew.member(name) else { continue };
                if helper.seat.part.is_some() {
                    if let Some(Step { what: What::Parts(parts), .. }) = out.last_mut() {
                        parts.push(helper);
                        continue;
                    }
                    What::Parts(vec![helper])
                } else {
                    What::Helper(helper)
                }
            }
            Entry::Returned(name) if member.entries.iter().any(|(_, other)| matches!(other, Entry::Started(started) if started == name)) => continue,
            Entry::Returned(name) => match chat.crew.member(name) {
                Some(helper) => What::Helper(helper),
                None => continue,
            },
            _ => continue,
        };
        out.push(Step { at: *at, entry: first + index, what });
    }
    out
}

fn took(s: &State, from: &str, count: usize) -> String {
    let source = s.bots.chat().and_then(|chat| chat.crew.member(from)).map_or_else(|| from.to_owned(), |member| who(s, member));
    if count == 1 { format!("Applied one change from {source}") } else { format!("Applied {count} changes from {source}") }
}

fn words(s: &State, what: &What) -> String {
    match what {
        What::Did(words) => (*words).to_owned(),
        What::Parts(helpers) => {
            let names: Vec<String> = helpers.iter().filter_map(|helper| helper.seat.part.clone()).collect();
            format!("Started {}", listed(&names))
        }
        What::Helper(helper) => who(s, helper),
        What::Took(from, count) => took(s, from, *count),
    }
}

fn plural(count: usize, one: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {one}s") }
}

fn lasted(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{} s", seconds.max(1)),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

fn clock(seconds: u64) -> String {
    if seconds < 3600 { format!("{}:{:02}", seconds / 60, seconds % 60) } else { format!("{}:{:02}:{:02}", seconds / 3600, seconds % 3600 / 60, seconds % 60) }
}

fn time(s: &State, started: u64, at: u64, column: f32) -> Option<El> {
    (column >= TIMES_FROM).then(|| text(clock(at.saturating_sub(started))).font(ty::FIGURE).color(s.theme.c.ink_muted).max_lines(1).a11y_hidden())
}

fn step_row(s: &State, step: &Step, started: u64, current: bool, column: f32) -> El {
    let c = &s.theme.c;
    row().key(format!("bots-step-{}", step.entry)).h(STEP_H).pl(WORDS).gap(step::S3).items_center().min_w(0.0)
        .child(Cut::Tail.text(words(s, &step.what)).font(if current { ty::BODY } else { ty::LABEL }).color(if current { c.ink } else { c.ink_muted }).max_lines(1).grow(1.0).min_w(0.0))
        .children(time(s, started, step.at, column).filter(|_| !current))
}

fn helper_row(s: &State, step: &Step, helper: &Member) -> El {
    let c = &s.theme.c;
    let name = who(s, helper);
    let told = s.bots.chat().map(|chat| crew_map::told(&chat.crew, s, helper)).unwrap_or_default();
    let failed = matches!(helper.phase, Phase::Failed(_));
    let face = if works(s, helper) { faces::alive(s, &helper.seat.bot, FACE) } else { faces::face(s, &helper.seat.bot, FACE) };
    let end = match helper.phase {
        Phase::Done => Some(icon(&glyphs::CHECK_SMALL, MARK).color(c.ink).a11y_hidden()),
        Phase::Short | Phase::Failed(_) => Some(icon(&glyphs::CIRCLE_X, MARK).color(c.error).a11y_hidden()),
        _ => None,
    };
    let target = helper.seat.name.clone();
    row().key(format!("bots-step-{}", step.entry)).h(HELPER_H).pl(WORDS).items_center().min_w(0.0)
        .child(pressable(row().key(format!("bots-helper-{target}")).h(space::ICON_BUTTON).px(step::S2).gap(step::S2).items_center().grow(1.0).min_w(0.0).radius(radius::ROW), c)
            .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring).role("button").label(format!("{name}, {told}. Open its conversation"))
            .child(face)
            .child(text(name).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1))
            .child(Cut::Tail.text(told).font(ty::LABEL).color(if failed { c.error } else { c.ink_muted }).max_lines(1).grow(1.0).min_w(0.0))
            .children(end)
            .on_press(move |s: &mut State| act::open_member(s, &target)))
}

fn dot(at: [f32; 2], ink: Color) -> El {
    el().absolute(at[0] - PAD, at[1] - PAD).size(2.0 * PAD, 2.0 * PAD).radius(radius::FULL).fill(ink)
}

fn toggle(s: &mut State, key: &(String, usize)) {
    if !s.bots.thread.open.remove(key) { s.bots.thread.open.insert(key.clone()); }
}

struct Trace {
    rows: Vec<El>,
    pads: Vec<El>,
    shape: Shape,
    live: Vec<Vec<[f32; 2]>>,
    y: f32,
    last: Option<f32>,
}

impl Trace {
    fn rail(&mut self, to: f32, ink: Color) {
        if let Some(from) = self.last { self.shape = std::mem::take(&mut self.shape).line([RAIL, from], [RAIL, to], COPPER, LineCap::Round, ink); }
        self.last = Some(to);
    }

    fn add(&mut self, el: El, height: f32) {
        self.rows.push(el);
        self.y += height;
    }
}

fn trace(s: &State, member: &Member, steps: &[Step], hidden: usize, live: bool, started: u64, column: f32, key: &(String, usize)) -> El {
    let c = &s.theme.c;
    let copper = marks::copper();
    let faint = c.panel.mix(copper, 0.4);
    let mut out = Trace { rows: Vec::new(), pads: Vec::new(), shape: Shape::new(), live: Vec::new(), y: 0.0, last: None };
    if hidden > 0 {
        let key = key.clone();
        let words = plural(hidden, "earlier step");
        out.rail(STEP_H / 2.0, copper);
        out.pads.push(dot([RAIL, STEP_H / 2.0], copper));
        out.add(row().h(STEP_H).pl(WORDS - step::S1H).items_center().child(
            pressable(row().key(format!("bots-steps-{}", key.1)).h(space::FIELD_H).px(step::S1H).gap(step::S1).items_center().radius(radius::ROW), c)
                .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring).role("button").label(format!("Show {words}"))
                .child(text(words).font(ty::LABEL).color(c.ink_muted)).child(disclosure(c, false))
                .on_press(move |s: &mut State| toggle(s, &key))), STEP_H);
    }
    let shown = &steps[hidden..];
    let doing = live && works(s, member) && matches!(shown.last(), Some(Step { what: What::Did(_), .. }));
    for (index, step) in shown.iter().enumerate() {
        let current = doing && index + 1 == shown.len();
        if let What::Helper(helper) = &step.what {
            let middle = out.y + HELPER_H / 2.0;
            let turn = middle - BRANCH;
            out.rail(turn, copper);
            let path = vec![[RAIL, turn], [RAIL + BRANCH, middle], [WORDS + step::S2 - 3.0, middle]];
            let ink = match helper.phase {
                Phase::Done | Phase::Short => copper,
                Phase::Failed(_) => c.error,
                _ => faint,
            };
            out.shape = std::mem::take(&mut out.shape).stroke_with(path.clone(), false, COPPER, LineCap::Round, ink);
            if works(s, helper) { out.live.push(path); }
            out.add(helper_row(s, step, helper), HELPER_H);
            continue;
        }
        let middle = out.y + STEP_H / 2.0;
        if current {
            if let Some(from) = out.last { out.live.push(vec![[RAIL, from], [RAIL, middle]]); }
            out.rail(middle, faint);
            out.pads.push(el().absolute(0.0, middle - RAIL).size(FACE, FACE).radius(radius::FULL).fill(c.panel).child(faces::alive(s, &member.seat.bot, MARK).absolute(2.0, 2.0)));
        } else {
            out.rail(middle, copper);
            out.pads.push(dot([RAIL, middle], copper));
        }
        let line = step_row(s, step, started, current, column);
        out.add(if live { line.sequence(Sequence::new(motion::LAND)) } else { line }, STEP_H);
    }
    if live && !doing {
        let middle = out.y + STEP_H / 2.0;
        let words = s.bots.chat().map(|chat| crew_map::told(&chat.crew, s, member)).unwrap_or_default();
        out.rail(middle, faint);
        out.pads.push(el().absolute(0.0, middle - RAIL).size(FACE, FACE).radius(radius::FULL).fill(c.panel).child(faces::face(s, &member.seat.bot, MARK).absolute(2.0, 2.0)));
        out.add(row().h(STEP_H).pl(WORDS).items_center().min_w(0.0).child(Cut::Tail.text(words).font(ty::BODY).color(c.ink).max_lines(1).grow(1.0).min_w(0.0)), STEP_H);
    }
    let height = out.y;
    el().min_w(0.0).w_full().h(height)
        .child(canvas(out.shape).absolute(0.0, 0.0).size(WORDS + step::S3, height).a11y_hidden().inert())
        .children(crew_map::glints(&out.live, &format!("run-{}", key.1)))
        .children(out.pads.into_iter().map(|pad| pad.a11y_hidden().inert()))
        .child(col().w_full().min_w(0.0).role("list").label("Steps").children(out.rows))
}

fn summary(s: &State, member: &Member, steps: &[Step], seconds: u64, open: bool, key: &(String, usize)) -> El {
    let c = &s.theme.c;
    let helpers: Vec<&Member> = steps.iter().flat_map(|step| match &step.what {
        What::Helper(helper) => vec![*helper],
        What::Parts(parts) => parts.clone(),
        _ => Vec::new(),
    }).collect();
    let did = steps.iter().filter(|step| matches!(step.what, What::Did(_) | What::Took(..))).count();
    let mut counts = Vec::new();
    if did > 0 { counts.push(plural(did, "step")); }
    if !helpers.is_empty() { counts.push(plural(helpers.len(), "helper")); }
    let counts = counts.join(", ");
    let mut bots: Vec<&str> = vec![member.seat.bot.as_str()];
    for helper in &helpers {
        if bots.len() < MOST_FACES && !bots.contains(&helper.seat.bot.as_str()) { bots.push(&helper.seat.bot); }
    }
    let worked = format!("Worked for {}", lasted(seconds));
    let key = key.clone();
    row().min_w(0.0).child(pressable(row().key(format!("bots-run-{}", key.1)).h(space::ICON_BUTTON).gap(step::S2).pr(step::S1H).items_center().min_w(0.0).shrink().radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring).role("button").label(format!("{worked}, {counts}")).expanded(open)
        .child(faces_of(s, &bots, FACE))
        .child(text(worked).font(ty::BODY).color(c.ink).max_lines(1))
        .child(Cut::Tail.text(counts).font(ty::LABEL).color(c.ink_muted).max_lines(1).shrink().min_w(0.0))
        .child(disclosure(c, open))
        .on_press(move |s: &mut State| toggle(s, &key)))
}

pub(super) fn view(s: &State, member: &Member, first: usize, until: usize, column: f32) -> Option<El> {
    let steps = steps(s, member, first, until);
    if steps.is_empty() { return None; }
    let entries = &member.entries;
    let started = first.checked_sub(1).map_or(entries[first].0, |before| entries[before].0);
    let live = until == entries.len() && busy(&member.phase) && !s.bots.chat().is_some_and(|chat| chat.held);
    let key = (member.seat.name.clone(), first);
    let open = s.bots.thread.open.contains(&key);
    if live {
        let hidden = if open { 0 } else { steps.len().saturating_sub(KEPT) };
        return Some(trace(s, member, &steps, hidden, true, started, column, &key));
    }
    if let [Step { what: What::Did(_) | What::Took(..) | What::Helper(_), .. }] = steps.as_slice() {
        return Some(trace(s, member, &steps, 0, false, started, column, &key));
    }
    let ended = entries.get(until).unwrap_or(&entries[until - 1]).0;
    Some(col().min_w(0.0).gap(step::S1)
        .child(summary(s, member, &steps, ended.saturating_sub(started), open, &key))
        .children(open.then(|| trace(s, member, &steps, 0, false, started, column, &key))))
}
