use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::super::{Cause, Event, MAX_TEXT, Message, Party, Phase, checks, prompt};
use super::{Engine, record, Key, busy, crews};
use crate::access::Job;
use crate::programs::accounts;
use crate::programs::acp::Fault;
use crate::programs::run::{Ended, Process, Said};

const AFTER_STEER: Duration = Duration::from_secs(2);
const CHECK_FAILED: &str = "Kelvin's check failed";
const PARTS_OPEN: &str = "Parts of the plan are not reached";
const ANOTHER_WAY: &str = " This way has failed twice. Try another approach, or give it to a fresh helper with what you learned.";
const MOST_RETURNS: usize = 8;

pub(super) struct Live {
    process: Process,
    attempt: u32,
    account: String,
    heard: Arc<Mutex<Instant>>,
    started: Instant,
    steers: bool,
    steered: bool,
    done: Option<Instant>,
    retried: bool,
    tokens: u64,
    reply: String,
    failure: Vec<String>,
}

impl Live {
    pub(super) fn new(process: Process, attempt: u32, account: String, heard: Arc<Mutex<Instant>>, steers: bool, retried: bool) -> Live {
        Live { process, attempt, account, heard, started: Instant::now(), steers, steered: false, done: None, retried, tokens: 0, reply: String::new(), failure: Vec::new() }
    }

    fn hear(&mut self) -> Option<String> {
        let mut session = None;
        while let Ok(said) = self.process.said.try_recv() {
            match said {
                Said::Session(id) => session = Some(id),
                Said::Reply(text) => (self.reply, self.done) = (text, None),
                Said::Note(_) => self.done = None,
                Said::Used(tokens) => self.tokens = if self.steers { self.tokens + tokens } else { self.tokens.max(tokens) },
                Said::Failed(why) => self.failure.push(why),
                Said::Fault(fault) => self.failure.push(if fault == Fault::SignedOut { "signed out".to_owned() } else { fault.to_string() }),
                Said::Done => self.done = Some(Instant::now()),
                Said::Offered(_) => {}
            }
        }
        session
    }

    fn spent(&self, before: (u64, u64), name: &str) -> Event {
        Event::Spent { name: name.to_owned(), tokens: before.0.saturating_add(self.tokens), seconds: before.1.saturating_add(self.started.elapsed().as_secs().max(1)) }
    }
}

