use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::SystemTime;

use kelvin_engine::project::paths::demo_project_in;
use rune::{Cursor, El, Pixels, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::plate::{self, Facts};
use super::wordmark::wordmark;
use super::{Pane, Recent};
use crate::shell::model::Units;
use crate::shell::{State, frame};
use crate::shell::chrome::{Cut, caps, keycaps};
use crate::shell::keymap::Action;
use crate::theme::{Colors, motion, radius, step, text as ty};

const COLUMN: f32 = 1056.0;
const GUTTER: f32 = 32.0;
const MARK_W: f32 = 248.0;
const CONTROL_H: f32 = 36.0;
const CARD_GAP: f32 = 24.0;
const TRAY_H: f32 = 276.0;
const LABEL_BAND: f32 = 34.0;
const TRAY_PAD: f32 = 28.0;
const TRAY_MIN_H: f32 = 168.0;
const FIXED_H: f32 = 448.0;
const ROOMY_H: f32 = 800.0;
const ROOM: [f32; 2] = [272.0, 176.0];
const MARGIN: f32 = 28.0;
const CARDS: usize = 3;
const DEMOS: [&str; 6] = ["stickhub", "pic_programmer", "royalblue54L_feather", "video", "cm5_minima", "tiny_tapeout"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Recent,
    Demo,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub size: [f32; 2],
    pub facts: Facts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plate {
    Drawing,
    Shown(Shown),
    Missing,
}

pub struct Card {
    pub project: PathBuf,
    pub board: PathBuf,
    pub name: String,
    pub folder: String,
    pub edited: String,
    pub kind: Kind,
    pub pixels: Pixels,
    pub plate: Plate,
}

pub struct Welcome {
    pub cards: Vec<Card>,
    pub demos_installed: bool,
    pub(super) demo_root: Option<PathBuf>,
    pub newer: crate::first_run::newer::Newer,
    pub(crate) closed: std::sync::Arc<std::sync::RwLock<bool>>,
    drawn: Option<Receiver<(usize, Option<plate::Picture>)>>,
}

impl Default for Welcome {
    fn default() -> Welcome {
        let demo_root = demo_folder();
        Welcome { closed: Default::default(), newer: Default::default(), cards: Vec::new(), demos_installed: demo_root.is_some(), demo_root, drawn: None }
    }
}

impl Drop for Welcome {
    fn drop(&mut self) {
        *self.closed.write().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    }
}

pub(crate) fn edited(board: &Path) -> String {
    let age = std::fs::metadata(board).and_then(|data| data.modified()).ok().and_then(|at| SystemTime::now().duration_since(at).ok());
    age.map_or_else(String::new, |age| ago(age.as_secs()))
}

pub(crate) fn ago(seconds: u64) -> String {
    let count = |n: u64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match seconds {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86_400 => count(seconds / 3600, "hour"),
        86_400..172_800 => "Yesterday".into(),
        _ => count(seconds / 86_400, "day"),
    }
}

pub(crate) fn home_relative(folder: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from).and_then(|home| folder.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

fn card(project: &Path, kind: Kind) -> Card {
    let board = project.with_extension("kicad_pcb");
    Card {
        name: project.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
        folder: project.parent().map(home_relative).unwrap_or_default(),
        edited: if kind == Kind::Recent { edited(&board) } else { String::new() },
        plate: if board.is_file() { Plate::Drawing } else { Plate::Missing },
        project: project.to_path_buf(),
        board,
        kind,
        pixels: Pixels::new(),
    }
}

pub fn demo_folder() -> Option<PathBuf> {
    demo_folder_in(kelvin_engine::project::env_vars::stock_data_dir())
}

pub(super) fn demo_folder_in(stock: Option<PathBuf>) -> Option<PathBuf> {
    stock.map(|dir| dir.join("demos")).filter(|folder| folder.is_dir())
}

fn demos() -> Vec<PathBuf> {
    let Some(folder) = demo_folder() else { return Vec::new() };
    DEMOS.iter().filter_map(|name| demo_project_in(&folder, name)).collect()
}

pub fn demo_project(name: &str) -> Option<PathBuf> {
    demo_project_in(&demo_folder()?, name)
}

fn cards(recent: &[Recent]) -> Vec<Card> {
    let mut cards: Vec<Card> = recent.iter().filter(|r| r.exists).take(CARDS).map(|r| card(&r.file, Kind::Recent)).collect();
    let fill = demos().into_iter().filter(|demo| cards.iter().all(|card| &card.project != demo)).take(CARDS - cards.len()).map(|demo| card(&demo, Kind::Demo)).collect::<Vec<_>>();
    cards.extend(fill);
    cards
}

fn place(card: &mut Card, picture: Option<plate::Picture>) {
    card.plate = match picture {
        Some(picture) => {
            card.pixels.set(picture.size[0], picture.size[1], picture.rgba);
            Plate::Shown(Shown { size: [picture.size[0] as f32 / plate::SCALE, picture.size[1] as f32 / plate::SCALE], facts: picture.facts })
        }
        None => Plate::Missing,
    };
}

pub fn open(s: &mut State) {
    s.manager.load_recent();
    s.manager.shown = true;
    s.manager.pane = Pane::Welcome;
    s.manager.welcome.cards = cards(&s.manager.recent);
    s.manager.welcome.drawn = None;
}

fn draw_in_background(s: &mut State) {
    let Some(waker) = &s.waker else { return };
    let (send, drawn) = channel();
    s.manager.welcome.drawn = Some(drawn);
    for (index, card) in s.manager.welcome.cards.iter().enumerate().filter(|(_, card)| card.plate == Plate::Drawing) {
        let (board, send, waker) = (card.board.clone(), send.clone(), waker.clone());
        let closed = s.manager.welcome.closed.clone();
        let _ = rune::task::spawn("kelvin-plate", move || {
            let _ = send.send((index, plate::draw(&board, ROOM, MARGIN, Some(&closed))));
            waker();
        });
    }
}

pub fn poll(s: &mut State) -> bool {
    if !s.manager.shown || s.manager.pane != Pane::Welcome {
        return false;
    }
    let newer = s.manager.welcome.newer.poll();
    if s.manager.welcome.drawn.is_none() {
        draw_in_background(s);
        return newer;
    }
    let done: Vec<(usize, Option<plate::Picture>)> = s.manager.welcome.drawn.as_ref().map(|drawn| drawn.try_iter().collect()).unwrap_or_default();
    let changed = newer || !done.is_empty();
    for (index, picture) in done {
        if let Some(card) = s.manager.welcome.cards.get_mut(index) {
            place(card, picture);
        }
    }
    changed
}

fn stage_welcome(s: &mut State) {
    s.switch_project(None);
    s.workspace = Box::default();
    s.manager.files = None;
    s.manager.shown = true;
    s.manager.pane = Pane::Welcome;
}

fn stage_cards(s: &mut State, cards: Vec<Card>, demos: bool) {
    s.manager.welcome.cards = cards;
    s.manager.welcome.demos_installed = demos;
    for card in &mut s.manager.welcome.cards {
        card.folder = match card.kind {
            Kind::Recent => format!("~/Projects/{}", card.name),
            Kind::Demo => format!("demos/{}", card.project.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy()),
        };
        let picture = plate::draw(&card.board, ROOM, MARGIN, None);
        place(card, picture);
    }
    let (_, drawn) = channel();
    s.manager.welcome.drawn = Some(drawn);
}

pub fn scene(s: &mut State) {
    let cards = ["pic_programmer/pic_programmer.kicad_pro", "stickhub/StickHub.kicad_pro", "ecc83/ecc83-pp.kicad_pro"]
        .iter()
        .map(|file| card(Path::new(crate::test_ref::demo_for("welcome", file)), Kind::Recent))
        .collect();
    stage_welcome(s);
    stage_cards(s, cards, true);
}

pub(crate) fn stage_demo_cards(s: &mut State) {
    let cards = [("stickhub", "StickHub"), ("pic_programmer", "pic_programmer")].map(|(folder, name)| {
        let project = demo_project(folder).unwrap_or_else(|| crate::test_ref::demo_for("welcome-first-run", &format!("{folder}/{name}.kicad_pro")).into());
        card(&project, Kind::Demo)
    }).into_iter().collect();
    stage_cards(s, cards, true);
}

pub fn scene_first_run(s: &mut State) {
    stage_welcome(s);
    stage_demo_cards(s);
}

pub fn scene_bare(s: &mut State) {
    stage_welcome(s);
    stage_cards(s, Vec::new(), false);
}

fn search(s: &State, c: &Colors) -> El {
    row().key("welcome-search")
        .h(32.0)
        .pl(10.0)
        .pr(6.0)
        .gap(8.0)
        .items_center()
        .radius(radius::CONTROL)
        .fill(c.raised)
        .border(0.5, c.edge)
        .shadow(1.0, 2.0, c.shadow.alpha(0.06))
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Search or run a command")
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.run(Action::Palette);
        })
        .focus_ring(2.0, 2.0, c.accent)
        .child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted))
        .child(text("Search or run a command").font(ty::LABEL).color(c.ink_muted))
        .child(el().w(28.0))
        .child(caps(c, &s.keymap.caps(Action::Palette)))
}

