pub(super) mod accept;
mod act;
mod composer;
pub(super) use composer::INPUT;
pub(super) use mentions::edited as mentions_edited;
use super::agentbar::{gallery, images};
mod crew_map;
mod cursors;
mod delivery;
mod design;
mod faces;
mod list;
mod mentions;
mod page;
mod picker;
mod places;
mod programs;
mod setup;
pub(super) use places::install_choices;
pub(super) mod routines;
mod preview;
pub(super) use preview::close as close_preview;
mod running;
pub(super) mod scenes;
mod store;
pub(super) use store::allowed;
mod thread;
pub(super) mod window;
pub(super) use thread::reply::tick as replay;

use std::collections::BTreeMap;
use std::path::PathBuf;

use kelvin_ax::bots::{Bot, Model};
use kelvin_ax::crew::{Crew, Member, Phase};
use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, row};

use super::State;
use super::View;
use super::keymap::Action;
use super::palette::Target;
use super::frame::{BAR_H, Frame};
use super::{stage, titlebar, toasts};
use crate::theme::{space, step};

pub(crate) use composer::{Asker, card};
pub(super) use design::design_left;

const COLUMN: f32 = 760.0;
const LIST_MIN: f32 = 272.0;
const LIST_MAX: f32 = 320.0;
const LIST_SMALL: f32 = 72.0;
const PHONE: f32 = 700.0;
const TIGHT: f32 = 1240.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Here {
    New { bot: String, project: Option<PathBuf> },
    Chat { chat: String, member: String },
    Page(String),
    Accounts,
    History,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DraftKey {
    Chat(String),
    New(String),
}

impl Here {
    fn draft_key(&self) -> Option<DraftKey> {
        match self {
            Self::Chat { chat, .. } => Some(DraftKey::Chat(chat.clone())),
            Self::New { bot, .. } => Some(DraftKey::New(bot.clone())),
            _ => None,
        }
    }
}

impl Default for Here {
    fn default() -> Self {
        Here::New { bot: "projects".into(), project: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Crew,
    Design,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Ready,
    SignedOut,
    Limit,
    Missing,
    Unchecked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub key: String,
    pub name: String,
    pub like: Option<kelvin_ax::programs::agents::Like>,
    pub models: Vec<Offered>,
    pub standing: Standing,
    pub allowed: bool,
}

pub struct Chat {
    pub id: String,
    pub bot: String,
    pub name: String,
    pub project: Option<PathBuf>,
    pub title: String,
    pub crew: Crew,
    pub draft: String,
    pub(super) draft_images: Vec<String>,
    pub unread: bool,
    pub held: bool,
}

struct Back {
    view: View,
    cameras: Vec<crate::shell::view_events::Bookmark>,
}

#[derive(Default)]
pub struct Desk {
    pub shown: bool,
    pub here: Here,
    pub side: Option<Side>,
    pub chats: Vec<Chat>,
    pub bots: BTreeMap<String, Bot>,
    pub order: Vec<String>,
    pub edit: TextEdit,
    pub(super) pictures: images::Draft,
    pub(super) picture_drafts: BTreeMap<DraftKey, images::Draft>,
    pub(super) gallery: gallery::Gallery,
    pub small: bool,
    pub(crate) chat_width: Option<f32>,
    pub drawer: bool,
    pub picking: Option<picker::Picking>,
    pub accounts: Vec<Account>,
    pub model: Model,
    pub helpers: Vec<Model>,
    pub list: list::Own,
    pub thread: thread::Own,
    pub map: crew_map::Own,
    pub page: page::Own,
    pub picker: picker::Own,
    pub places: places::Own,
    pub problem: Option<String>,
    pub elsewhere: bool,
    put: accept::Put,
    delivery: delivery::Delivery,
    preview: preview::Own,
    feed: Option<running::Feed>,
    back: Option<Back>,
    store: store::Own,
    window: window::Own,
    found: programs::Own,
    setup: setup::Setup,
}

impl Drop for Desk {
    fn drop(&mut self) {
        store::sync(self);
    }
}

impl Desk {
    pub(super) fn home(&self) -> Option<&super::agentbar::Home> {
        self.store.home.as_ref()
    }

    pub fn chat(&self) -> Option<&Chat> {
        let Here::Chat { chat, .. } = &self.here else { return None };
        self.chats.iter().find(|known| known.id == *chat)
    }

    pub fn member(&self) -> Option<&Member> {
        let Here::Chat { member, .. } = &self.here else { return None };
        self.chat()?.crew.member(member)
    }

    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.get(id)
    }

    pub fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.bots.get(id).map(|bot| bot.name.as_str())
            .or_else(|| self.chats.iter().find(|chat| chat.bot == id && !chat.name.is_empty()).map(|chat| chat.name.as_str()))
            .or_else(|| self.chats.iter().flat_map(|chat| chat.crew.made()).find(|bot| bot.id == id).map(|bot| bot.name.as_str()))
            .unwrap_or(id)
    }

    pub fn latest(&self, bot: &str) -> Option<&Chat> {
        let mine = || self.chats.iter().rev().filter(|chat| chat.bot == bot);
        mine().find(|chat| chat.held || chat.crew.for_person().is_some()).or_else(|| mine().next())
    }

    pub fn account(&self, key: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.key == key)
    }
}

