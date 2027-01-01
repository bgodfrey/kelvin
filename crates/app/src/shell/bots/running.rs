use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use kelvin_ax::bots::Model;
use kelvin_ax::crew::{self, Changes, Crew, Journal, Party, Phase, Runner, Setup};
use kelvin_ax::talk::Talk;
use rune::TextEdit;

use super::{Chat, Here, State, accept, store};
use super::routines::Due;
use crate::shell::agentbar::Home;

const EVERY: Duration = Duration::from_secs(1);

pub(super) enum Op {
    Revise { number: u64, text: Option<String> },
    Mention { team: Vec<crew::Teammate>, text: String, images: Vec<String> },
    Say { to: String, text: String, images: Vec<String> },
    Answer { number: u64, text: String, images: Vec<String> },
    Choose { name: String, model: Model },
    Agree,
    Full(bool),
    Stop(String),
    Leave,
    Remove,
}

enum Ask {
    Do(String, Op),
    Unsent { words: String, ids: Vec<String>, problem: String },
    Resume(String),
    Proposal(String, u64),
    Save(String, u64, PathBuf, crew::SaveIntent),
    Allowed(store::Access),
    Found(Vec<PathBuf>),
    Talk(Talk),
    Schedule(Vec<Due>),
    Wake,
    Quit,
}

pub(super) enum News {
    Chat { id: String, crew: Box<Crew>, held: bool, kept: Option<store::Kept> },
    Scheduled(String, String),
    Gone(String),
    Proposal(String, u64, Result<Changes, String>),
    Saved(String, Result<(PathBuf, u64), String>),
    Loaded(bool),
    Failed { chat: String, draft: Option<(String, Vec<String>)>, problem: String },
    Elsewhere(bool),
    Problem(String),
}

pub(super) struct Feed {
    talk: Talk,
    ask: Sender<Ask>,
    news: Receiver<News>,
    thread: Option<JoinHandle<()>>,
}

impl Feed {
    fn send(&self, ask: Ask) {
        let _ = self.ask.send(ask);
    }

    pub(super) fn act(&self, chat: &str, op: Op) {
        self.send(Ask::Do(chat.to_owned(), op));
    }

    pub(super) fn resume(&self, chat: &str) {
        self.send(Ask::Resume(chat.to_owned()));
    }

    pub(super) fn allowed(&self, allowed: &store::Access) {
        self.send(Ask::Allowed(allowed.clone()));
    }

    pub(super) fn found(&self, dirs: &[PathBuf]) {
        self.send(Ask::Found(dirs.to_vec()));
    }

    pub(super) fn save(&self, chat: &str, result: u64, folder: PathBuf, intent: crew::SaveIntent) {
        self.send(Ask::Save(chat.to_owned(), result, folder, intent));
    }

    pub(super) fn propose(&self, chat: &str, at: u64) {
        self.send(Ask::Proposal(chat.to_owned(), at));
    }

    pub(super) fn schedule(&self, due: Vec<Due>) {
        self.send(Ask::Schedule(due));
    }

