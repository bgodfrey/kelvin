use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kelvin_engine::datasheet_check::sheets::downloads_allowed;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::project::lockfile::{lock_path, project_lock_files};
use serde_json::json;

use super::super::{Cause, Crew, Event, Journal, Launch, Member, Party, Phase, builds, copy, prompt};
use super::{Command, Engine, record, Key, busy, crews, turn};
use crate::ax::Syntax;
use crate::bots::Model;
use crate::programs::agents::{Agent, Ask, Like, Target};
use crate::programs::models::Choice;
use crate::programs::run::{Process, Waker};

pub(in crate::crew) fn attachments<'a>(work: &std::path::Path, messages: impl Iterator<Item = &'a super::super::Message>) -> Result<Vec<Vec<u8>>, String> {
    let store = work.with_file_name("conversations");
    let mut remaining = 32 * 1024 * 1024;
    let mut images = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for message in messages.filter(|m| m.from == Party::Person && !m.images.is_empty() && seen.insert(m.number)) {
        for id in &message.images {
            let bytes = crate::attachments::archived(&store, id)
                .ok_or_else(|| format!("Cannot read an image from message {}. Paste it again.", message.number))?;
            if bytes.len() > remaining { return Err("Too many pending images. Send fewer images at once.".into()); }
            remaining -= bytes.len();
            images.push(bytes);
        }
    }
    Ok(images)
}

pub(super) fn wakeable(crew: &Crew, member: &Member) -> bool {
    let name = &member.seat.name;
    match member.phase {
        Phase::Ready => member.launch.is_some() || member.parent.is_some() || crew.unread(name, member.read).next().is_some(),
        Phase::Parked => {
            let left = crew.targets(name, &member.on).len();
            left == 0 || member.any && left < member.on.len()
        }
        _ => false,
    }
}

fn design_file(project: &std::path::Path) -> PathBuf {
    if crate::assembly::is_file(project) { return project.to_owned(); }
    crate::ax::design_file(project).unwrap_or_else(|| project.to_path_buf()).with_extension("kicad_pro")
}

fn previous_server_busy(project: &std::path::Path) -> bool {
    project_lock_files(project).into_iter().any(|document| {
        let path = lock_path(&document);
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).or_else(|_| std::fs::File::open(path));
        file.is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    })
}

impl Engine {
    pub(super) fn launch_ready(&mut self) -> bool {
        let mut changed = false;
        let mut waiting: Vec<Key> = Vec::new();
        for (id, journal) in &self.journals {
            if self.held.contains_key(id) || journal.broken().is_some() {
                continue;
            }
            let crew = journal.crew();
            for member in crew.members() {
                let key = (id.clone(), member.seat.name.clone());
                let orphan = busy(member) && member.launch.is_some();
                if !self.live.contains_key(&key) && !crew.under_stopped(&member.seat.name) && (orphan || wakeable(crew, member)) {
                    waiting.push(key);
                }
            }
        }
        self.waiting_for_lock.retain(|key, _| waiting.contains(key));
        while self.live.len() < self.setup.most {
            let running = |crew: &str| self.live.keys().filter(|(id, _)| id == crew).count();
            let Some(next) = (0..waiting.len()).min_by_key(|&at| running(&waiting[at].0)) else { break };
            let key = waiting.remove(next);
            let member = self.journals[&key.0].crew().member(&key.1).unwrap();
            if !member.seat.run.is_empty()
                && let Ok(project) = copy::working_project(&self.work, &member.seat.run)
                && previous_server_busy(&project)
            {
                if self.waiting_for_lock.entry(key.clone()).or_insert_with(Instant::now).elapsed() < Duration::from_secs(60) {
                    continue;
                }
                self.waiting_for_lock.remove(&key);
                self.fail(&key, Cause::Died, format!("{} is still open after one minute. Close the other session and try again.", project.display()));
                changed = true;
                continue;
            }
            self.waiting_for_lock.remove(&key);
            changed = true;
            if let Err((cause, why)) = self.launch(&key) {
                self.fail(&key, cause, why);
            }
        }
        changed
    }

    pub(super) fn fail(&mut self, key: &Key, cause: Cause, why: String) {
        let Some(journal) = self.journals.get_mut(&key.0) else { return };
        let name = key.1.clone();
        record(journal, |crew| {
            let Some(member) = crew.member(&name).filter(|member| !member.phase.ended()) else { return Ok(Vec::new()) };
            let mut events = Vec::new();
            if member.launch.is_some() {
                events.push(Event::Spent { name: name.clone(), tokens: member.spent.0, seconds: member.spent.1 });
            }
            events.push(Event::Ended { name: name.clone(), phase: Phase::Failed(cause), text: why, points: Vec::new() });
            Ok(events)
        });
    }

    fn agent(&self, model: &Model) -> Option<&Agent> {
        let agents = &self.setup.agents;
        if model.account.is_empty() { agents.first() } else { agents.iter().find(|agent| agent.key() == model.account) }
    }

