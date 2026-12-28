use std::collections::BTreeSet;

use kelvin_ax::crew::{Member, Note, Part, Phase, Plan, Planned};
use rune::{Beat, Cursor, El, Sequence, col, el, row, text};

use super::super::super::chrome::{Cut, disclosure, pressable};
use super::super::{Chat, Here, State, act, faces, works};
use super::listed;
use crate::theme::{marks, radius, space, step, stroke, text as ty};

const FACE: f32 = 20.0;
const ROW_H: f32 = 32.0;
const LEVEL_GAP: f32 = 8.0;
const LANE: f32 = 9.0;
const BEND: f32 = 6.0;
const PAD_DOT: f32 = 5.0;
const NAME_W: f32 = 104.0;
const NARROW_NAME_W: f32 = 80.0;
const NARROW: f32 = 520.0;
const MOST_FACTS: usize = 5;
const FRESH: u64 = 30;
const MARK: &[Beat] = &[Beat::new(0.0).opacity(1.0), Beat::new(1.4).opacity(1.0), Beat::new(2.0).opacity(GONE)];
const GONE: f32 = 0.0;

#[derive(Default)]
pub struct Own {
    checks: BTreeSet<(String, String)>,
    facts: BTreeSet<String>,
    unfolded: BTreeSet<String>,
    changes: BTreeSet<String>,
}

pub(super) struct Placed {
    pub entry: usize,
    pub document: bool,
    pub el: El,
}

#[derive(Clone, Copy, PartialEq)]
enum Stand {
    Unstarted,
    Working,
    Waiting,
    Asks,
    Done,
    Short,
    Stopped,
}

struct Change {
    at: u64,
    parts: Vec<String>,
    facts: Vec<String>,
}

fn first<'a>(plan: &'a Plan, part: &'a Part) -> Vec<&'a str> {
    let settling = plan.parts.iter().filter(|other| other.name != part.name && other.settles.iter().any(|key| part.needs.contains(key)));
    let mut names: Vec<&str> = part.after.iter().map(String::as_str).chain(settling.map(|other| other.name.as_str())).collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn after<'a>(plan: &'a Plan, name: &str, seen: &mut BTreeSet<&'a str>) {
    let Some(part) = plan.part(name) else { return };
    for before in first(plan, part) {
        if seen.insert(before) { after(plan, before, seen); }
    }
}

fn direct<'a>(plan: &'a Plan, part: &'a Part) -> Vec<&'a str> {
    let needed = first(plan, part);
    let mut implied = BTreeSet::new();
    for name in &needed {
        after(plan, name, &mut implied);
    }
    needed.into_iter().filter(|name| !implied.contains(name)).collect()
}

fn member_of<'a>(chat: &'a Chat, part: &str) -> Option<&'a Member> {
    chat.crew.members().filter(|member| member.seat.part.as_deref() == Some(part)).last()
}

fn stand(s: &State, chat: &Chat, part: &str) -> Stand {
    let Some(member) = member_of(chat, part) else { return Stand::Unstarted };
    let asks = chat.crew.for_person().is_some_and(|message| message.on_behalf.as_deref() == Some(member.seat.name.as_str()));
    match member.phase {
        _ if asks => Stand::Asks,
        Phase::Done => Stand::Done,
        Phase::Short | Phase::Failed(_) => Stand::Short,
        Phase::Stopped => Stand::Stopped,
        _ if works(s, member) => Stand::Working,
        _ => Stand::Waiting,
    }
}

fn levels(plan: &Plan) -> Vec<(usize, &Part)> {
    let mut level = vec![0usize; plan.parts.len()];
    for _ in 0..plan.parts.len() {
        for (index, part) in plan.parts.iter().enumerate() {
            let above = first(plan, part).iter().filter_map(|name| plan.parts.iter().position(|other| other.name == *name)).map(|at| level[at] + 1).max();
            level[index] = above.unwrap_or(0);
        }
    }
    let mut ordered: Vec<(usize, &Part)> = level.into_iter().zip(&plan.parts).collect();
    ordered.sort_by_key(|(level, _)| *level);
    ordered
}

struct Trace {
    from: usize,
    last: usize,
    lane: usize,
}

