use super::{Crew, Entry, Fault, MAX_TEXT, Member, Teammate};
use crate::bots::{Bot, Schedule};

pub const MAX_MADE: usize = 12;
pub const MAX_LESSON: usize = 8000;
const MAX_BECAUSE: usize = 200;
const MAX_NAME: usize = 40;
const LESSONS_EACH: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lesson {
    pub by: String,
    pub bot: String,
    pub instructions: String,
    pub because: String,
    pub at: u64,
    pub began: u64,
}

impl Crew {
    pub fn made(&self) -> &[Bot] {
        &self.made
    }

    pub fn lessons(&self) -> &[Lesson] {
        &self.lessons
    }

    pub(crate) fn made_like(&self, name: &str, job: &str) -> Option<&Bot> {
        self.made.iter().find(|bot| bot.name == name && bot.instructions == job)
    }

    fn may_make(&self, by: &str, bot: &Bot) -> Result<&Member, Fault> {
        let maker = self.going(by)?;
        if !maker.seat.makes || maker.parent.is_some() {
            return Err(Fault::NoMaking);
        }
        let name = bot.name.trim();
        if name.is_empty() || name != bot.name || name.chars().count() > MAX_NAME || maker.seat.team.iter().any(|mate| mate.name.eq_ignore_ascii_case(name)) {
            return Err(Fault::MakeName(bot.name.clone()));
        }
        if bot.instructions.trim().is_empty() {
            return Err(Fault::Empty);
        }
        if bot.instructions.chars().count() > MAX_TEXT {
            return Err(Fault::TooLong(MAX_TEXT));
        }
        let Some(access) = bot.grant else { return Err(Fault::MakeAccess(bot.name.clone())) };
        if bot.requested != access || maker.seat.access.narrow(access) != access || bot.makes || bot.full || bot.schedule != Schedule::Manual || !bot.crew_trigger.is_empty() || bot.made_by.as_deref() != Some(maker.seat.bot.as_str()) {
            return Err(Fault::MakeAccess(bot.name.clone()));
        }
        if bot.account.is_some() {
            let chosen = |model: &crate::bots::Model| Some(&model.account) == bot.account.as_ref() && model.model == bot.model && model.effort == bot.effort;
            let allowed = if maker.seat.helpers.is_empty() { chosen(&maker.seat.model) } else { maker.seat.helpers.iter().any(chosen) };
            if !allowed {
                return Err(Fault::Model(bot.name.clone()));
            }
        }
        if bot.project.as_ref().is_some_and(|project| !maker.seat.projects.contains(project)) {
            return Err(Fault::MakeProject(bot.name.clone()));
        }
        for mate in &bot.team {
            let known = maker.seat.team.iter().find(|known| known.bot == mate.bot).map(|known| known.access)
                .or_else(|| Bot::stock().find(|stock| stock.id == mate.bot).and_then(|stock| stock.effective_job()));
            if !known.is_some_and(|needed| access.narrow(needed) == needed) {
                return Err(Fault::MakeTeam(mate.bot.clone()));
            }
        }
        if bot.validate().is_err() {
            return Err(Fault::MakeName(bot.name.clone()));
        }
        Ok(maker)
    }

    pub(super) fn make(&mut self, at: u64, by: &str, bot: Bot) -> Result<(), Fault> {
        if self.made_like(&bot.name, &bot.instructions).is_some() {
            return Ok(());
        }
        let maker = self.may_make(by, &bot)?;
        if self.made.len() >= MAX_MADE {
            return Err(Fault::MakeMany);
        }
        let seat = &maker.seat;
        let model = bot.account.as_ref().map_or_else(|| seat.model.clone(), |account| crate::bots::Model { account: account.clone(), model: bot.model.clone(), effort: bot.effort.clone() });
        let team = bot.team.iter().map(|mate| {
            seat.team.iter().find(|known| known.bot == mate.bot).cloned().unwrap_or_else(|| {
                let stock = Bot::stock().find(|stock| stock.id == mate.bot);
                Teammate {
                    bot: mate.bot.clone(),
                    name: stock.as_ref().map(|stock| stock.name.clone()).unwrap_or_default(),
                    access: stock.and_then(|stock| stock.effective_job()).unwrap_or(crate::access::Job::Read),
                    model: Some(model.clone()), most: mate.most, project: None, helpers: Vec::new(), team: Vec::new(), made_by: None,
                }
            })
        }).collect();
        let teammate = Teammate {
            bot: bot.id.clone(), name: bot.name.clone(), access: bot.requested, model: Some(model), most: 1,
            project: bot.project.clone(), helpers: seat.helpers.clone(), team, made_by: bot.made_by.clone(),
        };
        let member = self.at(by)?;
        member.seat.team.push(teammate);
        member.entries.push((at, Entry::Made(bot.id.clone())));
        self.made.push(bot);
        Ok(())
    }

    pub(super) fn teach(&mut self, at: u64, by: &str, bot: String, instructions: String, because: String) -> Result<(), Fault> {
        let member = self.going(by)?;
        let own = member.seat.bot == bot;
        if !own && !member.seat.team.iter().any(|mate| mate.bot == bot && mate.made_by.as_deref() == Some(member.seat.bot.as_str())) {
            return Err(Fault::Teach(bot));
        }
        if instructions.trim().is_empty() || because.trim().is_empty() {
            return Err(Fault::Empty);
        }
        if instructions.chars().count() > MAX_LESSON || because.chars().count() > MAX_BECAUSE || instructions.contains('\0') {
            return Err(Fault::TeachLong);
        }
        let began = member.began;
        let mut before = self.lessons.iter().rev().filter(|lesson| lesson.bot == bot);
        if before.next().is_some_and(|last| last.instructions == instructions) {
            return Ok(());
        }
        if self.lessons.iter().filter(|lesson| lesson.bot == bot).count() >= LESSONS_EACH {
            return Err(Fault::TeachMany(bot));
        }
        let index = self.lessons.len();
        self.lessons.push(Lesson { by: by.to_owned(), bot, instructions, because, at, began });
        self.at(by)?.entries.push((at, Entry::Taught(index)));
        Ok(())
    }
}
