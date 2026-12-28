use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kelvin_ax::crew::{self, Phase};
use rune::{El, FileDialogOptions, FileDialogResult, Tx, col, row, text};

use super::super::chrome::{Weight, button};
use super::{Chat, State};
use crate::theme::{space, text as ty};

#[derive(Default)]
pub(super) struct Delivery {
    saving: BTreeMap<String, crew::SaveIntent>,
    failed: BTreeMap<String, u64>,
    pub revoking: BTreeSet<String>,
}

fn ready(chat: &Chat) -> Option<u64> {
    let lead = chat.crew.lead()?;
    (chat.project.is_none() && lead.seat.project.is_none() && lead.phase == Phase::Done
        && chat.crew.plan().is_some_and(|plan| plan.can_deliver())
        && crew::at_rest(&chat.crew)).then_some(lead.result)
}

fn folder(s: &State) -> Option<PathBuf> {
    s.manager.recent.iter().find(|recent| recent.exists)
        .and_then(|recent| recent.file.parent()?.parent()).map(Path::to_path_buf)
        .or_else(|| kelvin_engine::project::platform::documents_dir().map(|dir| dir.join("Kelvin")))
}

fn save(s: &mut State, id: &str, result: u64, folder: PathBuf, intent: crew::SaveIntent) {
    let Some(feed) = &s.bots.feed else { return };
    if let std::collections::btree_map::Entry::Vacant(slot) = s.bots.delivery.saving.entry(id.into()) {
        slot.insert(intent.clone());
        feed.save(id, result, folder, intent);
    }
}

impl Delivery {
    pub(super) fn automatic(&self, chat: &Chat) -> bool {
        !self.revoking.contains(&chat.id) && chat.crew.full_at_finish()
    }
}

pub(super) fn revoke(s: &mut State) {
    let Some(id) = s.bots.chat().map(|chat| chat.id.clone()) else { return };
    if let Some(intent) = s.bots.delivery.saving.get(&id) {
        intent.cancel_before_publish();
    }
    s.bots.delivery.revoking.insert(id);
}

pub(super) fn poll(s: &mut State) -> bool {
    if s.bots.feed.is_none() || s.bots.elsewhere { return false; }
    let next = s.bots.chats.iter().find_map(|chat| {
        if !s.bots.delivery.automatic(chat) || s.bots.delivery.saving.contains_key(&chat.id) { return None; }
        let result = ready(chat)?;
        (s.bots.delivery.failed.get(&chat.id) != Some(&result)).then(|| (chat.id.clone(), result))
    });
    let Some((id, result)) = next else { return false };
    let Some(folder) = folder(s) else { return false };
    save(s, &id, result, folder, crew::SaveIntent::automatic());
    true
}

pub(super) fn saved(s: &mut State, id: String, saved: Result<(PathBuf, u64), String>) {
    s.bots.delivery.saving.remove(&id);
    let Some(chat) = s.bots.chats.iter_mut().find(|chat| chat.id == id) else { return };
    match saved {
        Ok((path, result)) => {
            s.bots.delivery.failed.remove(&id);
            chat.project = Some(path);
            s.bots.store.delivered.insert(id, super::accept::result_id(result));
        }
        Err(problem) => {
            if let Some(result) = ready(chat) { s.bots.delivery.failed.insert(id, result); }
            s.bots.problem = Some(problem);
        }
    }
}

pub(super) fn action(s: &State, chat: &Chat) -> Option<El> {
    s.bots.feed.as_ref()?;
    let result = ready(chat)?;
    let c = &s.theme.c;
    if s.bots.delivery.saving.contains_key(&chat.id) {
        return Some(text("Saving the project…").font(ty::LABEL).color(c.ink_muted).role("status"));
    }
    let id = chat.id.clone();
    let default = folder(s);
    let save_here = default.as_ref().map(|path| {
        let (id, path) = (id.clone(), path.clone());
        button(&s.theme.kit, "bots-save-project", "Save as a project", Weight::Primary)
            .on_press(move |s: &mut State| save(s, &id, result, path.clone(), crew::SaveIntent::MANUAL))
    });
    let choose = button(&s.theme.kit, "bots-save-elsewhere", "Choose folder", Weight::Secondary)
        .on_press_tx(move |s: &mut State, tx| {
            let id = id.clone();
            let options = FileDialogOptions { title: "Save project in".into(), directory: folder(s), ..Default::default() };
            tx.open_folder(options, move |s: &mut State, answer: FileDialogResult, _: &mut Tx| match answer {
                Ok(Some(path)) => save(s, &id, result, path, crew::SaveIntent::MANUAL),
                Ok(None) => {}
                Err(problem) => s.bots.problem = Some(problem.to_string()),
            });
        });
    Some(row().gap(space::BUTTON_GAP).items_center().flex_wrap().min_w(0.0)
        .child(col().grow(1.0).min_w(0.0).children(default.map(|path| text(format!("New folder in {}", crate::shell::home::shown(&path))).font(ty::LABEL).color(c.ink).wrap_anywhere())))
        .child(choose).children(save_here))
}