fn traces(plan: &Plan, order: &[(usize, &Part)]) -> Vec<Trace> {
    let mut ends: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for (from, (_, source)) in order.iter().enumerate() {
        let Some(last) = order.iter().rposition(|(_, part)| direct(plan, part).contains(&source.name.as_str())) else { continue };
        let lane = ends.iter().position(|end| *end < from).unwrap_or(ends.len());
        if lane == ends.len() { ends.push(last); } else { ends[lane] = last; }
        out.push(Trace { from, last, lane });
    }
    out
}

fn copper(s: &State, chat: &Chat, part: &str) -> rune::Color {
    if stand(s, chat, part) == Stand::Done { marks::copper() } else { s.theme.c.raised.mix(marks::copper(), 0.6) }
}

struct Draw<'a> {
    plan: &'a Plan,
    order: Vec<(usize, &'a Part)>,
    traces: Vec<Trace>,
    gutter: f32,
}

fn wiring(s: &State, chat: &Chat, draw: &Draw, index: usize, middle: f32) -> Vec<El> {
    let mut out = Vec::new();
    let part = draw.order[index].1;
    let needed = direct(draw.plan, part);
    let end = draw.gutter - step::S1;
    let width = stroke::RING;
    for trace in &draw.traces {
        if index < trace.from || index > trace.last { continue; }
        let source = draw.order[trace.from].1.name.as_str();
        let ink = copper(s, chat, source);
        let x = draw.gutter - step::S1 - LANE * (trace.lane + 1) as f32;
        let joins = needed.contains(&source);
        let line = || el().a11y_hidden();
        if index == trace.from {
            out.push(line().pin(Some(x), Some(middle), None, Some(0.0)).w(end - x).border_sides([width, 0.0, 0.0, width], ink).corners([BEND, 0.0, 0.0, 0.0]));
        } else if index == trace.last {
            out.push(line().pin(Some(x), Some(0.0), None, None).size(end - x, middle + width / 2.0).border_sides([0.0, 0.0, width, width], ink).corners([0.0, 0.0, 0.0, BEND]));
        } else {
            out.push(line().pin(Some(x), Some(0.0), None, Some(0.0)).w(width).fill(ink));
            if joins {
                out.push(line().pin(Some(x), Some(middle - width / 2.0), None, None).size(end - x, width).fill(ink));
            }
        }
        if joins {
            out.push(line().pin(Some(end - PAD_DOT / 2.0), Some(middle - PAD_DOT / 2.0), None, None).size(PAD_DOT, PAD_DOT).radius(radius::FULL).fill(ink));
        }
    }
    out
}

fn word(s: &State, chat: &Chat, draw: &Draw, part: &Part, running: bool) -> (String, rune::Color) {
    let c = &s.theme.c;
    let words = match stand(s, chat, &part.name) {
        Stand::Unstarted => {
            let waits: Vec<String> = first(draw.plan, part).into_iter().filter(|name| stand(s, chat, name) != Stand::Done).map(str::to_owned).collect();
            if running && !waits.is_empty() { format!("Waits for {}", listed(&waits)) } else { String::new() }
        }
        Stand::Working => "Working".into(),
        Stand::Waiting => "Waiting".into(),
        Stand::Asks => return ("Needs you".into(), c.warning),
        Stand::Done => "Done".into(),
        Stand::Short => "Fell short".into(),
        Stand::Stopped => "Stopped".into(),
    };
    let strong = matches!(stand(s, chat, &part.name), Stand::Working);
    (words, if strong { c.ink } else { c.ink_muted })
}

fn facts_of(chat: &Chat, part: &Part) -> Vec<String> {
    part.needs.iter().map(|key| chat.crew.notes().iter().find(|note| note.key == *key).map_or_else(|| format!("{key}, not known yet"), |note| note.text.clone())).collect()
}

fn checks(s: &State, chat: &Chat, part: &Part, indent: f32) -> El {
    let c = &s.theme.c;
    let line = |words: &str, ink| text(words.to_owned()).font(ty::LABEL).color(ink).wrap_anywhere().selectable(true).min_w(0.0);
    let needs = facts_of(chat, part);
    col().pl(indent).pr(step::S2).pb(step::S2).gap(step::S1).min_w(0.0)
        .children(part.done.iter().map(|want| line(want, c.ink)))
        .children((!needs.is_empty()).then(|| col().pt(step::S1).gap(step::S1).child(line("Needs", c.ink_muted)).children(needs.iter().map(|need| line(need, c.ink_muted)))))
}

