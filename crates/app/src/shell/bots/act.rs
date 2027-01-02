use std::path::PathBuf;

use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot, Mate, Model, Schedule, Standing};
use kelvin_ax::crew::{self, Crew, Event, Journal, Message, Party, Phase, Seat};
use rune::{TextEdit, Tx};

use super::running::{self, Op};
use super::{Chat, Here, Side, State, now, programs, store};

fn chat(s: &mut State) -> Option<&mut Chat> {
    let Here::Chat { chat, .. } = &s.bots.here else { return None };
    let id = chat.clone();
    s.bots.chats.iter_mut().find(|known| known.id == id)
}

pub(super) fn record(s: &mut State, event: Event) {
    let at = now();
    let Some(chat) = chat(s) else { return };
    if let Err(fault) = chat.crew.apply(at, event) {
        s.bots.problem = Some(format!("Kelvin could not do that. {fault}"));
    }
}

fn running(s: &mut State) -> Option<(String, &running::Feed)> {
    running::start(s);
    let id = chat(s)?.id.clone();
    Some((id, s.bots.feed.as_ref()?))
}

fn perform(s: &mut State, op: Op) -> bool {
    let Some((id, feed)) = running(s) else { return false };
    feed.act(&id, op);
    true
}

pub(super) fn add_bot(s: &mut State, name: String, project: PathBuf) -> String {
    let id = format!("custom-{}", kelvin_engine::kiid::Kiid::random());
    let mate = |bot: &str, most| Mate { bot: bot.into(), model: None, most };
    s.bots.bots.insert(id.clone(), Bot {
        id: id.clone(), instructions: format!("Look after {name}. Split larger changes between the specialists and check their work together."), name,
        requested: Job::Whole, grant: Some(Job::Whole), account: None, model: String::new(), effort: String::new(), schedule: Schedule::Manual, project: Some(project),
        team: vec![mate("schematic", 1), mate("parts", 3), mate("layout", 1), mate("reviewer", 1)], helpers: Vec::new(), face: None, crew_trigger: String::new(), full: false, makes: false, made_by: None,
    });
    s.bots.order.insert(0, id.clone());
    id
}

pub(super) fn go(s: &mut State, here: Here) {
    store::keep_draft(&mut s.bots);
    store::sync(&mut s.bots);
    arrive(s, here);
}

pub(super) fn revise(s: &mut State, number: u64, text: Option<String>) {
    if s.bots.store.home.is_some() {
        if !perform(s, Op::Revise { number, text }) { return; }
    } else {
        record(s, Event::Revise { number, text });
    }
    if s.bots.thread.editing == Some(number) {
        s.bots.thread.editing = None;
        s.bots.thread.correction = TextEdit::default();
    }
}

pub(super) fn arrive(s: &mut State, here: Here) {
    super::crew_map::cancel_archive(s);
    s.bots.thread.editing = None;
    s.bots.thread.correction = TextEdit::default();
    s.bots.thread.mentions = Default::default();
    s.bots.thread.finished.changing = None;
    if !s.bots.pictures.is_empty() && let Some(key) = s.bots.here.draft_key() {
        s.bots.picture_drafts.insert(key, std::mem::take(&mut s.bots.pictures));
    }
    let cached = here.draft_key().and_then(|key| s.bots.picture_drafts.remove(&key));
    s.bots.here = here;
    s.bots.gallery = Default::default();
    restore_images(s);
    s.bots.picking = None;
    s.bots.problem = store::unsaved(&s.bots);
    s.bots.pictures = cached.unwrap_or_else(|| {
        let mut pictures = super::images::Draft::default();
        if let Some(home) = &s.bots.store.home && let Err(problem) = pictures.restore(&home.store, store::draft_images(&s.bots)) {
            s.bots.problem = Some(problem);
        }
        pictures
    });
    s.bots.drawer = false;
    let opened = match &s.bots.here {
        Here::New { bot, .. } | Here::Page(bot) => Some(bot.clone()),
        _ => s.bots.chat().map(|chat| chat.bot.clone()),
    };
    if let Some(bot) = opened {
        s.bots.store.layout.fresh.remove(&bot);
    }
    let draft = chat(s).map(|chat| {
        chat.unread = false;
        chat.draft.clone()
    });
    let draft = match &s.bots.here {
        Here::New { bot, .. } => s.bots.store.layout.drafts.get(bot).cloned(),
        _ => draft,
    };
    s.bots.edit = TextEdit::new(draft.as_deref().unwrap_or_default());
    match s.bots.here.clone() {
        Here::New { bot, .. } if s.bots.store.home.is_some() => {
            let own = s.bots.bot(&bot).and_then(|bot| Some(Model { account: bot.account.clone()?, model: bot.model.clone(), effort: bot.effort.clone() }));
            s.bots.model = own.unwrap_or_else(|| programs::default_model(&s.bots));
        }
        Here::Page(bot) => store::reopen(&mut s.bots, &bot),
        _ => {}
    }
}

