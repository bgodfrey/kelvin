use kelvin_ax::crew::Teammate;
use rune::{TextEdit, Tx};

use super::{Here, State, act};

fn intact(text: &str, at: usize, name: &str) -> bool {
    let Some((before, after)) = text.split_at_checked(at) else { return false };
    let Some(rest) = after.strip_prefix('@').and_then(|tail| tail.strip_prefix(name)) else { return false };
    (before.is_empty() || before.ends_with(char::is_whitespace))
        && !rest.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_'))
}

pub(super) fn display(crew: &kelvin_ax::crew::Crew, words: &str) -> String {
    let Some(lead) = crew.lead().filter(|_| words.contains('@')) else { return words.to_owned() };
    let mut shown = words.to_owned();
    for (at, _) in words.rmatch_indices('@') {
        if let Some(mate) = lead.seat.team.iter().find(|mate| intact(words, at, &mate.bot)) {
            shown.replace_range(at + 1..at + 1 + mate.bot.len(), &mate.name);
        }
    }
    shown
}

pub(in crate::shell) fn edited(s: &mut State, _: &mut Tx) {
    let desk = &mut s.bots;
    desk.thread.mentions.selected.retain(|(at, id)| desk.bots.get(id).is_some_and(|bot| intact(&desk.edit.text, *at, &bot.name)));
}

pub(super) fn resolve(s: &mut State) -> Option<(String, Vec<Teammate>)> {
    let mut text = s.bots.edit.text.clone();
    let mut team = Vec::new();
    for (at, id) in s.bots.thread.mentions.selected.iter().rev() {
        let Some(bot) = s.bots.bot(id) else { continue };
        if !intact(&text, *at, &bot.name) { continue; }
        let (within, project) = match &s.bots.here {
            Here::New { bot, project } => (s.bots.bot(bot)?.effective_job(), project),
            _ => {
                let lead = &s.bots.chat()?.crew.lead()?.seat;
                (Some(lead.access), &lead.project)
            }
        };
        let same_project = bot.project.is_none() || bot.project == *project;
        let Some(access) = bot.effective_job().filter(|job| same_project && within.is_some_and(|lead| lead.narrow(*job) == *job)) else {
            let here = Here::New { bot: id.clone(), project: bot.project.clone().or_else(|| project.clone()) };
            let original = s.bots.edit.text.clone();
            s.bots.edit = TextEdit::default();
            act::go(s, here);
            let draft = &s.bots.edit.text;
            s.bots.edit = TextEdit::new(&if draft.is_empty() { original } else { format!("{draft}\n{original}") });
            return None;
        };
        text.replace_range(*at..*at + 1 + bot.name.len(), &format!("@{id}"));
        if !team.iter().any(|mate: &Teammate| mate.bot == *id) {
            team.push(Teammate {
                bot: id.clone(), name: bot.name.clone(), access, model: None, most: 1,
                project: bot.project.clone(), helpers: Vec::new(), team: Vec::new(), made_by: bot.made_by.clone(),
            });
        }
    }
    team.reverse();
    Some((text.trim().to_owned(), team))
}
