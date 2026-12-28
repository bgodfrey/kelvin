use std::fs;
use std::path::Path;

use kelvin_ax::access::Job;
use kelvin_ax::project_run::Brief;
use kelvin_engine::atomic_file;

use super::{Bar, Conversation, Folder, History, Home, Product, Stage, Version};

impl Product {
    pub(super) fn checkpoint(&self, root: &Path) -> Result<(), String> {
        let path = root.join("design/.kelvin/build/result.json");
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        atomic_file::replace_entry(&path, &bytes).map_err(|e| format!("Could not save the board review. {e}"))
    }
}

fn resume(home: &Home, chat: &mut Conversation) -> Result<bool, String> {
    let Some(task) = &chat.task else { return Ok(false) };
    if task.job != Job::Brief || task.request != super::BUILD || task.stage != Stage::Interrupted { return Ok(false); }
    let Some(project) = &mut chat.project_run else { return Ok(false) };
    let folder = Folder::new(&home.work, &task.run)?;
    for attempt in [2, 1] {
        let root = folder.attempt(attempt, false)?;
        let path = root.join("design/.kelvin/build/result.json");
        let result = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        let board: Product = serde_json::from_slice(&result).map_err(|e| format!("Cannot recover the saved review. {e}"))?;
        let bytes = fs::read(path.with_file_name("brief.json")).map_err(|e| e.to_string())?;
        let brief: Brief = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if board.run != task.run || board.attempt != attempt || project.brief != brief {
            return Ok(false);
        }
        if project.product.as_ref() == Some(&board) { return Ok(false); }
        project.product = Some(board);
        return Ok(true);
    }
    Ok(false)
}

pub(in crate::shell::agentbar) fn recover(bar: &mut Bar) {
    let Some(home) = &bar.home else { return };
    let history = &mut bar.history;
    let mut changed = false;
    for chat in std::iter::once(&mut history.active).chain(&mut history.saved) {
        match resume(home, chat) {
            Ok(recovered) => changed |= recovered,
            Err(error) => bar.problem = Some(error),
        }
    }
    if changed { bar.save(); }
}

fn current(chat: &Conversation) -> Option<&str> {
    chat.project_run.as_ref()?.product.as_ref().map(|product| product.run.as_str())
}

pub(super) fn transfer(bar: &Bar, file: &Path, previous: Option<usize>) -> Result<(), String> {
    let home = bar.home.as_ref().ok_or("Missing local project folder.")?;
    let path = super::super::super::store::file_for(&home.store, file);
    if bar.journal.unsaved.contains_key(&path) { return Err("Save the open board’s conversation before switching.".into()); }
    let mut incoming = bar.history.active.clone();
    incoming.draft.clone_from(&bar.edit.text);
    if let Some(index) = previous {
        let project = incoming.project_run.as_mut().ok_or("No previous brief.")?;
        let Version { brief, product } = project.earlier.get(index).ok_or("This earlier board is unavailable.")?.clone();
        project.brief = brief;
        project.product = Some(product);
        project.earlier.clear();
        incoming.task = None;
    }
    let (mut history, problem) = History::load(&path, file);
    if let Some(error) = problem { return Err(error); }
    if let Some(index) = history.saved.iter().position(|c| current(c) == current(&incoming) && c.turns == incoming.turns) {
        std::mem::swap(&mut history.active, &mut history.saved[index]);
    }
    let active = &history.active;
    let same = current(active) == current(&incoming);
    let first = active == &Conversation::default() && history.saved.is_empty();
    let extends = same && incoming.turns.starts_with(&active.turns) && (active.draft.is_empty() || active.draft == incoming.draft);
    let newer = same && active.turns.starts_with(&incoming.turns) && (incoming.draft.is_empty() || active.draft == incoming.draft);
    if first || extends && !newer {
        if !first { incoming.id = active.id; }
        history.active = incoming;
    } else if !newer {
        incoming.id = history.next_id();
        let held = std::mem::replace(&mut history.active, incoming);
        history.saved.push(held);
    }
    history.save(&path).map_err(|e| format!("Could not carry this conversation into the editor. {e}"))
}
