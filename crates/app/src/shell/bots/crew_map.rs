mod route;

use std::collections::BTreeMap;

use kelvin_ax::crew::{Cause, Crew, Entry, Member, Message, Party, Phase, Pointer};
use rune::{Color, Cursor, Cycle, El, LineCap, LoopSpec, Shape, canvas, col, el, row, text};
use rune_kit::glyphs;

use super::{Chat, Here, State, act, busy, faces, first_sentence, since, works};
use crate::shell::chrome::{self, Cut, Weight};
use crate::shell::icons;
use crate::theme::{marks, motion, radius, space, step, stroke, text as ty};
use route::{PAD, Part, Tone};

const INDENT: f32 = 56.0;
const NARROW_INDENT: f32 = 44.0;
const NARROW: f32 = 360.0;
const FACE_X: f32 = 16.0;
const LEAD_FACE: f32 = 36.0;
const FACE: f32 = 28.0;
const LEAD_ROW: f32 = 60.0;
const ROW: f32 = 52.0;
const GAP: f32 = 8.0;
const LINES: f32 = 16.0;
const WIRE_ROOM: f32 = 28.0;
const END: f32 = 64.0;
const GLYPH: f32 = 6.3;
const WIDTH: f32 = 2.5;
const PIECE: f32 = 4.0;
const DASH: &[(f32, f32)] = &[(0.0, 0.0), (0.006, 1.0), (0.028, 1.0), (0.045, 0.0), (1.0, 0.0)];

#[derive(Default)]
pub struct Own {
    pub at: BTreeMap<String, Pointer>,
    pub hover: Option<String>,
    pending: Option<Archive>,
}

struct Archive {
    chat: String,
    results: BTreeMap<String, u64>,
    title: String,
}

fn eligible(member: &Member) -> bool {
    member.parent.is_some() && member.phase.ended() && member.result != 0
}

pub(super) fn archived(s: &State, chat: &Chat, member: &Member) -> bool {
    eligible(member) && s.bots.store.layout.archived_helpers.get(&chat.id).and_then(|results| results.get(&member.seat.name)) == Some(&member.result)
}

fn ask_archive(s: &mut State, target: Option<&str>) {
    let Some(chat) = s.bots.chat() else { return };
    let results: BTreeMap<_, _> = chat.crew.members()
        .filter(|member| target.is_none_or(|seat| seat == member.seat.name) && eligible(member) && !archived(s, chat, member))
        .map(|member| (member.seat.name.clone(), member.result))
        .collect();
    if results.is_empty() { return; }
    let title = if results.len() == 1 {
        let Some(member) = results.keys().next().and_then(|seat| chat.crew.member(seat)) else { return };
        format!("Archive the chat with {}?", name(&chat.crew, s, member))
    } else {
        format!("Archive {} finished chats?", results.len())
    };
    s.bots.map.pending = Some(Archive { chat: chat.id.clone(), title, results });
}

fn show_archive(s: &mut State, tx: &mut rune::Tx, target: Option<&str>) {
    ask_archive(s, target);
    if s.bots.map.pending.is_some() {
        tx.scroll_to_y("crew-scroll", 0.0);
        tx.focus("crew-cancel-archive", true);
    }
}

fn confirm_archive(s: &mut State) {
    let Some(mut request) = s.bots.map.pending.take() else { return };
    let Some(chat) = s.bots.chat().filter(|chat| chat.id == request.chat) else { return };
    request.results.retain(|seat, result| chat.crew.member(seat).is_some_and(|member| eligible(member) && member.result == *result));
    if request.results.is_empty() { return; }
    let switch = s.bots.member().is_some_and(|member| request.results.contains_key(&member.seat.name));
    let lead = chat.crew.lead().map(|member| member.seat.name.clone());
    s.bots.store.layout.archived_helpers.entry(request.chat).or_default().extend(request.results);
    if switch && let Some(lead) = lead { act::open_member(s, &lead); }
}