pub(super) fn restore_images(s: &mut State) {
    let Some(home) = &s.bots.store.home else { return };
    let Here::Chat { chat, .. } = &s.bots.here else { return };
    let Some(chat) = s.bots.chats.iter().find(|item| item.id == *chat) else { return };
    let ids = chat.crew.messages().iter().rev().flat_map(|message| &message.images);
    super::gallery::load(&mut s.bots.gallery, &home.store, ids, s.waker.clone());
}

fn held_back(s: &State, model: &Model) -> Option<String> {
    s.bots.account(&model.account).filter(|account| !account.allowed).map(|account| format!("Allow {} in Accounts first.", account.name))
}

pub(super) fn open_bot(s: &mut State, bot: &str, project: Option<PathBuf>) {
    let here = match s.bots.latest(bot) {
        Some(chat) => Here::Chat { chat: chat.id.clone(), member: lead(chat) },
        None => Here::New { bot: bot.to_owned(), project },
    };
    go(s, here);
}

pub(super) fn open_chat(s: &mut State, id: &str) {
    let Some(member) = s.bots.chats.iter().find(|chat| chat.id == id).map(lead) else { return };
    go(s, Here::Chat { chat: id.to_owned(), member });
}

fn lead(chat: &Chat) -> String {
    chat.crew.lead().map(|member| member.seat.name.clone()).unwrap_or_default()
}

pub(super) fn open_member(s: &mut State, name: &str) {
    let Here::Chat { chat, .. } = &s.bots.here else { return };
    let here = Here::Chat { chat: chat.clone(), member: name.to_owned() };
    go(s, here);
}

pub(super) fn agree(s: &mut State) {
    if perform(s, Op::Agree) { return; }
    let Some(chat) = s.bots.chat() else { return };
    let question = chat.crew.plan_approval_question().map(|question| question.number);
    if chat.crew.plan().is_some_and(|plan| plan.agreed) { return; }
    let Some(lead) = chat.crew.lead().map(|lead| lead.seat.name.clone()) else { return };
    record(s, Event::Agreed);
    say(s, Party::Bot(lead), "Build it.".into(), question);
}

pub(super) fn full(s: &mut State, on: bool) {
    if !on && s.bots.feed.is_some() { super::delivery::revoke(s); }
    if !perform(s, Op::Full(on)) { record(s, Event::Full { on }); }
}

fn say(s: &mut State, to: Party, text: String, answers: Option<u64>) {
    send_message(s, to, text, answers, Vec::new());
}

