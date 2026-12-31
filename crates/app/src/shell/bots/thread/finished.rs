use std::collections::BTreeMap;
use std::path::PathBuf;

use kelvin_ax::crew::{Member, Note, Phase};
use rune::{Align, Cursor, El, Side, SurfaceFit, TextEdit, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::super::super::model::field_length;
use super::super::super::chrome::{Cut, Weight, button, choice_mark, icon_button, pressable, surface, tick};
use super::super::preview::Shot;
use super::super::{Here, State, act, composer};
use super::pins;
use crate::theme::{motion, radius, size, space, step, stroke, text as ty};

const MENU_W: f32 = 280.0;
const GLIMPSE_W: f32 = 60.0;
const GLIMPSE_H: f32 = 40.0;
const ROUND_IT: f32 = 1.5;
const NEAREST: f32 = 0.75;
const MARK: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    Gerbers,
    Parts,
    Case,
    Firmware,
}

impl Made {
    fn name(self) -> &'static str {
        match self {
            Made::Gerbers => "Gerbers",
            Made::Parts => "Parts list",
            Made::Case => "Case",
            Made::Firmware => "Firmware",
        }
    }

    fn glyph(self) -> &'static rune::Icon {
        match self {
            Made::Gerbers => &glyphs::FOLDER,
            Made::Parts => &glyphs::FILE_TEXT,
            Made::Case => &glyphs::FILE,
            Made::Firmware => &glyphs::FILE_CODE,
        }
    }
}

#[derive(Default)]
pub struct Finished {
    pub files: Vec<(Made, PathBuf)>,
    pub saved_version: Option<String>,
}

#[derive(Default)]
pub struct Own {
    pub made: BTreeMap<String, Finished>,
    pub files_open: bool,
    pub(super) lit: Option<usize>,
    pub(in super::super) changing: Option<String>,
}

pub(super) fn applies(s: &State, member: &Member) -> bool {
    member.parent.is_none() && matches!(member.phase, Phase::Done | Phase::Short) && s.bots.chat().is_some_and(|chat| chat.crew.plan().is_some_and(|planned| planned.can_deliver() || chat.crew.full()))
}

pub(in super::super) fn found(s: &mut State) {
    let Some((id, folder)) = s.bots.chat().and_then(|chat| Some((chat.id.clone(), chat.project.as_ref()?.parent()?.to_owned()))) else { return };
    let files: Vec<_> = [(Made::Gerbers, "fab"), (Made::Case, "case"), (Made::Firmware, "firmware")].into_iter()
        .map(|(kind, name)| (kind, folder.join(name))).filter(|(_, path)| path.read_dir().is_ok_and(|mut files| files.next().is_some())).collect();
    if !files.is_empty() { s.bots.thread.finished.made.entry(id).or_default().files = files; }
}

fn open_project(s: &mut State) {
    let Some(file) = s.bots.chat().and_then(|chat| chat.project.clone()) else { return };
    super::super::leave(s);
    if !crate::shell::workspace::open_project(s, file.clone(), false) {
        crate::project_manager::open_in_place(s, file, false);
    }
}

fn open_file(s: &mut State, path: &std::path::Path) {
    s.bots.thread.finished.files_open = false;
    if !cfg!(test) && !rune::is_headless() && !crate::project_manager::files::open_in_system(path.as_os_str()) {
        s.bots.problem = Some(format!("Kelvin could not open {}.", path.display()));
    }
}

pub(super) fn change_this(s: &mut State, words: &str, tx: &mut rune::Tx) {
    s.bots.thread.finished.changing = Some(words.to_owned());
    tx.focus(composer::INPUT, false);
}

pub(super) fn lit(s: &State) -> Option<usize> {
    let own = &s.bots.thread.finished;
    let Some(changing) = &own.changing else { return own.lit };
    s.bots.chat()?.crew.decided().position(|note| note.text == *changing)
}

pub(super) fn light(s: &mut State, index: usize, on: bool) {
    let lit = &mut s.bots.thread.finished.lit;
    if on { *lit = Some(index); } else if *lit == Some(index) { *lit = None; }
}

fn undo(s: &mut State) {
    let Here::Chat { chat, .. } = &s.bots.here else { return };
    let Some(version) = s.bots.thread.finished.made.get(chat).and_then(|made| made.saved_version.clone()) else { return };
    s.bots.edit = TextEdit::new(&format!("Undo all of this. Put the project back to the version saved before you started, {version}."));
    act::send(s);
}

