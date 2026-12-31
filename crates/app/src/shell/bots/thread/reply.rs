mod replay;

pub(in crate::shell) use replay::tick;
use replay::{Frame, Replay};

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kelvin_ax::crew::{self, Entry, Member, Party, Phase};
use rune::{Cursor, El, Key, KeyEvent, Pixels, SurfaceFit, col, el, row, spacer, text};
use rune_kit::{MarkdownStyle, glyphs};

use super::super::preview::{self, Shot};
use super::super::{State, busy, faces, works};
use super::{entries, finished, pins};
use crate::shell::{chrome::{Weight, button, icon_button}, icons};
use crate::theme::{Appearance, radius, space, step, text as ty};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum View { Schematic, Board, Solid, Case, Assembly }

impl View {
    fn id(self) -> &'static str {
        match self { Self::Schematic => "schematic", Self::Board => "board", Self::Solid => "3d", Self::Case => "case", Self::Assembly => "assembly" }
    }

    fn label(self) -> &'static str {
        match self { Self::Schematic => "Schematic", Self::Board => "Board", Self::Solid => "3D", Self::Case => "Case", Self::Assembly => "Assembly" }
    }

    fn solid(self) -> bool {
        matches!(self, Self::Solid | Self::Case | Self::Assembly)
    }
}

struct Embed<'a> {
    before: &'a str,
    view: View,
    focus: Option<String>,
    after: &'a str,
}

fn embed(words: &str) -> Option<Embed<'_>> {
    let (before, rest, fence) = words.split_once("~~~kelvin-view").map(|(a, b)| (a, b, "~~~"))
        .or_else(|| words.split_once("```kelvin-view").map(|(a, b)| (a, b, "```")))?;
    if !before.is_empty() && !before.ends_with('\n') { return None; }
    let (start, rest) = rest.split_once('\n')?;
    let (line, rest) = rest.split_once('\n')?;
    let (end, after) = rest.split_once('\n').unwrap_or((rest, ""));
    if !start.trim().is_empty() || end.trim() != fence { return None; }
    let mut fields = line.split_ascii_whitespace();
    let view = match fields.next()? {
        "schematic" => View::Schematic,
        "board" => View::Board,
        "3d" => View::Solid,
        "case" => View::Case,
        "assembly" => View::Assembly,
        _ => return None,
    };
    let parts: Vec<&str> = fields.collect();
    if parts.len() > MOST_PARTS || !parts.is_empty() && view.solid() || parts.iter().any(|part| part.len() > 32 ||
        !part.starts_with(|c: char| c.is_ascii_alphabetic()) ||
        !part.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))) { return None; }
    let focus = (!parts.is_empty()).then(|| parts.join(" "));
    Some(Embed { before: before.trim_end(), view, focus, after: after.trim_start() })
}

const MOST_PARTS: usize = 6;
const LIVE: usize = usize::MAX;
const LIVE_EVERY: Duration = Duration::from_secs(2);
const LIVE_FACE: f32 = 16.0;

#[derive(Clone, PartialEq)]
struct Source {
    run: String,
    count: usize,
    result: u64,
    dark: bool,
    live: Option<(String, usize)>,
    order: bool,
}

type Drawn = (View, Result<(Shot, Option<Shot>), String>);

#[derive(Default)]
pub(in crate::shell::bots) struct Own {
    source: Option<Source>,
    active: Option<Preview>,
    worker: rune::Latest<Drawn>,
    asked: Option<Instant>,
    late: bool,
    replay: Replay,
}

struct Preview {
    index: usize,
    view: View,
    chosen: bool,
    focus: Option<String>,
    whole: bool,
    images: BTreeMap<View, Result<Shot, String>>,
    current: BTreeSet<View>,
    loading: Option<View>,
    case: bool,
    expanded: bool,
    zoom: f32,
    pan: [f32; 2],
    start: [f32; 2],
}

impl Preview {
    fn new(index: usize, view: View, focus: Option<String>) -> Self {
        Self { index, view, chosen: false, focus, whole: false, images: BTreeMap::new(), current: BTreeSet::new(), loading: None, case: view == View::Case, expanded: false, zoom: 1.0, pan: [0.0; 2], start: [0.0; 2] }
    }

    fn live(&self) -> bool {
        self.index == LIVE
    }