fn send_message(s: &mut State, to: Party, text: String, answers: Option<u64>, images: Vec<String>) {
    let Some(number) = chat(s).map(|chat| chat.crew.messages().len() as u64 + 1) else { return };
    let op = match (answers, &to) {
        (Some(number), _) => Op::Answer { number, text: text.clone(), images: images.clone() },
        (None, Party::Bot(name)) => Op::Say { to: name.clone(), text: text.clone(), images: images.clone() },
        _ => return,
    };
    if let Some(chat) = chat(s) {
        chat.held = false;
    }
    if !perform(s, op) {
        record(s, Event::Said(Message { number, from: Party::Person, to, text, ask: false, answers, about: Vec::new(), choices: Vec::new(), why: String::new(), images, on_behalf: None, passed: None }));
    }
}

pub(super) fn send(s: &mut State) {
    s.checks.datasheets.forget_downloads();
    if s.bots.pictures.preparing() { return; }
    let Some((text, team)) = super::mentions::resolve(s) else { return };
    if text.is_empty() && s.bots.pictures.ready.is_empty() {
        return if s.bots.thread.finished.changing.is_none() { super::thread::plan::build_if_waiting(s) };
    }
    let target = if team.is_empty() { s.bots.member() } else { s.bots.chat().and_then(|chat| chat.crew.lead()) };
    let model = target.map_or_else(|| s.bots.model.clone(), |member| member.seat.model.clone());
    if let Some(problem) = held_back(s, &model) {
        s.bots.problem = Some(problem);
        return;
    }
    let images = if s.bots.pictures.ready.is_empty() {
        Vec::new()
    } else {
        if s.bots.account(&model.account).is_some_and(|account| account.like == Some(kelvin_ax::programs::agents::Like::Droid)) {
            s.bots.problem = Some("Droid cannot take images. Choose another agent or remove the images.".into());
            return;
        }
        let Some(home) = &s.bots.store.home else {
            s.bots.problem = Some("Cannot save attachments in this conversation.".into());
            return;
        };
        let (ids, problem) = s.bots.gallery.record(&home.store, &s.bots.pictures.ready);
        if let Some(problem) = problem { s.bots.problem = Some(problem); return; }
        ids
    };
    let member = match &s.bots.here {
        Here::Chat { member, .. } => member.clone(),
        Here::New { bot, project } => {
            let (bot, project) = (bot.clone(), project.clone());
            return start(s, &bot, project, text, team, images);
        }
        _ => return,
    };
    let text = match s.bots.thread.finished.changing.take() {
        Some(words) => format!("Change this: {}. {text}", words.trim_end_matches('.')),
        None => text,
    };
    s.bots.thread.mentions = Default::default();
    if !team.is_empty() {
        let Some(chat) = chat(s) else { return };
        let to = Party::Bot(lead(chat));
        chat.held = false;
        if s.bots.store.home.is_some() {
            if perform(s, Op::Mention { team, text, images }) {
                s.bots.pictures.ready.clear();
                s.bots.edit = TextEdit::default();
            }
        } else {
            for mate in team {
                record(s, Event::TeamAdded { mate });
            }
            send_message(s, to, text, None, images);
            s.bots.pictures.ready.clear();
            s.bots.edit = TextEdit::default();
        }
        return;
    }
    let to = Party::Bot(member);
    let answers = answer_target(s, &to);
    s.bots.edit = TextEdit::default();
    s.bots.pictures.ready.clear();
    send_message(s, to, text, answers, images);
}