    pub(super) fn wake(&self) {
        self.send(Ask::Wake);
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.send(Ask::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    talk: Talk,
    home: Home,
    journals: BTreeMap<String, Journal>,
    held: BTreeMap<String, usize>,
    runner: Option<Runner>,
    online: bool,
    elsewhere: bool,
    refused: bool,
    allowed: store::Access,
    restart: bool,
    ask: Sender<Ask>,
    news: Sender<News>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn from_person(crew: &Crew) -> usize {
    crew.messages().iter().filter(|message| message.from == Party::Person).count()
}

pub(super) fn start(s: &mut State) {
    let talk = s.ui.talk;
    let desk = &mut s.bots;
    if let Some(feed) = &mut desk.feed {
        if feed.talk != talk {
            feed.talk = talk;
            feed.send(Ask::Talk(talk));
        }
        return;
    }
    let wake = s.waker.clone();
    let Some(home) = desk.store.home.clone() else { return };
    let (ask, asked) = channel();
    let (news, heard) = channel();
    let mut worker = Worker {
        talk, home, journals: BTreeMap::new(), held: BTreeMap::new(), runner: None, online: !kelvin_engine::offline::network_is_forbidden(), elsewhere: false, refused: false,
        allowed: desk.store.layout.access.clone(), restart: false, ask: ask.clone(), news, wake,
    };
    match std::thread::Builder::new().name("kelvin-desk".into()).spawn(move || worker.run(&asked)) {
        Ok(thread) => desk.feed = Some(Feed { talk, ask, news: heard, thread: Some(thread) }),
        Err(error) => desk.problem = Some(format!("Kelvin could not start your bots. {error}")),
    }
}

impl Worker {
    fn tell(&self, news: News) {
        if self.news.send(news).is_ok() && let Some(wake) = &self.wake {
            wake();
        }
    }

    fn run(&mut self, asked: &Receiver<Ask>) {
        let (problem, imported) = store::migrate(&self.home);
        if let Some(problem) = problem {
            self.tell(News::Problem(problem));
        }
        self.scan(true);
        self.tell(News::Loaded(imported));
        let mut pending = Vec::new();
        loop {
            self.start_runner();
            let mut next = match asked.recv_timeout(EVERY) {
                Ok(ask) => Some(ask),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(Ask::Quit),
            };
            let mut due = Vec::new();
            let mut quit = false;
            while let Some(ask) = next {
                match ask {
                    Ask::Quit => {
                        quit = true;
                        break;
                    }
                    Ask::Wake => {}
                    Ask::Schedule(items) => due.extend(items),
                    Ask::Do(chat, op) => self.act(&chat, op),
                    Ask::Unsent { words, ids, problem } => pending.push((words, ids, problem, false)),
                    Ask::Resume(chat) => {
                        self.held.remove(&chat);
                        if let Some(runner) = &self.runner {
                            runner.resume(&chat);
                        }
                        self.send_chat(&chat, None);
                    }
                    Ask::Proposal(chat, at) => {
                        let found = crew::proposal(&crew::crews(&self.home.work).join(&chat));
                        self.tell(News::Proposal(chat, at, found));
                    }
                    Ask::Save(chat, result, folder, intent) => {
                        let saved = crew::save_with_intent(&crew::crews(&self.home.work).join(&chat), result, &folder, intent);
                        self.tell(News::Saved(chat, saved));
                    }
                    Ask::Talk(talk) => {
                        self.talk = talk;
                        if let Some(runner) = &self.runner { runner.set_talk(talk); }
                    }
                    Ask::Found(dirs) => {
                        self.restart = true;
                        self.refused = false;
                        self.home.dirs = dirs;
                    }
                    Ask::Allowed(allowed) => {
                        self.restart |= allowed != self.allowed;
                        self.allowed = allowed;
                    }
                }
                next = asked.try_recv().ok();
            }
            pending.retain_mut(|(words, ids, problem, warned)| {
                match kelvin_ax::attachments::save_unsent(&self.home.store, words, ids) {
                    Ok(file) => {
                        self.tell(News::Problem(format!("{problem} Unsent message saved to {}", file.display())));
                        false
                    }
                    Err(error) => {
                        if !*warned {
                            self.tell(News::Problem(format!("{problem} Could not save the unsent message. {error} Keep Kelvin open while it retries.")));
                            *warned = true;
                        }
                        true
                    }
                }
            });
            if quit { return; }
            self.scan(false);
            if self.restart || self.runner.is_none() { continue; }
            for item in due {
                match item.start(&self.home, &self.journals) {
                    Ok(Some(id)) => {
                        self.scan(false);
                        self.tell(News::Scheduled(id, item.profile.name));
                        if let Some(runner) = &self.runner { runner.wake(); }
                    }
                    Ok(None) => {}
                    Err(error) => self.tell(News::Problem(error)),
                }
            }
        }
    }

    fn setup(&self) -> Result<Setup, String> {
        let kelvin = self.home.kelvin.clone().ok_or("The kelvin command is missing, so your bots cannot run.")?;
        let wake = self.ask.clone();
        let mut setup = Setup::in_dirs(&self.home.config, &self.home.dirs, kelvin, Arc::new(move || { let _ = wake.send(Ask::Wake); }))?;
        setup.talk = self.talk;
        setup.agents.retain(|agent| self.allowed.permits(agent));
        Ok(setup)
    }

    fn start_runner(&mut self) {
        if self.restart && self.journals.values().all(|journal| crew::at_rest(journal.crew())) {
            self.restart = false;
            self.runner = None;
        }
        if self.runner.is_some() || !self.online || self.refused { return; }
        let setup = match self.setup() {
            Ok(setup) => setup,
            Err(problem) => {
                self.refused = true;
                self.tell(News::Problem(problem));
                return;
            }
        };
        match Runner::start(self.home.work.clone(), setup) {
            Ok(runner) => {
                if self.elsewhere {
                    let busy: Vec<(String, usize)> = self.journals.iter().filter(|(_, journal)| !crew::at_rest(journal.crew())).map(|(id, journal)| (id.clone(), from_person(journal.crew()))).collect();
                    for (id, asked) in busy {
                        self.held.insert(id.clone(), asked);
                        self.send_chat(&id, None);
                    }
                }
                for id in self.journals.keys().filter(|id| !self.held.contains_key(*id)) {
                    runner.resume(id);
                }
                self.runner = Some(runner);
                if std::mem::take(&mut self.elsewhere) {
                    self.tell(News::Elsewhere(false));
                }
            }
            Err(_) => {
                if !std::mem::replace(&mut self.elsewhere, true) {
                    self.tell(News::Elsewhere(true));
                    let ids: Vec<String> = std::mem::take(&mut self.held).into_keys().collect();
                    for id in ids {
                        self.send_chat(&id, None);
                    }
                }
            }
        }
    }

    fn send_chat(&mut self, id: &str, kept: Option<store::Kept>) {
        let Some(journal) = self.journals.get(id) else { return };
        let crew = Box::new(journal.crew().clone());
        let held = self.held.contains_key(id);
        self.tell(News::Chat { id: id.to_owned(), crew, held, kept });
    }

    fn scan(&mut self, first: bool) {
        let dir = crew::crews(&self.home.work);
        let found: BTreeSet<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        let gone: Vec<String> = self.journals.keys().filter(|id| !found.contains(*id)).cloned().collect();
        for id in gone {
            self.journals.remove(&id);
            self.held.remove(&id);
            self.tell(News::Gone(id));
        }
        let running_elsewhere = first && crew::running(&self.home.work);
        for id in found {
            if let Some(journal) = self.journals.get_mut(&id) {
                match journal.refresh() {
                    Ok(true) => {
                        let crew = journal.crew();
                        if self.held.get(&id).is_some_and(|&before| from_person(crew) > before || crew::at_rest(crew)) {
                            self.held.remove(&id);
                        }
                        self.send_chat(&id, None);
                    }
                    Ok(false) => {}
                    Err(error) => self.tell(News::Problem(error.to_string())),
                }
                continue;
            }
            match Journal::open(&dir.join(&id)) {
                Ok(mut journal) => {
                    if journal.crew().lead().is_none() { continue; }
                    if let Some(why) = journal.broken() {
                        self.tell(News::Problem(format!("A chat is read-only because {why}.")));
                    }
                    if first && !running_elsewhere && !crew::at_rest(journal.crew()) {
                        self.held.insert(id.clone(), from_person(journal.crew()));
                    }
                    let mut kept = store::kept(&self.home, &id);
                    if let Err(problem) = kept.restore(&mut journal) {
                        self.tell(News::Problem(problem));
                    }
                    self.journals.insert(id.clone(), journal);
                    self.send_chat(&id, Some(kept));
                }
                Err(error) => self.tell(News::Problem(error.to_string())),
            }
        }
    }

    fn act(&mut self, chat: &str, op: Op) {
        let work = self.home.work.clone();
        let draft = match &op {
            Op::Revise { text: Some(text), .. } => Some((text.clone(), Vec::new())),
            Op::Mention { text, images, .. } | Op::Say { text, images, .. } | Op::Answer { text, images, .. } => Some((text.clone(), images.clone())),
            _ => None,
        };
        let removing = matches!(op, Op::Remove);
        let done = match op {
            Op::Revise { number, text } => crew::revise(&work, chat, number, text),
            Op::Mention { team, text, images } => crew::mention_with_images(&work, chat, team, &text, images),
            Op::Say { to, text, images } => crew::say_with_images(&work, chat, &to, &text, images),
            Op::Answer { number, text, images } => crew::answer_with_images(&work, chat, number, &text, images),
            Op::Choose { name, model } => crew::choose(&work, chat, &name, model),
            Op::Agree => crew::agree(&work, chat),
            Op::Full(on) => crew::full(&work, chat, on),
            Op::Stop(name) => crew::stop(&work, chat, &name),
            Op::Leave => {
                self.held.remove(chat);
                crew::leave(&work, chat)
            }
            Op::Remove => {
                if crew::crews(&work).join(chat).exists() { crew::remove(&work, chat) } else { Ok(()) }
            }
        };
        if removing && done.is_ok() {
            self.journals.remove(chat);
            self.held.remove(chat);
            self.tell(News::Gone(chat.to_owned()));
        }
        if let Err(problem) = done {
            self.tell(News::Failed { chat: chat.to_owned(), draft, problem });
        }
        if let Some(runner) = &self.runner {
            runner.wake();
        }
    }
}

pub(super) fn title(crew: &Crew) -> String {
    let asked = crew.messages().iter().find(|message| message.from == Party::Person).map(|message| message.text.as_str());
    let words = asked.or_else(|| crew.lead().map(|lead| lead.seat.job.as_str())).unwrap_or_default();
    super::mentions::display(crew, words).lines().map(str::trim).find(|line| !line.is_empty()).map_or_else(|| "New chat".to_owned(), |line| line.chars().take(80).collect())
}

fn opened(chat: &Chat) -> u64 {
    chat.crew.lead().map_or(0, |lead| lead.entries.first().map_or(lead.since, |(at, _)| *at))
}

fn ended(crew: &Crew) -> Option<Phase> {
    crew.lead().map(|lead| lead.phase.clone()).filter(Phase::ended)
}

fn news_for_person(before: &Crew, after: &Crew) -> bool {
    let asked = after.messages().iter().skip(before.messages().len()).any(|message| message.to == Party::Person && matches!(message.from, Party::Bot(_)));
    asked || ended(before).is_none() && ended(after).is_some()
}

pub(super) fn showing(s: &State, id: &str) -> bool {
    s.bots.shown && matches!(&s.bots.here, Here::Chat { chat, .. } if chat == id)
}

fn hear_chat(s: &mut State, id: String, crew: Crew, held: bool, kept: Option<store::Kept>) {
    if s.bots.places.removed.as_ref().is_some_and(|removed| removed.chat.id == id) { return; }
    if !crew.full() { s.bots.delivery.revoking.remove(&id); }
    let seen = showing(s, &id);
    if let Some(chat) = s.bots.chats.iter_mut().find(|chat| chat.id == id) {
        chat.unread |= !seen && news_for_person(&chat.crew, &crew);
        let learned = crew.made().len() > chat.crew.made().len() || crew.lessons().len() > chat.crew.lessons().len();
        chat.crew = crew;
        chat.held = held;
        if learned {
            store::learn(&mut s.bots, &id);
        }
        return;
    }
    let Some(lead) = crew.lead() else { return };
    let kept = kept.unwrap_or_default();
    let learned = !crew.made().is_empty() || !crew.lessons().is_empty();
    let chat = Chat {
        bot: if kept.bot.is_empty() { lead.seat.bot.clone() } else { kept.bot },
        name: kept.name,
        project: kept.project.or_else(|| lead.seat.project.clone()),
        title: title(&crew),
        draft: kept.draft,
        draft_images: kept.draft_images,
        unread: kept.unread,
        held,
        crew,
        id,
    };
    s.bots.store.delivered.insert(chat.id.clone(), kept.put);
    s.bots.store.keep(&chat);
    let at = s.bots.chats.partition_point(|known| (opened(known), &known.id) <= (opened(&chat), &chat.id));
    let id = chat.id.clone();
    s.bots.chats.insert(at, chat);
    if learned {
        store::learn(&mut s.bots, &id);
    }
}

pub(super) fn poll(s: &mut State) -> bool {
    let mut heard = false;
    loop {
        let Some(feed) = &s.bots.feed else { return heard };
        let news = match feed.news.try_recv() {
            Ok(news) => news,
            Err(TryRecvError::Empty) => return heard,
            Err(TryRecvError::Disconnected) => {
                s.bots.feed = None;
                s.bots.problem = Some("Your bots stopped. Open agent mode again.".into());
                return true;
            }
        };
        heard = true;
        match news {
            News::Chat { id, crew, held, kept } => {
                let active = showing(s, &id) && s.bots.chat().is_some_and(|chat| chat.crew.messages().len() != crew.messages().len());
                hear_chat(s, id, *crew, held, kept);
                if active { super::act::restore_images(s); }
            }
            News::Proposal(chat, at, found) => accept::heard(s, chat, at, found),
            News::Saved(chat, saved) => super::delivery::saved(s, chat, saved),
            News::Scheduled(id, name) => {
                if let Some(chat) = s.bots.chats.iter_mut().find(|chat| chat.id == id) {
                    chat.name = name;
                    chat.unread = true;
                }
            }
            News::Gone(id) => {
                s.bots.chats.retain(|chat| chat.id != id);
                s.bots.delivery.revoking.remove(&id);
                s.bots.store.forget(&id);
                if matches!(&s.bots.here, Here::Chat { chat, .. } if chat == &id) {
                    s.bots.pictures = Default::default();
                    super::act::arrive(s, Here::default());
                }
                s.bots.picture_drafts.remove(&super::DraftKey::Chat(id));
            }
            News::Loaded(imported) => s.bots.store.layout.imported |= imported,
            News::Failed { chat, draft, problem } => {
                let Some((words, ids)) = draft else {
                    s.bots.problem = Some(format!("Kelvin could not do that. {problem}"));
                    continue;
                };
                let active = matches!(&s.bots.here, Here::Chat { chat: current, .. } if current == &chat);
                let Some(home) = &s.bots.store.home else { continue };
                let current = s.bots.chats.iter_mut().find(|known| known.id == chat);
                let occupied = if active {
                    !s.bots.edit.text.is_empty() || !s.bots.pictures.is_empty()
                } else {
                    current.as_ref().is_none_or(|known| !known.draft.is_empty() || !known.draft_images.is_empty())
                        || s.bots.picture_drafts.contains_key(&super::DraftKey::Chat(chat))
                };
                if occupied {
                    feed.send(Ask::Unsent { words, ids, problem });
                    continue;
                }
                s.bots.problem = Some(format!("Kelvin could not do that. {problem}"));
                if active {
                    s.bots.edit = TextEdit::new(&words);
                    if let Err(error) = s.bots.pictures.restore(&home.store, &ids) {
                        s.bots.problem = Some(format!("{problem} {error}"));
                    }
                }
                if let Some(current) = current {
                    current.draft = words;
                    current.draft_images = ids;
                }
            }
            News::Elsewhere(elsewhere) => s.bots.elsewhere = elsewhere,
            News::Problem(problem) => s.bots.problem = Some(problem),
        }
    }
}