    fn zoom(&mut self, factor: f32) {
        let zoom = (self.zoom * factor).clamp(1.0, 6.0);
        let ratio = if zoom == 1.0 { 0.0 } else { zoom / self.zoom };
        self.pan = self.pan.map(|offset| offset * ratio);
        self.zoom = zoom;
    }

    fn zoom_at(&mut self, factor: f32, x: f32, y: f32) {
        let before = self.zoom;
        self.zoom(factor);
        if self.zoom > 1.0 {
            let shift = 1.0 - self.zoom / before;
            self.pan[0] += x * shift;
            self.pan[1] += y * shift;
        }
    }

    fn focus(&self) -> Option<&str> {
        self.focus.as_deref().filter(|_| !self.whole && !self.view.solid())
    }
}

pub(in crate::shell::bots) fn summary(words: &str) -> &str {
    match embed(words) {
        Some(item) if item.before.is_empty() && item.after.is_empty() => item.view.label(),
        Some(item) if item.before.is_empty() => item.after,
        _ => words,
    }
}

fn latest(s: &State) -> Option<Preview> {
    let chat = s.bots.chat()?;
    let member = s.bots.member()?;
    for (index, (_, entry)) in member.entries.iter().enumerate().rev() {
        let words = match entry {
            Entry::Ended { phase: Phase::Done | Phase::Short, text } => text,
            Entry::Message(number) => {
                let message = chat.crew.message(*number)?;
                if message.to != Party::Person || !matches!(&message.from, Party::Bot(name) if name == &member.seat.name) || message.ask { continue; }
                &message.text
            }
            _ => continue,
        };
        if let Some(item) = embed(words) {
            return Some(Preview::new(index, item.view, item.focus));
        }
        if matches!(entry, Entry::Ended { phase: Phase::Done, .. }) && (finished::applies(s, member) || super::order::shown(s).is_some()) && !words.is_empty() {
            let view = if member.seat.project.as_deref().is_some_and(kelvin_ax::assembly::is_file) { View::Assembly } else { View::Board };
            return Some(Preview::new(index, view, None));
        }
    }
    None
}

fn at_work(s: &State) -> Option<&Member> {
    let chat = s.bots.chat().filter(|chat| !chat.held)?;
    let member = s.bots.member().filter(|member| busy(&member.phase))?;
    std::iter::once(member).chain(chat.crew.below(&member.seat.name)).find(|other| works(s, other) && !other.seat.run.is_empty() && crew::builds(other.seat.access))
}

fn dark(s: &State) -> bool {
    s.theme.c.appearance == Appearance::Cold
}

fn source(s: &State) -> Option<Source> {
    let member = s.bots.member().filter(|_| s.bots.shown && s.bots.store.home.is_some())?;
    Some(Source { run: member.seat.run.clone(), count: member.entries.len(), result: member.result, dark: dark(s), order: super::order::shown(s).is_some(), live: at_work(s).map(|other| (other.seat.run.clone(), other.entries.len())) })
}

fn turn(s: &mut State, next: Option<Source>) {
    let settled = next.as_ref().filter(|next| next.live.is_none()).and_then(|_| latest(s));
    let live = next.as_ref().is_some_and(|next| next.live.is_some());
    let own = &mut s.bots.thread.reply;
    if own.source.as_ref().map(|source| &source.run) != next.as_ref().map(|source| &source.run) {
        own.active = None;
        own.replay = Replay::default();
    }
    let before = own.active.take();
    own.active = if live {
        let mut preview = before.filter(Preview::live).unwrap_or_else(|| Preview::new(LIVE, View::Board, None));
        preview.current.clear();
        own.late = preview.loading.is_some();
        Some(preview)
    } else {
        own.worker.cancel();
        own.late = false;
        settled.map(|mut preview| {
            if let Some(before) = before.filter(|before| before.live() || before.index == preview.index && before.focus == preview.focus) {
                if preview.focus.is_none() { preview.images = before.images; }
                preview.images.retain(|_, image| image.is_ok());
            }
            preview
        })
    };
    own.source = next;
    seen_case(s);
    finished::found(s);
}

