use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::state::{Crew, Entry, Fault, Message, Note, Party, Phase, Seat, usable_name};
use crate::access::Job;

const MAX_PARTS: usize = 24;
const MAX_WORDS: usize = 12_000;
const REVIEWER: &str = "reviewer";

const FIRST: &str = "Plan first: read, search and start helpers that only read, write what you find as notes with sources, then send plan. For a trial build before that, set preview: true. Nothing in the design was changed.";
const WAITS: &str = "The person has not agreed to the plan yet. End your turn; Kelvin wakes you when they answer.";
const BY_PART: &str = "With full access a helper that changes the design works on a part of the plan. Give part, or add one to the plan.";
const SECOND: &str = "Have a reviewer read the plan before anybody builds: start one with the job to find what would make this fail, wait for it, then change the plan or note why it stands.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub does: String,
    pub bot: String,
    pub done: Vec<String>,
    pub needs: Vec<String>,
    pub settles: Vec<String>,
    pub after: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Risk {
    pub what: String,
    pub check: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Plan {
    pub goal: String,
    pub gets: Vec<String>,
    pub facts: Vec<String>,
    pub parts: Vec<Part>,
    pub risks: Vec<Risk>,
    pub unchecked: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub plan: Plan,
    pub first_entry: usize,
    pub latest_entry: usize,
    pub previous: Option<Plan>,
    pub agreed: bool,
    pub approval_message: Option<u64>,
    pub(super) built_under_full: bool,
    pub at: u64,
    since: u64,
}

impl Planned {
    pub fn can_deliver(&self) -> bool {
        self.agreed || self.built_under_full
    }
}

pub fn builds(access: Job) -> bool {
    !matches!(access, Job::Read | Job::Brief | Job::Parts)
}

fn asks_for_approval(text: &str) -> bool {
    let text = text.trim().trim_end_matches(['?', '.', '!']);
    let question = text.rsplit(['.', '!', '?', '\n']).next().unwrap_or_default().trim().to_ascii_lowercase();
    matches!(question.as_str(),
        "approve" | "approve this plan" | "approve the plan" | "do you approve this plan" | "do you approve the plan"
        | "shall i build it" | "should i build it" | "shall i build this plan" | "should i build this plan"
        | "shall i proceed with this plan" | "should i proceed with this plan" | "build it")
}

impl Plan {
    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|part| part.name == name)
    }

    fn first<'a>(&'a self, part: &'a Part) -> BTreeSet<&'a str> {
        let settling = self.parts.iter().filter(|other| other.name != part.name && other.settles.iter().any(|key| part.needs.contains(key)));
        part.after.iter().map(String::as_str).chain(settling.map(|other| other.name.as_str())).collect()
    }

    fn circle(&self) -> bool {
        let mut left: Vec<&Part> = self.parts.iter().collect();
        loop {
            let names: BTreeSet<&str> = left.iter().map(|part| part.name.as_str()).collect();
            let before = left.len();
            left.retain(|part| !self.first(part).is_disjoint(&names));
            if left.len() == before {
                return before > 0;
            }
        }
    }

    fn words(&self) -> usize {
        let parts = self.parts.iter().flat_map(|part| [&part.name, &part.does, &part.bot].into_iter().chain(&part.done).chain(&part.needs).chain(&part.settles).chain(&part.after));
        let risks = self.risks.iter().flat_map(|risk| [&risk.what, &risk.check]);
        std::iter::once(&self.goal).chain(&self.gets).chain(&self.facts).chain(&self.unchecked).chain(parts).chain(risks).map(|text| text.chars().count()).sum()
    }
}

impl Crew {
    pub fn plan(&self) -> Option<&Planned> {
        self.plan.as_ref()
    }

    pub fn plan_approval_question(&self) -> Option<&Message> {
        let (lead, planned) = self.lead().zip(self.plan.as_ref())?;
        let question = self.for_person()?;
        if planned.agreed || question.passed.is_some() || question.on_behalf.is_some() || !question.choices.is_empty() || !matches!(&question.from, Party::Bot(name) if name == &lead.seat.name) {
            return None;
        }
        let after_plan = lead.entries.iter().position(|(_, entry)| matches!(entry, Entry::Message(number) if *number == question.number)).is_some_and(|at| at >= planned.latest_entry);
        (after_plan && asks_for_approval(&question.text)).then_some(question)
    }