fn works(s: &State, member: &Member) -> bool {
    member.phase == Phase::Working && !s.bots.chat().is_some_and(|chat| chat.held)
}

fn busy(phase: &Phase) -> bool {
    matches!(phase, Phase::Ready | Phase::Working | Phase::Waiting | Phase::Parked)
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn member_name(s: &State, member: &Member) -> String {
    let name = s.bots.name(&member.seat.bot);
    match member.seat.name.rsplit_once('-').filter(|(_, number)| number.parse::<u32>().is_ok()) {
        Some((_, number)) => format!("{name} {number}"),
        None => name.to_owned(),
    }
}

fn first_sentence(text: &str) -> String {
    let text = thread::reply::summary(text).replace("**", "").replace('`', "");
    let line = text.trim().lines().next().unwrap_or_default();
    line.find(". ").map_or(line, |at| &line[..=at]).to_owned()
}

fn since(at: u64) -> String {
    let ago = now().saturating_sub(at);
    match ago {
        0..60 => "now".into(),
        60..3600 => format!("{} min", ago / 60),
        3600..86_400 => format!("{} h", ago / 3600),
        86_400..604_800 => ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(at / 86_400 % 7) as usize].into(),
        _ => format!("{} w", ago / 604_800),
    }
}

fn last_at(chat: &Chat) -> u64 {
    chat.crew.members().flat_map(|member| member.entries.iter().map(|(at, _)| *at).chain([member.since])).max().unwrap_or_default()
}

pub(super) fn enter(s: &mut State) {
    if s.bots.shown { return; }
    s.ui.palette_open = false;
    s.palette.menu = None;
    s.bots.back = Some(Back { view: s.ui.view, cameras: s.bookmarks() });
    s.bots.shown = true;
    s.bots.drawer = false;
    if s.bots.store.home.is_none() {
        let home = s.agent_bar.home.get_or_insert_with(super::agentbar::Home::of_this_computer).clone();
        store::load(&mut s.bots, home);
        programs::scan(s);
        let problem = s.bots.problem.take();
        s.bots.edit = TextEdit::default();
        s.bots.model = programs::default_model(&s.bots);
        act::arrive(s, Here::default());
        s.bots.problem = problem;
    } else {
        programs::scan(s);
    }
}

pub(super) fn leave(s: &mut State) {
    if !s.bots.shown { return; }
    store::sync(&mut s.bots);
    s.bots.shown = false;
    preview::close(s);
    s.bots.picking = None;
    let Some(back) = s.bots.back.take() else { return };
    if s.ui.view != back.view {
        s.set_view(back.view);
    }
    s.restore_bookmarks(back.cameras);
}

pub(super) fn open_accounts(s: &mut State) {
    enter(s);
    act::go(s, Here::Accounts);
}

pub(super) fn leave_for(s: &mut State, target: &Target) {
    s.ui.palette_open = false;
    if !matches!(target, Target::Command(action) if stays(*action)) {
        leave(s);
    }
}