fn seen_case(s: &mut State) {
    let Some(work) = s.bots.store.home.as_ref().map(|home| home.work.clone()) else { return };
    let own = &mut s.bots.thread.reply;
    let (Some(preview), Some(source)) = (&mut own.active, &own.source) else { return };
    let run = source.live.as_ref().filter(|_| preview.live()).map_or(&source.run, |(run, _)| run);
    preview.case |= kelvin_ax::enclosure::saved(&work.join("tasks").join(run).join("design")).is_some();
}

fn take(s: &mut State) -> bool {
    let own = &mut s.bots.thread.reply;
    let Some((view, result)) = own.worker.take() else { return false };
    let late = std::mem::take(&mut own.late);
    let Some(preview) = &mut own.active else { return true };
    preview.loading = None;
    if !late { preview.current.insert(view); }
    match result {
        Ok((shot, small)) => {
            if let Some(small) = small.filter(|_| preview.live() || own.replay.begun()) { own.replay.keep(Frame { view, shot: small }); }
            if preview.live() && !preview.chosen { preview.view = view; }
            preview.images.insert(view, Ok(shot));
        }
        Err(_) if preview.live() && !preview.chosen => {}
        Err(error) => { preview.images.insert(view, Err(error)); }
    }
    true
}

pub(in crate::shell::bots) fn poll(s: &mut State) -> bool {
    let next = source(s);
    let same = s.bots.thread.reply.source == next;
    if !same { turn(s, next); }
    let took = take(s);
    let project = s.bots.member().and_then(|m| m.seat.project.clone());
    let waker = s.waker.clone();
    let Some(work) = s.bots.store.home.as_ref().map(|home| home.work.clone()) else { return !same || took };
    let own = &mut s.bots.thread.reply;
    let (Some(preview), Some(source)) = (&mut own.active, &own.source) else { return !same || took };
    let view = preview.view;
    let soon = preview.live() && own.asked.is_some_and(|asked| asked.elapsed() < LIVE_EVERY);
    if preview.current.contains(&view) || preview.loading == Some(view) || preview.live() && preview.loading.is_some() || soon { return !same || took; }
    preview.loading = Some(view);
    own.asked = Some(Instant::now());
    let run = source.live.as_ref().filter(|_| preview.live()).map_or_else(|| source.run.clone(), |(run, _)| run.clone());
    let either = preview.live() && !preview.chosen;
    let dark = source.dark;
    let input = (work, run, preview.focus().map(str::to_owned));
    if let Some(waker) = waker { own.worker.set_waker(waker); }
    own.worker.request(input, move |(work, run, focus)| {
        let draw = |view: View| preview::render(&work, &run, project.as_deref(), view.id(), focus.as_deref(), dark).map(|(shot, image)| {
            let small = (!view.solid() && focus.is_none()).then(|| shot.small(&image));
            (shot, small)
        });
        if !either { return (view, draw(view)); }
        match draw(View::Board) {
            Ok(drawn) if !drawn.0.spots.is_empty() => (View::Board, Ok(drawn)),
            _ => (View::Schematic, draw(View::Schematic)),
        }
    });
    !same || took
}

pub(in crate::shell::bots) fn stage(s: &mut State, index: Option<usize>, stages: &[PathBuf]) {
    let dark = dark(s);
    let own = &mut s.bots.thread.reply;
    let mut preview = Preview::new(index.unwrap_or(LIVE), View::Board, None);
    for path in stages {
        let (shot, image) = match preview::shot(path, None, View::Board.id(), None, dark) {
            Ok(drawn) => drawn,
            Err(problem) => {
                s.bots.problem = Some(problem);
                return;
            }
        };
        own.replay.keep(Frame { view: View::Board, shot: shot.small(&image) });
        preview.images.insert(View::Board, Ok(shot));
    }
    if let Some(path) = stages.last() {
        preview.images.insert(View::Schematic, preview::shot(path, None, View::Schematic.id(), None, dark).map(|(shot, _)| shot));
    }
    own.active = Some(preview);
}

pub(in crate::shell::bots) fn stage_solid(s: &mut State, index: usize, project: &std::path::Path) {
    let dark = dark(s);
    let view = if kelvin_ax::assembly::is_file(project) { View::Assembly } else { View::Case };
    let mut preview = Preview::new(index, view, None);
    preview.images.insert(view, preview::shot(project, None, view.id(), None, dark).map(|(shot, _)| shot));
    s.bots.thread.reply.active = Some(preview);
}