    pub fn full(&self) -> bool {
        self.lead().is_some_and(|lead| lead.seat.full)
    }

    pub fn decided(&self) -> impl Iterator<Item = &Note> {
        self.notes().iter().filter(|note| !note.instead.is_empty() && matches!(note.by, Party::Bot(_)))
    }

    pub(super) fn may_change(&self) -> Result<(), Fault> {
        let Some(planned) = &self.plan else {
            return if self.full() { Err(Fault::Plan(FIRST)) } else { Ok(()) };
        };
        if !self.full() {
            return if planned.agreed { Ok(()) } else { Err(Fault::Plan(WAITS)) };
        }
        if planned.plan.parts.len() == 1 {
            return Ok(());
        }
        let facts = &planned.plan.facts;
        let sourced = |key: &String| self.notes().iter().any(|note| note.key == *key && !note.text.trim().is_empty() && !note.source.trim().is_empty());
        if facts.is_empty() || !facts.iter().all(sourced) {
            return Err(Fault::Plan("List the facts behind the plan. Each fact needs a note with its source."));
        }
        let reads = self.lead().is_some_and(|lead| lead.seat.team.iter().any(|mate| mate.bot == REVIEWER));
        let read = self.members().any(|member| member.seat.bot == REVIEWER && member.phase == Phase::Done && member.result > planned.since);
        if reads && !read { Err(Fault::Plan(SECOND)) } else { Ok(()) }
    }

    fn reached(&self, part: &str) -> bool {
        self.members().any(|member| member.seat.part.as_deref() == Some(part) && member.phase == Phase::Done)
    }

    pub(super) fn open_parts(&self) -> Vec<&str> {
        let Some((lead, planned)) = self.lead().zip(self.plan.as_ref()) else { return Vec::new() };
        let own = |part: &Part| part.bot == lead.seat.bot && !self.members().any(|member| member.seat.part.as_ref() == Some(&part.name));
        planned.plan.parts.iter().filter(|part| !own(part) && !self.reached(&part.name)).map(|part| part.name.as_str()).collect()
    }

    pub(super) fn may_build(&self, seat: &Seat, parent: &str) -> Result<(), Fault> {
        if let Some(name) = &seat.part {
            let part = self.plan.as_ref().and_then(|planned| planned.plan.part(name)).ok_or_else(|| Fault::NoPart(name.clone()))?;
            let facts = part.needs.iter().filter(|key| !self.notes().iter().any(|note| note.key == **key));
            let parts = part.after.iter().filter(|before| !self.reached(before));
            let missing: Vec<String> = facts.chain(parts).cloned().collect();
            if !missing.is_empty() {
                return Err(Fault::Before(name.clone(), missing));
            }
        }
        if !builds(seat.access) {
            return Ok(());
        }
        self.may_change()?;
        if self.full() && seat.part.is_none() && self.lead().is_some_and(|lead| lead.seat.name == parent) {
            return Err(Fault::Plan(BY_PART));
        }
        Ok(())
    }