fn action(s: &State, c: &Colors, action: Action, label: &'static str, primary: bool) -> El {
    let keys = s.keymap.caps(action);
    let (fill, ink, key_ink, key_fill, over, down) = if primary { (c.ink, c.ground, c.ground.alpha(0.7), c.ground.alpha(0.12), c.ground.alpha(0.1), c.ground.alpha(0.18)) } else { (c.raised, c.ink, c.ink_muted, c.ink.alpha(0.05), c.hover, c.pressed) };
    let face = row()
        .key(format!("welcome-{action:?}"))
        .h(CONTROL_H)
        .pl(14.0)
        .pr(if keys.is_empty() { 14.0 } else { 9.0 })
        .gap(12.0)
        .items_center()
        .radius(radius::CONTROL)
        .fill(fill)
        .shadow(1.0, 2.0, c.shadow.alpha(if primary { 0.2 } else { 0.07 }))
        .hover(over)
        .press(down)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label)
        .on_press(move |s: &mut State| s.run(action))
        .focus_ring(2.0, 2.0, c.accent)
        .child(text(label).font(ty::BODY_MEDIUM).color(ink));
    let face = if primary { face } else { face.border(0.5, c.edge) };
    face.children((!keys.is_empty()).then(|| keycaps(c, &keys, key_ink, key_fill)))
}