fn part_row(s: &State, chat: &Chat, draw: &Draw, index: usize, column: f32, marked: bool, running: bool) -> El {
    let c = &s.theme.c;
    let (level, part) = draw.order[index];
    let above = if index > 0 && draw.order[index - 1].0 != level { LEVEL_GAP } else { 0.0 };
    let (state, ink) = word(s, chat, draw, part, running);
    let member = member_of(chat, &part.name);
    let narrow = column < NARROW;
    let bot = member.map_or(part.bot.as_str(), |member| member.seat.bot.as_str());
    let face = if stand(s, chat, &part.name) == Stand::Working { faces::alive(s, bot, FACE) } else { faces::face(s, bot, FACE) };
    let open_key = (chat.id.clone(), part.name.clone());
    let open = member.is_none() && s.bots.thread.plan.checks.contains(&open_key);
    let doing = member.filter(|member| works(s, member) && !member.doing.is_empty()).map(|member| member.doing.as_str());
    let target = member.map(|member| member.seat.name.clone());
    let spoken = [Some(part.name.as_str()), Some(part.does.as_str()), (!state.is_empty()).then_some(state.as_str())].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let line = pressable(row().key(format!("bots-part-{}", part.name)).h(ROW_H).ml(draw.gutter).px(step::S1).gap(step::S2).items_center().min_w(0.0).radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring).role("button").label(spoken)
        .on_press(move |s: &mut State| match &target {
            Some(name) => act::open_member(s, name),
            None => {
                if !s.bots.thread.plan.checks.remove(&open_key) { s.bots.thread.plan.checks.insert(open_key.clone()); }
            }
        })
        .child(face)
        .child(Cut::Tail.text(part.name.clone()).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).w(if narrow { NARROW_NAME_W } else { NAME_W }))
        .child(Cut::Tail.text(doing.unwrap_or(&part.does)).font(ty::LABEL).color(c.ink_muted).max_lines(1).grow(1.0).min_w(0.0))
        .child(text(state).font(ty::LABEL).color(ink).max_lines(1));
    let changed = marked.then(|| el().key(format!("bots-changed-{}-{}", part.name, chat.crew.plan().map_or(0, |plan| plan.at)))
        .pin(Some(draw.gutter), Some(above), Some(0.0), None).h(ROW_H).radius(radius::ROW).fill(c.selected_wash)
        .sequence(Sequence::new(MARK)).a11y_hidden());
    el().w(column).min_w(0.0)
        .children(changed)
        .children(wiring(s, chat, draw, index, above + ROW_H / 2.0))
        .child(col().w_full().pt(above).min_w(0.0)
            .child(line)
            .children(open.then(|| checks(s, chat, part, draw.gutter + FACE + step::S3))))
}

fn heading(s: &State, words: &str) -> El {
    text(words).font(ty::BODY_MEDIUM).color(s.theme.c.ink).role("heading")
}

fn more_button(s: &State, key: &str, words: String, chat: &str) -> El {
    let c = &s.theme.c;
    let id = chat.to_owned();
    row().key(format!("{key}-row")).child(pressable(row().key(key.to_owned()).h(space::ICON_BUTTON).px(step::S1H).ml(-step::S1H).items_center().radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring).role("button").label(words.clone())
        .child(text(words).font(ty::LABEL).color(c.ink_muted))
        .on_press(move |s: &mut State| {
            if !s.bots.thread.plan.facts.remove(&id) { s.bots.thread.plan.facts.insert(id.clone()); }
        }))
}

fn fact_line(s: &State, words: String, after: String, column: f32) -> El {
    let c = &s.theme.c;
    let full = format!("{words} ({after})");
    row().gap(step::S2).items_center().min_w(0.0).max_w(column)
        .child(Cut::Tail.text(words).font(ty::BODY).color(c.ink).max_lines(1).min_w(0.0).shrink())
        .children((!after.is_empty()).then(|| Cut::Tail.text(after).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).max_w((column * 0.4).floor()).help(full)))
}

