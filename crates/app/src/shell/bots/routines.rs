use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use kelvin_ax::bots::{Bot, Model};
use kelvin_ax::crew::{self, Journal, Seat};

use super::{State, running, store};
use crate::shell::agentbar::Home;

pub(in crate::shell) struct Due {
    pub(in crate::shell) profile: Bot,
    pub(in crate::shell) commit: Option<String>,
}

pub(in crate::shell) fn time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub(in crate::shell) fn submit(s: &mut State, due: Vec<Due>) -> Result<(), String> {
    if due.is_empty() { return Ok(()); }
    if s.bots.store.home.is_none() {
        let home = s.agent_bar.home.clone().ok_or("Missing account settings.")?;
        store::load(&mut s.bots, home);
    }
    running::start(s);
    let feed = s.bots.feed.as_ref().ok_or("Your bots are not running.")?;
    feed.schedule(due);
    Ok(())
}

impl Due {
    pub(in crate::shell) fn label(&self) -> String {
        match self.commit.as_deref() {
            Some(id) => format!("Check the project after commit {}", &id[..8]),
            None => "Weekly check".to_owned(),
        }
    }

    pub(super) fn start(&self, home: &Home, journals: &BTreeMap<String, Journal>) -> Result<Option<String>, String> {
        let bot = &self.profile;
        let (Some(account), Some(access)) = (&bot.account, bot.effective_job()) else { return Ok(None) };
        if account.is_empty() || journals.values().any(|journal| {
            let crew = journal.crew();
            !crew::at_rest(crew) && crew.members().any(|member| member.seat.bot == bot.id)
        }) {
            return Ok(None);
        }
        let library = home.library();
        let bots = Bot::stock().chain(library.list().map_err(|e| e.to_string())?).map(|bot| (bot.id.clone(), bot)).collect::<BTreeMap<_, _>>();
        let now = time();
        let commit = self.commit.as_deref();
        if bots.get(&bot.id) != Some(bot) || !library.due(bot, now, commit).map_err(|e| e.to_string())? {
            return Ok(None);
        }
        let model = Model { account: account.clone(), model: bot.model.clone(), effort: bot.effort.clone() };
        let seat = Seat::lead(bot, &bots, access, model, bot.project.clone(), bot.project.iter().cloned().collect());
        library.mark_run(bot, now, commit).map_err(|e| e.to_string())?;
        crew::start(&home.work, seat, &self.label()).map(Some)
    }
}