fn archive_controls(s: &State, chat: &Chat, width: f32) -> Option<El> {
    let kit = &s.theme.kit;
    if let Some(request) = s.bots.map.pending.as_ref().filter(|request| request.chat == chat.id) {
        return Some(col().w(width).gap(step::S2)
            .child(text(request.title.clone()).font(ty::BODY_MEDIUM).color(s.theme.c.ink).wrap().w(width))
            .child(text("The crew keeps its history. You can restore archived chats here.").font(ty::LABEL).color(s.theme.c.ink_muted).wrap().w(width))
            .child(row().gap(step::S2)
                .child(chrome::button(kit, "crew-confirm-archive", "Archive", Weight::Primary).on_press(confirm_archive))
                .child(chrome::button(kit, "crew-cancel-archive", "Cancel", Weight::Secondary).on_press(|s: &mut State| s.bots.map.pending = None))));
    }
    let (mut finished, mut hidden) = (0, 0);
    for member in chat.crew.members().filter(|member| eligible(member)) {
        if archived(s, chat, member) { hidden += 1; } else { finished += 1; }
    }
    if finished + hidden == 0 { return None; }
    let id = chat.id.clone();
    Some(row().gap(step::S2)
        .children((finished > 0).then(|| chrome::button(kit, "crew-archive-finished", "Archive finished", Weight::Secondary)
            .help("Archive all finished helper chats").on_press_tx(|s: &mut State, tx| show_archive(s, tx, None))))
        .children((hidden > 0).then(|| chrome::button(kit, "crew-restore", &format!("Restore ({hidden})"), Weight::Secondary)
            .help("Restore all archived chats in this crew").on_press(move |s: &mut State| { s.bots.store.layout.archived_helpers.remove(&id); }))))
}

struct Line<'a> {
    member: &'a Member,
    parent: Option<usize>,
    asks: Option<&'a Message>,
    asks_lines: f32,
    top: f32,
    base: f32,
    height: f32,
    narrow: bool,
}

impl Line<'_> {
    fn face(&self) -> f32 {
        if self.member.parent.is_none() { LEAD_FACE } else { FACE }
    }

    fn left(&self) -> f32 {
        (if self.narrow { NARROW_INDENT } else { INDENT }) * self.member.depth as f32
    }

    fn middle(&self) -> f32 {
        self.top + self.base / 2.0
    }

    fn words(&self) -> f32 {
        self.left() + FACE_X + self.face() + step::S3
    }

    fn end(&self) -> f32 {
        if self.narrow && !(eligible(self.member) && matches!(self.member.phase, Phase::Stopped | Phase::Failed(_))) { space::ICON_BUTTON } else { END }
    }
}

pub(super) fn name(crew: &Crew, s: &State, member: &Member) -> String {
    let title = s.bots.name(&member.seat.bot).to_owned();
    let same: Vec<&Member> = crew.members().filter(|other| other.seat.bot == member.seat.bot).collect();
    match same.iter().position(|other| other.seat.name == member.seat.name) {
        Some(index) if same.len() > 1 => format!("{title} {}", index + 1),
        _ => title,
    }
}

