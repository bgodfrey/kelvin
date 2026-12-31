use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use kelvin_ax::crew::{self, Changes, Phase};
use kelvin_engine::core::{Author, task_merge::{self, Prepared}};
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::sexpr;
use kelvin_engine::vcs::LocalHistory;
use kelvin_engine::vcs::three_way::{Clash, Side as Version, Take};
use rune::{El, row, spacer, text};

use super::super::chrome::{Weight, button};
use crate::project_manager::open_in_place;
use super::composer::{asks, plate, quiet};
use super::{Chat, Side, State, act, thread};
use crate::shell::workspace::{open_project, opened_file, split};
use crate::shell::Opening;
use crate::theme::{space, step, text as ty};

struct Found {
    at: u64,
    changes: Changes,
    words: String,
    takes: BTreeMap<PathBuf, Take>,
    conflicts: Vec<(PathBuf, Clash)>,
    revision: Option<u64>,
    waits: bool,
    review: u64,
    wanted: Wanted,
}

#[derive(Clone, Copy, PartialEq)]
enum Wanted {
    Auto,
    Look,
    Put,
}

struct Intent {
    chat: String,
    wanted: Wanted,
    at: u64,
    opened: bool,
}

struct Proposal {
    chat: String,
    at: u64,
    session: u64,
    nonce: u64,
    project: PathBuf,
    save: bool,
    reply: Receiver<Result<serde_json::Value, String>>,
}

struct Done {
    at: u64,
    project: PathBuf,
    nonce: u64,
    revision: u64,
}

impl Done {
    fn current(&self, s: &State) -> bool {
        kelvin_ax::assembly::is_file(&self.project) || self.nonce == s.engine_nonce && here(s, &self.project)
            && s.engine.as_ref().is_some_and(|engine| engine.revision() == self.revision && engine.can_undo())
    }
}

#[derive(Default)]
pub struct Put {
    product: Option<(String, u64, PathBuf, Receiver<Result<crew::ProductResult, String>>)>,
    found: BTreeMap<String, Found>,
    asked: BTreeMap<String, u64>,
    intent: Option<Intent>,
    proposal: Option<Proposal>,
    done: BTreeMap<String, Done>,
}

pub(super) fn result_id(result: u64) -> u64 {
    result | (1 << 63)
}

fn finished(chat: &Chat) -> Option<(u64, &Path)> {
    let lead = chat.crew.lead()?;
    (lead.phase == Phase::Done && !lead.seat.run.is_empty() && kelvin_ax::crew::builds(lead.seat.access)).then_some(())?;
    let project = lead.seat.project.as_deref().or(chat.project.as_deref())?;
    Some((result_id(lead.result), project))
}

fn current(s: &State, id: &str, at: u64) -> bool {
    s.bots.chats.iter().find(|chat| chat.id == id).and_then(finished).is_some_and(|(result, _)| result == at)
}

pub(super) fn heard(s: &mut State, chat: String, at: u64, changes: Result<Changes, String>) {
    if !current(s, &chat, at) || s.bots.put.asked.get(&chat) != Some(&at) { return; }
    let changes = match changes {
        Ok(changes) => changes,
        Err(problem) => {
            s.bots.problem = Some(problem);
            return;
        }
    };
    match summary(&changes) {
        Some(words) => {
            s.bots.put.done.remove(&chat);
            let found = Found { at, changes, words, takes: BTreeMap::new(), conflicts: Vec::new(), revision: None, waits: false, review: 0, wanted: Wanted::Put };
            s.bots.put.found.insert(chat, found);
        }
        None => handled(s, &chat, at),
    }
}

fn handled(s: &mut State, chat: &str, at: u64) {
    s.bots.put.found.remove(chat);
    s.bots.store.delivered.insert(chat.to_owned(), at);
}

fn settled(s: &mut State, chat: &str) {
    if let Some(at) = s.bots.put.found.get(chat).map(|found| found.at) {
        handled(s, chat, at);
    }
}