fn change(s: &mut State, edit: impl FnOnce(&mut Preview)) {
    if let Some(preview) = &mut s.bots.thread.reply.active { edit(preview); }
}

fn tabs(s: &State, preview: &Preview, id: &str) -> El {
    if preview.view == View::Assembly { return row().role("group").label("Assembly"); }
    let c = &s.theme.c;
    let shown = s.bots.thread.reply.replay.shown().filter(|_| !preview.expanded).map_or(preview.view, |frame| frame.view);
    row().gap(step::HALF).role("tablist").label("Working copy").focus_group()
        .children([View::Schematic, View::Board, View::Solid, View::Case].into_iter().filter(|view| *view != View::Case || preview.case).map(|view| {
            let selected = shown == view;
            el().key(format!("{id}-{}", view.id())).h(space::ICON_BUTTON).px(step::S2).radius(radius::SEGMENT).center()
                .role("tab").label(view.label()).focus_selected(selected).cursor(Cursor::Pointer)
                .fill(if selected { c.well } else { rune::Color::TRANSPARENT }).hover(c.hover).press(c.pressed)
                .child(text(view.label()).font(ty::BODY_MEDIUM).color(if selected { c.ink } else { c.ink_muted }))
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    s.bots.thread.reply.replay.stop();
                    change(s, |p| { p.view = view; p.chosen = true; p.zoom(0.0); });
                })
        }))
}

fn scope(s: &State, p: &Preview, id: &str, width: f32) -> Option<El> {
    if width < 300.0 { return None; }
    let c = &s.theme.c;
    if p.live() {
        let working = s.bots.member().map(|member| at_work(s).unwrap_or(member))?;
        return Some(row().gap(step::S2).items_center().min_w(0.0).pr(step::S1).role("status").label(format!("{} is working on this", super::who(s, working)))
            .child(if works(s, working) { faces::alive(s, &working.seat.bot, LIVE_FACE) } else { faces::face(s, &working.seat.bot, LIVE_FACE) })
            .child(text("Live").font(ty::LABEL).color(c.ink).max_lines(1)));
    }
    let Some(part) = p.focus.as_deref().filter(|_| !p.view.solid()) else {
        return (width >= 340.0).then(|| text("Working copy").font(ty::LABEL).color(c.ink_muted).pr(step::S1));
    };
    let label = if p.whole { format!("Find {part}") } else { "Show all".to_owned() };
    Some(row().items_center().min_w(0.0).shrink().gap(step::S1)
        .children((!p.whole && width > 342.0).then(|| text(part).font(ty::MONO).color(c.ink).max_lines(1).min_w(0.0).shrink()))
        .child(el().key(format!("{id}-scope")).h(space::ICON_BUTTON).px(step::S2).center().radius(radius::SEGMENT)
            .cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).role("button").label(&label)
            .child(text(label).font(ty::LABEL).color(c.ink).max_lines(1))
            .on_press(|s: &mut State| {
                s.bots.thread.reply.worker.cancel();
                change(s, |p| {
                    p.whole = !p.whole;
                    p.loading = None;
                    p.images.retain(|view, _| view.solid());
                    p.current.retain(|view| view.solid());
                    p.zoom(0.0);
                });
            })))
}