    pub(super) fn planned(&mut self, at: u64, plan: Plan) -> Result<(), Fault> {
        let Some(lead) = self.lead() else { return Err(Fault::Empty) };
        if plan.goal.is_empty() || plan.parts.is_empty() || plan.parts.iter().any(|part| part.does.is_empty()) {
            return Err(Fault::Empty);
        }
        if plan.words() > MAX_WORDS || plan.parts.len() > MAX_PARTS {
            return Err(Fault::TooLong(MAX_WORDS));
        }
        for (index, part) in plan.parts.iter().enumerate() {
            if !usable_name(&part.name) {
                return Err(Fault::Name(part.name.clone()));
            }
            if plan.parts[..index].iter().any(|other| other.name == part.name) {
                return Err(Fault::Taken(part.name.clone()));
            }
            if part.bot != lead.seat.bot && !lead.seat.team.iter().any(|mate| mate.bot == part.bot) {
                return Err(Fault::Rights(part.name.clone()));
            }
            if let Some(unknown) = part.after.iter().find(|name| plan.part(name).is_none()) {
                return Err(Fault::NoPart(unknown.clone()));
            }
            let settled = |key: &String| self.notes().iter().any(|note| note.key == *key) || plan.parts.iter().any(|other| other.name != part.name && other.settles.contains(key));
            let open: Vec<String> = part.needs.iter().filter(|key| !settled(key)).cloned().collect();
            if !open.is_empty() {
                return Err(Fault::Before(part.name.clone(), open));
            }
        }
        if plan.circle() {
            return Err(Fault::Circle(plan.parts.iter().map(|part| part.name.clone()).collect()));
        }
        let mut told = Vec::new();
        let (mut agreed, mut since) = (false, self.results());
        if let Some(old) = &self.plan {
            if old.plan == plan {
                return Ok(());
            }
            agreed = old.agreed && old.plan.goal == plan.goal && old.plan.gets == plan.gets;
            since = old.since;
            for member in self.members().filter(|member| !member.phase.ended()) {
                let Some(name) = &member.seat.part else { continue };
                match (old.plan.part(name), plan.part(name)) {
                    (_, None) => told.push((member.seat.name.clone(), format!("The plan has no part {name} any more. Say what you have and end."))),
                    (Some(before), Some(after)) if before != after => told.push((member.seat.name.clone(), format!("Your part of the plan changed. It is now: {} Done when: {}", after.does, after.done.join("; ")))),
                    _ => {}
                }
            }
        }
        let latest_entry = lead.entries.len();
        let first_entry = self.plan.as_ref().map_or(latest_entry, |old| old.first_entry);
        let approval_message = self.plan.as_ref().filter(|_| agreed).and_then(|old| old.approval_message);
        let previous = self.plan.take().map(|old| old.plan);
        self.plan = Some(Planned { plan, first_entry, latest_entry, previous, agreed, approval_message, built_under_full: false, at, since });
        self.tell(at, told);
        Ok(())
    }

    pub(super) fn agreed(&mut self) -> Result<(), Fault> {
        let number = self.messages().len() as u64 + 1;
        let plan = self.plan.as_mut().ok_or(Fault::Empty)?;
        plan.agreed = true;
        plan.approval_message = Some(number);
        Ok(())
    }

    pub(super) fn set_full(&mut self, at: u64, on: bool) {
        let open: Vec<(u64, Party)> = self.open_questions().filter(|message| on && message.to == Party::Person).map(|message| (message.number, message.from.clone())).collect();
        self.give_full(on);
        for (number, to) in open {
            self.push(at, from_kelvin(to, "The person gave full access. Choose what is best for the result.".to_owned(), Some(number)));
        }
    }

    pub(super) fn users_of(&self, note: &Note) -> Vec<(String, String)> {
        let parts = self.plan.as_ref().map(|planned| &planned.plan);
        let uses = |seat: &Seat| seat.give.contains(&note.key) || seat.part.as_ref().and_then(|name| parts?.part(name)).is_some_and(|part| part.needs.contains(&note.key));
        let mut told = Vec::new();
        let mut finished = Vec::new();
        for member in self.members().filter(|member| Party::Bot(member.seat.name.clone()) != note.by && uses(&member.seat)) {
            match member.phase {
                Phase::Done | Phase::Short => finished.push(member.seat.name.as_str()),
                Phase::Stopped | Phase::Failed(_) => {}
                _ => told.push((member.seat.name.clone(), format!("{} changed. It is now: {} (source: {})", note.key, note.text, note.source))),
            }
        }
        if let (Some(lead), false) = (self.lead(), finished.is_empty()) {
            told.push((lead.seat.name.clone(), format!("{} changed after {} had finished with the old value. Check whether that work still holds.", note.key, finished.join(", "))));
        }
        told
    }

    pub(super) fn tell(&mut self, at: u64, told: Vec<(String, String)>) {
        for (name, text) in told {
            if !self.under_stopped(&name) {
                self.push(at, from_kelvin(Party::Bot(name), text, None));
            }
        }
    }
}

fn from_kelvin(to: Party, text: String, answers: Option<u64>) -> Message {
    Message { number: 0, from: Party::Kelvin, to, text, ask: false, answers, about: Vec::new(), choices: Vec::new(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None }
}
