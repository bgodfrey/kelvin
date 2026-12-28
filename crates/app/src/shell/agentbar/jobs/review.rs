use std::collections::BTreeMap;
use std::path::PathBuf;

use kelvin_engine::core::{Author, task_merge::{self, Prepared}};
use kelvin_engine::vcs::three_way::{Clash, Side, Take};
use rune::{El, col, row, text};

use super::copy::{Changes, Folder, Source};
use super::{Bar, Bot, Stage, State};
use crate::shell::agentbar::select_chat;
use crate::shell::chrome::{Weight, button};
use crate::theme::{step, text as ty};

struct Choices {
    run: String,
    changes: Changes,
    revision: u64,
    conflicts: Vec<(PathBuf, Clash)>,
    selected: BTreeMap<PathBuf, Take>,
}

struct Pending {
    session: u64,
    run: String,
    revision: u64,
}

#[derive(Default)]
pub(super) struct Review {
    choices: Option<Choices>,
    pending: Option<Pending>,
}

impl Review {
    pub(super) fn active(&self) -> bool {
        self.pending.is_some()
    }
}

impl Bar {
    pub(in crate::shell) fn finish_task_review(&mut self, session: u64, revision: Option<u64>, accepted: Option<bool>) {
        let Some(pending) = self.jobs.review.pending.take_if(|pending| pending.session == session) else { return };
        let history = &mut self.history;
        let record = std::iter::once(&mut history.active).chain(&mut history.saved)
            .filter_map(|chat| chat.task.as_mut()).find(|record| record.run == pending.run);
        if let Some(record) = record {
            record.stage = match accepted {
                Some(true) => Stage::Accepted,
                Some(false) if revision == Some(pending.revision) => Stage::Discarded,
                _ => Stage::Review,
            };
            self.save();
        }
    }
}

fn preview(s: &mut State) {
    if let Err(error) = prepare(s) {
        s.agent_bar.problem = Some(error);
    }
}

fn prepare(s: &mut State) -> Result<(), String> {
    if s.agents.pending.is_some() || s.agent_bar.reviewing() {
        return Err("Finish the open review first.".into());
    }
    let bar = &mut s.agent_bar;
    let chat = &bar.history.active;
    let record = chat.task.as_ref().filter(|task| task.stage == Stage::Review).ok_or("Open the task with the proposed changes.")?;
    let folder = Folder::new(&bar.home.as_ref().ok_or("Reopen Agent mode.")?.work, &record.run)?;
    let engine = s.engine.as_mut().ok_or("Reopen the original design to review this change.")?;
    let revision = engine.revision();
    let run = record.run.clone();
    let old = bar.jobs.review.choices.take().filter(|choices| choices.run == run && choices.revision == revision);
    let (changes, selected, reviewed) = match old {
        Some(choices) => (choices.changes, choices.selected, Some(choices.revision)),
        None => (folder.changes(record.job)?, BTreeMap::new(), None),
    };
    bar.problem = None;
    match task_merge::prepare(engine, &changes.original, &changes.proposed, &selected, reviewed)? {
        Prepared::Conflicts(conflicts) => {
            bar.jobs.review.choices = Some(Choices { run, changes, revision, conflicts, selected });
        }
        Prepared::Unchanged => {
            discard(s);
            s.agent_bar.problem = Some("The open design already has the changes you chose.".into());
        }
        Prepared::Ready(parked) => {
            let session = (u64::from_str_radix(&run[..16], 16).map_err(|e| e.to_string())? >> 2) | (1 << 62);
            let name = record.bot.title(bar).to_owned();
            let lines = changes.proposed.iter().filter(|(path, text)| changes.original.get(*path) != Some(*text))
                .map(|(path, _)| format!("Update {}", path.display())).collect();
            bar.jobs.review.pending = Some(Pending { session, run, revision });
            let label = format!("Changes from {name}");
            s.propose_parked(parked, None, label, Author::Agent { name }, session, None, None, lines, serde_json::json!({}));
            if s.agents.pending.is_none() {
                s.agent_bar.jobs.review.pending = None;
                return Err("The design changed. Open the task to review it again.".into());
            }
        }
    }
    Ok(())
}