fn lines<'a>(s: &State, chat: &'a Chat, width: f32) -> Vec<Line<'a>> {
    let crew = &chat.crew;
    let mut order: Vec<(&Member, Option<usize>)> = Vec::new();
    let mut stack: Vec<(&Member, Option<usize>)> = crew.lead().map(|lead| (lead, None)).into_iter().collect();
    while let Some((member, parent)) = stack.pop() {
        let next = if archived(s, chat, member) {
            parent
        } else {
            order.push((member, parent));
            Some(order.len() - 1)
        };
        let children: Vec<&Member> = crew.children(&member.seat.name).collect();
        stack.extend(children.into_iter().rev().map(|child| (child, next)));
    }
    let asked: Vec<&Message> = crew.open_questions().filter(|message| matches!((&message.from, &message.to), (Party::Bot(_), Party::Bot(_)))).collect();
    let wired = !asked.is_empty();
    let mut top = 0.0;
    order.into_iter().map(|(member, parent)| {
        let asks = asked.iter().copied().find(|message| message.from == Party::Bot(member.seat.name.clone()));
        let mut line = Line { member, parent, asks, asks_lines: 0.0, top, base: 0.0, height: 0.0, narrow: width < NARROW };
        line.base = if member.parent.is_none() { LEAD_ROW } else { ROW };
        let room = width - line.words() - step::S2 - if wired { WIRE_ROOM } else { 0.0 };
        line.asks_lines = asks.map_or(0.0, |message| if message.text.chars().count() as f32 * GLYPH > room { 2.0 } else { 1.0 });
        line.height = line.base + if asks.is_some() { line.asks_lines * LINES + step::S1 } else { 0.0 };
        top += line.height + GAP;
        line
    }).collect()
}

fn part_state(phase: &Phase) -> route::State {
    match phase {
        Phase::Ready => route::State::Ready,
        Phase::Working => route::State::Working,
        Phase::Waiting | Phase::Parked => route::State::Busy,
        Phase::Done | Phase::Short => route::State::Done,
        Phase::Stopped => route::State::Stopped,
        Phase::Failed(_) => route::State::Failed,
    }
}

fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

fn result(member: &Member) -> String {
    member.entries.iter().rev().find_map(|(_, entry)| match entry {
        Entry::Ended { text, .. } => Some(first_sentence(text)),
        _ => None,
    }).unwrap_or_default()
}

fn waits(crew: &Crew, s: &State, on: &[String]) -> String {
    let named: Vec<String> = on.iter().filter_map(|wait| {
        if let Some(member) = crew.member(wait) {
            return (!member.phase.ended()).then(|| name(crew, s, member));
        }
        let message = crew.message(wait.strip_prefix('m')?.parse().ok()?)?;
        match &message.to {
            Party::Bot(to) => Some(name(crew, s, crew.member(to)?)),
            _ => Some("you".to_owned()),
        }
    }).collect();
    match named.as_slice() {
        [] => "Waiting".to_owned(),
        [one] => format!("Waits for {one}"),
        [one, two] => format!("Waits for {one} and {two}"),
        [one, two, three] => format!("Waits for {one}, {two} and {three}"),
        [one, two, rest @ ..] => format!("Waits for {one}, {two} and {} more", rest.len()),
    }
}

pub(super) fn told(crew: &Crew, s: &State, member: &Member) -> String {
    let doing = || if member.doing.is_empty() { plain(&member.seat.job) } else { member.doing.clone() };
    match &member.phase {
        Phase::Ready | Phase::Working => doing(),
        Phase::Waiting | Phase::Parked => waits(crew, s, &member.on),
        Phase::Done | Phase::Short => Some(result(member)).filter(|words| !words.is_empty()).unwrap_or_else(|| "Finished".to_owned()),
        Phase::Stopped => "Stopped".to_owned(),
        Phase::Failed(cause) => Some(result(member)).filter(|words| !words.is_empty()).unwrap_or_else(|| match cause {
            Cause::Died => "Stopped unexpectedly",
            Cause::Hung => "Stopped answering",
            Cause::Limit => "Reached its usage limit",
            Cause::Account => "Could not sign in to its account",
            Cause::Share => "Used its time or tokens",
        }.to_owned()),
    }
}

fn state_word(phase: &Phase) -> &'static str {
    match phase {
        Phase::Ready => "Ready",
        Phase::Working => "Working",
        Phase::Waiting | Phase::Parked => "Waiting",
        Phase::Done | Phase::Short => "Finished",
        Phase::Stopped => "Stopped",
        Phase::Failed(_) => "Failed",
    }
}

fn model_name(s: &State, member: &Member) -> String {
    let model = &member.seat.model;
    s.bots.account(&model.account).and_then(|account| account.models.iter().find(|offered| offered.id == model.model))
        .map_or_else(|| model.model.clone(), |offered| offered.name.clone())
}

