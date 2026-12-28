use std::collections::BTreeMap;

use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot as Profile, Library, Schedule};
use kelvin_engine::kiid::Kiid;

use kelvin_ax::programs::agents::Agent;
use kelvin_ax::programs::models::Choice;
use super::tasks::Bot;
use super::{Bar, Home};

#[derive(Default)]
pub(super) struct Profiles {
    saved: BTreeMap<String, Profile>,
    problem: Option<String>,
}

impl Home {
    pub(in crate::shell) fn library(&self) -> Library {
        Library::new(self.config.with_file_name("bots"))
    }
}

impl Bot {
    pub(in crate::shell) fn id(self) -> String {
        match self {
            Self::Custom(bytes) => format!("custom-{}", Kiid(bytes)),
            _ => self.name().to_ascii_lowercase(),
        }
    }

    pub(in crate::shell) fn from_id(id: &str) -> Option<Self> {
        if let Some(number) = id.strip_prefix("custom-") {
            return Some(Self::Custom(Kiid::parse(number)?.0));
        }
        Self::STOCK.into_iter().find(|bot| bot.name().eq_ignore_ascii_case(id))
    }

    pub(super) fn title(self, bar: &Bar) -> &str {
        bar.profiles.saved.get(&self.id()).map(|item| item.name.as_str()).unwrap_or_else(|| self.name())
    }

    pub(super) fn summary(self, bar: &Bar) -> &str {
        bar.profiles.saved.get(&self.id()).filter(|_| matches!(self, Self::Custom(_))).and_then(|bot| bot.instructions.lines().next()).unwrap_or_else(|| self.job())
    }

    fn instructions(self) -> &'static str {
        kelvin_ax::bots::STOCK.iter().find(|stock| stock.0 == self.id()).map_or_else(|| self.job(), |stock| stock.4)
    }

    pub(super) fn profile(self, bar: &Bar) -> Result<Profile, String> {
        if let Some(problem) = &bar.profiles.problem {
            return Err(problem.clone());
        }
        if let Some(bot) = bar.profiles.saved.get(&self.id()) {
            return Ok(bot.clone());
        }
        if matches!(self, Self::Custom(_)) {
            return Err("This bot was removed. Its conversations are still here.".into());
        }
        Ok(Profile {
            id: self.id(),
            name: self.name().into(),
            instructions: self.instructions().into(),
            account: None,
            model: String::new(),
            effort: String::new(),
            requested: self.scope(),
            grant: Some(self.scope()),
            schedule: Schedule::Manual,
            project: None,
            team: Vec::new(),
            helpers: Vec::new(),
            face: None,
            crew_trigger: String::new(), full: false,
            makes: false,
            made_by: None,
        })
    }
}

pub(super) struct Assignment {
    pub bot: Bot,
    pub agent: Agent,
    pub choice: Choice,
    pub job: Job,
    pub instructions: String,
    pub memory: String,
}

fn scope(bot: Bot, profile: &Profile) -> Result<Job, String> {
    let grant = profile.effective_job().ok_or_else(|| format!("Choose what {} can change before sending.", profile.name))?;
    Ok(if matches!(bot, Bot::Custom(_)) { grant } else { bot.scope().narrow(grant) })
}

impl Bar {
    pub(super) fn reload_bots(&mut self) {
        let Some(home) = self.home.as_ref() else { return };
        match home.library().list() {
            Ok(bots) => {
                self.profiles.saved = bots.into_iter().map(|bot| (bot.id.clone(), bot)).collect();
                self.profiles.problem = None;
            }
            Err(error) => {
                let problem = format!("Cannot read your bot settings. {error}");
                self.profiles.problem = Some(problem.clone());
                self.problem = Some(problem);
            }
        }
    }

    pub(super) fn bots(&self) -> impl Iterator<Item = Bot> + '_ {
        Bot::STOCK.into_iter().chain(self.profiles.saved.keys().filter(|id| id.starts_with("custom-")).filter_map(|id| Bot::from_id(id)))
    }

    pub(super) fn bot_defaults(&mut self, bot: Bot) {
        if bot != self.history.active.bot || self.history.active.override_account { return; }
        let Ok(profile) = bot.profile(self) else { return };
        let Some(account) = profile.account else { return };
        self.chosen = self.agents.iter().position(|agent| agent.key() == account).unwrap_or(self.agents.len());
        self.history.active.account = Some(account);
        self.history.active.agent = self.agent().map(|agent| agent.name.clone());
        if let Some(agent) = self.agent() {
            let key = agent.session_key();
            let choice = Choice { model: profile.model, effort: profile.effort };
            if self.choice() != choice {
                self.history.active.sessions.remove(&key);
                self.history.active.choices.insert(key, choice);
            }
        }
    }

    fn mention(&self, prompt: &str) -> Result<Option<Bot>, String> {
        let Some(text) = prompt.trim_start().strip_prefix('@') else { return Ok(None) };
        let text = text.to_lowercase();
        let matching = self.bots().filter_map(|bot| {
            let name = bot.title(self).to_lowercase();
            let rest = text.strip_prefix(&name)?;
            (rest.is_empty() || rest.starts_with([' ', '\t', '\n', ',', ':'])).then_some((name.len(), bot))
        }).max_by_key(|(length, _)| *length);
        matching.map(|(_, bot)| Some(bot)).ok_or_else(|| "Choose a bot from the list after @.".into())
    }

    pub(super) fn assignment(&self, prompt: &str, scheduled: Option<Bot>) -> Result<Assignment, String> {
        let current = scheduled.unwrap_or(self.history.active.bot);
        let bot = match scheduled {
            Some(bot) => bot,
            None => self.mention(prompt)?.unwrap_or(current),
        };
        let profile = bot.profile(self)?;
        let mut job = scope(bot, &profile)?;
        let helper = bot != current;
        if helper {
            job = scope(current, &current.profile(self)?)?.narrow(job);
        }
        let key = profile.account.as_ref().filter(|_| helper || scheduled.is_some());
        if scheduled.is_some() && key.is_none() {
            return Err(format!("Choose an account for {} before scheduling.", profile.name));
        }
        let agent = match key {
            Some(key) => self.agents.iter().find(|agent| agent.key() == *key),
            None => self.agent(),
        }.cloned().ok_or_else(|| format!("Choose an available account for {}.", profile.name))?;
        let choice = if key.is_some() { Choice { model: profile.model, effort: profile.effort } } else { self.choice() };
        let memory = if bot == Bot::Assistant {
            String::new()
        } else {
            self.home.as_ref().ok_or("Reopen Agent mode.")?.library().memory(&profile.id).map_err(|e| format!("Could not read {}’s memory. {e}", profile.name))?
        };
        Ok(Assignment { bot, agent, choice, job, instructions: profile.instructions, memory })
    }
}
