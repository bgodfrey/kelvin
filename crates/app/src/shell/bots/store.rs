use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot, Library, Model, Standing, Taught, Version};
use kelvin_ax::crew::{Cause, Crew, Event, Journal, Message, Party, Phase, Seat};
use kelvin_ax::programs::agents::{Agent, Like};
use kelvin_engine::atomic_file;
use serde::{Deserialize, Serialize};

use super::running::Op;
use super::{Chat, Desk, Here};
use crate::shell::agentbar::Home;
use crate::shell::agentbar::store::{Conversation, History, Outcome};

const DRAFT_REST: f64 = 0.4;
const WRITING: f64 = 0.05;
const ELSEWHERE: &str = "This bot changed in another window. Reopen the bot before editing it.";
const MEMORY_ELSEWHERE: &str = "Memory changed. Reopen the bot before editing it.";

type Written = (String, Result<(), String>);
type Stamp = (String, bool, String, Option<PathBuf>, u64, Vec<String>);

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Layout {
    order: Vec<String>,
    pub(super) chat_width: Option<f32>,
    pub(super) draft_images: BTreeMap<String, Vec<String>>,
    pub(super) drafts: BTreeMap<String, String>,
    #[serde(flatten)]
    pub(super) access: Access,
    pub(super) imported: bool,
    pub(super) fresh: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) archived_helpers: BTreeMap<String, BTreeMap<String, u64>>,
    pub(super) looked: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Default)]