fn end(s: &State, line: &Line, who: &str) -> El {
    let c = &s.theme.c;
    let member = line.member;
    let held = row().w(line.end()).justify_end().items_center().gap(step::HALF);
    let aged = (!line.narrow).then(|| text(&since(member.since)).font(ty::LABEL).color(c.ink_muted).max_lines(1));
    if s.bots.map.hover.as_deref() != Some(member.seat.name.as_str()) {
        return held.children(aged);
    }
    let target = member.seat.name.clone();
    if busy(&member.phase) {
        return held.child(chrome::icon_button(c, format!("crew-stop-{target}"), &icons::STOP, space::ICON_BUTTON, false)
            .role("button").label(format!("Stop {who}")).help("Stop").on_press(move |s: &mut State| act::stop(s, &target)));
    }
    let held = if eligible(member) {
        let name = target.clone();
        held.child(chrome::icon_button(c, format!("crew-archive-{name}"), &icons::PANEL_HIDE, space::ICON_BUTTON, false)
            .role("button").label(format!("Archive {who}")).help("Archive chat").on_press_tx(move |s: &mut State, tx| show_archive(s, tx, Some(&name))))
    } else {
        held
    };
    if matches!(member.phase, Phase::Stopped | Phase::Failed(_)) {
        return held.child(chrome::icon_button(c, format!("crew-go-{target}"), &glyphs::TRIANGLE_RIGHT, space::ICON_BUTTON, false)
            .role("button").label(format!("Continue {who}")).help("Continue").on_press(move |s: &mut State| act::again(s, &target)));
    }
    if eligible(member) { held } else { held.children(aged) }
}

fn member_row(s: &State, crew: &Crew, line: &Line, width: f32, shown: bool) -> El {
    let c = &s.theme.c;
    let member = line.member;
    let who = name(crew, s, member);
    let said = told(crew, s, member);
    let model = crew.lead().filter(|lead| !line.narrow && lead.seat.model.model != member.seat.model.model).map(|_| model_name(s, member));
    let working = works(s, member);
    let face = if working { faces::alive(s, &member.seat.bot, line.face()) } else { faces::face(s, &member.seat.bot, line.face()) };
    let failed = matches!(member.phase, Phase::Failed(_));
    let left = line.left();
    let text_x = line.words() - left;
    let top = (line.base - 36.0) / 2.0;
    let reserved = if line.narrow && s.bots.map.hover.as_deref() != Some(member.seat.name.as_str()) { 0.0 } else { line.end() + step::S2 };
    let title = row().h(20.0).gap(step::S2).items_center().min_w(0.0)
        .child(if line.narrow { Cut::Middle } else { Cut::Tail }.text(who.clone()).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).min_w(0.0).shrink())
        .children(model.map(|model| Cut::Tail.text(model).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).shrink()));
    let words = col().absolute(text_x, top).w((width - left - text_x - reserved - step::S2).max(0.0)).min_w(0.0)
        .child(title)
        .child(Cut::Tail.text(said.clone()).font(ty::LABEL).color(if failed { c.error } else { c.ink_muted }).max_lines(1).min_w(0.0));
    let target = member.seat.name.clone();
    let entered = target.clone();
    let keyed = target.clone();
    el().key(format!("crew-row-{target}")).absolute(left, line.top).size(width - left, line.height)
        .radius(radius::CONTROL).fill(if shown { c.active } else { Color::TRANSPARENT }).hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer).focusable(true).focus_selected(shown).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
        .role("listitem").label(format!("{who}, {}, {said}", state_word(&member.phase)))
        .on_press(move |s: &mut State| act::open_member(s, &target))
        .on_hover_change(move |s: &mut State, inside, _| {
            if inside {
                s.bots.map.hover = Some(entered.clone());
            } else if s.bots.map.hover.as_deref() == Some(entered.as_str()) {
                s.bots.map.hover = None;
            }
        })
        .on_key(move |s: &mut State, ev, tx| match &ev.key {
            rune::Key::Backspace | rune::Key::Delete => {
                if s.bots.chat().and_then(|chat| chat.crew.member(&keyed)).is_some_and(|member| member.phase.ended()) {
                    show_archive(s, tx, Some(&keyed));
                } else {
                    act::stop(s, &keyed);
                }
                true
            }
            rune::Key::Text(typed) if typed == "c" && s.bots.chat().and_then(|chat| chat.crew.member(&keyed)).is_some_and(|member| matches!(member.phase, Phase::Stopped | Phase::Failed(_))) => {
                act::again(s, &keyed);
                true
            }
            _ => false,
        })
        .child(el().absolute(FACE_X, (line.base - line.face()) / 2.0).child(face))
        .child(words)
        .child(el().absolute(width - left - line.end() - step::S2, (line.base - space::ICON_BUTTON) / 2.0).h(space::ICON_BUTTON).center_y().child(end(s, line, &who).h(space::ICON_BUTTON)))
        .children(line.asks.map(|message| {
            el().absolute(text_x, top + 36.0 + step::S1).w((width - left - text_x - step::S2).max(0.0))
                .child(Cut::Tail.text(plain(&message.text)).font(ty::LABEL).color(c.ink).max_lines(line.asks_lines as usize).w_full())
        }))
}