fn facts(chat: &Chat, plan: &Plan) -> Vec<(String, String)> {
    let shown = |note: &Note| (if note.means.is_empty() { note.text.clone() } else { note.means.clone() }, note.source.clone());
    let named = plan.facts.iter().map(|fact| chat.crew.notes().iter().find(|note| note.key == *fact).map_or_else(|| (fact.clone(), String::new()), shown));
    let chosen = chat.crew.decided().filter(|note| !plan.facts.contains(&note.key)).map(shown);
    named.chain(chosen).collect()
}

fn decided(s: &State, chat: &Chat, plan: &Plan, column: f32) -> Option<El> {
    let all = facts(chat, plan);
    if all.is_empty() { return None; }
    let open = s.bots.thread.plan.facts.contains(&chat.id);
    let hidden = all.len().saturating_sub(MOST_FACTS);
    let shown = if open { all.len() } else { all.len().min(MOST_FACTS) };
    Some(col().gap(step::S1).min_w(0.0)
        .child(heading(s, "Decided"))
        .children(all.into_iter().take(shown).map(|(words, after)| fact_line(s, words, after, column)))
        .children((hidden > 0).then(|| more_button(s, "bots-plan-more", if open { "Show fewer".into() } else { format!("{hidden} more") }, &chat.id))))
}

fn risks(s: &State, plan: &Plan) -> Option<El> {
    if plan.risks.is_empty() && plan.unchecked.is_empty() { return None; }
    let c = &s.theme.c;
    let line = |words: &str, ink| text(words.to_owned()).font(ty::BODY).color(ink).wrap().selectable(true).min_w(0.0);
    let listed = (!plan.risks.is_empty()).then(|| col().gap(step::S2).min_w(0.0)
        .child(heading(s, "Risks"))
        .children(plan.risks.iter().map(|risk| col().min_w(0.0)
            .child(line(&risk.what, c.ink))
            .child(text(&risk.check).font(ty::LABEL).color(c.ink_muted).wrap().selectable(true).min_w(0.0)))));
    let unchecked = (!plan.unchecked.is_empty()).then(|| col().gap(step::S1).min_w(0.0)
        .child(heading(s, "Left for you to check"))
        .children(plan.unchecked.iter().map(|item| line(item, c.ink_muted))));
    Some(col().gap(step::S5).min_w(0.0).children(listed).children(unchecked))
}

fn work(s: &State, chat: &Chat, planned: &Planned, column: f32, change: Option<&Change>) -> El {
    let plan = &planned.plan;
    let order = levels(plan);
    let traces = traces(plan, &order);
    let lanes = traces.iter().map(|trace| trace.lane + 1).max().unwrap_or(0);
    let gutter = if lanes == 0 { 0.0 } else { LANE * lanes as f32 + step::S2H };
    let draw = Draw { plan, order, traces, gutter };
    let running = planned.can_deliver() || chat.crew.full();
    let fresh = change.filter(|change| super::super::now().saturating_sub(change.at) < FRESH);
    let rows = (0..draw.order.len()).map(|index| {
        let marked = fresh.is_some_and(|change| change.parts.contains(&draw.order[index].1.name));
        part_row(s, chat, &draw, index, column, marked, running)
    });
    col().gap(step::S1).min_w(0.0)
        .child(heading(s, "The work"))
        .child(col().min_w(0.0).role("list").label("Parts of the work").focus_group().children(rows))
}

fn done(s: &State, chat: &Chat, plan: &Plan) -> bool {
    plan.parts.iter().all(|part| stand(s, chat, &part.name) == Stand::Done)
}

fn fold_line(s: &State, chat: &Chat, plan: &Plan, open: bool) -> El {
    let c = &s.theme.c;
    let count = plan.parts.len();
    let words = format!("Plan, {count} part{} done", if count == 1 { "" } else { "s" });
    let id = chat.id.clone();
    row().child(pressable(row().key("bots-plan-fold").h(space::ICON_BUTTON).gap(step::S2).px(step::S1H).ml(-step::S1H).items_center().radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring).role("button").label(words.clone()).expanded(open)
        .child(disclosure(c, open))
        .child(text(words).font(ty::BODY_MEDIUM).color(c.ink))
        .on_press(move |s: &mut State| {
            if !s.bots.thread.plan.unfolded.remove(&id) { s.bots.thread.plan.unfolded.insert(id.clone()); }
        }))
}