fn picture(s: &State, preview: &Preview, w: f32, h: f32, large: bool) -> El {
    let c = &s.theme.c;
    let label = format!("{} of the working copy", preview.view.label());
    let area = el().size(w, h).fill(c.ground).clip_rounded(0.0);
    if let Some(frame) = s.bots.thread.reply.replay.shown().filter(|_| !large) {
        return area.fill(frame.shot.ground(c.ground)).key("bots-view-step").role("img").label(format!("{} while it was built", frame.view.label()))
            .child(el().size(w, h).pixels_fit(&frame.shot.pixels, SurfaceFit::Fit))
            .children(s.bots.thread.reply.replay.fresh(s, fitted(&frame.shot.pixels, w, h)));
    }
    let shot = match preview.images.get(&preview.view) {
        Some(Ok(shot)) => shot,
        Some(Err(error)) => return area.center().child(col().max_w(w - step::S6).items_center().gap(step::S2)
            .child(text(error).font(ty::BODY).color(c.ink).wrap_anywhere().max_lines(3))
            .child(button(&s.theme.kit, "bots-view-retry", "Try again", Weight::Secondary).on_press(|s: &mut State| change(s, |p| { p.images.remove(&p.view); p.current.remove(&p.view); })))),
        None => return area.center().role("status").child(text(format!("Preparing {}…", preview.view.label().to_lowercase())).font(ty::LABEL).color(c.ink)),
    };
    let pixels = &shot.pixels;
    if !large {
        let place = fitted(pixels, w, h);
        let marks = if preview.live() { s.bots.thread.reply.replay.fresh(s, place) } else if let Some(parts) = preview.focus() { pins::named(s, shot, parts, place) } else if !preview.view.solid() { super::order::pins(s, shot, place).unwrap_or_else(|| pins::over(s, shot, place)) } else { Vec::new() };
        return area.fill(shot.ground(c.ground)).key("bots-view-expand").role("button").focusable(true).cursor(Cursor::Pointer)
            .label(format!("Enlarge {label}")).help("Enlarge view")
            .child(el().size(w, h).pixels_fit(pixels, SurfaceFit::Fit))
            .children(marks)
            .on_press(|s: &mut State| change(s, |p| p.expanded = true));
    }
    let zoom = preview.zoom;
    let origin = |size: f32, offset: f32| (size * (1.0 - zoom) * 0.5 + offset).clamp(size * (1.0 - zoom), 0.0);
    area.fill(shot.ground(c.ground)).key("bots-view-detail").role("img").label(label)
        .child(el().pin(Some(origin(w, preview.pan[0])), Some(origin(h, preview.pan[1])), None, None)
            .size(w * zoom, h * zoom).pixels_fit(pixels, SurfaceFit::Fit))
        .on_magnify(move |s: &mut State, e: rune::MagnifyEvent, tx| {
            tx.instant();
            change(s, |p| p.zoom_at(1.0 + e.delta, e.x - w / 2.0, e.y - h / 2.0));
            true
        })
        .on_wheel(move |s: &mut State, e: rune::WheelEvent, tx| {
            tx.instant();
            change(s, |p| p.zoom_at((e.dy * 0.006).exp(), e.x - w / 2.0, e.y - h / 2.0));
            true
        })
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx| {
            tx.instant();
            change(s, |p| {
                if d.phase == rune::Phase::Down { p.start = p.pan; }
                let limit = |dx: f32, size: f32| dx.clamp(-size * (zoom - 1.0) * 0.5, size * (zoom - 1.0) * 0.5);
                p.pan = [limit(p.start[0] + d.dx, w), limit(p.start[1] + d.dy, h)];
            });
        })
}

pub(super) fn shown(s: &State) -> Option<&Shot> {
    let p = s.bots.thread.reply.active.as_ref().filter(|p| !p.live() && p.focus().is_none() && !p.view.solid())?;
    p.images.get(&p.view)?.as_ref().ok()
}

fn fitted(pixels: &Pixels, w: f32, h: f32) -> [f32; 4] {
    let (across, down) = pixels.size();
    let scale = (w / across.max(1) as f32).min(h / down.max(1) as f32);
    let (across, down) = (across as f32 * scale, down as f32 * scale);
    [(w - across) / 2.0, (h - down) / 2.0, across, down]
}

fn panel(s: &State, p: &Preview, width: f32) -> El {
    let c = &s.theme.c;
    let shot = p.images.values().find_map(|image| image.as_ref().ok().filter(|shot| shot.board.is_some()));
    col().key("bots-view").min_w(0.0).radius(radius::PLATE).clip_rounded(radius::PLATE).border(0.5, c.rule)
        .child(row().px(step::S2).py(step::S1).items_center().child(tabs(s, p, "bots-view")).child(spacer())
            .children(scope(s, p, "bots-view", width)))
        .child(picture(s, p, width, if p.focus().is_some() { width * 5.0 / 12.0 } else { (width * 0.52).clamp(172.0, 316.0) }, false))
        .children(s.bots.thread.reply.replay.strip(s, width))
        .children(finished::verdict(s, shot.filter(|_| !p.live())))
        .children(ends(s, p).then(|| finished::sections(s)).flatten())
}

fn ends(s: &State, p: &Preview) -> bool {
    s.bots.member().and_then(|member| member.entries.iter().rposition(|(_, entry)| matches!(entry, Entry::Ended { .. }))) == Some(p.index)
}