fn dot(at: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    (0..24).map(|step| {
        let angle = step as f32 / 24.0 * std::f32::consts::TAU;
        [at[0] + radius * angle.cos(), at[1] + radius * angle.sin()]
    }).collect()
}

fn dashed(mut shape: Shape, points: &[[f32; 2]], color: Color) -> Shape {
    let (on, off) = (4.0, 3.0);
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let at = |d: f32| [a[0] + (b[0] - a[0]) * d / length, a[1] + (b[1] - a[1]) * d / length];
        let mut d = 0.0;
        while d < length {
            let phase = (travelled + d) % (on + off);
            let drawn = phase < on;
            let next = (d + if drawn { on - phase } else { on + off - phase }).min(length);
            if drawn {
                shape = shape.line(at(d), at(next), stroke::HAIRLINE, LineCap::Butt, color);
            }
            d = next.max(d + 0.01);
        }
        travelled += length;
    }
    shape
}

fn wires(mut shape: Shape, s: &State, rows: &[Line], crew: &Crew, width: f32) -> Shape {
    let color = s.theme.c.warning;
    let asked = crew.open_questions().filter_map(|message| match (&message.from, &message.to) {
        (Party::Bot(from), Party::Bot(to)) => Some((from, to)),
        _ => None,
    });
    let row_of = |name: &str| rows.iter().find(|line| line.member.seat.name == name);
    for (index, (from, to)) in asked.enumerate() {
        let (Some(from), Some(to)) = (row_of(from), row_of(to)) else { continue };
        let pad = (width - WIRE_ROOM + step::S1).floor() + 0.5;
        let lane = (width - step::S1 - 6.0 * index.min(2) as f32).floor() + 0.5;
        let (a, b) = (from.middle().floor() + 0.5, to.middle().floor() + 0.5);
        let bend = 6.0_f32.min((a - b).abs() / 2.0);
        let down = (b - a).signum();
        let points = [[pad, a], [lane - bend, a], [lane, a + bend * down], [lane, b - bend * down], [lane - bend, b], [pad, b]];
        shape = dashed(shape, &points, color);
        for y in [a, b] {
            shape = shape.fill(dot([pad, y], 3.0), color);
        }
    }
    shape
}