fn actions(s: &State, c: &Colors) -> El {
    row().key("welcome-actions")
        .gap(8.0)
        .items_center()
        .child(action(s, c, Action::NewProject, "New project", true))
        .child(crate::shell::assembly::new_button(s))
        .child(action(s, c, Action::OpenProject, "Open\u{2026}", false))
        .child(action(s, c, Action::CloneProject, "Clone repository\u{2026}", false))
}

fn want_unit(s: &State) -> Units {
    match s.ui.pcbnew.base.system_units {
        kelvin_engine::settings::app_settings::EDA_UNITS_MILS => Units::Mil,
        0 => Units::Inch,
        _ => Units::Mm,
    }
}

fn millimetres(nm: i64, unit: Units) -> String {
    let precision = if unit == Units::Inch { 2 } else { 1 };
    let value = kelvin_engine::properties::units::to_user_unit(&kelvin_engine::libeval::units::PCB_IU_SCALE, unit.eda(), nm as f64);
    format!("{value:.precision$}")
}

fn layers(count: i32) -> String {
    if count == 1 { "1 layer".into() } else { format!("{count} layers") }
}

fn tray(card: &Card, c: &Colors, size: [f32; 2], unit: Units) -> El {
    let base = el()
        .h(size[1])
        .radius(radius::PLATE)
        .fill(c.raised)
        .border(0.5, c.edge)
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius::PLATE).fill(c.hover).group_opacity(0.0, 1.0).motion(motion::FAST));
    match card.plate {
        Plate::Shown(shown) => base
            .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(LABEL_BAND - 12.0)).center().child(el().size(shown.size[0] * fit(shown.size, size), shown.size[1] * fit(shown.size, size)).pixels(&card.pixels).key(format!("welcome-plate-{}", card.name)).transition(motion::enter_only(motion::SLOW)).role("img").label(format!("{}, top side", card.name))))
            .child(
                row().pin(Some(16.0), None, Some(16.0), Some(13.0))
                    .items_center()
                    .child(text(format!("{} \u{d7} {} {}", millimetres(shown.facts.width_nm, unit), millimetres(shown.facts.height_nm, unit), unit.short_name())).font(ty::SPECIMEN).color(c.ink))
                    .child(spacer())
                    .child(text(layers(shown.facts.copper_layers)).font(ty::SPECIMEN).color(c.ink_muted)),
            ),
        Plate::Drawing => base,
        Plate::Missing => base.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(text("No board in this project yet. Open the project to add one.").font(ty::LABEL).color(c.ink_muted).wrap().align(rune::Align::Center)).px(step::S3)),
    }
}

fn fit([picture_x, picture_y]: [f32; 2], [tray_x, tray_y]: [f32; 2]) -> f32 {
    ((tray_x - 2.0 * TRAY_PAD + 2.0 * MARGIN) / picture_x).min((tray_y - LABEL_BAND - 2.0 * TRAY_PAD + 2.0 * MARGIN) / picture_y).min(1.0)
}

fn card_view(card: &Card, index: usize, c: &Colors, tray_size: [f32; 2], unit: Units) -> El {
    let project = card.project.clone();
    let tag = (card.kind == Kind::Demo).then(|| text("Demo").font(ty::LABEL).color(c.ink_muted));
    let aside = (!card.edited.is_empty()).then(|| text(card.edited.clone()).font(ty::FIGURE).color(c.ink_muted));
    let kind = if card.kind == Kind::Demo { ", demo project" } else { "" };
    let when = if card.edited.is_empty() { String::new() } else { format!(", edited {}", card.edited.to_lowercase()) };
    let words = format!("Open {}{kind}{when}, in {}", card.name, card.folder);
    col().key(format!("welcome-card-{index}"))
        .w(tray_size[0])
        .gap(12.0)
        .hover_group()
        .cursor(Cursor::Pointer)
        .role("button")
        .label(words)
        .on_press(move |s: &mut State| super::open(s, &project, false))
        .focus_ring(2.0, 3.0, c.accent)
        .child(tray(card, c, tray_size, unit))
        .child(
            col().px(4.0)
                .gap(2.0)
                .child(row().gap(8.0).items_center().child(Cut::Middle.text(card.name.clone()).font(ty::BODY_STRONG).color(c.ink).shrink()).children(tag).child(spacer()).children(aside))
                .child(Cut::Head.text(card.folder.clone()).font(ty::LABEL).color(c.ink_muted)),
        )
}