pub(super) fn section(s: &State, words: &str) -> El {
    col().px(step::S4).pt(step::S4).pb(step::S2).min_w(0.0)
        .child(text(words).font(ty::BODY_MEDIUM).color(s.theme.c.ink).role("heading").mb(step::S1))
}

fn short(s: &State, member: &Member) -> Option<El> {
    if member.phase != Phase::Short { return None; }
    let c = &s.theme.c;
    let missed: Vec<(String, Option<String>)> = member.points.iter().filter_map(|point| match (&point.found, &point.claim) {
        (Some((true, _)), _) => None,
        (Some((false, found)), _) => Some((point.want.clone(), Some(found.clone()))),
        (None, Some((_, claim))) => Some((point.want.clone(), Some(format!("Not confirmed: {claim}")))),
        (None, None) => Some((point.want.clone(), None)),
    }).collect();
    if missed.is_empty() { return None; }
    Some(section(s, "Fell short").key("bots-short").gap(step::S2).pb(step::S4)
        .children(missed.into_iter().map(|(want, found)| col().min_w(0.0).gap(step::HALF)
            .child(text(want).font(ty::BODY).color(c.ink).wrap_anywhere().selectable(true))
            .children(found.map(|found| text(found).font(ty::LABEL).color(c.error).wrap_anywhere().selectable(true))))))
}

fn check(s: &State, name: &str, met: bool, detail: &str) -> El {
    let c = &s.theme.c;
    let clean = met && detail.starts_with("No ");
    let mark = match (met, clean) {
        (true, true) => icon(&glyphs::CHECK_SMALL, MARK).color(c.ink),
        (true, false) => el().size(MARK, MARK).center().child(el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::FULL).border(stroke::RING, c.warning)),
        _ => icon(&glyphs::CIRCLE_X, MARK).color(c.error),
    };
    let words = if clean { format!("{name} checks pass") } else { format!("{name}: {detail}") };
    row().gap(step::S1).items_center().min_w(0.0).child(mark.a11y_hidden())
        .child(Cut::Tail.text(words).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).min_w(0.0).shrink())
}

pub(super) fn verdict(s: &State, shot: Option<&Shot>) -> Option<El> {
    let c = &s.theme.c;
    let member = s.bots.member().filter(|member| applies(s, member) || super::order::shown(s).is_some())?;
    let checks = [("erc", "Electrical"), ("drc", "Board")].into_iter().filter_map(|(key, name)| {
        let (met, detail) = member.points.iter().find(|point| point.want.eq_ignore_ascii_case(key))?.found.as_ref()?;
        Some(check(s, name, *met, detail))
    });
    let units = s.doc.cursor.units;
    let tenth = |mm: f64| (mm * 10.0).round() as i64 * 100_000;
    let board = shot.and_then(|shot| shot.board).filter(|(parts, _)| *parts > 0).map(|(parts, [w, h])| {
        let count = if parts == 1 { "1 part".to_owned() } else { format!("{parts} parts") };
        if w > 0.0 && h > 0.0 { vec![count, format!("{} × {} {}", field_length(tenth(w), units), field_length(tenth(h), units), units.short_name())] } else { vec![count] }
    }).unwrap_or_default();
    let assembly = member.points.iter().filter(|p| matches!(p.want.as_str(), "Assembly" | "Assembly error" | "Warning" | "Not checked") || p.want.ends_with(" drc") || p.want.ends_with(" erc")).filter_map(|p| {
        let (met, detail) = p.found.as_ref()?;
        Some(check(s, &p.want, *met, detail))
    });
    let all: Vec<El> = checks.chain(assembly).chain(board.into_iter().map(|fact| text(fact).font(ty::BODY).color(c.ink_muted).max_lines(1))).collect();
    (!all.is_empty()).then(|| row().key("bots-verdict").flex_wrap().gap(step::S4).px(step::S3).py(step::S2H).min_w(0.0).items_center().border_sides([1.0, 0.0, 0.0, 0.0], c.rule)
        .role("group").label("Checks").children(all))
}