pub(super) fn glints(live: &[Vec<[f32; 2]>], key: &str) -> Vec<El> {
    if motion::reduced() { return Vec::new(); }
    let light = marks::silkscreen().alpha(0.55);
    let mut out = Vec::new();
    for (trace, path) in live.iter().enumerate() {
        let total: f32 = path.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        let mut travelled = 0.0;
        for (leg, pair) in path.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let count = (length / PIECE).ceil().max(1.0) as usize;
            for index in 0..count {
                let at = |i: usize| [a[0] + (b[0] - a[0]) * i as f32 / count as f32, a[1] + (b[1] - a[1]) * i as f32 / count as f32];
                let (p, q) = (at(index), at(index + 1));
                let origin = [p[0].min(q[0]).floor() - 2.0, p[1].min(q[1]).floor() - 2.0];
                let size = [p[0].max(q[0]) - origin[0] + 2.0, p[1].max(q[1]) - origin[1] + 2.0];
                let local = |v: [f32; 2]| [v[0] - origin[0], v[1] - origin[1]];
                let phase = 0.19 * trace as f32 + 0.3 * (travelled + length * (index as f32 + 0.5) / count as f32) / total;
                let cycle = Cycle { period: 2.0, phase, stops: DASH, still: 0.0, fps: Cycle::DISPLAY_RATE };
                out.push(canvas(Shape::new().line(local(p), local(q), WIDTH, LineCap::Butt, light))
                    .key(format!("{key}-glint-{trace}-{leg}-{index}")).absolute(origin[0], origin[1]).size(size[0], size[1])
                    .looping(LoopSpec::cycle(cycle)).a11y_hidden().inert());
            }
            travelled += length;
        }
    }
    out
}

fn drawing(s: &State, chat: &Chat, width: f32) -> El {
    let c = &s.theme.c;
    let crew = &chat.crew;
    let rows = lines(s, chat, width);
    let height = rows.last().map_or(0.0, |line| line.top + line.height);
    let wired = crew.open_questions().any(|message| matches!((&message.from, &message.to), (Party::Bot(_), Party::Bot(_))));
    let row_width = width - if wired { WIRE_ROOM } else { 0.0 };
    let parts: Vec<Part> = rows.iter().map(|line| Part {
        parent: line.parent,
        center: line.left() + FACE_X + line.face() / 2.0,
        size: line.face(),
        pad: line.left() + FACE_X - step::S2 + step::HAIR,
        y: line.middle(),
        state: part_state(&line.member.phase),
    }).collect();
    let board = route::route(&parts);
    let ground = c.ground;
    let color = |tone: Tone| match tone {
        Tone::Faded => ground.mix(marks::copper(), 0.35),
        Tone::Copper => marks::copper(),
        Tone::Error => c.error,
    };
    let mut shape = Shape::new();
    for line in &board.lines {
        let cap = if line.square { LineCap::Butt } else { LineCap::Round };
        shape = shape.stroke_with(line.points.clone(), false, WIDTH, cap, color(line.tone));
    }
    for pad in &board.pads {
        shape = shape.fill(dot(pad.at, PAD), color(pad.tone));
        if !pad.filled {
            shape = shape.fill(dot(pad.at, 1.75), ground);
        }
    }
    let shown = match &s.bots.here {
        Here::Chat { member, .. } => member.as_str(),
        _ => "",
    };
    el().w(width).h(height)
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).role("list").label("Crew").focus_group()
            .children(rows.iter().map(|line| member_row(s, crew, line, row_width, line.member.seat.name == shown))))
        .child(canvas(wires(shape, s, &rows, crew, width)).key("crew-copper").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).a11y_hidden().inert())
        .children(glints(&board.live, "crew"))
}

