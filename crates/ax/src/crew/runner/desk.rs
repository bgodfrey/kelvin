use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::kiid::Kiid;

use super::super::journal::now;
use super::super::{Crew, Error, Event, Fault, Journal, Message, Party, Phase, Seat};
use super::{busy, crews, launch};
use crate::bots::Model;

pub struct Listed {
    pub id: String,
    pub title: String,
    pub bot: String,
    pub project: Option<PathBuf>,
    pub crew: Crew,
}

fn open(work: &Path, id: &str) -> Result<Journal, String> {
    if id.is_empty() || Path::new(id).file_name().and_then(|name| name.to_str()) != Some(id) {
        return Err(format!("{id} is not a crew."));
    }
    Journal::open(&crews(work).join(id)).map_err(|error| error.to_string())
}

fn words(error: Error) -> String {
    error.to_string()
}

fn message(crew: &Crew, to: Party, text: &str, answers: Option<u64>, images: Vec<String>) -> Message {
    Message { number: crew.messages().len() as u64 + 1, from: Party::Person, to, text: text.to_owned(), ask: false, answers, about: Vec::new(), choices: Vec::new(), why: String::new(), images, on_behalf: None, passed: None }
}

pub fn list(work: &Path) -> Vec<Listed> {
    let mut found: Vec<(u64, Listed)> = fs::read_dir(crews(work)).into_iter().flatten().flatten()
        .filter_map(|entry| {
            let id = entry.file_name().into_string().ok()?;
            let journal = open(work, &id).ok()?;
            let crew = journal.crew().clone();
            let lead = crew.lead()?;
            let title = crew.messages().iter().find(|message| message.from == Party::Person).map_or(&lead.seat.job, |message| &message.text);
            let title = title.lines().next().unwrap_or_default().chars().take(80).collect();
            let (bot, project, since) = (lead.seat.bot.clone(), lead.seat.project.clone(), lead.entries.first().map_or(lead.since, |(at, _)| *at));
            Some((since, Listed { id, title, bot, project, crew }))
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
    found.into_iter().map(|(_, listed)| listed).collect()
}

pub fn start(work: &Path, seat: Seat, text: &str) -> Result<String, String> {
    start_with_images(work, seat, text, Vec::new())
}

pub fn start_with_images(work: &Path, seat: Seat, text: &str, images: Vec<String>) -> Result<String, String> {
    let id = Kiid::random().to_string();
    let lead = seat.name.clone();
    fs::create_dir_all(crews(work)).map_err(|error| error.to_string())?;
    let mut journal = Journal::create(&crews(work).join(&id), seat, now()).map_err(words)?;
    journal.write(|crew| Ok(vec![Event::Said(message(crew, Party::Bot(lead), text, None, images))])).map_err(words)?;
    Ok(id)
}

pub fn revise(work: &Path, id: &str, number: u64, text: Option<String>) -> Result<(), String> {
    open(work, id)?.write(|_| Ok(vec![Event::Revise { number, text }])).map_err(words)
}

pub fn say(work: &Path, id: &str, to: &str, text: &str) -> Result<(), String> {
    say_with_images(work, id, to, text, Vec::new())
}

pub fn say_with_images(work: &Path, id: &str, to: &str, text: &str, images: Vec<String>) -> Result<(), String> {
    open(work, id)?.write(|crew| Ok(vec![Event::Said(message(crew, Party::Bot(to.to_owned()), text, None, images))])).map_err(words)
}

pub fn mention(work: &Path, id: &str, team: Vec<super::super::Teammate>, text: &str) -> Result<(), String> {
    mention_with_images(work, id, team, text, Vec::new())
}

pub fn mention_with_images(work: &Path, id: &str, team: Vec<super::super::Teammate>, text: &str, images: Vec<String>) -> Result<(), String> {
    open(work, id)?.write(|crew| {
        let lead = &crew.lead().ok_or(Fault::Empty)?.seat;
        let mut events: Vec<_> = team.into_iter().filter(|mate| mate.bot != lead.bot && !lead.team.iter().any(|known| known.bot == mate.bot))
            .map(|mate| Event::TeamAdded { mate }).collect();
        events.push(Event::Said(message(crew, Party::Bot(lead.name.clone()), text, None, images)));
        Ok(events)
    }).map_err(words)
}

pub fn answer(work: &Path, id: &str, question: u64, text: &str) -> Result<(), String> {
    answer_with_images(work, id, question, text, Vec::new())
}

pub fn answer_with_images(work: &Path, id: &str, question: u64, text: &str, images: Vec<String>) -> Result<(), String> {
    open(work, id)?.write(|crew| Ok(vec![Event::Said(message(crew, Party::Person, text, Some(question), images))])).map_err(words)
}

pub fn agree(work: &Path, id: &str) -> Result<(), String> {
    open(work, id)?
        .write(|crew| {
            let question = crew.plan_approval_question().map(|question| question.number);
            if crew.plan().is_some_and(|plan| plan.agreed) { return Ok(Vec::new()); }
            let lead = crew.lead().map(|lead| lead.seat.name.clone()).ok_or(Fault::Empty)?;
            Ok(vec![Event::Agreed, Event::Said(message(crew, Party::Bot(lead), "Build it.", question, Vec::new()))])
        })
        .map_err(words)
}

pub fn full(work: &Path, id: &str, on: bool) -> Result<(), String> {
    open(work, id)?.write(|crew| {
        let mut events = vec![Event::Full { on }];
        if on && !crew.full() && crew.for_person().is_none() && crew.plan().is_some_and(|plan| !plan.can_deliver())
            && let Some(lead) = crew.lead().filter(|lead| lead.phase == Phase::Done)
        {
            events.push(Event::Said(message(crew, Party::Bot(lead.seat.name.clone()), "Build it with full access.", None, Vec::new())));
        }
        Ok(events)
    }).map_err(words)
}

pub fn choose(work: &Path, id: &str, member: &str, model: Model) -> Result<(), String> {
    open(work, id)?.write(|_| Ok(vec![Event::Chose { name: member.to_owned(), model }])).map_err(words)
}

fn ended(name: &str) -> Event {
    Event::Ended { name: name.to_owned(), phase: Phase::Stopped, text: String::new(), points: Vec::new() }
}

pub fn stop(work: &Path, id: &str, member: &str) -> Result<(), String> {
    open(work, id)?.write(|_| Ok(vec![ended(member)])).map_err(words)
}

pub fn leave(work: &Path, id: &str) -> Result<(), String> {
    open(work, id)?
        .write(|crew| {
            let top = crew.members().filter(|member| busy(member) || launch::wakeable(crew, member) || member.phase == Phase::Parked).map(|member| member.seat.name.clone());
            let mut draft = crew.clone();
            let mut events = Vec::new();
            for name in top.collect::<Vec<_>>() {
                if draft.member(&name).is_some_and(|member| !member.phase.ended()) {
                    draft.apply(now(), ended(&name))?;
                    events.push(ended(&name));
                }
            }
            Ok(events)
        })
        .map_err(words)
}

pub fn remove(work: &Path, id: &str) -> Result<(), String> {
    leave(work, id)?;
    let journal = open(work, id)?;
    for member in journal.crew().members().filter(|member| !member.seat.run.is_empty()) {
        let task = work.join("tasks").join(&member.seat.run);
        if task.exists() {
            kelvin_engine::datasheet_check::sheets::forget_downloads(&task.join("design")).map_err(|error| error.to_string())?;
            fs::remove_dir_all(&task).map_err(|error| error.to_string())?;
        }
    }
    drop(journal);
    fs::remove_dir_all(crews(work).join(id)).map_err(|error| error.to_string())
}