pub(super) fn glimpse(shot: &Shot, [x, y, w, h]: [f32; 4]) -> El {
    let (across, down) = shot.pixels.size();
    let (across, down) = (across.max(1) as f32, down.max(1) as f32);
    let near = (GLIMPSE_W / (w * across * ROUND_IT).max(1.0)).min(GLIMPSE_H / (h * down * ROUND_IT).max(1.0)).min(NEAREST);
    let scale = near.max(GLIMPSE_W / across).max(GLIMPSE_H / down);
    let (across, down) = (across * scale, down * scale);
    let left = (GLIMPSE_W / 2.0 - (x + w / 2.0) * across).clamp(GLIMPSE_W - across, 0.0);
    let top = (GLIMPSE_H / 2.0 - (y + h / 2.0) * down).clamp(GLIMPSE_H - down, 0.0);
    el().size(GLIMPSE_W, GLIMPSE_H).clip_rounded(radius::ROW).a11y_hidden().inert()
        .child(el().absolute(left, top).size(across, down).pixels_fit(&shot.pixels, SurfaceFit::Fit))
}

fn choice(s: &State, index: usize, note: &Note, shot: Option<&Shot>) -> El {
    let c = &s.theme.c;
    let words = note.text.clone();
    let lit = lit(s) == Some(index);
    let spot = shot.and_then(|shot| Some((shot, *pins::boxes(shot, note).first()?)));
    pressable(row().key(format!("bots-decided-{index}")).gap(step::S3).items_center().padding(step::S2).mx(-step::S2).min_w(0.0).radius(radius::CONTROL), c)
        .fill(if lit { c.hover } else { rune::Color::TRANSPARENT })
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
        .role("button").label(format!("Decision {}, {words}. Change it", index + 1))
        .child(pins::badge(s, index + 1, spot.is_some()))
        .child(col().grow(1.0).min_w(0.0).gap(step::HALF)
            .child(text(&note.text).font(ty::BODY).color(c.ink).wrap_anywhere())
            .child(text(&note.instead).font(ty::LABEL).color(c.ink_muted).wrap_anywhere()))
        .child(text("Change").font(ty::LABEL_STRONG).color(if lit { c.ink } else { rune::Color::TRANSPARENT }).a11y_hidden())
        .children(spot.map(|(shot, spot)| glimpse(shot, spot)))
        .on_hover_change(move |s: &mut State, inside, _| light(s, index, inside))
        .on_press_tx(move |s: &mut State, tx| change_this(s, &words, tx))
}

fn decided(s: &State) -> Option<El> {
    let shot = super::reply::shown(s);
    let notes: Vec<&Note> = s.bots.chat()?.crew.decided().collect();
    (!notes.is_empty()).then(|| section(s, "Decided for you")
        .children(notes.into_iter().enumerate().map(|(index, note)| choice(s, index, note, shot))))
}

fn look(s: &mut State, item: &str) {
    let Some(id) = s.bots.chat().map(|chat| chat.id.clone()) else { return };
    let looked = s.bots.store.layout.looked.entry(id).or_default();
    if !looked.remove(item) { looked.insert(item.to_owned()); }
}

fn unchecked(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let chat = s.bots.chat()?;
    let items = &chat.crew.plan()?.plan.unchecked;
    let looked = s.bots.store.layout.looked.get(&chat.id);
    (!items.is_empty()).then(|| section(s, "Left for you to check")
        .children(items.iter().enumerate().map(|(index, item)| {
            let done = looked.is_some_and(|looked| looked.contains(item));
            let words = item.clone();
            pressable(row().key(format!("bots-look-{index}")).min_h(space::CONTROL).gap(step::S3).items_center().px(step::S2).py(step::S1H).mx(-step::S2).min_w(0.0).radius(radius::CONTROL), c)
                .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
                .role("checkbox").label(item.clone()).checked(done)
                .child(el().size(pins::SIZE, pins::SIZE).center().a11y_hidden().child(tick(c, done)))
                .child(text(item).font(ty::BODY).color(if done { c.ink_muted } else { c.ink }).wrap_anywhere().grow(1.0).min_w(0.0))
                .on_press(move |s: &mut State| look(s, &words))
        })))
}

