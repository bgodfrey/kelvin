use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::access::Job;
use crate::bots::{Bot, Model};

mod make;

pub use make::Lesson;
use make::{MAX_LESSON, MAX_MADE};

use super::plan::{Plan, Planned};

pub const MAX_DEPTH: usize = 4;
pub const MAX_MEMBERS: usize = 24;
pub const MAX_TEXT: usize = 4000;
pub const MAX_BRIEF: usize = 40_000;
pub const MAX_UNREAD: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Party {
    Person,
    Kelvin,
    Bot(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    Died,
    Hung,
    Limit,
    Account,
    Share,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Ready,
    Working,
    Waiting,
    Parked,
    Done,
    Short,
    Stopped,
    Failed(Cause),
}

impl Phase {
    pub fn ended(&self) -> bool {
        matches!(self, Phase::Done | Phase::Short | Phase::Stopped | Phase::Failed(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pointer {
    Item { document: String, id: String, label: String },
    Net { name: String },
    Place { document: String, at: [i32; 2], label: String },
}

impl Pointer {
    pub fn label(&self) -> &str {
        match self {
            Pointer::Item { label, .. } | Pointer::Place { label, .. } => label,
            Pointer::Net { name } => name,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub want: String,
    #[serde(default)]
    pub claim: Option<(bool, String)>,
    #[serde(default)]
    pub found: Option<(bool, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    #[serde(default)]
    pub effect: String,
    #[serde(default)]
    pub advised: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub number: u64,
    pub from: Party,
    pub to: Party,
    pub text: String,
    #[serde(default)]
    pub ask: bool,
    #[serde(default)]
    pub answers: Option<u64>,
    #[serde(default)]
    pub about: Vec<Pointer>,
    #[serde(default)]
    pub choices: Vec<Choice>,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub on_behalf: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    #[serde(default)]
    pub passed: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub key: String,
    pub text: String,
    pub source: String,
    #[serde(default)]
    pub means: String,
    #[serde(default)]
    pub instead: String,
    pub by: Party,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub name: String,
    pub bot: String,
    pub run: String,
    pub job: String,
    pub done: Vec<String>,
    pub checks: Vec<String>,
    pub access: Job,
    pub model: Model,
    #[serde(default)]
    pub project: Option<PathBuf>,
    pub tokens: u64,
    pub seconds: u64,
    #[serde(default)]
    pub helpers: Vec<Model>,
    #[serde(default)]
    pub team: Vec<Teammate>,
    #[serde(default)]
    pub give: Vec<String>,
    #[serde(default)]
    pub part: Option<String>,
    #[serde(default)]
    pub full: bool,
    #[serde(default)]
    pub makes: bool,
    #[serde(default)]
    pub projects: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Teammate {
    pub bot: String,
    pub access: Job,
    #[serde(default)]
    pub model: Option<Model>,
    pub most: u8,
    #[serde(default)]
    pub project: Option<PathBuf>,
    #[serde(default)]
    pub helpers: Vec<Model>,
    #[serde(default)]
    pub team: Vec<Teammate>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub made_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    pub attempt: u32,
    pub pid: u32,
    pub born: u64,
    #[serde(default)]
    pub run: String,
    #[serde(default)]
    pub retry: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Opened { seat: Seat },
    Started { by: String, seat: Seat },
    Launched { name: String, launch: Launch },
    Spawned { name: String, pid: u32, born: u64 },
    Session { name: String, account: String, session: String },
    Doing { name: String, words: String },
    TeamAdded { mate: Teammate },
    Said(Message),
    Read { name: String, upto: u64 },
    Shown { name: String, upto: u64, results: u64, over: bool },
    Chose { name: String, model: Model },
    Noted(Note),
    Planned(Plan),
    Agreed,
    Full { on: bool },
    Waiting { name: String, on: Vec<String>, any: bool, until: u64 },
    Parked { name: String, on: Vec<String> },
    Taken { by: String, from: String, items: Vec<Pointer> },
    Spent { name: String, tokens: u64, seconds: u64 },
    Ended { name: String, phase: Phase, text: String, points: Vec<Point> },
    Made { by: String, bot: Box<Bot> },
    Taught { by: String, bot: String, instructions: String, because: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Did(String),
    Message(u64),
    Took { from: String, items: Vec<Pointer> },
    Started(String),
    Returned(String),
    Ended { phase: Phase, text: String },
    Made(String),
    Taught(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub seat: Seat,
    pub parent: Option<String>,
    pub depth: usize,
    pub phase: Phase,
    pub doing: String,
    pub on: Vec<String>,
    pub any: bool,
    pub until: Option<u64>,
    pub launch: Option<Launch>,
    pub session: Option<(String, String)>,
    pub read: u64,
    pub seen: u64,
    pub result: u64,
    pub results_read: u64,
    pub results_seen: u64,
    budget: (u64, u64),
    held: (u64, u64),
    returned: (u64, u64),
    unreported: bool,
    unknown: bool,
    pub points: Vec<Point>,
    pub spent: (u64, u64),
    pub since: u64,
    pub began: u64,
    pub entries: Vec<(u64, Entry)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Empty,
    Unknown(String),
    Taken(String),
    Name(String),
    TooDeep,
    TooMany,
    TooLong(usize),
    Flood(String),
    Rights(String),
    Model(String),
    Share(String),
    Ended(String),
    Stopped(String),
    Circle(Vec<String>),
    Unread,
    Over(String),
    NotYours(String),
    NoQuestion(u64),
    Plan(&'static str),
    NoPart(String),
    Before(String, Vec<String>),
    NotAsked,
    NoMaking,
    MakeAccess(String),
    MakeProject(String),
    MakeTeam(String),
    MakeName(String),
    MakeMany,
    Teach(String),
    TeachLong,
    TeachMany(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Empty => write!(f, "Something needed is empty. Fill it in and call again."),
            Fault::Unknown(name) => write!(f, "No job is called {name}. Call see \"crew\" for the names."),
            Fault::Taken(name) => write!(f, "A job called {name} already exists. Pick another name."),
            Fault::Name(name) => write!(f, "{name:.40} cannot name a job. Use up to 64 letters, digits, - or _, not person, kelvin or m and a number."),
            Fault::TooDeep => write!(f, "This crew is already {MAX_DEPTH} levels deep. Do this part yourself."),
            Fault::TooMany => write!(f, "No more jobs can be started. Do this part yourself or wait for one to finish."),
            Fault::TooLong(most) => write!(f, "The text is over {most} characters. Shorten it and point at files or parts."),
            Fault::Flood(name) => write!(f, "{name} has {MAX_UNREAD} unread messages from you. Wait for an answer before you write more."),
            Fault::Rights(name) => write!(f, "{name} would get more access than you have, or is not on your team. See \"crew\" lists your team."),
            Fault::Model(name) => write!(f, "You may not give {name} that model. Leave model out or pick one that see \"crew\" lists."),
            Fault::Share(name) => write!(f, "You have no tokens or time left to share with {name}. Do the work yourself or finish."),
            Fault::Ended(name) => write!(f, "{name} has finished. Write to it first to continue it."),
            Fault::Stopped(name) => write!(f, "{name} was stopped. Do not write to it; go on without it."),
            Fault::Circle(names) => write!(f, "{} would wait for you while you wait for them. Answer what they asked or ask your starter.", names.join(", ")),
            Fault::Unread => write!(f, "A new message is waiting for you. Read it, then call again if you still need to wait."),
            Fault::Over(name) => write!(f, "This run of {name} has ended. Stop here."),
            Fault::NotYours(what) => write!(f, "{what} is not yours to change. Ask the one who made it."),
            Fault::Plan(why) => write!(f, "{why}"),
            Fault::NoPart(name) => write!(f, "The plan has no part called {name}. Call see \"plan\", or change the plan."),
            Fault::Before(name, what) => write!(f, "{name} cannot start yet: {} must be settled first.", what.join(", ")),
            Fault::NotAsked => write!(f, "The person gave full access and is not asked. Choose what is best for the result and write it as a note with instead: what you decided against and why."),
            Fault::NoQuestion(number) => write!(f, "m{number} is not an open question. Leave it and go on."),
            Fault::NoMaking => write!(f, "You may not make bots. Do the work yourself or ask the person."),
            Fault::MakeAccess(name) => write!(f, "{name} would get more access than you have. Give it less, using one of the access words."),
            Fault::MakeProject(name) => write!(f, "{name} cannot work on that project. Leave project out or pick one that see \"crew\" lists."),
            Fault::MakeTeam(who) => write!(f, "{who} cannot join that bot: it is not on your team or stock, or needs more access than the bot has. Change team or may."),
            Fault::MakeName(name) => write!(f, "{name:.40} cannot name a new bot. Use 1 to 40 characters that no bot on your team has."),
            Fault::MakeMany => write!(f, "This crew has made {MAX_MADE} bots. Use the ones you have."),
            Fault::Teach(who) => write!(f, "You may rewrite your own instructions and those of bots you made, not those of {who}."),
            Fault::TeachLong => write!(f, "Instructions take up to {MAX_LESSON} characters and because up to 200. Shorten them."),
            Fault::TeachMany(who) => write!(f, "The instructions of {who} already changed several times in this crew. Keep them and go on."),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crew {
    order: Vec<String>,
    members: BTreeMap<String, Member>,
    messages: Vec<Message>,
    notes: Vec<Note>,
    past_notes: Vec<Note>,
    pub(super) plan: Option<Planned>,
    results: u64,
    full_at_finish: bool,
    made: Vec<Bot>,
    lessons: Vec<Lesson>,
}

fn sub(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    (a.0.saturating_sub(b.0), a.1.saturating_sub(b.1))
}

fn add(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
}

fn least(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    (a.0.min(b.0), a.1.min(b.1))
}

fn question_number(target: &str) -> Option<u64> {
    target.strip_prefix('m').and_then(|digits| digits.parse().ok())
}

pub(super) fn usable_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
        && !matches!(name, "person" | "kelvin")
        && question_number(name).is_none()
}

impl Crew {
    pub fn lead(&self) -> Option<&Member> {
        self.members.get(self.order.first()?)
    }

    pub fn members(&self) -> impl Iterator<Item = &Member> {
        self.order.iter().map(|name| &self.members[name])
    }

    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.get(name)
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Member> {
        self.members().filter(move |member| member.parent.as_deref() == Some(name))
    }

    pub fn below(&self, name: &str) -> Vec<&Member> {
        let mut found: Vec<&Member> = self.members().filter(|member| member.parent.as_deref() == Some(name)).collect();
        let mut next = 0;
        while next < found.len() {
            let name = found[next].seat.name.as_str();
            found.extend(self.children(name));
            next += 1;
        }
        found
    }

    pub fn messages(&self) -> &[Message] { &self.messages }

    pub fn message(&self, number: u64) -> Option<&Message> {
        self.messages.get(usize::try_from(number.checked_sub(1)?).ok()?)
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub(crate) fn results(&self) -> u64 {
        self.results
    }

    pub fn answered(&self, question: u64) -> bool {
        self.messages.iter().any(|message| message.answers == Some(question))
    }

    pub fn open_questions(&self) -> impl Iterator<Item = &Message> {
        self.messages.iter().filter(|message| message.ask && !self.answered(message.number) && match &message.from {
            Party::Bot(name) => self.members.get(name).is_some_and(|member| !member.phase.ended()),
            _ => true,
        })
    }

    pub fn for_person(&self) -> Option<&Message> {
        self.open_questions().find(|message| message.to == Party::Person)
    }

    pub(crate) fn left(&self, name: &str) -> (u64, u64) {
        self.members.get(name).map_or((0, 0), |member| sub(sub(member.budget, member.spent), member.held))
    }

    pub(crate) fn under_stopped(&self, name: &str) -> bool {
        self.members.get(name).is_some_and(|member| member.phase == Phase::Stopped || member.parent.as_deref().is_some_and(|parent| self.under_stopped(parent)))
    }

    fn above(&self, name: &str, other: &str) -> bool {
        self.members.get(other).and_then(|member| member.parent.as_deref()).is_some_and(|parent| parent == name || self.above(name, parent))
    }

    pub(crate) fn targets(&self, name: &str, set: &[String]) -> BTreeSet<String> {
        set.iter()
            .filter_map(|target| match question_number(target) {
                Some(number) => self.open_questions().find(|message| message.number == number && message.from == Party::Bot(name.to_owned())).map(|message| match &message.to {
                    Party::Bot(to) => to.clone(),
                    _ => "person".to_owned(),
                }),
                None => self.members.get(target).filter(|member| !member.phase.ended()).map(|_| target.clone()),
            })
            .collect()
    }

    fn circle(&self, name: &str, set: &[String]) -> Option<Vec<String>> {
        let mut queue: VecDeque<Vec<String>> = self.targets(name, set).into_iter().map(|target| vec![target]).collect();
        let mut been = BTreeSet::new();
        while let Some(path) = queue.pop_front() {
            let last = path.last()?;
            let Some(member) = self.members.get(last).filter(|member| member.phase == Phase::Parked) else { continue };
            for next in self.targets(last, &member.on) {
                if next == name {
                    return Some(path);
                }
                if been.insert(next.clone()) {
                    let mut longer = path.clone();
                    longer.push(next);
                    queue.push_back(longer);
                }
            }
        }
        None
    }

    pub(crate) fn unread<'a>(&'a self, name: &str, after: u64) -> impl Iterator<Item = &'a Message> {
        let to = Party::Bot(name.to_owned());
        self.messages.iter().skip(usize::try_from(after).unwrap_or(usize::MAX)).filter(move |message| message.to == to)
    }

    pub(crate) fn finished_since<'a>(&'a self, name: &'a str, after: u64) -> impl Iterator<Item = &'a Member> {
        self.children(name).filter(move |member| member.result > after)
    }

    fn at(&mut self, name: &str) -> Result<&mut Member, Fault> {
        self.members.get_mut(name).ok_or_else(|| Fault::Unknown(name.to_owned()))
    }

    fn known(&self, name: &str) -> Result<&Member, Fault> {
        self.members.get(name).ok_or_else(|| Fault::Unknown(name.to_owned()))
    }

    fn going(&self, name: &str) -> Result<&Member, Fault> {
        let member = self.known(name)?;
        if self.under_stopped(name) {
            return Err(Fault::Stopped(name.to_owned()));
        }
        if member.phase.ended() {
            return Err(Fault::Ended(name.to_owned()));
        }
        Ok(member)
    }

    fn seat(&mut self, seat: Seat, parent: Option<String>, depth: usize, at: u64) -> Result<(), Fault> {
        if self.members.contains_key(&seat.name) {
            return Err(Fault::Taken(seat.name));
        }
        if !usable_name(&seat.name) {
            return Err(Fault::Name(seat.name));
        }
        if seat.job.chars().count() > MAX_TEXT || seat.done.iter().chain(&seat.checks).map(|line| line.chars().count()).sum::<usize>() > MAX_TEXT {
            return Err(Fault::TooLong(MAX_TEXT));
        }
        if depth > MAX_DEPTH {
            return Err(Fault::TooDeep);
        }
        if self.order.len() >= MAX_MEMBERS {
            return Err(Fault::TooMany);
        }
        if let Some(parent) = &parent {
            self.may_build(&seat, parent)?;
        }
        let points = seat.done.iter().map(|want| Point { want: want.clone(), ..Point::default() }).collect();
        let mut budget = (seat.tokens, seat.seconds);
        if let Some(parent) = &parent {
            budget = least(budget, self.left(parent));
            let held = &mut self.at(parent)?.held;
            *held = add(*held, budget);
        }
        self.order.push(seat.name.clone());
        self.members.insert(seat.name.clone(), Member {
            seat, parent, depth, phase: Phase::Ready, doing: String::new(), on: Vec::new(), any: false, until: None,
            launch: None, session: None, read: 0, seen: 0, result: 0, results_read: 0, results_seen: 0,
            budget, held: (0, 0), returned: (0, 0), unreported: false, unknown: false,
            points, spent: (0, 0), since: at, began: at, entries: Vec::new(),
        });
        Ok(())
    }

    fn may_start(&self, by: &str, seat: &Seat) -> Result<(), Fault> {
        let parent = self.going(by)?;
        let mate = parent.seat.team.iter().find(|mate| mate.bot == seat.bot);
        let ceiling = match mate {
            Some(mate) => parent.seat.access.narrow(mate.access),
            None => parent.seat.access,
        };
        if ceiling.narrow(seat.access) != seat.access {
            return Err(Fault::Rights(seat.name.clone()));
        }
        let allowed = mate.and_then(|mate| mate.model.as_ref()) == Some(&seat.model)
            || if parent.seat.helpers.is_empty() { parent.seat.model == seat.model } else { parent.seat.helpers.contains(&seat.model) };
        if !allowed {
            return Err(Fault::Model(seat.name.clone()));
        }
        if let Some(mate) = mate
            && self.children(by).filter(|child| child.seat.bot == mate.bot && !child.phase.ended()).count() >= usize::from(mate.most)
        {
            return Err(Fault::TooMany);
        }
        Ok(())
    }

    pub fn apply(&mut self, at: u64, event: Event) -> Result<(), Fault> {
        match event {
            Event::Opened { seat } => {
                if !self.order.is_empty() {
                    return Err(Fault::Taken(seat.name));
                }
                self.seat(seat, None, 0, at)?;
            }
            Event::Started { by, seat } => {
                if self.members.get(&seat.name).is_some_and(|old| old.parent.as_deref() == Some(by.as_str()) && old.seat.job == seat.job) {
                    return Ok(());
                }
                self.may_start(&by, &seat)?;
                let depth = self.known(&by)?.depth + 1;
                let name = seat.name.clone();
                self.seat(seat, Some(by.clone()), depth, at)?;
                self.at(&by)?.entries.push((at, Entry::Started(name)));
            }
            Event::Launched { name, launch } => {
                self.going(&name)?;
                let (seen, results) = (self.messages.len() as u64, self.results);
                let member = self.at(&name)?;
                if member.seat.run.is_empty() {
                    member.seat.run.clone_from(&launch.run);
                }
                member.launch = Some(launch);
                member.phase = Phase::Working;
                (member.seen, member.results_seen) = (seen, results);
                member.unknown |= member.unreported;
                member.unreported = true;
                member.on.clear();
                member.until = None;
                member.since = at;
                member.began = at;
            }
            Event::Spawned { name, pid, born } => {
                if let Some(launch) = &mut self.at(&name)?.launch {
                    (launch.pid, launch.born) = (pid, born);
                }
            }
            Event::Session { name, account, session } => self.at(&name)?.session = Some((account, session)),
            Event::Doing { name, words } => {
                self.going(&name)?;
                let member = self.at(&name)?;
                member.doing.clone_from(&words);
                member.phase = Phase::Working;
                member.on.clear();
                member.until = None;
                member.entries.push((at, Entry::Did(words)));
            }
            Event::TeamAdded { mate } => {
                let lead = self.order.first().ok_or(Fault::Empty)?.clone();
                self.at(&lead)?.seat.include(mate)?;
            }
            Event::Said(message) => self.said(at, message)?,
            Event::Read { name, upto } => {
                let member = self.at(&name)?;
                member.read = member.read.max(upto.min(member.seen));
                member.results_read = member.results_seen;
            }
            Event::Shown { name, upto, results, over } => {
                let (count, all) = (self.messages.len() as u64, self.results);
                let member = self.at(&name)?;
                member.seen = member.seen.max(upto.min(count));
                member.results_seen = member.results_seen.max(results.min(all));
                if over {
                    member.on.clear();
                }
                if member.phase == Phase::Waiting {
                    (member.phase, member.until, member.since) = (Phase::Working, None, at);
                }
            }
            Event::Chose { name, model } => self.at(&name)?.seat.model = model,
            Event::Noted(note) => {
                let told = self.noted(note)?;
                self.tell(at, told);
            }
            Event::Planned(plan) => self.planned(at, plan)?,
            Event::Agreed => self.agreed()?,
            Event::Full { on } => self.set_full(at, on),
            Event::Waiting { name, on, any, until } => {
                self.may_wait(&name, &on)?;
                let member = self.at(&name)?;
                (member.phase, member.on, member.any, member.until, member.since) = (Phase::Waiting, on, any, Some(until), at);
            }
            Event::Parked { name, on } => {
                self.may_wait(&name, &on)?;
                let member = self.at(&name)?;
                member.read = member.seen;
                member.results_read = member.results_seen;
                (member.phase, member.on, member.any, member.until, member.since) = (Phase::Parked, on, false, None, at);
            }
            Event::Taken { by, from, items } => self.at(&by)?.entries.push((at, Entry::Took { from, items })),
            Event::Spent { name, tokens, seconds } => {
                let member = self.at(&name)?;
                member.spent = (tokens, seconds);
                member.unreported = false;
            }
            Event::Ended { name, phase, text, points } => self.ended(at, &name, phase, text, points)?,
            Event::Made { by, bot } => self.make(at, &by, *bot)?,
            Event::Taught { by, bot, instructions, because } => self.teach(at, &by, bot, instructions, because)?,
        }
        Ok(())
    }

    fn may_wait(&self, name: &str, on: &[String]) -> Result<(), Fault> {
        let member = self.going(name)?;
        if on.is_empty() {
            return Err(Fault::Empty);
        }
        if self.unread(name, member.seen).next().is_some() {
            return Err(Fault::Unread);
        }
        match self.circle(name, on) {
            Some(names) => Err(Fault::Circle(names)),
            None => Ok(()),
        }
    }

    fn noted(&mut self, note: Note) -> Result<Vec<(String, String)>, Fault> {
        if note.key.is_empty() || note.text.is_empty() {
            return Err(Fault::Empty);
        }
        if [&note.key, &note.text, &note.source, &note.means, &note.instead].iter().any(|text| text.chars().count() > MAX_TEXT) {
            return Err(Fault::TooLong(MAX_TEXT));
        }
        match self.notes.iter().position(|old| old.key == note.key) {
            Some(at) => {
                let allowed = match (&self.notes[at].by, &note.by) {
                    (old, new) if old == new => true,
                    (_, Party::Person | Party::Kelvin) => true,
                    (Party::Bot(old), Party::Bot(new)) => self.above(new, old),
                    _ => false,
                };
                if !allowed {
                    return Err(Fault::NotYours(format!("The note {}", note.key)));
                }
                let changed = self.notes[at].text != note.text;
                let told = if changed { self.users_of(&note) } else { Vec::new() };
                self.past_notes.push(std::mem::replace(&mut self.notes[at], note));
                return Ok(told);
            }
            None => self.notes.push(note),
        }
        Ok(Vec::new())
    }

    fn ended(&mut self, at: u64, name: &str, phase: Phase, text: String, points: Vec<Point>) -> Result<(), Fault> {
        let member = self.known(name)?;
        if !phase.ended() {
            return Err(Fault::Ended(name.to_owned()));
        }
        if phase == Phase::Stopped {
            self.stop(at, name, text, points);
            return Ok(());
        }
        if member.phase.ended() {
            return Err(Fault::Ended(name.to_owned()));
        }
        let finishing = matches!(phase, Phase::Done | Phase::Short);
        let read = member.read.max(member.seen);
        let results_read = member.results_seen;
        let waits = member.on.clone();
        let unseen = finishing && (self.unread(name, read).next().is_some() || self.finished_since(name, results_read).next().is_some());
        let parks = phase == Phase::Done && !self.targets(name, &waits).is_empty() && self.circle(name, &waits).is_none();
        let children: Vec<String> = self.children(name).filter(|child| !child.phase.ended()).map(|child| child.seat.name.clone()).collect();
        let member = self.at(name)?;
        if !points.is_empty() {
            member.points = points;
        }
        if finishing {
            (member.read, member.results_read) = (read, results_read);
        }
        member.until = None;
        member.since = at;
        if unseen || parks {
            if !text.is_empty() {
                member.entries.push((at, Entry::Did(text)));
            }
            member.phase = if unseen { Phase::Ready } else { Phase::Parked };
            if unseen {
                member.on.clear();
            }
            return Ok(());
        }
        let gone = BTreeSet::from([name.to_owned()]);
        if phase == Phase::Done && !children.is_empty() {
            self.close(at, &gone, &phase);
            let member = self.at(name)?;
            if !text.is_empty() {
                member.entries.push((at, Entry::Did(text)));
            }
            (member.phase, member.on, member.any) = (Phase::Parked, children.clone(), false);
            if self.circle(name, &children).is_some() {
                let owing: Vec<Party> = self.open_questions().filter(|message| message.from != Party::Bot(name.to_owned())).map(|message| message.to.clone()).collect();
                for party in owing {
                    let Party::Bot(owes) = party else { continue };
                    self.wake(at, &owes);
                }
            }
            return Ok(());
        }
        member.phase = phase.clone();
        member.on.clear();
        member.entries.push((at, Entry::Ended { phase: phase.clone(), text }));
        self.close(at, &gone, &phase);
        self.settle(at, name);
        Ok(())
    }

    fn stop(&mut self, at: u64, name: &str, text: String, points: Vec<Point>) {
        let mut gone: Vec<(usize, String)> = self.members.get(name).into_iter().chain(self.below(name))
            .filter(|member| !member.phase.ended())
            .map(|member| (member.depth, member.seat.name.clone()))
            .collect();
        for (_, stopped) in &gone {
            let Some(member) = self.members.get_mut(stopped) else { continue };
            member.phase = Phase::Stopped;
            member.on.clear();
            member.until = None;
            member.since = at;
            let text = if stopped == name { text.clone() } else { String::new() };
            if stopped == name && !points.is_empty() {
                member.points.clone_from(&points);
            }
            member.entries.push((at, Entry::Ended { phase: Phase::Stopped, text }));
        }
        let names: BTreeSet<String> = gone.iter().map(|(_, name)| name.clone()).collect();
        self.close(at, &names, &Phase::Stopped);
        gone.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
        for (_, stopped) in gone {
            self.settle(at, &stopped);
        }
    }

    fn close(&mut self, at: u64, gone: &BTreeSet<String>, phase: &Phase) {
        let how = match phase {
            Phase::Stopped => "was stopped",
            Phase::Failed(_) => "failed",
            _ => "finished",
        };
        let is_gone = |party: &Party| matches!(party, Party::Bot(name) if gone.contains(name));
        let open: Vec<Message> = self.messages.iter().filter(|message| message.ask && !self.answered(message.number)).cloned().collect();
        for question in open.iter().filter(|question| is_gone(&question.to)) {
            let Party::Bot(name) = &question.to else { continue };
            let text = format!("{name} {how} without an answer.");
            self.push(at, Message { number: 0, from: Party::Kelvin, to: question.from.clone(), text, ask: false, answers: Some(question.number), about: Vec::new(), choices: Vec::new(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None });
        }
        for question in open.iter().filter(|question| is_gone(&question.from) && !is_gone(&question.to)) {
            self.push(at, Message { number: 0, from: Party::Kelvin, to: Party::Kelvin, text: String::new(), ask: false, answers: Some(question.number), about: Vec::new(), choices: Vec::new(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None });
        }
    }

    fn settle(&mut self, at: u64, name: &str) {
        let left = self.left(name);
        self.results += 1;
        let results = self.results;
        let Some(member) = self.members.get_mut(name) else { return };
        member.result = results;
        if member.parent.is_none() {
            self.full_at_finish = member.phase == Phase::Done && member.seat.full;
            if let Some(plan) = &mut self.plan { plan.built_under_full = self.full_at_finish; }
        }
        let back = if member.unknown || member.unreported { (0, 0) } else { left };
        member.returned = back;
        if let Some(parent) = member.parent.clone()
            && let Some(parent) = self.members.get_mut(&parent)
        {
            parent.held = sub(parent.held, back);
            parent.entries.push((at, Entry::Returned(name.to_owned())));
        }
    }

    fn wake(&mut self, at: u64, name: &str) {
        let Some(member) = self.members.get(name) else { return };
        if !member.phase.ended() && member.phase != Phase::Parked || self.under_stopped(name) {
            return;
        }
        self.reopen(at, name);
    }

    fn reopen(&mut self, at: u64, name: &str) {
        let Some(member) = self.members.get(name) else { return };
        if member.phase.ended() {
            let (returned, parent) = (member.returned, member.parent.clone());
            if let Some(parent) = parent {
                let take = least(returned, self.left(&parent));
                if let Some(parent) = self.members.get_mut(&parent) {
                    parent.held = add(parent.held, take);
                }
                if let Some(member) = self.members.get_mut(name) {
                    member.budget = sub(member.budget, sub(returned, take));
                }
            }
        }
        if let Some(member) = self.members.get_mut(name) {
            (member.phase, member.since, member.result, member.returned) = (Phase::Ready, at, 0, (0, 0));
            member.on.clear();
        }
    }

    pub(super) fn push(&mut self, at: u64, mut message: Message) {
        message.number = self.messages.len() as u64 + 1;
        for party in [&message.from, &message.to] {
            if let Party::Bot(name) = party
                && let Some(member) = self.members.get_mut(name)
            {
                member.entries.push((at, Entry::Message(message.number)));
            }
        }
        if let Party::Bot(name) = &message.to {
            if message.from == Party::Person {
                self.renew(name);
            }
            self.wake(at, name);
        }
        self.messages.push(message);
    }

    pub fn full_at_finish(&self) -> bool {
        self.full_at_finish && self.full()
    }

    pub(super) fn give_full(&mut self, on: bool) {
        self.full_at_finish &= on;
        if let Some(lead) = self.order.first().and_then(|name| self.members.get_mut(name)) {
            lead.seat.full = on;
        }
    }

    fn renew(&mut self, name: &str) {
        if let Some(member) = self.members.get_mut(name).filter(|member| member.parent.is_none()) {
            member.budget = add(add(member.spent, member.held), (member.seat.tokens, member.seat.seconds));
        }
    }

    pub(crate) fn repeated(&self, message: &Message) -> Option<u64> {
        let Party::Bot(name) = &message.from else { return None };
        let read = self.members.get(name)?.read;
        self.messages.iter()
            .skip(usize::try_from(read).unwrap_or(usize::MAX))
            .find(|old| old.from == message.from && old.to == self.addressed(message) && old.text == message.text && old.answers == message.answers)
            .map(|old| old.number)
    }

    fn addressed(&self, message: &Message) -> Party {
        if let Some(question) = message.answers.and_then(|number| self.message(number)) {
            return question.from.clone();
        }
        if message.ask && message.to == Party::Person && let Party::Bot(name) = &message.from
            && let Some(parent) = self.members.get(name).and_then(|member| member.parent.clone())
        {
            return Party::Bot(parent);
        }
        message.to.clone()
    }

    fn said(&mut self, at: u64, mut message: Message) -> Result<(), Fault> {
        let most = if message.from == Party::Person { MAX_BRIEF } else { MAX_TEXT };
        if message.text.chars().count() > most || message.why.chars().count() + message.choices.iter().map(|choice| choice.label.chars().count() + choice.effect.chars().count()).sum::<usize>() > MAX_TEXT || message.about.len() > 64 {
            return Err(Fault::TooLong(most));
        }
        if message.text.is_empty() && (message.from != Party::Person || message.images.is_empty()) {
            return Err(Fault::Empty);
        }
        if let Party::Bot(name) = &message.from {
            self.known(name)?;
            if self.under_stopped(name) {
                return Err(Fault::Stopped(name.clone()));
            }
        }
        if message.ask && message.to == Party::Person && self.full() {
            return Err(Fault::NotAsked);
        }
        if self.repeated(&message).is_some() {
            return Ok(());
        }
        if message.number != self.messages.len() as u64 + 1 {
            return Err(Fault::NoQuestion(message.number));
        }
        message.to = self.addressed(&message);
        let mut original = None;
        if let Some(number) = message.answers {
            let asked = self.message(number).filter(|asked| asked.ask && !self.answered(number)).ok_or(Fault::NoQuestion(number))?;
            let allowed = match (&message.from, &asked.to) {
                (Party::Person | Party::Kelvin, _) => true,
                (from, to) if from == to => true,
                (Party::Bot(from), Party::Bot(to)) => self.above(from, to),
                _ => false,
            };
            if !allowed {
                return Err(Fault::NotYours(format!("m{number}")));
            }
            message.on_behalf = match &asked.to {
                Party::Bot(name) if asked.to != message.from => Some(name.clone()),
                _ => None,
            };
            message.ask = false;
            original = asked.passed;
        } else if let Some(number) = message.passed {
            let asked = self.message(number).filter(|asked| asked.ask && !self.answered(number) && asked.to == message.from).ok_or(Fault::NoQuestion(number))?;
            message.on_behalf = match &asked.from {
                Party::Bot(name) => Some(name.clone()),
                _ => None,
            };
        }
        if message.from == message.to {
            return Err(Fault::NotYours("A message to yourself".to_owned()));
        }
        if let Party::Bot(name) = &message.to {
            let member = self.known(name)?;
            let read = member.read;
            let below_stopped = member.parent.as_deref().is_some_and(|parent| self.under_stopped(parent));
            let continues = member.phase == Phase::Stopped && match &message.from {
                Party::Person => true,
                Party::Bot(from) => self.above(from, name),
                Party::Kelvin => false,
            };
            if below_stopped || member.phase == Phase::Stopped && !continues {
                return Err(Fault::Stopped(name.clone()));
            }
            if matches!(message.from, Party::Bot(_)) && self.unread(name, read).filter(|old| old.from == message.from).count() >= MAX_UNREAD {
                return Err(Fault::Flood(name.clone()));
            }
            if continues {
                self.reopen(at, &name.clone());
            }
        }
        let copy = message.clone();
        self.push(at, message);
        let mut answers = original;
        while let Some(number) = answers {
            let Some(question) = self.message(number).filter(|_| !self.answered(number)) else { break };
            let (to, next) = (question.from.clone(), question.passed);
            if !matches!(&to, Party::Bot(name) if self.under_stopped(name)) {
                self.push(at, Message { to, answers: Some(number), ..copy.clone() });
            }
            answers = next;
        }
        Ok(())
    }
}