fn items(source: &str) -> BTreeMap<String, (String, String)> {
    let Ok(root) = sexpr::parse(source) else { return BTreeMap::new() };
    root.children().filter_map(|item| {
        let id = item.child("uuid")?.atom(0)?.text().into_owned();
        Some((id, (item.name().to_owned(), source[item.span.clone()].to_owned())))
    }).collect()
}

fn summary(changes: &Changes) -> Option<String> {
    if let Some((_, text)) = changes.proposed.iter().find(|(path, _)| kelvin_ax::assembly::is_file(path)) {
        let model: kelvin_engine::assembly::Assembly = serde_json::from_str(text).ok()?;
        let names = model.boards.iter().map(|b| b.id.as_str()).collect::<Vec<_>>().join(", ");
        return Some(format!("Updates {} and its boards ({names}).", model.name));
    }
    let mut folders: Vec<&str> = changes.files.iter().filter_map(|file| match file.path.iter().next()?.to_str()? {
        "case" => Some("the case"),
        "firmware" => Some("the firmware"),
        _ => Some("the fabrication files"),
    }).collect();
    folders.dedup();
    let files = (!folders.is_empty()).then(|| format!("Updates {}", folders.join(" and ")));
    match (design_summary(changes), files) {
        (Some(design), Some(files)) => Some(format!("{design}. {files}")),
        (design, files) => design.or(files),
    }
}

fn put_files(s: &mut State, chat: &str, project: &Path) {
    let Some(found) = s.bots.put.found.get(chat).filter(|found| !found.changes.files.is_empty()) else { return };
    let (Some(home), Some(folder)) = (&s.bots.store.home, project.parent()) else { return };
    let problem = match crew::put_files(&crew::crews(&home.work).join(chat), &found.changes.files, folder) {
        Ok(kept) if kept.is_empty() => None,
        Ok(kept) => Some(format!("You changed or deleted {} yourself, so Kelvin kept your version.", kept.iter().map(|path| path.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>().join(", "))),
        Err(problem) => Some(problem),
    };
    if problem.is_some() { s.bots.problem = problem; }
    s.viewer3d.board_changed();
    if split::shows(s, crate::shell::View::Board3d) { s.start_3d_build(false); }
    thread::finished::found(s);
}

fn design_summary(changes: &Changes) -> Option<String> {
    let [mut parts, mut tracks, mut vias, mut texts, mut others] = [0_usize; 5];
    let mut documents = BTreeSet::new();
    let mut settings = BTreeSet::new();
    for (path, proposed) in &changes.proposed {
        if task_merge::is_settings(path) {
            settings.extend(changed_settings(path, changes.original.get(path), proposed));
            continue;
        }
        let Some(original) = changes.original.get(path).filter(|original| *original != proposed) else { continue };
        documents.insert(if path.extension().is_some_and(|extension| extension == "kicad_pcb") { "the board" } else { "the schematic" });
        let (old, new) = (items(original), items(proposed));
        for id in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
            let (before, after) = (old.get(id), new.get(id));
            if before == after { continue; }
            match after.or(before).map(|item| item.0.as_str()) {
                Some("footprint" | "symbol") => parts += 1,
                Some("segment" | "arc") => tracks += 1,
                Some("via") => vias += 1,
                Some("gr_text" | "text") => texts += 1,
                _ => others += 1,
            }
        }
    }
    let documents: Vec<&str> = documents.into_iter().collect();
    let settings: Vec<&str> = settings.into_iter().collect();
    if documents.is_empty() {
        return (!settings.is_empty()).then(|| format!("Changes {}", settings.join(" and ")));
    }
    let counted: Vec<String> = [(parts, "part"), (tracks, "track"), (vias, "via"), (texts, "text item"), (others, "other item")].into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, word)| format!("{count} {word}{}", if count == 1 { "" } else { "s" }))
        .collect();
    let what = match counted.split_last() {
        None => "the settings".to_owned(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    };
    let also = if settings.is_empty() { String::new() } else { format!(", and {}", settings.join(" and ")) };
    Some(format!("Changes {what} on {}{also}", documents.join(" and ")))
}