    pub(super) fn copy_of(&self, crew: &Crew, name: &str) -> Result<Option<PathBuf>, String> {
        let Some(member) = crew.member(name).filter(|member| !member.seat.run.is_empty()) else { return Ok(None) };
        let task = self.work.join("tasks").join(&member.seat.run);
        let parent = member.parent.as_deref().and_then(|parent| crew.member(parent));
        let shared = match parent.filter(|parent| parent.seat.project == member.seat.project) {
            Some(parent) => self.copy_of(crew, &parent.seat.name)?,
            None => None,
        };
        if let Some(from) = shared.or_else(|| member.seat.project.as_deref().map(design_file)) {
            return copy::make(&task, &from).map(Some);
        }
        if member.parent.is_some() || !builds(member.seat.access) {
            return Ok(None);
        }
        let asked = crew.messages().iter().find(|message| message.from == Party::Person);
        copy::create(&task, asked.map_or("", |message| &message.text)).map(Some)
    }

    fn launch(&mut self, key: &Key) -> Result<(), (Cause, String)> {
        let Some(mut journal) = self.journals.remove(&key.0) else { return Ok(()) };
        let launched = self.start_program(key, &mut journal);
        self.journals.insert(key.0.clone(), journal);
        launched
    }

    fn start_program(&mut self, key: &Key, journal: &mut Journal) -> Result<(), (Cause, String)> {
        let (id, name) = key;
        let retry = self.died.remove(key);
        let run = Kiid::random().to_string();
        let died = |why: String| (Cause::Died, why);
        let mut before = None;
        journal
            .write(|crew| {
                let Some(member) = crew.member(name).filter(|member| !member.phase.ended()) else { return Ok(Vec::new()) };
                before = Some((crew.clone(), member.launch.as_ref().map_or(0, |launch| launch.attempt) + 1));
                let attempt = member.launch.as_ref().map_or(0, |launch| launch.attempt) + 1;
                Ok(vec![Event::Launched { name: name.clone(), launch: Launch { attempt, pid: 0, born: 0, run: run.clone(), retry } }])
            })
            .map_err(|error| died(error.to_string()))?;
        let Some((before, attempt)) = before else { return Ok(()) };
        let crew = journal.crew().clone();
        let (Some(member), Some(now)) = (before.member(name), crew.member(name)) else { return Ok(()) };
        let left = crew.left(name);
        if left.0 == 0 || left.1 == 0 {
            return Err((Cause::Share, String::new()));
        }
        let agent = self.agent(&now.seat.model).cloned().ok_or_else(|| (Cause::Account, format!("The account {} is not set up on this computer.", now.seat.model.account)))?;
        let library = self.setup.library();
        let bot = library.find(&now.seat.bot).ok().flatten().or_else(|| crate::bots::Bot::stock().find(|bot| bot.id == now.seat.bot));
        let (bot_name, instructions) = bot.map_or_else(|| (now.seat.bot.clone(), String::new()), |bot| (bot.name, bot.instructions));
        let memory = library.memory(&now.seat.bot).unwrap_or_default();
        let session = now.session.as_ref().filter(|(account, _)| *account == agent.key()).map(|(_, session)| session.clone());
        let project = self.copy_of(&crew, name).map_err(died)?;
        let design = match &project {
            Some(project) if session.is_none() => crate::ax::open(json!({ "path": project }), Syntax::Do).map_or_else(|why| why.to_string(), |(_, reply)| reply.text),
            _ => String::new(),
        };
        let (words, given) = match &session {
            Some(_) => (prompt::resumed(&before, member, self.setup.talk), Vec::new()),
            None => prompt::launch(&before, member, &prompt::About { name: &bot_name, instructions: &instructions, memory: &memory, talk: self.setup.talk, design: &design }),
        };
        let work = match &project {
            Some(project) => project.parent().map(PathBuf::from).unwrap_or_default(),
            None => self.work.join("tasks").join(&now.seat.run).join("session"),
        };
        let dir = crews(&self.work).join(id);
        let unsaved = now.parent.is_none() && now.seat.project.is_none() && !dir.join("project.json").exists();
        let level = self.setup.level.min(copy::level(now.seat.access, unsaved));
        let target = Target::Member { project: project.as_deref(), job: now.seat.access, level, crew: &dir, name, attempt };
        let choice = Choice { model: now.seat.model.model.clone(), effort: now.seat.model.effort.clone() };
        let search = crew.full() || now.seat.project.as_deref().and_then(std::path::Path::parent).is_some_and(downloads_allowed);
        let launch = agent.launch(&Ask { choice: &choice, prompt: &words, session: session.as_deref(), kelvin: &self.setup.kelvin, target, run: &run, work: &work, search }, self.setup.env.clone());
        let warm = launch.keep.is_some();
        let heard = Arc::new(Mutex::new(Instant::now()));
        let (noted, wake) = (heard.clone(), self.wake.clone());
        let waker: Waker = Arc::new(move || {
            *noted.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
            let _ = wake.send(Command::Wake);
        });
        let images = attachments(&self.work, given.into_iter().chain(before.unread(name, member.read))).map_err(died)?;
        let images: Vec<_> = images.iter().map(Vec::as_slice).collect();
        let process = Process::start_with_images(launch, agent.like, &words, &work, &images, Some(waker)).map_err(|error| died(format!("{} did not start. {error}", agent.name)))?;
        let pid = process.id();
        let born = turn::born(pid).unwrap_or_default();
        record(journal, |_| Ok(vec![Event::Spawned { name: name.clone(), pid, born }]));
        let steers = warm && agent.like == Like::Claude;
        self.live.insert(key.clone(), turn::Live::new(process, attempt, agent.key(), heard, steers, retry));
        Ok(())
    }
}