pub(super) fn files_menu(s: &State, member: &Member) -> Option<El> {
    let finished = &s.bots.thread.finished;
    if !finished.files_open || !applies(s, member) { return None; }
    let made = finished.made.get(&s.bots.chat()?.id).filter(|made| !made.files.is_empty())?;
    let c = &s.theme.c;
    Some(surface(c).key("bots-files-menu").w(MENU_W).padding(step::S1).gap(step::HALF)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .anchored_fit("bots-files", Side::Top, Align::End, step::S1)
        .modal(true, |s: &mut State| s.bots.thread.finished.files_open = false)
        .role("menu").label("Files").focus_group()
        .children(made.files.iter().enumerate().map(|(index, (kind, path))| {
            let path = path.clone();
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
            let item = pressable(row().key(format!("bots-file-{}", kind.name())).h(space::CONTROL).px(step::S2).gap(step::S2H).items_center().min_w(0.0).radius(radius::ROW), c)
                .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
                .role("menuitem").label(kind.name())
                .child(icon(kind.glyph(), MARK).color(c.ink_muted).a11y_hidden())
                .child(text(kind.name()).font(ty::BODY).color(c.ink).max_lines(1))
                .child(spacer())
                .children(name.map(|name| Cut::Middle.text(name).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).shrink()))
                .on_press(move |s: &mut State| open_file(s, &path));
            if index == 0 { item.autofocus() } else { item }
        })))
}

fn actions(s: &State, made: &Finished) -> Option<El> {
    let c = &s.theme.c;
    let open = s.bots.thread.finished.files_open;
    let project = s.bots.chat().is_some_and(|chat| chat.project.is_some());
    if !project && made.files.is_empty() && made.saved_version.is_none() { return None; }
    let files = (!made.files.is_empty()).then(|| button(&s.theme.kit, "bots-files", "Files", Weight::Secondary).h(space::PRIMARY_H).gap(step::S1H).expanded(open)
        .child(choice_mark(c, open))
        .on_press(|s: &mut State| s.bots.thread.finished.files_open = !s.bots.thread.finished.files_open));
    Some(foot(row().flex_wrap().gap(space::BUTTON_GAP).items_center()
        .children(made.saved_version.as_ref().map(|_| composer::quiet(s, "bots-undo-all", "Undo all", true).ml(-step::S2H).on_press(undo)))
        .child(spacer())
        .children(project.then(|| super::order::button(s, Weight::Secondary)).flatten())
        .children(files)
        .children(project.then(|| button(&s.theme.kit, "bots-open-project", "Open the project", Weight::Primary).h(space::PRIMARY_H).on_press(open_project)))))
}

pub(super) fn foot(el: El) -> El {
    el.px(step::S4).py(step::S3)
}

pub(in super::super) fn chip(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let words = s.bots.thread.finished.changing.as_ref()?;
    Some(row().key("bots-changing").min_h(space::ICON_BUTTON).pl(step::S2H).gap(step::S1H).items_center().min_w(0.0).radius(radius::CONTROL).fill(c.well)
        .role("group").label(format!("Changing {words}"))
        .child(text("Changing").font(ty::LABEL).color(c.ink_muted).max_lines(1))
        .child(Cut::Tail.text(words.clone()).font(ty::LABEL_STRONG).color(c.ink).max_lines(1).grow(1.0).min_w(0.0))
        .child(icon_button(c, "bots-changing-off".into(), &glyphs::CLOSE, space::ICON_BUTTON, false).role("button").label("Keep it as it is").help("Keep it as it is")
            .on_press_tx(|s: &mut State, tx| {
                s.bots.thread.finished.changing = None;
                tx.focus(composer::INPUT, false);
            })))
}

pub(super) fn sections(s: &State) -> Option<El> {
    if let Some(order) = super::order::sections(s) { return Some(order); }
    let member = s.bots.member().filter(|member| applies(s, member))?;
    let chat = s.bots.chat()?;
    let none = Finished::default();
    let made = s.bots.thread.finished.made.get(&chat.id).unwrap_or(&none);
    let all = [short(s, member), decided(s), unchecked(s), super::order::consent(s).map(foot), super::super::delivery::action(s, chat).map(foot), actions(s, made)];
    Some(col().key("bots-finished").min_w(0.0).role("region").label("The finished work")
        .children(all.into_iter().flatten().map(|section| section.border_sides([1.0, 0.0, 0.0, 0.0], s.theme.c.rule))))
}

pub(super) fn view(s: &State, column: f32) -> Option<El> {
    if super::reply::settled(s) { return None; }
    Some(sections(s)?.w(column).radius(radius::PLATE).clip_rounded(radius::PLATE).border(0.5, s.theme.c.rule))
}