fn changed_settings(path: &Path, original: Option<&String>, proposed: &str) -> Vec<&'static str> {
    if original.is_some_and(|original| original == proposed) { return Vec::new(); }
    let read = |text: &str| ProjectFile::parse(text).ok();
    match (original.and_then(|original| read(original)), read(proposed)) {
        (Some(before), Some(after)) if path.extension().is_some_and(|extension| extension == "kicad_pro") => after.changed_sections(&before).iter()
            .filter(|section| *section != "schematic.used_designators").map(|section| task_merge::settings_words(path, section)).collect(),
        _ => vec![task_merge::settings_words(path, "")],
    }
}

fn here(s: &State, project: &Path) -> bool {
    s.engine.is_some() && opened_file(s).as_deref() == Some(project)
}

fn name(project: &Path) -> String {
    project.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

fn want(s: &mut State, chat: String, wanted: Wanted) {
    let Some(found) = s.bots.put.found.get_mut(&chat) else { return };
    found.waits = true;
    s.bots.put.intent = Some(Intent { chat, wanted, at: found.at, opened: false });
}

pub(super) fn poll(s: &mut State) -> bool {
    if let Some((id, at, project, reply)) = s.bots.put.product.take() {
        match reply.try_recv() {
            Err(TryRecvError::Empty) => {
                s.bots.put.product = Some((id, at, project, reply));
                return false;
            }
            Err(_) => s.bots.problem = Some("Delivery stopped. Check the assembly files.".into()),
            Ok(Err(error)) => s.bots.problem = Some(error),
            Ok(Ok(crew::ProductResult::Applied)) => {
                crate::shell::assembly::reload(s, &project);
                s.bots.put.done.insert(id.clone(), Done { at, nonce: s.engine_nonce, project, revision: 0 });
                settled(s, &id);
            }
            Ok(Ok(crew::ProductResult::Conflicts(nonce, conflicts))) => {
                if let Some(found) = s.bots.put.found.get_mut(&id) {
                    if found.revision != Some(nonce) { found.takes.clear(); }
                    found.revision = Some(nonce);
                    found.conflicts = conflicts;
                }
            }
        }
        return true;
    }
    let mut changed = follow(s);
    let put = &mut s.bots.put;
    put.asked.retain(|id, at| {
        let valid = s.bots.chats.iter().find(|chat| chat.id == *id).and_then(finished).is_some_and(|(result, _)| result == *at);
        if !valid {
            put.found.remove(id);
            put.done.remove(id);
            changed = true;
        }
        valid
    });
    if let Some(feed) = &s.bots.feed {
        for chat in &s.bots.chats {
            let Some((at, _)) = finished(chat) else { continue };
            let delivered = s.bots.store.delivered.get(&chat.id).copied().unwrap_or_default();
            if delivered == at || delivered != 0 && chat.crew.lead().is_some_and(|lead| lead.since == delivered) || put.asked.contains_key(&chat.id) { continue; }
            feed.propose(&chat.id, at);
            put.asked.insert(chat.id.clone(), at);
        }
    }
    if put.proposal.is_some() || s.away.is_some() || s.agents.pending.is_some() || s.confirm.is_open() { return changed; }
    if put.intent.is_none() && s.bots.feed.is_some() {
        let next = s.bots.chats.iter()
            .find(|chat| s.bots.delivery.automatic(chat) && !chat.held && put.found.get(&chat.id).is_some_and(|found| !found.waits))
            .map(|chat| chat.id.clone());
        if let Some(chat) = next {
            want(s, chat, Wanted::Auto);
        }
    }
    changed | act_on_intent(s)
}

pub(in crate::shell) fn showing(s: &State, session: u64) -> bool {
    s.bots.shown && s.bots.put.proposal.as_ref().is_some_and(|p| {
        p.session == session && s.bots.chat().is_some_and(|chat| chat.id == p.chat)
    })
}

fn looking(s: &State, chat: &str) -> bool {
    s.bots.put.proposal.as_ref().is_some_and(|p| p.chat == chat && s.agents.pending.as_ref().is_some_and(|pending| pending.session == p.session))
}

fn follow(s: &mut State) -> bool {
    let Some(p) = &s.bots.put.proposal else { return false };
    if looking(s, &p.chat) {
        if current(s, &p.chat, p.at) && s.engine_nonce == p.nonce { return false; }
        s.settle_proposal(false);
        s.bots.put.proposal = None;
        return true;
    }
    let reply = p.reply.try_recv();
    if matches!(reply, Err(TryRecvError::Empty)) { return false; }
    let Some(p) = s.bots.put.proposal.take() else { return false };
    let Ok(Ok(report)) = reply else { return true };
    let Some(revision) = report["revision"].as_u64() else { return true };
    if !current(s, &p.chat, p.at) { return true; }
    let done = Done { at: p.at, nonce: p.nonce, project: p.project, revision };
    let full = s.bots.chats.iter().any(|chat| chat.id == p.chat && s.bots.delivery.automatic(chat));
    if p.save && full && done.current(s) && !s.save_now() {
        s.bots.problem = Some("The changes are in the project, but Kelvin could not save them.".into());
    }
    put_files(s, &p.chat, &done.project);
    handled(s, &p.chat, p.at);
    s.bots.put.done.insert(p.chat, done);
    true
}

pub(in crate::shell) fn before_accept(s: &mut State, session: u64) -> bool {
    let Some(p) = s.bots.put.proposal.as_ref().filter(|p| p.session == session) else { return true };
    let Some(chat) = s.bots.chats.iter().find(|chat| chat.id == p.chat) else { return false };
    if !current(s, &p.chat, p.at) || s.engine_nonce != p.nonce || !here(s, &p.project)
        || !s.agents.pending.as_ref().is_some_and(|pending| s.engine.as_ref().is_some_and(|engine| pending.revision == engine.revision())) {
        return false;
    }
    let full = s.bots.delivery.automatic(chat);
    if full {
        let version = format!("Before {}: {}", s.bots.name(&chat.bot), chat.title);
        if !p.project.parent().is_some_and(|folder| LocalHistory::new(folder).checkpoint_project(&version)) {
            s.bots.problem = Some("Kelvin could not save a version before applying these changes.".into());
            return false;
        }
    }
    let save = full && !s.unsaved_work();
    if let Some(p) = &mut s.bots.put.proposal { p.save = save; }
    true
}

fn act_on_intent(s: &mut State) -> bool {
    let Some(intent) = s.bots.put.intent.take() else { return false };
    let (id, wanted, opened, at) = (intent.chat, intent.wanted, intent.opened, intent.at);
    let Some(chat) = s.bots.chats.iter().find(|chat| chat.id == id) else { return true };
    let Some((result, project)) = finished(chat) else { return true };
    if result != at || !s.bots.put.found.get(&id).is_some_and(|found| found.at == at)
        || wanted == Wanted::Auto && (!s.bots.delivery.automatic(chat) || chat.held || s.bots.feed.is_none()) { return true; }
    let project = project.to_owned();
    if kelvin_ax::assembly::is_file(&project) {
        if s.unsaved_work() || crate::shell::assembly::edited(s, &project) {
            s.bots.problem = Some("Save or undo your edits before merging the assembly.".into());
            return true;
        }
        let Some(home) = &s.bots.store.home else { return true };
        let folder = crew::crews(&home.work).join(&id);
        let found = &s.bots.put.found[&id];
        let (path, changes, takes, revision) = (project.clone(), found.changes.clone(), found.takes.clone(), found.revision);
        let (send, reply) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(crew::apply_product(&folder, &path, &changes, &takes, revision));
        });
        s.bots.put.product = Some((id, at, project, reply));
        return true;
    }
    let label = format!("Changes from {}", s.bots.name(&chat.bot));
    let author = s.bots.name(&chat.bot).to_owned();
    if !here(s, &project) {
        if opened {
            if matches!(&s.opening, Opening::Loading { path, .. } if *path == project) {
                s.bots.put.intent = Some(Intent { chat: id, wanted, at, opened });
                return false;
            }
            return true;
        }
        let open = move |s: &mut State| {
            if !current(s, &id, at) { return; }
            s.bots.put.intent = Some(Intent { chat: id, wanted, at, opened: true });
            if !open_project(s, project.clone(), false) {
                open_in_place(s, project, false);
            }
        };
        if s.unsaved_work() {
            s.before_quitting_the_tab(move |s, _| open(s));
        } else {
            open(s);
        }
        return true;
    }
    let (Some(engine), Some(found)) = (s.engine.as_mut(), s.bots.put.found.get_mut(&id)) else { return false };
    let before = engine.revision();
    if found.review != s.engine_nonce {
        found.takes.clear();
        found.revision = None;
        found.review = s.engine_nonce;
    }
    let parked = match task_merge::prepare(engine, &found.changes.original, &found.changes.proposed, &found.takes, found.revision) {
        Ok(Prepared::Ready(parked)) => parked,
        Ok(Prepared::Conflicts(conflicts)) => {
            if found.revision != Some(before) {
                found.takes.clear();
            }
            found.wanted = wanted;
            (found.conflicts, found.revision) = (conflicts, Some(before));
            return true;
        }
        Ok(Prepared::Unchanged) => {
            if wanted == Wanted::Look && !found.changes.files.is_empty() {
                s.bots.problem = Some("The board and the schematic already have these changes. Only files are left to put into the project.".into());
                return true;
            }
            if found.changes.files.is_empty() {
                s.bots.problem = Some("The project already has these changes.".into());
            } else {
                put_files(s, &id, &project);
                s.bots.put.done.insert(id.clone(), Done { at, nonce: s.engine_nonce, project, revision: u64::MAX });
            }
            settled(s, &id);
            return true;
        }
        Err(problem) => {
            s.bots.problem = Some(problem);
            return true;
        }
    };
    let lines = found.changes.proposed.iter().filter(|(path, source)| found.changes.original.get(*path) != Some(*source))
        .map(|(path, _)| format!("Update {}", path.display())).collect();
    let session = (u64::from_str_radix(&kelvin_engine::kiid::Kiid::random().to_string()[..8], 16).unwrap_or_default()) | (1 << 62);
    let (send, reply) = mpsc::channel();
    s.propose_parked(parked, None, label, Author::Agent { name: author }, session, Some(send.into()), None, lines, serde_json::json!({}));
    if s.agents.pending.as_ref().is_none_or(|pending| pending.session != session) {
        s.bots.problem = Some("Kelvin could not show these changes on the design.".into());
        return true;
    }
    s.bots.put.proposal = Some(Proposal { chat: id, at, session, project, nonce: s.engine_nonce, save: false, reply });
    if wanted == Wanted::Look {
        act::side(s, Side::Design);
    } else {
        s.settle_proposal(true);
    }
    true
}