fn document(s: &State, chat: &Chat, planned: &Planned, column: f32, change: Option<&Change>) -> El {
    let c = &s.theme.c;
    let plan = &planned.plan;
    let folded = done(s, chat, plan);
    let open = !folded || s.bots.thread.plan.unfolded.contains(&chat.id);
    let body = open.then(|| col().gap(step::S5).min_w(0.0)
        .child(col().gap(step::S2).min_w(0.0)
            .child(text(&plan.goal).font(ty::BODY_STRONG).color(c.ink).wrap().selectable(true))
            .child(col().gap(step::HALF).min_w(0.0).children(plan.gets.iter().map(|get| text(get).font(ty::MESSAGE).color(c.ink).wrap().selectable(true)))))
        .children(decided(s, chat, plan, column))
        .child(work(s, chat, planned, column, change))
        .children(risks(s, plan)));
    col().key("bots-plan").w(column).gap(step::S3).min_w(0.0).role("region").label("Plan")
        .children(folded.then(|| fold_line(s, chat, plan, open)))
        .children(body)
}

fn changes(chat: &Chat, planned: &Planned) -> Option<Change> {
    let old = planned.previous.as_ref()?;
    let plan = &planned.plan;
    let parts = plan.parts.iter().filter(|part| old.part(&part.name) != Some(*part)).map(|part| part.name.clone())
        .chain(old.parts.iter().filter(|part| plan.part(&part.name).is_none()).map(|part| part.name.clone())).collect();
    let named = |fact: &String| chat.crew.notes().iter().find(|note| note.key == *fact).map_or_else(|| fact.clone(), |note| note.text.clone());
    let facts = plan.facts.iter().filter(|fact| !old.facts.contains(fact)).chain(old.facts.iter().filter(|fact| !plan.facts.contains(fact))).map(named).collect();
    Some(Change { at: planned.at, parts, facts })
}

fn changed_line(s: &State, chat: &Chat, change: &Change) -> El {
    let c = &s.theme.c;
    let open = s.bots.thread.plan.changes.contains(&chat.id);
    let id = chat.id.clone();
    let what: Vec<String> = change.parts.iter().chain(&change.facts).cloned().collect();
    col().min_w(0.0).gap(step::S1)
        .child(row().gap(step::S2).items_center().min_w(0.0)
            .child(text("Changed the plan").font(ty::LABEL).color(c.ink_muted))
            .child(pressable(row().key("bots-plan-changes").h(space::ICON_BUTTON).gap(step::S1).px(step::S1H).items_center().radius(radius::ROW), c)
                .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring).role("button").label("What changed").expanded(open)
                .child(text("What changed").font(ty::LABEL).color(c.ink))
                .child(disclosure(c, open))
                .on_press(move |s: &mut State| {
                    if !s.bots.thread.plan.changes.remove(&id) { s.bots.thread.plan.changes.insert(id.clone()); }
                })))
        .children(open.then(|| col().gap(step::S1).pl(step::S3).border_sides([0.0, 0.0, 0.0, 1.0], c.rule)
            .children(what.into_iter().map(|words| text(words).font(ty::LABEL).color(c.ink).wrap()))))
}

pub(super) fn placed(s: &State, member: &Member, column: f32) -> Vec<Placed> {
    let Some(chat) = s.bots.chat() else { return Vec::new() };
    let Some(planned) = chat.crew.plan().filter(|_| member.parent.is_none()) else { return Vec::new() };
    let change = changes(chat, planned);
    let mut out = vec![Placed { entry: planned.first_entry, document: true, el: document(s, chat, planned, column, change.as_ref()) }];
    if let Some(change) = &change {
        out.push(Placed { entry: planned.latest_entry, document: false, el: changed_line(s, chat, change) });
    }
    out
}

pub(in super::super) fn awaited(chat: &Chat) -> bool {
    let lead_done = chat.crew.lead().is_some_and(|lead| lead.phase != Phase::Working);
    chat.crew.plan().is_some_and(|planned| !planned.can_deliver()) && !chat.crew.full() && !chat.held && lead_done
}

pub(in super::super) fn agree(s: &mut State) {
    act::agree(s);
}

pub(in super::super) fn build_if_waiting(s: &mut State) {
    let Here::Chat { member, .. } = &s.bots.here else { return };
    let leading = s.bots.chat().is_some_and(|chat| awaited(chat) && chat.crew.lead().is_some_and(|lead| lead.seat.name == *member));
    if leading && act::question(s).is_none() { agree(s); }
}