pub(super) fn settled(s: &State) -> bool {
    s.bots.thread.reply.active.as_ref().is_some_and(|p| ends(s, p))
}

pub(super) fn live(s: &State, column: f32) -> Option<El> {
    let own = &s.bots.thread.reply;
    let p = own.active.as_ref().filter(|p| p.live())?;
    let begun = p.images.values().any(Result::is_ok) && (own.replay.moved() || s.bots.member().is_some_and(|member| member.seat.project.is_none()));
    (begun || p.chosen).then(|| panel(s, p, column.max(1.0)))
}

impl Own {
    pub(super) fn drawing(&self) -> bool {
        self.active.as_ref().is_some_and(|preview| preview.images.is_empty())
    }
}

pub(super) fn first(s: &State, index: usize) -> String {
    let part = if s.bots.thread.reply.active.as_ref().is_some_and(|preview| preview.index == index) { "before" } else { "text" };
    format!("bots-reply-{index}-{part}")
}

pub(super) fn body(s: &State, index: usize, words: &str, column: f32, style: &MarkdownStyle) -> El {
    let parsed = embed(words);
    let active = s.bots.thread.reply.active.as_ref().filter(|p| p.index == index);
    let markdown = |suffix, content| entries::markdown(format!("bots-reply-{index}-{suffix}"), content, style);
    if parsed.is_none() && active.is_none() { return markdown("text", words); }
    let (before, after) = parsed.as_ref().map_or((words, ""), |item| (item.before, item.after));
    let panel = if let Some(p) = active {
        panel(s, p, column.max(1.0))
    } else if let Some(item) = parsed {
        let view = item.view;
        let focus = item.focus;
        row().child(button(&s.theme.kit, format!("bots-preview-{index}"), &format!("Show {}", view.label().to_lowercase()), Weight::Secondary)
            .on_press(move |s: &mut State| {
                s.bots.thread.reply.worker.cancel();
                s.bots.thread.reply.active = Some(Preview::new(index, view, focus.clone()));
            }))
    } else { return markdown("text", words); };
    col().gap(step::S3).min_w(0.0)
        .children((!before.is_empty()).then(|| markdown("before", before)))
        .child(panel)
        .children((!after.is_empty()).then(|| markdown("after", after)))
}

fn close(s: &mut State) {
    change(s, |p| { p.expanded = false; p.zoom(0.0); });
}

pub(in crate::shell::bots) fn expanded(s: &State, [w, h]: [f32; 2]) -> Option<El> {
    let p = s.bots.thread.reply.active.as_ref().filter(|p| p.expanded)?;
    let c = &s.theme.c;
    let tool = |id: &str, glyph, label: &'static str, factor| icon_button(c, format!("bots-large-{id}"), glyph, space::ICON_BUTTON, false)
        .label(label).help(label).on_press(move |s: &mut State| change(s, |p| p.zoom(factor)));
    let bar = row().h(48.0).px(step::S3).gap(step::S1).items_center()
        .child(tabs(s, p, "bots-large")).child(spacer())
        .children(scope(s, p, "bots-large", w - 144.0))
        .child(tool("out", &icons::MIXED, "Zoom out", 0.75))
        .child(tool("fit", &icons::ZOOM_FIT, "Fit view", 0.0))
        .child(tool("in", &icons::PLUS, "Zoom in", 4.0 / 3.0))
        .child(icon_button(c, "bots-large-close".into(), &glyphs::CLOSE, space::ICON_BUTTON, false).label("Close preview").help("Close preview").on_press(close));
    Some(col().key("bots-view-expanded").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(c.raised)
        .modal(true, close).role("dialog").label("Working copy").child(bar)
        .child(picture(s, p, w, (h - 48.0).max(1.0), true)))
}

pub(in crate::shell::bots) fn key(s: &mut State, ev: &KeyEvent) -> bool {
    if !s.bots.thread.reply.active.as_ref().is_some_and(|p| p.expanded) { return false; }
    match &ev.key {
        Key::Escape => close(s),
        Key::Text(t) => change(s, |p| match t.as_str() {
            "+" | "=" => p.zoom(4.0 / 3.0),
            "-" => p.zoom(0.75),
            "0" => p.zoom(0.0),
            _ => {}
        }),
        _ => return false,
    }
    true
}
