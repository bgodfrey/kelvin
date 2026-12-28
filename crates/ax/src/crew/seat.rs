use std::collections::BTreeMap;
use std::path::PathBuf;

use super::state::{MAX_DEPTH, Seat, Teammate};
use crate::access::Job;
use crate::bots::{Bot, Model};

const TOKENS: u64 = 10_000_000;
const SECONDS: u64 = 6 * 3600;

fn team(bot: &Bot, model: &Model, bots: &BTreeMap<String, Bot>, levels: usize) -> Vec<Teammate> {
    if levels == 0 {
        return Vec::new();
    }
    bot.team.iter()
        .filter_map(|mate| bots.get(&mate.bot).map(|known| (mate, known)))
        .map(|(mate, known)| {
            let model = mate.model.as_ref().unwrap_or(model);
            Teammate {
                bot: known.id.clone(),
                name: known.name.clone(),
                made_by: known.made_by.clone(),
                access: known.effective_job().unwrap_or(Job::Read),
                model: Some(model.clone()),
                most: mate.most,
                project: known.project.clone(),
                helpers: known.helpers.clone(),
                team: team(known, model, bots, levels - 1),
            }
        })
        .collect()
}

impl Seat {
    pub fn include(&mut self, mate: Teammate) -> Result<(), super::Fault> {
        if self.access.narrow(mate.access) != mate.access || mate.project.as_ref().is_some_and(|path| Some(path) != self.project.as_ref() && !self.projects.contains(path)) {
            return Err(super::Fault::Rights(mate.name));
        }
        if self.bot != mate.bot && !self.team.iter().any(|known| known.bot == mate.bot) {
            self.team.push(mate);
        }
        Ok(())
    }

    pub fn lead(bot: &Bot, bots: &BTreeMap<String, Bot>, access: Job, model: Model, project: Option<PathBuf>, projects: Vec<PathBuf>) -> Seat {
        Seat {
            name: "lead".into(), bot: bot.id.clone(), run: String::new(), job: String::new(), done: Vec::new(), checks: Vec::new(),
            access, project, tokens: TOKENS, seconds: SECONDS,
            helpers: bot.helpers.clone(), team: team(bot, &model, bots, MAX_DEPTH), give: Vec::new(), part: None, full: bot.full, model,
            makes: bot.makes, projects,
        }
    }
}