fn discard(s: &mut State) {
    let bar = &mut s.agent_bar;
    bar.jobs.review.choices = None;
    if let Some(record) = &mut bar.history.active.task {
        record.stage = Stage::Discarded;
    }
    bar.problem = None;
    bar.save();
}

fn choose(s: &mut State, side: Side) {
    let Some(choices) = &mut s.agent_bar.jobs.review.choices else { return };
    if let Some((path, clash)) = choices.conflicts.pop() {
        choices.selected.entry(path).or_default().each.insert(clash.id, side);
    }
    if choices.conflicts.is_empty() {
        preview(s);
    }
}

fn second_opinion(s: &mut State) {
    let chat = &s.agent_bar.history.active;
    let Some(record) = chat.task.as_ref().filter(|task| task.stage == Stage::Review).cloned() else { return };
    let request = record.request.clone();
    let source = chat.id;
    select_chat(s, None);
    if source == s.agent_bar.history.active.id {
        return;
    }
    s.agent_bar.history.active.bot = Bot::Reviewer;
    s.agent_bar.bot_defaults(Bot::Reviewer);
    let prompt = format!("Check the proposed design against the request below. Identify concrete defects with the affected item and the missing evidence. State which checks you ran.\n\nReference data\n{}", serde_json::json!({"request":request}));
    let shown = format!("Review this proposed change\n\n{request}");
    if let Err(problem) = super::start(s, Source::Proposal(record), &prompt, &shown) {
        select_chat(s, Some(source));
        s.agent_bar.problem = Some(problem);
    }
}

fn conflicts(s: &State, choices: &Choices) -> Option<El> {
    let (path, clash) = choices.conflicts.last()?;
    let c = &s.theme.c;
    let [ours, theirs] = clash.excerpts();
    let version = |key: &str, label: &str, value: &str, side| {
        let label = label.to_owned();
        col().gap(step::S1).min_w(0.0)
            .child(text(value).font(ty::MONO).color(c.ink).wrap_anywhere())
            .child(row().child(button(&s.theme.kit, key, &label, Weight::Secondary).on_press(move |s: &mut State| choose(s, side))))
    };
    let heading = format!("{} changed in both copies", clash.name);
    let progress = format!("{}  ·  {} remaining", path.display(), choices.conflicts.len());
    Some(col().key("bot-conflict").min_w(0.0).gap(step::S3)
        .child(text(heading).font(ty::CONTACT).color(c.ink).wrap_anywhere())
        .child(text(progress).font(ty::LABEL).color(c.ink).wrap_anywhere())
        .child(version("bot-keep-mine", "Keep my edit", &ours, Side::Ours))
        .child(version("bot-keep-task", "Use the bot’s edit", &theirs, Side::Theirs)))
}

pub(in crate::shell::agentbar) fn result(s: &State) -> Option<El> {
    let bar = &s.agent_bar;
    let record = bar.history.active.task.as_ref()?;
    let c = &s.theme.c;
    let status = |words| text(words).font(ty::LABEL).color(c.ink);
    match record.stage {
        Stage::Review if bar.reviewing() => Some(status("Applying the changes…")),
        Stage::Review => {
            if let Some(choices) = bar.jobs.review.choices.as_ref().filter(|choices| choices.run == record.run) {
                return conflicts(s, choices);
            }
            let actions = row().key("bot-ready").flex_wrap().items_center().gap(step::S2)
                .child(button(&s.theme.kit, "bot-review", "Review changes", Weight::Primary).on_press(preview))
                .child(button(&s.theme.kit, "bot-second", "Second opinion", Weight::Secondary).on_press(second_opinion))
                .child(button(&s.theme.kit, "bot-discard", "Discard", Weight::Secondary).on_press(discard));
            Some(col().min_w(0.0).gap(step::S2).child(status("On a private copy")).child(actions))
        }
        Stage::Accepted => Some(status("Applied in one undo step")),
        Stage::Discarded => Some(status("Your design stayed as it was.")),
        _ => None,
    }
}