fn stays(action: Action) -> bool {
    matches!(action, Action::AgentWorkspace | Action::Palette | Action::OpenPreferences | Action::Hotkeys | Action::QuitEditor)
}

pub(super) fn poll(s: &mut State) -> bool {
    if s.bots.shown && !crate::ai_switch::agent_mode(s) {
        leave(s);
        s.bots.feed = None;
        return true;
    }
    if !crate::ai_switch::agent_mode(s) {
        s.bots.feed = None;
    } else {
        running::start(s);
    }
    let heard = setup::poll(s) | programs::poll(&mut s.bots) | running::poll(s) | accept::poll(s) | delivery::poll(s) | thread::order::poll(s) | thread::reply::poll(s) | preview::poll(s) | window::poll(s);
    let prepared = images::poll(&mut s.bots.pictures, &mut s.bots.problem, &s.waker, s.ui.now);
    let files = images::poll_files(&mut s.bots.pictures, &mut s.bots.edit, &mut s.bots.problem);
    heard | prepared | files | s.bots.gallery.poll() | store::tick(&mut s.bots, s.ui.now)
}

pub(super) fn keep(s: &mut State) {
    store::sync(&mut s.bots);
}

pub(super) fn tick(s: &State, tx: &mut Tx) {
    if let Some(due) = store::next(&s.bots, s.ui.now) {
        tx.wake_at(due);
    }
}

fn focused(s: &mut State) {
    store::retry(&mut s.bots);
    if !s.bots.found.checking {
        programs::scan(s);
    }
}

fn list_width(s: &State, width: f32) -> f32 {
    if width < PHONE {
        0.0
    } else if s.bots.small || s.bots.side.is_some() && width < TIGHT {
        LIST_SMALL
    } else {
        (width * 0.21).clamp(LIST_MIN, LIST_MAX)
    }
}

fn chat_width(wanted: f32, room: f32) -> f32 {
    wanted.clamp(280.0, (room - super::workspace::split::MIN_HALF).floor().max(280.0)).round()
}

fn side_left(s: &State, width: f32) -> Option<f32> {
    s.bots.side?;
    let list = list_width(s, width);
    if width < PHONE { return Some(0.0); }
    let room = width - list;
    let wanted = s.bots.chat_width.or(s.bots.store.layout.chat_width).unwrap_or_else(|| (room * 0.46).clamp(360.0, 640.0));
    Some(list + chat_width(wanted, room))
}

pub(in crate::shell) fn root(s: &State, cx: &Cx<State>, frame: &Frame) -> El {
    let c = &s.theme.c;
    let [width, height] = frame.window;
    let leading = titlebar::leading(cx) + step::S3;
    let list = list_width(s, width);
    let side = side_left(s, width);
    let room = (side.unwrap_or(width) - list).max(0.0);
    let page = room.min(COLUMN + 2.0 * step::S6);
    let main = match &s.bots.here {
        Here::New { .. } | Here::Chat { .. } => thread::view(s, page, height),
        Here::Page(_) => page::view(s, page),
        Here::Accounts => places::accounts(s, page),
        Here::History => places::history(s, page),
    };
    let chat = col().key("bots-main").pin(Some(list), Some(0.0), side.map(|x| width - x).or(Some(0.0)), Some(0.0))
        .fill(c.raised).clip_rounded(0.0)
        .child(places::head(s, room, if list == 0.0 { leading } else { step::S4 }))
        .child(row().min_h(0.0).grow(1.0).justify_center().child(col().w(page).min_w(0.0).min_h(0.0).child(main)));
    el().key("shell").w_full().h_full().fill(c.raised)
        .on_window_focus(|s: &mut State, on, tx| {
            stage::window_focus(s, on, tx);
            if on { focused(s); }
        })
        .children((list > 0.0 && side != Some(0.0)).then(|| list::view(s, list, leading)))
        .children((room > 0.0).then_some(chat))
        .children(side.and_then(|x| match s.bots.side? {
            Side::Crew => Some(el().key("bots-side").pin(Some(x), Some(BAR_H), Some(0.0), Some(0.0)).fill(c.ground).border_sides([0.0, 0.0, 0.0, 0.5], c.rule).child(crew_map::view(s, width - x, height - BAR_H))),
            Side::Design => Some(design::view(s, frame, x, cx.env().scale)),
        }))
        .children(side.map(|x| design::bar(s, x, width - x)))
        .children(side.filter(|&x| x > 0.0).map(|x| design::divider(s, list, x, width)))
        .children((s.bots.drawer && list == 0.0).then(|| list::view(s, width.min(LIST_MAX), leading)))
        .child(col().pin(None, None, Some(space::EDGE), Some(90.0)).child(toasts::view(s)))
        .children(thread::reply::expanded(s, frame.window))
}