fn shelf(s: &State, c: &Colors, width: f32, tray_h: f32) -> Option<El> {
    let cards = &s.manager.welcome.cards;
    if cards.is_empty() {
        return None;
    }
    let tray_size = [(width - CARD_GAP * (CARDS as f32 - 1.0)) / CARDS as f32, tray_h];
    let unit = want_unit(s);
    let title = if cards.iter().any(|card| card.kind == Kind::Recent) { "Recent projects" } else { "Demo projects" };
    let shelf = col().key("welcome-shelf")
        .w(width)
        .gap(14.0)
        .child(row().px(4.0).child(text(title).font(ty::LABEL_STRONG).color(c.ink_muted)))
        .child(row().gap(CARD_GAP).items_start().children(cards.iter().enumerate().map(|(index, card)| card_view(card, index, c, tray_size, unit))));
    Some(shelf)
}

fn link(c: &Colors, action: Action, label: &'static str) -> El {
    row().key(format!("welcome-link-{action:?}"))
        .h(28.0)
        .items_center()
        .hover_group()
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label)
        .on_press(move |s: &mut State| s.run(action))
        .focus_ring(2.0, 2.0, c.accent)
        .child(text(label).font(ty::LABEL).color(c.ink_muted).group_color(c.ink))
}

fn agents(s: &State, c: &Colors) -> Option<El> {
    s.agents.events.as_ref()?;
    Some(
        row().key("welcome-agents")
            .gap(8.0)
            .items_center()
            .child(el().size(6.0, 6.0).radius(radius::FULL).fill(c.accent))
            .child(text("Listening for agents").font(ty::LABEL).color(c.ink_muted))
            .child(text("kelvin mcp --attach").font(ty::MONO).color(c.ink).selectable(true)),
    )
}

fn footer(s: &State, c: &Colors, width: f32, centred: bool) -> El {
    row().key("welcome-footer")
        .w(width)
        .h(frame::BAR_H)
        .px(4.0)
        .gap(20.0)
        .items_center()
        .children(centred.then(spacer))
        .child(link(c, Action::FirstBoard, "Build your first board"))
        .children(s.manager.welcome.demos_installed.then(|| link(c, Action::OpenDemoProject, "Demo projects")))
        .child(link(c, Action::ConvertOldProjects, "Convert old projects"))
        .children(kelvin_engine::backplane::compatible().then(|| link(c, Action::ShowMultiBoard, "Multi-board")))
        .child(spacer())
        .children(agents(s, c))
}

pub fn view(s: &State, [window_w, window_h]: [f32; 2]) -> El {
    let c = &s.theme.c;
    let width = COLUMN.min(window_w - 2.0 * GUTTER);
    let strip = crate::shell::workspace::tab_strip::height(s);
    let window_h = window_h - strip;
    let roomy = window_h >= ROOMY_H;
    let tray_h = (window_h - FIXED_H).clamp(TRAY_MIN_H, TRAY_H);
    let shelf = shelf(s, c, width, tray_h);
    let first_run = shelf.is_none();
    col().key("welcome")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(c.ground)
        .items_center()
        .transition(motion::fade(motion::MODERATE, motion::MODERATE_EXIT))
        .child(row().w_full().h(frame::BAR_H).px(12.0).items_center().window_drag().child(spacer()).child(search(s, c)))
        .child(el().h(strip))
        .child(el().grow(if shelf.is_some() { 0.72 } else { 0.8 }))
        .child(wordmark(MARK_W, c.ink))
        .child(el().h(if roomy { 40.0 } else { 28.0 }))
        .child(actions(s, c))
        .children(crate::first_run::newer::view(s))
        .children(shelf.is_none().then(|| el().h(step::S4)))
        .children(shelf.is_none().then(|| text("No boards yet. Open a project, or start a new one.").font(ty::LABEL).color(c.ink_muted)))
        .children(shelf.is_some().then(|| el().h(if roomy { 72.0 } else { 40.0 })))
        .children(shelf)
        .child(el().grow(1.0))
        .children(crate::support::card(s, width))
        .child(footer(s, c, width, first_run))
}