fn summary(s: &State, chat: &Chat) -> El {
    let c = &s.theme.c;
    let members: Vec<&Member> = chat.crew.members().filter(|member| !archived(s, chat, member)).collect();
    let count = |is: fn(&Phase) -> bool| members.iter().filter(|member| is(&member.phase)).count();
    let mut words = vec![if members.len() == 1 { "1 bot".to_owned() } else { format!("{} bots", members.len()) }];
    let counted = [
        if chat.held { (count(busy), "paused") } else { (count(|phase| *phase == Phase::Working), "working") },
        (count(|phase| matches!(phase, Phase::Done | Phase::Short)), "finished"),
        (count(|phase| *phase == Phase::Stopped), "stopped"),
        (count(|phase| matches!(phase, Phase::Failed(_))), "failed"),
    ];
    words.extend(counted.iter().filter(|(number, _)| *number > 0).map(|(number, word)| format!("{number} {word}")));
    let lead = chat.crew.lead().map(|lead| lead.seat.name.clone()).filter(|_| !chat.held && members.iter().any(|member| busy(&member.phase)));
    row().h(space::ICON_BUTTON).items_center().gap(step::S3)
        .child(Cut::Tail.text(words.join(", ")).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).grow(1.0))
        .children(lead.map(|lead| chrome::button(&s.theme.kit, "crew-stop-all", "Stop all", Weight::Secondary).on_press(move |s: &mut State| act::stop(s, &lead))))
}

fn decision(s: &State, chat: &Chat) -> Option<El> {
    let c = &s.theme.c;
    let asked = chat.crew.for_person()?;
    let name_of = asked.on_behalf.as_deref().or(match &asked.from {
        Party::Bot(name) => Some(name.as_str()),
        _ => None,
    })?;
    let member = chat.crew.member(name_of)?;
    let who = name(&chat.crew, s, member);
    let open = name_of.to_owned();
    let words = format!("{who} needs a decision");
    Some(row().key("crew-decision").h(space::CONTROL).px(step::S2).gap(step::S3).items_center()
        .radius(radius::CONTROL).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true)
        .focus_ring(stroke::RING, -stroke::RING, c.focus_ring).role("button").label(words.clone())
        .on_press(move |s: &mut State| act::open_member(s, &open))
        .child(faces::face(s, &member.seat.bot, FACE))
        .child(Cut::Tail.text(words).font(ty::BODY_MEDIUM).color(c.warning).max_lines(1).min_w(0.0)))
}

fn notes(s: &State, chat: &Chat, width: f32) -> Option<El> {
    let c = &s.theme.c;
    if chat.crew.notes().is_empty() { return None; }
    let entries = chat.crew.notes().iter().enumerate().map(|(index, note)| {
        let author = match &note.by {
            Party::Bot(name) => chat.crew.member(name).map(|member| faces::face(s, &member.seat.bot, 14.0)),
            _ => None,
        };
        col().py(step::S2H).gap(step::S1)
            .border_sides([if index == 0 { 0.0 } else { 0.5 }, 0.0, 0.0, 0.0], c.rule)
            .children((!note.means.is_empty()).then(|| text(&plain(&note.means)).font(ty::BODY).color(c.ink).w(width).wrap()))
            .child(if note.means.is_empty() {
                text(&plain(&note.text)).font(ty::BODY).color(c.ink).w(width).wrap()
            } else {
                text(&plain(&note.text)).font(ty::LABEL).color(c.ink).w(width).wrap()
            })
            .child(row().gap(step::S1H).items_center()
                .children(author)
                .child(Cut::Tail.text(note.source.clone()).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0)))
    });
    Some(col().w(width).pt(28.0 - step::S4).child(text("Agreed").font(ty::BODY_MEDIUM).color(c.ink).pb(step::S1)).children(entries))
}

pub(super) fn cancel_archive(s: &mut State) -> bool {
    s.bots.map.pending.take().is_some()
}

pub(super) fn view(s: &State, width: f32, height: f32) -> El {
    let column = col().key("crew-map").w(width).h(height);
    let Some(chat) = s.bots.chat() else { return column };
    let pad = if width < NARROW { step::S3 } else { step::S6 };
    let inner = (width - 2.0 * pad).max(0.0);
    column.child(chrome::scrolled(col().key("crew-scroll").w(width).h(height).min_h(0.0))
        .child(col().padding(pad).gap(step::S4)
            .child(summary(s, chat))
            .children(archive_controls(s, chat, inner))
            .children(decision(s, chat))
            .child(drawing(s, chat, inner))
            .children(notes(s, chat, inner))))
}
