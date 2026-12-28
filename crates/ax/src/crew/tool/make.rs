use std::path::PathBuf;

use kelvin_engine::kiid::Kiid;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Draft, model};
use crate::access::Job;
use crate::bots::{Bot, Mate, Schedule};
use crate::crew::{Crew, Event, Fault, Plan, Seat, Teammate};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewBot {
    name: String,
    job: String,
    may: String,
    project: Option<PathBuf>,
    model: Option<String>,
    #[serde(default)]
    team: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Teach {
    bot: Option<String>,
    instructions: String,
    because: String,
}

pub(super) fn mate<'a>(seat: &'a Seat, named: &str) -> Option<&'a Teammate> {
    seat.team.iter().find(|mate| mate.bot == named).or_else(|| seat.team.iter().find(|mate| mate.name.eq_ignore_ascii_case(named)))
}

pub(super) fn with_ids(crew: &Crew, me: &str, plan: &Plan) -> Plan {
    let mut plan = plan.clone();
    if let Some(member) = crew.member(me) {
        let single = plan.parts.len() == 1;
        for part in &mut plan.parts {
            if single && part.bot.is_empty() {
                part.bot.clone_from(&member.seat.bot);
            } else if let Some(mate) = mate(&member.seat, &part.bot) {
                part.bot.clone_from(&mate.bot);
            }
        }
    }
    plan
}

fn member_of(seat: &Seat, named: &str) -> Option<Mate> {
    if let Some(mate) = mate(seat, named) {
        return Some(Mate { bot: mate.bot.clone(), model: None, most: mate.most });
    }
    Bot::stock().find(|stock| stock.id == named || stock.name.eq_ignore_ascii_case(named)).map(|stock| Mate { bot: stock.id, model: None, most: 1 })
}

fn new_bot(seat: &Seat, new: &NewBot) -> Result<Bot, Fault> {
    let name = new.name.clone();
    let may = Job::parse(&new.may).map_err(|_| Fault::MakeAccess(name.clone()))?;
    let chosen = new.model.as_deref().map(|words| model(words).ok_or_else(|| Fault::Model(name.clone()))).transpose()?;
    let team = new.team.iter().map(|who| member_of(seat, who).ok_or_else(|| Fault::MakeTeam(who.clone()))).collect::<Result<Vec<_>, _>>()?;
    let (account, model, effort) = chosen.map_or_else(Default::default, |chosen| (Some(chosen.account), chosen.model, chosen.effort));
    Ok(Bot {
        id: format!("custom-{}", Kiid::random()), name, instructions: new.job.clone(), requested: may, grant: Some(may), account, model, effort,
        schedule: Schedule::Manual, project: new.project.clone(), team, helpers: Vec::new(), face: None, crew_trigger: String::new(), full: false, makes: false, made_by: Some(seat.bot.clone()),
    })
}

pub(super) fn bots(draft: &mut Draft, me: &str, new: &[NewBot], reply: &mut Map<String, Value>) -> Result<(), Fault> {
    let mut made = Vec::new();
    for new in new {
        let seat = &draft.crew.member(me).ok_or_else(|| Fault::Unknown(me.to_owned()))?.seat;
        let id = match draft.crew.made_like(&new.name, &new.job) {
            Some(old) => old.id.clone(),
            None => {
                let bot = new_bot(seat, new)?;
                let id = bot.id.clone();
                draft.push(Event::Made { by: me.to_owned(), bot: Box::new(bot) })?;
                id
            }
        };
        made.push(json!({"name": new.name, "bot": id}));
    }
    if !made.is_empty() {
        reply.insert("made".to_owned(), Value::Array(made));
    }
    Ok(())
}

pub(super) fn lessons(draft: &mut Draft, me: &str, teach: &[Teach], reply: &mut Map<String, Value>) -> Result<(), Fault> {
    let mut taught = Vec::new();
    for lesson in teach {
        let seat = &draft.crew.member(me).ok_or_else(|| Fault::Unknown(me.to_owned()))?.seat;
        let bot = lesson.bot.as_ref().map_or_else(|| seat.bot.clone(), |named| mate(seat, named).map_or_else(|| named.clone(), |mate| mate.bot.clone()));
        if draft.crew.lessons().iter().rev().find(|old| old.bot == bot).is_none_or(|old| old.instructions != lesson.instructions) {
            draft.push(Event::Taught { by: me.to_owned(), bot: bot.clone(), instructions: lesson.instructions.clone(), because: lesson.because.clone() })?;
        }
        taught.push(json!(bot));
    }
    if !taught.is_empty() {
        reply.insert("taught".to_owned(), Value::Array(taught));
    }
    Ok(())
}