fn start(s: &mut State, bot: &str, project: Option<PathBuf>, text: String, team: Vec<crew::Teammate>, images: Vec<String>) {
    let Some(known) = s.bots.bot(bot) else { return };
    let Some(access) = known.effective_job() else {
        s.bots.problem = Some(format!("{} has no permission yet. Set it on the bot's page.", s.bots.name(bot)));
        return;
    };
    let projects = projects(s);
    let mut seat = Seat { full: super::composer::full_for(s, known), ..Seat::lead(known, &s.bots.bots, access, s.bots.model.clone(), project.clone(), projects) };
    for mate in team {
        if let Err(problem) = seat.include(mate) {
            s.bots.problem = Some(problem.to_string());
            return;
        }
    }
    let work = s.bots.store.home.as_ref().map(|home| home.work.clone());
    let made = match &work {
        Some(work) => crew::start_with_images(work, seat, &text, images).and_then(|id| Journal::open(&crew::crews(work).join(&id)).map(|journal| (id, journal.crew().clone())).map_err(|error| error.to_string())),
        None => scene_crew(seat, &text, images),
    };
    let (id, crew) = match made {
        Ok(made) => made,
        Err(problem) => {
            s.bots.problem = Some(format!("Kelvin could not do that. {problem}"));
            return;
        }
    };
    s.bots.edit = TextEdit::default();
    s.bots.pictures.ready.clear();
    let chat = Chat { id: id.clone(), bot: bot.to_owned(), name: s.bots.name(bot).to_owned(), project, title: running::title(&crew), crew, draft: String::new(), draft_images: Vec::new(), unread: false, held: false };
    s.bots.thread.access = Default::default();
    s.bots.chats.push(chat);
    running::start(s);
    if let Some(feed) = &s.bots.feed {
        feed.wake();
    }
    go(s, Here::Chat { chat: id, member: "lead".into() });
}

fn scene_crew(seat: Seat, text: &str, images: Vec<String>) -> Result<(String, Crew), String> {
    let mut crew = Crew::default();
    let message = Message { number: 1, from: Party::Person, to: Party::Bot("lead".into()), text: text.to_owned(), ask: false, answers: None, about: Vec::new(), choices: Vec::new(), why: String::new(), images, on_behalf: None, passed: None };
    for event in [Event::Opened { seat }, Event::Said(message)] {
        crew.apply(now(), event).map_err(|fault| fault.to_string())?;
    }
    Ok((format!("chat-{}", kelvin_engine::kiid::Kiid::random()), crew))
}

fn projects(s: &State) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = super::page::open_project(s).into_iter()
        .chain(s.bots.bots.values().filter_map(|bot| bot.project.clone()))
        .chain(s.manager.recent.iter().filter(|recent| recent.exists).map(|recent| recent.file.clone()))
        .collect();
    found.sort();
    found.dedup();
    found
}

pub(super) fn drop_bot(s: &mut State, id: &str) {
    s.bots.bots.remove(id);
    s.bots.store.layout.draft_images.remove(id);
    s.bots.picture_drafts.remove(&super::DraftKey::New(id.to_owned()));
    s.bots.order.retain(|known| known != id);
    for bot in s.bots.bots.values_mut() {
        bot.team.retain(|mate| mate.bot != id);
    }
    s.bots.page.memory.remove(id);
}

pub(super) fn take_back(s: &mut State, bot: &str, key: &str) {
    let Some(before) = s.bots.store.versions.get(bot).and_then(|versions| versions.iter().find(|version| version.key == key)).map(|version| version.before.clone()) else { return };
    store::settle(&mut s.bots, bot, key, Standing::Undone, before);
}

pub(super) fn use_version(s: &mut State, bot: &str, key: &str, instructions: String) {
    store::settle(&mut s.bots, bot, key, Standing::Used, instructions);
}

pub(super) fn retry(s: &mut State, name: &str) {
    say(s, Party::Bot(name.to_owned()), "Try again".into(), None);
}

pub(super) fn attach(_: &mut State, tx: &mut Tx) {
    let types = ["kicad_pro", "kelvin-assembly"].into_iter().chain(super::images::FILES.iter().copied()).collect::<Vec<_>>();
    let options = rune::FileDialogOptions { title: "Add a project or manufacturing file".into(), ..Default::default() }.filter("Project or manufacturing file", &types);
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| match result {
        Ok(Some(file)) if super::images::manufacturing_file(&file) => {
            super::images::load_file(s, file);
        }
        Ok(Some(file)) => match &mut s.bots.here {
            Here::New { project, .. } => *project = Some(file),
            _ => {
                if let Some(chat) = s.bots.chat() {
                    let bot = chat.bot.clone();
                    go(s, Here::New { bot, project: Some(file) });
                }
            }
        },
        Ok(None) => {}
        Err(error) => s.bots.problem = Some(error.to_string()),
    });
}