pub(in crate::shell) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if thread::reply::key(s, ev) { return true; }
    if let Some(action) = s.keymap.actions(ev, tx, s.area()).into_iter().find(|action| stays(*action)) {
        tx.instant();
        s.run(action);
        return true;
    }
    match &ev.key {
        Key::Escape => act::back(s, tx),
        Key::Text(typed) if !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && matches!(s.bots.here, Here::New { .. } | Here::Chat { .. }) => {
            s.bots.edit.paste(typed);
            tx.focus(composer::INPUT, false);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
pub(in crate::shell) fn recover_images(s: &mut State, folder: &std::path::Path, pictures: images::Draft, ids: &[String]) {
    scenes::saved_chat(s, folder);
    act::revise(s, 1, Some("Keep J1 on the left".into()));
    wait_for_problem(s);
    assert_eq!(s.bots.edit.text, "Keep J1 on the left");
    s.bots.problem = None;
    s.bots.edit = TextEdit::default();
    s.bots.pictures = pictures;
    fail_send(s, "", false);
    assert_eq!(s.bots.pictures.ready.len(), ids.len());
    store::sync(&mut s.bots);
    let home = s.bots.store.home.clone().unwrap();
    assert_eq!(store::kept(&home, "now").draft_images, ids);
    let draft = std::mem::take(&mut s.bots.pictures);
    act::go(s, Here::default());
    s.bots.pictures = draft;
    store::sync(&mut s.bots);
    s.bots = Default::default();
    store::load(&mut s.bots, home);
    act::arrive(s, Here::default());
    assert_eq!(store::draft_images(&s.bots), ids);
    assert_eq!(s.bots.pictures.ready.len(), ids.len());

    let archive = folder.join("store");
    for away in [false, true] {
        s.bots = Default::default();
        let folder = folder.join(if away { "away" } else { "active" });
        scenes::saved_chat(s, &folder);
        s.bots.pictures.restore(&archive, ids).unwrap();
        s.bots.edit = TextEdit::new("original");
        let blocked = folder.join("store/unsent");
        if away {
            std::fs::create_dir_all(blocked.parent().unwrap()).unwrap();
            std::fs::write(&blocked, b"busy").unwrap();
        }
        fail_send(s, "newer", away);
        if away {
            std::fs::remove_file(&blocked).unwrap();
            s.bots.problem = None;
            s.bots.feed.as_ref().unwrap().wake();
            wait_for_problem(s);
        }
        store::sync(&mut s.bots);
        let kept = store::kept(s.bots.store.home.as_ref().unwrap(), "now");
        assert_eq!(kept.draft, "newer");
        assert!(kept.draft_images.is_empty());
        let (_, path) = s.bots.problem.as_deref().unwrap().rsplit_once("Unsent message saved to ").unwrap();
        let file = std::path::Path::new(path);
        assert_eq!(file.parent().unwrap(), folder.join("store/unsent"));
        assert_eq!(std::fs::read_to_string(file).unwrap(), format!("original\n../images/{}.png\n../images/{}.png", ids[0], ids[1]));
    }
}

#[cfg(test)]
fn fail_send(s: &mut State, next: &str, away: bool) {
    act::send(s);
    s.bots.edit = TextEdit::new(next);
    if away { act::go(s, Here::default()); }
    wait_for_problem(s);
}

#[cfg(test)]
fn wait_for_problem(s: &mut State) {
    let start = std::time::Instant::now();
    while s.bots.problem.is_none() {
        running::poll(s);
        assert!(start.elapsed().as_secs() < 10);
        std::thread::yield_now();
    }
}