#[cfg(target_os = "linux")]
pub(super) fn born(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "macos")]
pub(super) fn born(pid: u32) -> Option<u64> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe { libc::proc_pidinfo(libc::c_int::try_from(pid).ok()?, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (read == size).then(|| info.pbi_start_tvsec.wrapping_mul(1_000_000).wrapping_add(info.pbi_start_tvusec))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn born(_: u32) -> Option<u64> {
    None
}

#[cfg(not(unix))]
pub(super) fn end_orphan(_: u32, _: u64) {}

#[cfg(unix)]
pub(super) fn end_orphan(pid: u32, started: u64) {
    if pid > 1
        && born(pid) == Some(started)
        && let Ok(group) = libc::pid_t::try_from(pid)
    {
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
}

fn since(time: SystemTime) -> Duration {
    time.elapsed().unwrap_or_default()
}

fn followup(crew: &super::Crew, name: &str, upto: u64, question: u64) -> bool {
    for message in crew.messages().iter().rev().take_while(|message| message.number > question) {
        match (&message.from, &message.to) {
            (Party::Bot(from), Party::Person) if from == name => return false,
            (Party::Person, Party::Bot(to)) if to == name && message.number <= upto && crew.message(message.number).is_some() => return message.answers.is_none(),
            _ => {}
        }
    }
    false
}

impl Engine {
    pub(super) fn drive(&mut self) -> bool {
        let mut changed = false;
        for key in self.live.keys().cloned().collect::<Vec<_>>() {
            let Some(mut live) = self.live.remove(&key) else { continue };
            let session = live.hear();
            let Some(journal) = self.journals.get_mut(&key.0) else { continue };
            let name = key.1.as_str();
            let account = live.account.clone();
            if let Some(session) = session
                && journal.crew().member(name).is_some_and(|member| member.session.as_ref() != Some(&(account.clone(), session.clone())))
            {
                changed |= record(journal, |_| Ok(vec![Event::Session { name: name.to_owned(), account, session }]));
            }
            let Some(member) = journal.crew().member(name) else { continue };
            let current = busy(member) && member.launch.as_ref().is_some_and(|launch| launch.attempt == live.attempt);
            if !current {
                live.process.stop();
                let spent = member.spent;
                record(journal, |_| Ok(vec![live.spent(spent, name)]));
                changed = true;
                continue;
            }
            let called = std::fs::metadata(crews(&self.work).join(&key.0).join("calls").join(name)).and_then(|meta| meta.modified()).map_or(Duration::MAX, since);
            let silent = live.heard.lock().unwrap_or_else(PoisonError::into_inner).elapsed().min(called);
            if member.phase != Phase::Waiting && silent > self.setup.quiet {
                live.process.stop();
                let spent = member.spent;
                record(journal, |_| Ok(vec![live.spent(spent, name)]));
                let why = format!("Nothing was heard from it for {} seconds.", self.setup.quiet.as_secs());
                self.fail(&key, Cause::Hung, why);
                changed = true;
                continue;
            }
            let left = journal.crew().left(name);
            if live.done.is_none() && (live.started.elapsed().as_secs() >= left.1 || live.tokens >= left.0) {
                live.process.stop();
                let spent = member.spent;
                record(journal, |_| Ok(vec![live.spent(spent, name)]));
                self.fail(&key, Cause::Share, String::new());
                changed = true;
                continue;
            }
            if live.steers && live.done.is_none() && journal.crew().unread(name, member.seen).any(|m| m.from == Party::Person) {
                let mut sent = false;
                let recorded = record(journal, |crew| {
                    let Some(member) = crew.member(name) else { return Ok(Vec::new()) };
                    if !busy(member) || member.launch.as_ref().is_none_or(|l| l.attempt != live.attempt) { return Ok(Vec::new()); }
                    let new: Vec<&Message> = crew.unread(name, member.seen).filter(|m| m.from == Party::Person).collect();
                    let Some(last) = new.last() else { return Ok(Vec::new()) };
                    let words: Vec<&str> = new.iter().map(|message| message.text.as_str()).filter(|text| !text.is_empty()).collect();
                    let prompt = if words.is_empty() { String::new() } else { format!("The person says: {}", words.join("\n")) };
                    if let Ok(images) = super::launch::attachments(&self.work, new.iter().copied())
                        && live.process.steer(&prompt, &images).is_ok()
                    {
                        sent = true;
                        live.steered = true;
                        return Ok(vec![Event::Shown { name: name.to_owned(), upto: last.number, results: member.results_seen, over: false }]);
                    }
                    Ok(Vec::new())
                });
                changed |= recorded && sent;
            }
            if let Some(done) = live.done
                && (!live.steered || done.elapsed() >= AFTER_STEER)
            {
                live.process.finish_input();
            }
            match live.process.ended() {
                Ended::Running if !live.process.warm() || live.done.is_none() || live.steers => {
                    self.live.insert(key, live);
                }
                ended => {
                    live.hear();
                    let (ok, last) = match ended {
                        Ended::Finished { ok, last_error } => (ok, last_error),
                        Ended::Running => (true, None),
                    };
                    live.process.stop();
                    self.finish(&key, live, ok, last);
                    changed = true;
                }
            }
        }
        changed
    }

    fn finish(&mut self, key: &Key, mut live: Live, ok: bool, last: Option<String>) {
        let name = key.1.clone();
        let Some(journal) = self.journals.get(&key.0) else { return };
        let Some(member) = journal.crew().member(&name) else { return };
        let spent = member.spent;
        let failure = !ok || live.reply.trim().is_empty() && (live.done.is_none() || !live.failure.is_empty());
        if failure {
            live.failure.extend(last);
            live.failure.push(std::mem::take(&mut live.reply));
            let words = live.failure.join("\n").trim().to_owned();
            let lower = words.to_ascii_lowercase();
            let cause = if accounts::limited(&words) {
                Some(Cause::Limit)
            } else if ["signed out", "not logged in", "authentication_error", "invalid api key", "please run /login"].iter().any(|phrase| lower.contains(phrase)) {
                Some(Cause::Account)
            } else {
                live.retried.then_some(Cause::Died)
            };
            let Some(journal) = self.journals.get_mut(&key.0) else { return };
            record(journal, |_| Ok(vec![live.spent(spent, &name)]));
            match cause {
                Some(cause) => self.fail(key, cause, words),
                None => {
                    self.died.insert(key.clone());
                }
            }
            return;
        }
        let (text, mut points) = prompt::claimed(member, &live.reply);
        let crew = journal.crew();
        let question = |crew: &super::Crew| crew.for_person().filter(|asked| matches!(&asked.from, Party::Bot(from) if from == &name)).map(|asked| asked.number);
        let settling = question(crew).is_some() || !crew.targets(&name, &member.on).is_empty() || crew.children(&name).any(|child| !child.phase.ended());
        let plan = crew.plan().filter(|plan| !settling && member.parent.is_none() && (crew.full() || plan.agreed));
        let access = member.seat.access;
        let planned = plan.is_some();
        let design = (planned && matches!(access, Job::Design | Job::Whole | Job::Layout | Job::Schematic)).then_some(access);
        let mut failed = Vec::new();
        if !settling {
            failed.extend(points.iter().filter(|point| !point.claim.as_ref().is_some_and(|(met, evidence)| *met && !evidence.trim().is_empty())).map(|point| format!("{}: missing evidence", point.want)));
            if plan.is_some_and(|plan| plan.plan.gets.is_empty() || plan.plan.gets.iter().any(|item| item.trim().is_empty())) {
                failed.push("No deliverable specified".to_owned());
            }
            if design.is_some() || !member.seat.checks.is_empty() {
                let scratch = self.work.join("tasks").join(&member.seat.run);
                match self.copy_of(crew, &name) {
                    Ok(Some(copy)) => {
                        let checked = checks::run(&copy, &member.seat.checks, design, &scratch);
                        failed.extend(checked.iter().filter_map(|point| match &point.found {
                            _ if matches!(point.want.as_str(), "Not checked" | "Warning") => None,
                            Some((true, _)) => None,
                            Some((false, why)) => Some(format!("{}: {why}", point.want)),
                            None => Some(format!("{}: check did not run", point.want)),
                        }));
                        points.extend(checked);
                    }
                    Ok(None) => failed.push("No design to check".to_owned()),
                    Err(why) => failed.push(why),
                }
            }
        }
        let Some(journal) = self.journals.get_mut(&key.0) else { return };
        let attempt = live.attempt;
        record(journal, |crew| {
            let mut events = vec![live.spent(spent, &name)];
            let Some(member) = crew.member(&name).filter(|member| busy(member) && member.launch.as_ref().is_some_and(|launch| launch.attempt == attempt)) else {
                return Ok(events);
            };
            if let Some(number) = question(crew)
                && crew.unread(&name, member.seen).next().is_none()
            {
                if followup(crew, &name, member.seen, number) {
                    let text = if text.trim().is_empty() { "No reply came back. Your message is still in the chat. Try again or answer the pending question." } else { &text };
                    events.push(Event::Said(Message {
                        number: crew.messages().len() as u64 + 1,
                        from: Party::Bot(name.clone()),
                        to: Party::Person,
                        text: text.chars().take(MAX_TEXT).collect(),
                        ask: false, answers: None, about: Vec::new(), choices: Vec::new(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None,
                    }));
                }
                events.push(Event::Parked { name: name.clone(), on: vec![format!("m{number}")] });
                return Ok(events);
            }
            let (mut phase, mut text) = (Phase::Done, text);
            let open = if planned { crew.open_parts() } else { Vec::new() };
            let warnings = |start: &str| {
                let to_me = crew.messages().iter().rev().filter(|message| message.to == Party::Bot(name.clone()));
                let since = to_me.take_while(|message| if crew.full() { message.from != Party::Person } else { message.from == Party::Kelvin });
                since.filter(|message| message.from == Party::Kelvin && message.text.starts_with(start)).map(|message| message.text.as_str()).collect::<Vec<_>>()
            };
            let mut back = None;
            if !failed.is_empty() {
                let warned = warnings(CHECK_FAILED);
                if warned.len() >= if crew.full() { MOST_RETURNS } else { 1 } {
                    phase = Phase::Short;
                    text = format!("{text}\n\nShort: {}", failed.join("; "));
                } else {
                    let again = crew.full() && warned.first().is_some_and(|last| failed.iter().any(|failure| failure.split_once(':').is_some_and(|(check, _)| last.contains(&format!("{check}:")))));
                    let hint = if again { ANOTHER_WAY } else { "" };
                    back = Some(format!("{CHECK_FAILED}: {}. Repair it and end again.{hint}", failed.join("; ")));
                }
            } else if !open.is_empty() {
                if warnings(PARTS_OPEN).is_empty() {
                    back = Some(format!("{PARTS_OPEN}: {}. Start a helper for each, or send a plan without them.", open.join(", ")));
                } else {
                    phase = Phase::Short;
                    text = format!("{text}\n\nShort: parts not reached: {}", open.join(", "));
                }
            }
            if let Some(back) = back {
                events.push(Event::Said(Message { number: crew.messages().len() as u64 + 1, from: Party::Kelvin, to: Party::Bot(name.clone()), text: back.chars().take(MAX_TEXT).collect(), ask: false, answers: None, about: Vec::new(), choices: Vec::new(), why: "Kelvin requested another turn.".into(), images: Vec::new(), on_behalf: None, passed: None }));
            }
            events.push(Event::Ended { name: name.clone(), phase, text, points });
            Ok(events)
        });
    }
}