fn put(s: &mut State, chat: String) {
    if looking(s, &chat) {
        s.settle_proposal(true);
    } else {
        want(s, chat, Wanted::Put);
    }
}

fn not_now(s: &mut State, chat: String) {
    if looking(s, &chat) {
        s.settle_proposal(false);
    }
    settled(s, &chat);
}

fn choose(s: &mut State, chat: String, path: PathBuf, clash: String, side: Version) {
    let Some(found) = s.bots.put.found.get_mut(&chat) else { return };
    if !found.conflicts.iter().any(|(file, open)| *file == path && open.id == clash) { return; }
    found.takes.entry(path.clone()).or_default().each.insert(clash.clone(), side);
    found.conflicts.retain(|(file, open)| *file != path || open.id != clash);
    if found.conflicts.is_empty() {
        let wanted = if found.wanted == Wanted::Look { Wanted::Look } else { Wanted::Put };
        want(s, chat, wanted);
    }
}

pub(super) fn card(s: &State, chat: &Chat) -> Option<El> {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let (at, project) = finished(chat)?;
    let lead = chat.crew.lead()?;
    let (bot, who) = (lead.seat.bot.as_str(), thread::who(s, lead));
    if let Some(done) = s.bots.put.done.get(&chat.id).filter(|done| done.at == at) {
        let fresh = done.current(s);
        let project = name(&done.project);
        let id = chat.id.clone();
        return Some(plate(s, "bots-put-done", "Changes are in the project")
            .child(row().gap(space::BUTTON_GAP).items_center().min_w(0.0)
                .child(asks(s, bot, who, &format!("changed {project}")).grow(1.0))
                .children(fresh.then(|| button(kit, "bots-put-undo", "Undo", Weight::Secondary).on_press(move |s: &mut State| {
                    if !s.bots.put.done.get(&id).is_some_and(|done| done.at == at && done.current(s)) { return; }
                    let project = s.bots.put.done[&id].project.clone();
                    if kelvin_ax::assembly::is_file(&project) {
                        if crate::shell::assembly::edited(s, &project) {
                            s.bots.problem = Some("Save or undo your edits before taking the bots' changes back.".into());
                            return;
                        }
                        let Some(home) = &s.bots.store.home else { return };
                        if let Err(problem) = crew::undo_product(&crew::crews(&home.work).join(&id)) {
                            s.bots.problem = Some(problem);
                            return;
                        }
                        crate::shell::assembly::reload(s, &project);
                    } else { s.history(false); }
                    s.bots.put.done.remove(&id);
                })))));
    }
    let found = s.bots.put.found.get(&chat.id).filter(|found| found.at == at)?;
    let id = chat.id.clone();
    let clashes = found.conflicts.iter().enumerate().map(|(index, (path, clash))| {
        let pick = |side: Version, key: &str, label: &str| {
            let (chat, path, clash) = (id.clone(), path.clone(), clash.id.clone());
            button(kit, format!("{key}-{index}"), label, Weight::Secondary)
                .on_press(move |s: &mut State| choose(s, chat.clone(), path.clone(), clash.clone(), side))
        };
        row().gap(space::BUTTON_GAP).items_center().min_w(0.0)
            .child(text(format!("You and the bot both changed {}", clash.name)).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
            .child(pick(Version::Ours, "bots-put-mine", "Keep mine"))
            .child(pick(Version::Theirs, "bots-put-theirs", "Use the bot's"))
    });
    let looking = looking(s, &chat.id);
    let busy = !looking && (s.bots.put.product.is_some() || s.bots.put.proposal.is_some() || s.bots.put.intent.is_some() || s.agents.pending.is_some());
    let clear = found.conflicts.is_empty();
    let actions = row().gap(space::BUTTON_GAP).items_center().flex_wrap()
        .child({
            let id = id.clone();
            quiet(s, "bots-put-not-now", "Not now", true).ml(-step::S2H).on_press(move |s: &mut State| not_now(s, id.clone()))
        })
        .child(spacer())
        .children((clear && !looking && !kelvin_ax::assembly::is_file(project) && design_summary(&found.changes).is_some()).then(|| {
            let id = id.clone();
            button(kit, "bots-put-look", "Look", Weight::Secondary).on_press(move |s: &mut State| want(s, id.clone(), Wanted::Look))
        }))
        .children(clear.then(|| {
            let id = id.clone();
            button(kit, "bots-put", "Put into the project", Weight::Primary).on_press(move |s: &mut State| put(s, id.clone()))
        }));
    Some(plate(s, "bots-put-card", "Changes wait for you")
        .child(asks(s, bot, who, &format!("wants to change {}", name(project))))
        .child(text(found.words.clone()).font(ty::MESSAGE).color(c.ink).wrap())
        .children(clashes)
        .children((!busy).then_some(actions)))
}

pub(super) fn stage(s: &mut State, chat: &str, changes: Changes, clashes: &[&str]) {
    let Some(at) = s.bots.chats.iter().find(|known| known.id == chat).and_then(finished).map(|(at, _)| at) else { return };
    let path = changes.proposed.keys().next().cloned().unwrap_or_default();
    s.bots.put.asked.insert(chat.to_owned(), at);
    heard(s, chat.to_owned(), at, Ok(changes));
    let Some(found) = s.bots.put.found.get_mut(chat) else { return };
    let version = || kelvin_engine::vcs::three_way::Version { text: None, at: None };
    found.conflicts = clashes.iter().map(|&name| (path.clone(), Clash { id: name.into(), kind: "footprint".into(), name: name.into(), fields: Vec::new(), ours: version(), theirs: version(), taken: None })).collect();
}