pub struct Own {
    pub(super) home: Option<Home>,
    pub(super) layout: Layout,
    written: Layout,
    stored: BTreeMap<String, Bot>,
    tried: BTreeMap<String, Option<Bot>>,
    remembered: BTreeMap<String, String>,
    tried_memory: BTreeMap<String, String>,
    chats: BTreeMap<String, Stamp>,
    pub(super) delivered: BTreeMap<String, u64>,
    left: BTreeSet<String>,
    failing: BTreeMap<String, String>,
    said: Option<String>,
    pub(super) versions: BTreeMap<String, Vec<Version>>,
    pub(super) arrived: BTreeSet<String>,
    draft_due: Option<f64>,
    writing: Option<JoinHandle<Vec<Written>>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Kept {
    pub(super) bot: String,
    pub(super) name: String,
    pub(super) project: Option<PathBuf>,
    pub(super) draft: String,
    pub(super) draft_images: Vec<String>,
    pub(super) unread: bool,
    pub(super) put: u64,
}

impl Kept {
    pub(super) fn restore(&mut self, journal: &mut Journal) -> Result<(), String> {
        let Some(lead) = journal.crew().lead() else { return Ok(()) };
        if lead.seat.project.is_none() && !lead.seat.run.is_empty() {
            match kelvin_ax::crew::saved_project(journal) {
                Ok(Some((path, result))) => {
                    self.project = Some(path);
                    self.put = self.put.max(super::accept::result_id(result));
                }
                Ok(None) => {}
                Err(problem) => {
                    self.project = None;
                    return Err(problem);
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Old {
    id: String,
    bot: String,
    name: String,
    project: Option<PathBuf>,
    draft: String,
    unread: bool,
    events: Vec<(u64, Event)>,
}

struct Chats(PathBuf);

impl Chats {
    fn of(home: &Home) -> Self {
        Chats(home.config.with_file_name("desk").join("chats"))
    }

    fn file(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    fn save(&self, id: &str, kept: &Kept) -> io::Result<()> {
        std::fs::create_dir_all(&self.0)?;
        atomic_file::replace_entry(&self.file(id), &serde_json::to_vec(kept)?)
    }

    fn remove(&self, id: &str) -> io::Result<()> {
        match std::fs::remove_file(self.file(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

pub(super) fn kept(home: &Home, id: &str) -> Kept {
    std::fs::read(Chats::of(home).file(id)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn journal(home: &Home, id: &str, events: &[(u64, Event)]) -> Result<(), String> {
    let dir = kelvin_ax::crew::crews(&home.work).join(id);
    if dir.join("journal").exists() { return Ok(()); }
    let Some(((at, Event::Opened { seat }), rest)) = events.split_first() else { return Err("It does not start with a bot.".into()) };
    let mut seat = seat.clone();
    if seat.tokens == 0 {
        let budget = Bot::stock().next().map(|bot| Seat::lead(&bot, &BTreeMap::new(), seat.access, seat.model.clone(), None, Vec::new()));
        (seat.tokens, seat.seconds) = budget.map_or((0, 0), |lead| (lead.tokens, lead.seconds));
    }
    let half = home.work.join(format!("import-{id}"));
    if half.exists() {
        std::fs::remove_dir_all(&half).map_err(|error| error.to_string())?;
    }
    let mut journal = Journal::create(&half, seat, *at).map_err(|error| error.to_string())?;
    for (at, event) in rest {
        journal.write_at(*at, |_| Ok(vec![event.clone()])).map_err(|error| error.to_string())?;
    }
    drop(journal);
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::rename(&half, &dir).map_err(|error| error.to_string())
}

fn convert(home: &Home, path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let Ok(old) = serde_json::from_slice::<Old>(&bytes) else {
        return serde_json::from_slice::<Kept>(&bytes).map(drop).map_err(|error| error.to_string());
    };
    journal(home, &old.id, &old.events)?;
    std::fs::rename(path, path.with_extension("json.old")).map_err(|error| error.to_string())?;
    let kept = Kept { bot: old.bot, name: old.name, project: old.project, draft: old.draft, draft_images: Vec::new(), unread: old.unread, put: 0 };
    Chats::of(home).save(&old.id, &kept).map_err(|error| error.to_string())
}

fn converted(home: &Home) -> Option<String> {
    let entries = match std::fs::read_dir(Chats::of(home).0) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => return Some(format!("Could not read your chats. {error}")),
    };
    let mut problem = None;
    for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        if path.extension().is_none_or(|extension| extension != "json") { continue; }
        if let Err(error) = convert(home, &path) {
            problem = Some(format!("Could not read a chat in {}. {error}", path.display()));
        }
    }
    problem
}

pub(super) fn migrate(home: &Home) -> (Option<String>, bool) {
    let problem = converted(home);
    if read_layout(home).is_ok_and(|layout| layout.imported) { return (problem, false); }
    let bots: BTreeMap<String, Bot> = Bot::stock().chain(home.library().list().unwrap_or_default()).map(|bot| (bot.id.clone(), bot)).collect();
    match import(home, &bots) {
        Ok(()) => (problem, true),
        Err(error) => (Some(error), false),
    }
}

fn layout_file(home: &Home) -> PathBuf {
    home.config.with_file_name("desk.json")
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::shell) struct Access {
    allowed: BTreeSet<String>,
    disabled: BTreeSet<String>,
}

impl Access {
    pub(in crate::shell) fn permits(&self, agent: &Agent) -> bool {
        let key = agent.key();
        !self.disabled.contains(&key) && (agent.like != Like::Acp || self.allowed.contains(&key))
    }

    pub(super) fn set(&mut self, key: &str, like: Like, enable: bool) {
        if enable {
            self.disabled.remove(key);
            if like == Like::Acp { self.allowed.insert(key.to_owned()); }
        } else {
            self.allowed.remove(key);
            self.disabled.insert(key.to_owned());
        }
    }

    pub(super) fn disabled(&self, key: &str) -> bool { self.disabled.contains(key) }
}

pub(in crate::shell) fn allowed(home: &Home) -> Access {
    read_layout(home).map(|layout| layout.access).unwrap_or_default()
}

fn read_layout(home: &Home) -> Result<Layout, String> {
    match std::fs::read(layout_file(home)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Layout::default()),
        Err(error) => Err(error.to_string()),
    }
}

fn write_layout(home: &Home, layout: &Layout) -> io::Result<()> {
    let file = layout_file(home);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    atomic_file::replace_entry(&file, &serde_json::to_vec_pretty(layout)?)
}

fn unchanged_stock(bot: &Bot) -> bool {
    Bot::stock().any(|stock| stock == *bot)
}

pub(super) fn load(desk: &mut Desk, home: Home) {
    let library = home.library();
    let mut problem = None;
    desk.bots = Bot::stock().map(|bot| (bot.id.clone(), bot)).collect();
    match library.list() {
        Ok(saved) => {
            for bot in saved {
                desk.store.stored.insert(bot.id.clone(), bot.clone());
                desk.bots.insert(bot.id.clone(), bot);
            }
        }
        Err(error) => problem = Some(format!("Cannot read your bot settings. {error}")),
    }
    match read_layout(&home) {
        Ok(layout) => desk.store.layout = layout,
        Err(error) => {
            let aside = layout_file(&home).with_extension("unreadable.json");
            problem = Some(match std::fs::rename(layout_file(&home), &aside) {
                Ok(()) => format!("Could not read the order of your bots. The file is kept as {}. {error}", aside.display()),
                Err(_) => format!("Cannot read {}. {error}", layout_file(&home).display()),
            });
        }
    }
    desk.store.written = desk.store.layout.clone();
    let mut order: Vec<String> = desk.store.layout.order.iter().filter(|id| desk.bots.contains_key(*id)).cloned().collect();
    let stock = Bot::stock().map(|bot| bot.id);
    for id in std::iter::once("projects".to_owned()).chain(desk.bots.keys().filter(|id| id.starts_with("custom-")).cloned()).chain(stock) {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    desk.order = order;
    for id in desk.bots.keys() {
        match library.memory(id) {
            Ok(memory) if !memory.is_empty() => {
                desk.store.remembered.insert(id.clone(), memory.clone());
                desk.page.memory.insert(id.clone(), memory);
            }
            Ok(_) => {}
            Err(error) => problem = Some(format!("Cannot read a bot's memory. {error}")),
        }
    }
    for id in desk.bots.keys() {
        match library.versions(id) {
            Ok(versions) if !versions.is_empty() => {
                desk.store.versions.insert(id.clone(), versions);
            }
            Ok(_) => {}
            Err(error) => problem = Some(format!("Cannot read a bot's earlier instructions. {error}")),
        }
    }
    desk.problem = problem;
    desk.store.home = Some(home);
}

impl Own {
    fn stamp(&self, chat: &Chat) -> Stamp {
        (chat.draft.clone(), chat.unread, chat.name.clone(), chat.project.clone(), self.delivered.get(&chat.id).copied().unwrap_or_default(), chat.draft_images.clone())
    }

    pub(super) fn keep(&mut self, chat: &Chat) {
        let stamp = self.stamp(chat);
        self.chats.insert(chat.id.clone(), stamp);
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.chats.remove(id);
    }
}

pub(super) fn draft_images(desk: &Desk) -> &[String] {
    match &desk.here {
        Here::Chat { .. } => desk.chat().map(|chat| &chat.draft_images),
        Here::New { bot, .. } => desk.store.layout.draft_images.get(bot),
        _ => None,
    }.map_or(&[], Vec::as_slice)
}

fn draft_kept(desk: &Desk) -> bool {
    let kept = match &desk.here {
        Here::Chat { chat, .. } => desk.chats.iter().find(|known| known.id == *chat).map(|chat| chat.draft.as_str()),
        Here::New { bot, .. } => Some(desk.store.layout.drafts.get(bot).map_or("", String::as_str)),
        Here::Page(_) | Here::Accounts | Here::History => None,
    };
    kept.is_none_or(|kept| kept == desk.edit.text && !desk.pictures.changed(draft_images(desk)))
}

pub(super) fn keep_draft(desk: &mut Desk) {
    desk.store.draft_due = None;
    let text = desk.edit.text.clone();
    let mut ids = draft_images(desk).to_vec();
    if let Some(home) = &desk.store.home && let Err(problem) = desk.pictures.save(&home.store, &mut ids) {
        desk.problem = Some(problem);
    }
    match &desk.here {
        Here::Chat { chat, .. } => {
            if let Some(chat) = desk.chats.iter_mut().find(|known| known.id == *chat) {
                chat.draft = text;
                chat.draft_images = ids;
            }
        }
        Here::New { bot, .. } => {
            if ids.is_empty() {
                desk.store.layout.draft_images.remove(bot);
            } else {
                desk.store.layout.draft_images.insert(bot.clone(), ids);
            }
            if text.is_empty() {
                desk.store.layout.drafts.remove(bot);
            } else {
                desk.store.layout.drafts.insert(bot.clone(), text);
            }
        }
        Here::Page(_) | Here::Accounts | Here::History => {}
    }
}

fn write_bot(library: &Library, disk: Option<&Bot>, bot: &Bot) -> io::Result<()> {
    let found = library.find(&bot.id)?;
    if found.as_ref() != disk && found.as_ref() != Some(bot) {
        return Err(io::Error::other(ELSEWHERE));
    }
    library.save(bot)
}

fn erase_bot(library: &Library, disk: &Bot) -> io::Result<()> {
    match library.find(&disk.id)? {
        None => Ok(()),
        Some(found) if found == *disk => {
            library.clear_memory(&disk.id)?;
            library.clear_log(&disk.id)?;
            library.remove(&disk.id)
        }
        Some(_) => Err(io::Error::other(ELSEWHERE)),
    }
}

fn save_bots(desk: &mut Desk, library: &Library) {
    let ids: BTreeSet<String> = desk.bots.keys().chain(desk.store.stored.keys()).cloned().collect();
    for id in ids {
        let now = desk.bots.get(&id);
        let disk = desk.store.stored.get(&id);
        let key = format!("bot:{id}");
        if now == disk || disk.is_none() && now.is_some_and(unchanged_stock) {
            desk.store.failing.remove(&key);
            continue;
        }
        if desk.store.tried.get(&id).is_some_and(|tried| tried.as_ref() == now) { continue; }
        let done = match (now, disk) {
            (Some(bot), _) => write_bot(library, disk, bot),
            (None, Some(disk)) => erase_bot(library, disk),
            (None, None) => Ok(()),
        };
        match done {
            Ok(()) => {
                match now.cloned() {
                    Some(bot) => desk.store.stored.insert(id.clone(), bot),
                    None => desk.store.stored.remove(&id),
                };
                desk.store.tried.remove(&id);
                desk.store.failing.remove(&key);
            }
            Err(error) => {
                desk.store.tried.insert(id.clone(), now.cloned());
                desk.store.failing.insert(key, format!("Not saved. {error}"));
            }
        }
    }
}

fn write_memory(library: &Library, id: &str, was: &str, now: &str) -> io::Result<()> {
    let found = library.memory(id)?;
    if found != was && found != now {
        return Err(io::Error::other(MEMORY_ELSEWHERE));
    }
    library.write_memory(id, now)
}

fn save_memory(desk: &mut Desk, library: &Library) {
    let ids: BTreeSet<String> = desk.page.memory.keys().chain(desk.store.remembered.keys()).cloned().collect();
    for id in ids.into_iter().filter(|id| desk.bots.contains_key(id)) {
        let now = desk.page.memory.get(&id).cloned().unwrap_or_default();
        let was = desk.store.remembered.get(&id).cloned().unwrap_or_default();
        let key = format!("memory:{id}");
        if now == was {
            desk.store.failing.remove(&key);
            continue;
        }
        if desk.store.tried_memory.get(&id) == Some(&now) { continue; }
        match write_memory(library, &id, &was, &now) {
            Ok(()) => {
                desk.store.remembered.insert(id.clone(), now);
                desk.store.tried_memory.remove(&id);
                desk.store.failing.remove(&key);
            }
            Err(error) => {
                desk.store.tried_memory.insert(id, now);
                desk.store.failing.insert(key, format!("Not saved. {error}"));
            }
        }
    }
}

fn reread(desk: &mut Desk, library: &Library, id: &str) -> io::Result<()> {
    if let Some(bot) = library.find(id)? {
        desk.bots.insert(id.to_owned(), bot.clone());
        desk.store.stored.insert(id.to_owned(), bot);
        if !desk.order.iter().any(|known| known == id) {
            desk.order.push(id.to_owned());
        }
    }
    let versions = library.versions(id)?;
    if !versions.is_empty() {
        desk.store.versions.insert(id.to_owned(), versions);
    }
    if desk.page.bound == id {
        desk.page.bound.clear();
    }
    Ok(())
}

pub(super) fn learn(desk: &mut Desk, chat: &str) {
    let Some(library) = desk.store.home.as_ref().map(Home::library) else { return };
    let library = &library;
    let Some(known) = desk.chats.iter().find(|known| known.id == chat) else { return };
    let made = known.crew.made().to_vec();
    let lessons = known.crew.lessons().to_vec();
    let key = format!("learn:{chat}");
    let done = (|| -> io::Result<()> {
        for bot in made {
            let Some(maker) = bot.made_by.clone() else { continue };
            if library.admit(&bot, &maker)? {
                desk.store.layout.fresh.insert(bot.id.clone());
                desk.store.arrived.insert(bot.id.clone());
                reread(desk, library, &bot.id)?;
                reread(desk, library, &maker)?;
            }
        }
        for (index, lesson) in lessons.iter().enumerate() {
            let by = desk.chats.iter().find(|known| known.id == chat).and_then(|known| known.crew.member(&lesson.by)).map_or_else(String::new, |member| member.seat.bot.clone());
            let name = format!("{chat}:{index}");
            let taught = Taught { key: &name, by: &by, instructions: &lesson.instructions, because: &lesson.because, began: lesson.began, at: lesson.at };
            if library.teach(&lesson.bot, &taught)? {
                reread(desk, library, &lesson.bot)?;
            }
        }
        Ok(())
    })();
    match done {
        Ok(()) => desk.store.failing.remove(&key),
        Err(error) => desk.store.failing.insert(key, format!("Not saved. {error}")),
    };
}

pub(super) fn settle(desk: &mut Desk, bot: &str, key: &str, standing: Standing, instructions: String) {
    if let Some(known) = desk.bots.get_mut(bot) {
        known.instructions = instructions;
    }
    desk.page.bound.clear();
    for version in desk.store.versions.entry(bot.to_owned()).or_default().iter_mut().filter(|version| !key.is_empty() && version.key == key) {
        version.standing = standing;
    }
    sync(desk);
    let Some(home) = desk.store.home.clone() else { return };
    let library = home.library();
    let marked = if key.is_empty() { Ok(()) } else { library.mark(bot, key, standing) };
    if let Err(error) = marked.and_then(|()| reread(desk, &library, bot)) {
        desk.problem = Some(format!("Not saved. {error}"));
    }
}

struct Changed {
    home: Home,
    chats: Vec<(String, Kept)>,
    layout: Option<Layout>,
}

impl Changed {
    fn of(desk: &mut Desk, home: &Home) -> Option<Self> {
        let mut chats = Vec::new();
        for chat in &desk.chats {
            let now = desk.store.stamp(chat);
            if desk.store.chats.get(&chat.id) == Some(&now) { continue; }
            chats.push((chat.id.clone(), Kept { bot: chat.bot.clone(), name: chat.name.clone(), project: chat.project.clone(), draft: chat.draft.clone(), draft_images: now.5.clone(), unread: chat.unread, put: now.4 }));
            desk.store.chats.insert(chat.id.clone(), now);
        }
        desk.store.layout.order.clone_from(&desk.order);
        let layout = (desk.store.layout != desk.store.written).then(|| desk.store.layout.clone());
        if let Some(layout) = &layout { desk.store.written = layout.clone(); }
        (!chats.is_empty() || layout.is_some()).then(|| Changed { home: home.clone(), chats, layout })
    }

    fn write(self) -> Vec<Written> {
        let files = Chats::of(&self.home);
        let chats = self.chats.into_iter().map(|(id, kept)| (format!("chat:{id}"), files.save(&id, &kept).map_err(|error| format!("Chat not saved. {error}"))));
        let layout = self.layout.map(|layout| ("layout".to_owned(), write_layout(&self.home, &layout).map_err(|error| format!("Not saved. {error}"))));
        chats.chain(layout).collect()
    }
}

fn note(desk: &mut Desk, written: Vec<Written>) {
    for (key, done) in written {
        match done {
            Ok(()) => desk.store.failing.remove(&key),
            Err(problem) => desk.store.failing.insert(key, problem),
        };
    }
}

fn finish_writing(desk: &mut Desk) {
    let Some(writing) = desk.store.writing.take() else { return };
    let written = writing.join().unwrap_or_else(|_| {
        desk.store.chats.clear();
        desk.store.written = Layout::default();
        Vec::new()
    });
    note(desk, written);
}

fn remove_chats(desk: &mut Desk, chats: &Chats) {
    let held_back = desk.places.removed.as_ref().map(|removed| removed.chat.id.clone());
    if let Some(id) = &held_back && desk.store.left.insert(id.clone()) && let Some(feed) = &desk.feed {
        feed.act(id, Op::Leave);
    }
    if held_back.is_none() {
        desk.store.left.clear();
    }
    let gone: Vec<String> = desk.store.chats.keys().filter(|id| Some(*id) != held_back.as_ref() && !desk.chats.iter().any(|chat| chat.id == **id)).cloned().collect();
    if !gone.is_empty() { finish_writing(desk); }
    for id in gone {
        let key = format!("chat:{id}");
        match chats.remove(&id) {
            Ok(()) => desk.store.failing.remove(&key),
            Err(error) => desk.store.failing.insert(key, format!("Chat not removed. {error}")),
        };
        if let Some(feed) = &desk.feed {
            feed.act(&id, Op::Remove);
        }
        desk.store.chats.remove(&id);
        desk.store.layout.looked.remove(&id);
        desk.store.layout.archived_helpers.remove(&id);
        desk.picture_drafts.remove(&super::DraftKey::Chat(id));
    }
}

fn save(desk: &mut Desk, home: &Home) {
    let library = home.library();
    save_bots(desk, &library);
    save_memory(desk, &library);
    remove_chats(desk, &Chats::of(home));
}

fn say(desk: &mut Desk) {
    match desk.store.failing.values().next() {
        Some(problem) => {
            desk.problem = Some(problem.clone());
            desk.store.said = Some(problem.clone());
        }
        None => {
            if desk.store.said.take().is_some_and(|said| desk.problem.as_ref() == Some(&said)) {
                desk.problem = None;
            }
        }
    }
}

pub(super) fn sync(desk: &mut Desk) {
    desk.places.removed = None;
    flush(desk);
}

fn flush(desk: &mut Desk) {
    let Some(home) = desk.store.home.clone() else { return };
    finish_writing(desk);
    keep_draft(desk);
    save(desk, &home);
    if let Some(changed) = Changed::of(desk, &home) {
        note(desk, changed.write());
    }
    say(desk);
}

pub(super) fn tick(desk: &mut Desk, now: f64) -> bool {
    let expired = desk.places.removed.as_ref().is_some_and(|removed| now >= removed.until);
    if expired { desk.places.removed = None; }
    let Some(home) = desk.store.home.clone() else { return expired };
    let shown = desk.problem.clone();
    if desk.store.draft_due.is_none() && !draft_kept(desk) {
        desk.store.draft_due = Some(now + DRAFT_REST);
    }
    if desk.store.writing.as_ref().is_some_and(JoinHandle::is_finished) {
        finish_writing(desk);
    }
    save(desk, &home);
    if desk.store.writing.is_none() {
        if desk.store.draft_due.is_some_and(|due| now >= due) {
            keep_draft(desk);
        }
        if let Some(changed) = Changed::of(desk, &home) {
            match kelvin_engine::threads::spawn_or_give_back("kelvin-chat-save", move || changed.write()) {
                Ok(writing) => desk.store.writing = Some(writing),
                Err(write) => note(desk, write()),
            }
        }
    }
    say(desk);
    expired || desk.problem != shown
}

pub(super) fn next(desk: &Desk, now: f64) -> Option<f64> {
    let save = if desk.store.writing.is_some() { Some(now + WRITING) } else { desk.store.draft_due };
    let undo = desk.places.removed.as_ref().map(|removed| removed.until);
    save.into_iter().chain(undo).reduce(f64::min)
}

pub(super) fn unsaved(desk: &Desk) -> Option<String> {
    desk.store.failing.values().next().cloned()
}

pub(super) fn retry(desk: &mut Desk) {
    for key in desk.store.failing.keys().cloned().collect::<Vec<_>>() {
        if let Some(id) = key.strip_prefix("bot:") {
            desk.store.tried.remove(id);
        } else if let Some(id) = key.strip_prefix("memory:") {
            desk.store.tried_memory.remove(id);
        } else if let Some(id) = key.strip_prefix("learn:") {
            learn(desk, id);
        } else if let Some(id) = key.strip_prefix("chat:") {
            desk.store.chats.remove(id);
        } else {
            desk.store.written = Layout::default();
        }
    }
    flush(desk);
}

pub(super) fn reopen(desk: &mut Desk, id: &str) {
    let Some(home) = desk.store.home.clone() else { return };
    let library = home.library();
    let key = format!("bot:{id}");
    let conflict = desk.store.failing.get(&key).is_some_and(|problem| problem.ends_with(ELSEWHERE));
    let pending = desk.bots.get(id) != desk.store.stored.get(id) && !desk.bots.get(id).is_some_and(unchanged_stock);
    if (!pending || conflict) && let Ok(Some(disk)) = library.find(id) {
        desk.bots.insert(id.to_owned(), disk.clone());
        desk.store.stored.insert(id.to_owned(), disk);
        desk.store.tried.remove(id);
        desk.store.failing.remove(&key);
    }
    let key = format!("memory:{id}");
    let conflict = desk.store.failing.get(&key).is_some_and(|problem| problem.ends_with(MEMORY_ELSEWHERE));
    let pending = desk.page.memory.get(id) != desk.store.remembered.get(id);
    if (!pending || conflict) && let Ok(memory) = library.memory(id) {
        if memory.is_empty() {
            desk.page.memory.remove(id);
            desk.store.remembered.remove(id);
        } else {
            desk.page.memory.insert(id.to_owned(), memory.clone());
            desk.store.remembered.insert(id.to_owned(), memory);
        }
        desk.store.tried_memory.remove(id);
        desk.store.failing.remove(&key);
    }
    desk.page.bound.clear();
}

fn imported(at: u64, conversation: &Conversation, bot: &str) -> Option<Vec<(u64, Event)>> {
    let seat = Seat { name: "lead".into(), bot: bot.into(), run: String::new(), job: String::new(), done: Vec::new(), checks: Vec::new(), access: Job::Read, model: Model::default(), project: None, tokens: 0, seconds: 0, helpers: Vec::new(), team: Vec::new(), give: Vec::new(), part: None, full: false, makes: false, projects: Vec::new() };
    let mut events = vec![Event::Opened { seat }];
    let mut number = 0;
    let lead = || Party::Bot("lead".into());
    let mut say = |from: Party, to: Party, text: &str, images: &[String]| {
        if text.trim().is_empty() && images.is_empty() { return None; }
        number += 1;
        let text = text.chars().take(kelvin_ax::crew::MAX_TEXT).collect();
        Some(Event::Said(Message { number, from, to, text, ask: false, answers: None, about: Vec::new(), choices: Vec::new(), why: String::new(), images: images.to_vec(), on_behalf: None, passed: None }))
    };
    for turn in &conversation.turns {
        events.extend(say(Party::Person, lead(), &turn.prompt, &turn.attachments));
        events.extend(say(lead(), Party::Person, &turn.reply, &[]));
    }
    let phase = match conversation.turns.last().map(|turn| &turn.outcome) {
        Some(Outcome::Answered) => Some(Phase::Done),
        Some(Outcome::Failed(_)) => Some(Phase::Failed(Cause::Died)),
        Some(Outcome::Running | Outcome::Stopped) => Some(Phase::Stopped),
        None => None,
    };
    events.extend(phase.map(|phase| Event::Ended { name: "lead".into(), phase, text: String::new(), points: Vec::new() }));
    let mut crew = Crew::default();
    let events: Vec<(u64, Event)> = events.into_iter().map(|event| (at, event)).collect();
    events.iter().try_for_each(|(at, event)| crew.apply(*at, event.clone())).ok()?;
    Some(events)
}

fn import(home: &Home, bots: &BTreeMap<String, Bot>) -> Result<(), String> {
    let failed = |error: String| format!("Could not bring in your older conversations. {error}");
    let entries = match std::fs::read_dir(&home.store) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failed(error.to_string())),
    };
    let chats = Chats::of(home);
    for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        if path.extension().is_none_or(|extension| extension != "json") { continue; }
        let at = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs());
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(history) = serde_json::from_slice::<History>(&bytes) else { continue };
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let project = (!history.project.is_empty()).then(|| PathBuf::from(&history.project));
        for conversation in history.chats().filter(|chat| !chat.turns.is_empty() || !chat.draft.is_empty() || !chat.draft_images.is_empty()) {
            let known = format!("old-{stem}-{}", conversation.id);
            if chats.file(&known).exists() { continue; }
            let old = conversation.bot.id();
            let id = if old == "assistant" { "projects".to_owned() } else { old };
            let Some(log) = imported(at, conversation, &id) else { continue };
            journal(home, &known, &log).map_err(failed)?;
            let name = bots.get(&id).map_or_else(|| "Removed bot".to_owned(), |bot| bot.name.clone());
            let kept = Kept { bot: id, name, project: project.clone(), draft: conversation.draft.clone(), draft_images: conversation.draft_images.clone(), unread: false, put: 0 };
            chats.save(&known, &kept).map_err(|error| failed(error.to_string()))?;
        }
    }
    Ok(())
}