pub(super) fn question(s: &State) -> Option<u64> {
    s.bots.chat()?.crew.for_person().map(|asked| asked.number)
}

fn answer_target(s: &State, to: &Party) -> Option<u64> {
    let number = question(s)?;
    let asked = s.bots.chat()?.crew.message(number)?;
    let forwarded = matches!(to, Party::Bot(name) if asked.on_behalf.as_ref() == Some(name));
    (&asked.from == to || forwarded).then_some(number)
}

pub(super) fn answers_question(s: &State, member: &str) -> bool {
    answer_target(s, &Party::Bot(member.to_owned())).is_some()
}

pub(super) fn answer(s: &mut State, number: u64, text: &str) {
    let Some(asked) = s.bots.chat().and_then(|chat| chat.crew.message(number)).map(|asked| asked.from.clone()) else { return };
    say(s, asked, text.to_owned(), Some(number));
}

pub(super) fn explain(s: &mut State, number: u64, words: &str) {
    let Some(asked) = s.bots.chat().and_then(|chat| chat.crew.message(number)).map(|asked| asked.from.clone()) else { return };
    say(s, asked, words.to_owned(), None);
}

pub(super) fn stop(s: &mut State, name: &str) {
    if perform(s, Op::Stop(name.to_owned())) { return; }
    let Some(chat) = s.bots.chat() else { return };
    let names: Vec<String> = chat.crew.member(name).into_iter().chain(chat.crew.below(name))
        .filter(|member| super::busy(&member.phase)).map(|member| member.seat.name.clone()).collect();
    for name in names {
        record(s, Event::Ended { name, phase: Phase::Stopped, text: String::new(), points: Vec::new() });
    }
}

pub(super) fn again(s: &mut State, name: &str) {
    if s.bots.store.home.is_some() {
        return say(s, Party::Bot(name.to_owned()), "Continue".into(), None);
    }
    let Some(mut launch) = s.bots.chat().and_then(|chat| chat.crew.member(name)).and_then(|member| member.launch.clone()) else { return };
    launch.attempt += 1;
    record(s, Event::Launched { name: name.to_owned(), launch });
}

pub(super) fn resume(s: &mut State) {
    let Some(chat) = chat(s) else { return };
    chat.held = false;
    if let Some((id, feed)) = running(s) {
        feed.resume(&id);
    }
}

pub(super) fn leave(s: &mut State) {
    if let Some(chat) = chat(s) { chat.held = false; }
    if perform(s, Op::Leave) { return; }
    let Some(lead) = s.bots.chat().map(lead) else { return };
    stop(s, &lead);
}

pub(super) fn choose_model(s: &mut State, model: Model) {
    match &s.bots.here {
        Here::Chat { member, .. } => {
            let name = member.clone();
            if !perform(s, Op::Choose { name: name.clone(), model: model.clone() }) {
                record(s, Event::Chose { name, model });
            }
        }
        _ => s.bots.model = model,
    }
}

pub(super) fn side(s: &mut State, side: Side) {
    super::crew_map::cancel_archive(s);
    s.bots.side = if s.bots.side == Some(side) { None } else { Some(side) };
}

pub(super) fn back(s: &mut State, tx: &mut Tx) -> bool {
    if super::crew_map::cancel_archive(s) { return true; }
    if s.bots.picking.take().is_some() || std::mem::take(&mut s.bots.drawer) || s.bots.side.take().is_some() { return true; }
    let up = s.bots.chat().and_then(|chat| Some((s.bots.member()?.parent.clone()?, chat.id.clone())));
    if let Some((parent, _)) = up {
        open_member(s, &parent);
        return true;
    }
    tx.blur();
    true
}
