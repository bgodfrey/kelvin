use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::kiid::Kiid;

use super::commit::Picker;
use super::design::DocId;
use super::{Applied, Author, Draft, Engine, Named, pcb_commit, pcb_zone_damage};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checkpoint {
    texts: BTreeMap<DocId, String>,
}

impl Checkpoint {
    pub fn texts(&self) -> &BTreeMap<DocId, String> {
        &self.texts
    }
}

#[derive(Debug, Default)]
pub(super) struct BeforeRun {
    run: Option<u64>,
    texts: BTreeMap<PathBuf, Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunUndone {
    pub applied: Applied,
    pub steps: usize,
    pub stopped_at: Option<String>,
    pub past_save: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunUndoError {
    Busy,
    ViewOnly,
    Nothing,
    NotThisRuns { who: String, label: String },
    NoCheckpoint(String),
}

#[derive(Debug)]
pub(super) struct Entry {
    pub label: String,
    pub author: Author,
    pub actor: String,
    pub seqs: Vec<u64>,
    pub steps: Vec<u64>,
    pub pickers: Vec<Picker>,
    pub named: Named,
    pub run: Option<u64>,
    pub after: Vec<String>,
    pub dirty: Dirty,
    pub clean: Clean,
    pub saved: BTreeSet<PathBuf>,
}

#[derive(Debug)]
pub(super) struct Clean {
    revision: u64,
    docs: Vec<DocId>,
}

impl Clean {
    pub(super) fn mark(revision: u64, modified: &mut BTreeSet<DocId>, pickers: &[Picker]) -> Self {
        let mut docs = Vec::new();
        for picker in pickers {
            if let Some(doc) = picker.doc() {
                if modified.insert(doc) && matches!(doc, DocId::Board | DocId::Screen(_)) {
                    docs.push(doc);
                }
            } else if matches!(picker, Picker::Schematic { .. }) {
                modified.insert(DocId::Screen(0));
            }
        }
        Self { revision, docs }
    }

    pub(super) fn then(&mut self, next: Self) {
        self.docs.extend(next.docs);
    }

    pub(super) fn restore(self, engine: &mut Engine) {
        for doc in self.docs {
            if engine.save_points.get(&doc).is_none_or(|&saved| saved < self.revision) {
                engine.modified.remove(&doc);
            }
        }
    }
}

pub struct PlacementHistory {
    depth: usize,
    revision: u64,
    redo: Vec<Entry>,
}

#[derive(Debug)]
pub(super) struct Dirty {
    pub restore: BTreeSet<Kiid>,
    pub expect: Option<BTreeSet<Kiid>>,
}

impl Dirty {
    pub(super) fn between(restore: BTreeSet<Kiid>, expect: BTreeSet<Kiid>) -> Dirty {
        Dirty { restore, expect: Some(expect) }
    }

    pub(super) fn then(&mut self, next: Dirty) {
        self.expect = if self.expect.as_ref() == Some(&next.restore) { next.expect } else { None };
    }
}

fn who(entry: &Entry) -> String {
    match &entry.author {
        Author::Human => "the user".to_owned(),
        Author::Agent { name } => name.clone(),
    }
}

impl Engine {
    pub fn aside_for_changes(&self) -> Engine {
        let mut aside = self.aside();
        aside.modified = self.modified.clone();
        aside.project_modified = self.project_modified;
        aside.drc_rules_modified = self.drc_rules_modified;
        aside
    }

    pub fn set_agent_run(&mut self, run: Option<u64>) {
        self.agent_run = run;
    }

    pub fn agent_run(&self) -> Option<u64> {
        self.agent_run
    }

    pub(super) fn keep_files_of_run(&mut self) {
        if self.agent_run.is_none() || !self.modified.iter().any(|doc| matches!(doc, DocId::Board | DocId::Screen(_))) {
            return;
        }
        if self.before_run.run != self.agent_run {
            self.before_run = BeforeRun { run: self.agent_run, texts: BTreeMap::new() };
        }
        for doc in self.modified.iter().filter(|doc| matches!(doc, DocId::Board | DocId::Screen(_))) {
            let file = self.design.file(*doc);
            if !self.before_run.texts.contains_key(file) {
                self.before_run.texts.insert(file.to_path_buf(), std::fs::read_to_string(file).ok());
            }
        }
    }

    pub fn saved_in_run(&self, file: &Path) -> bool {
        self.agent_run.is_some() && self.before_run.run == self.agent_run && self.before_run.texts.contains_key(file)
    }

    pub(super) fn record_run_save(&mut self, doc: DocId) {
        if !matches!(doc, DocId::Board | DocId::Screen(_)) {
            return;
        }
        let file = self.design.file(doc);
        for entry in &mut self.redo {
            entry.saved.remove(file);
        }
        for entry in self.undo.iter_mut().rev() {
            if entry.saved.contains(file) {
                break;
            }
            if entry.run.is_some() && entry.pickers.iter().any(|picker| picker.doc() == Some(doc)) {
                entry.saved.insert(file.to_path_buf());
            }
        }
    }

    fn undone_past_save(&self) -> Vec<PathBuf> {
        let Some(entry) = self.redo.last().filter(|entry| entry.run == self.agent_run && !entry.saved.is_empty()) else { return Vec::new() };
        self.design.documents().into_iter().filter(|doc| matches!(doc, DocId::Board | DocId::Screen(_))).filter_map(|doc| {
            let file = self.design.file(doc);
            (entry.saved.contains(file) && std::fs::read_to_string(file).is_ok_and(|saved| saved != self.design.render(doc))).then(|| file.to_path_buf())
        }).collect()
    }

    pub fn text_before_run(&self, file: &Path) -> Option<String> {
        if self.saved_in_run(file) { self.before_run.texts[file].clone() } else { std::fs::read_to_string(file).ok() }
    }

    pub(super) fn push_entry(&mut self, label: String, author: Author, pickers: Vec<Picker>, named: Named, dirty: Dirty, clean: Clean) {
        let run = match author {
            Author::Agent { .. } => self.agent_run,
            Author::Human => None,
        };
        let after = std::mem::take(&mut self.pending_marks);
        self.undo.push(Entry { label, author, actor: self.actor.clone(), seqs: Vec::new(), steps: Vec::new(), pickers, named, run, after, dirty, clean, saved: BTreeSet::new() });
        self.clear_redo_after();
        self.record_newest();
    }

    pub(super) fn checkpoint_now(&self) -> Checkpoint {
        let kept = self.design.documents().into_iter().filter(|doc| matches!(doc, DocId::Board | DocId::Screen(_)));
        let texts = kept.map(|doc| (doc, self.design.render(doc))).collect();
        Checkpoint { texts }
    }

    pub(super) fn keep_checkpoint(&mut self, name: String, checkpoint: Checkpoint) {
        self.forget_mark(&name);
        self.checkpoints.insert(name.clone(), checkpoint);
        self.pending_marks.push(name);
    }

    fn forget_mark(&mut self, name: &str) {
        self.pending_marks.retain(|mark| mark != name);
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            entry.after.retain(|mark| mark != name);
        }
    }

    pub fn hold_redo_for_placement(&mut self) -> PlacementHistory {
        PlacementHistory {
            depth: self.undo.len(),
            revision: self.revision,
            redo: std::mem::take(&mut self.redo),
        }
    }

    pub fn restore_cancelled_placement(&mut self, before: PlacementHistory) {
        if self.undo.len() != before.depth || (self.revision != before.revision && self.redo.len() != 1) {
            return;
        }
        self.redo = before.redo;
    }

    pub fn checkpoint(&mut self, name: &str) {
        let checkpoint = self.checkpoint_now();
        self.keep_checkpoint(name.to_owned(), checkpoint);
    }

    pub fn checkpoint_in<'a>(&'a self, name: &str, draft: Option<&'a Draft>) -> Option<&'a Checkpoint> {
        draft.and_then(|draft| draft.checkpoint(name)).or_else(|| self.checkpoints.get(name))
    }

    pub fn checkpoint_names(&self) -> impl Iterator<Item = &str> {
        self.checkpoints.keys().map(String::as_str)
    }

    pub fn run_title(&self, agent: &str) -> Option<String> {
        let run = self.agent_run?;
        let entries: Vec<&Entry> = self.undo.iter().filter(|entry| entry.run == Some(run)).collect();
        if entries.is_empty() {
            return None;
        }
        let mut labels: Vec<&str> = Vec::new();
        for entry in &entries {
            if !labels.contains(&entry.label.as_str()) && labels.len() < 3 {
                labels.push(&entry.label);
            }
        }
        let named = if agent == "Agent" { "Agent".to_owned() } else { format!("Agent {agent}") };
        let steps = entries.len();
        let plural = if steps == 1 { "step" } else { "steps" };
        Some(format!("{named}: {} ({steps} {plural})", labels.join(", ")))
    }

    pub fn run_changes(&self) -> Option<(usize, usize)> {
        let run = self.agent_run?;
        let mut items: BTreeSet<(String, String)> = BTreeSet::new();
        for entry in self.undo.iter().filter(|entry| entry.run == Some(run)) {
            let diff = self.diff(&entry.pickers);
            items.extend(diff.added.into_iter().chain(diff.modified).chain(diff.removed).map(|change| (change.document, change.id)));
        }
        let documents: BTreeSet<&str> = items.iter().map(|item| item.0.as_str()).collect();
        (!items.is_empty()).then_some((documents.len(), items.len()))
    }

    pub fn undo_run(&mut self, to: Option<&str>) -> Result<RunUndone, RunUndoError> {
        if self.drafting.is_some() {
            return Err(RunUndoError::Busy);
        }
        if self.view_only() {
            return Err(RunUndoError::ViewOnly);
        }
        let run = self.agent_run.ok_or(RunUndoError::Nothing)?;
        let start = match to {
            None => 0,
            Some(name) if self.pending_marks.iter().any(|mark| mark == name) => return Err(RunUndoError::Nothing),
            Some(name) => self.undo.iter().position(|entry| entry.after.iter().any(|mark| mark == name)).ok_or_else(|| RunUndoError::NoCheckpoint(name.to_owned()))?,
        };
        let mut from = self.undo.len();
        while from > start && self.undo[from - 1].run == Some(run) {
            from -= 1;
        }
        let steps = self.undo.len() - from;
        let blocker = (from > start).then(|| &self.undo[from - 1]);
        if steps == 0 {
            return Err(blocker.map_or(RunUndoError::Nothing, |entry| RunUndoError::NotThisRuns { who: who(entry), label: entry.label.clone() }));
        }
        let stopped_at = blocker.map(|entry| format!("{:?} by {}", entry.label, who(entry)));
        if steps > 1 {
            self.fold_undo_from(from, &format!("Agent run ({steps} steps)"));
        }
        let author = self.undo.last().map(|entry| entry.author.clone());
        let applied = self.step_in_order(false).ok_or(RunUndoError::Nothing)?;
        if let Some(author) = author {
            self.credit_newest_edit(author);
        }
        Ok(RunUndone { applied, steps, stopped_at, past_save: self.undone_past_save() })
    }

    pub(super) fn fold_undo_from(&mut self, from: usize, label: &str) {
        let mut folded = self.undo.drain(from..);
        let Some(first) = folded.next() else { return };
        let Entry { author, actor, mut seqs, steps, mut pickers, mut named, run, after, mut dirty, mut clean, mut saved, .. } = first;
        for entry in folded {
            seqs.extend(entry.seqs);
            pickers.extend(entry.pickers);
            named.join(entry.named);
            dirty.then(entry.dirty);
            clean.then(entry.clean);
            saved.extend(entry.saved);
        }
        self.undo.push(Entry { label: label.to_owned(), author, actor, seqs, steps, pickers, named, run, after, dirty, clean, saved });
    }

    pub fn merge_undo_since(&mut self, depth: usize, label: &str) {
        if self.drafting.is_some() || self.undo.len() <= depth + 1 || self.undo[depth..].iter().any(|entry| matches!(entry.author, Author::Human) || entry.actor != self.undo[depth].actor) {
            return;
        }
        self.fold_undo_from(depth, label);
    }

    pub fn hold_nets(&mut self, hold: bool) {
        self.design.holds_nets = hold;
    }

    pub fn settle_nets_since(&mut self, depth: usize) {
        if self.undo.len() <= depth || self.drafting.is_some() || self.view_only || (!self.mingled && !self.redo.is_empty()) {
            return;
        }
        let Some((label, author, actor)) = self.undo.last().map(|entry| (entry.label.clone(), entry.author.clone(), entry.actor.clone())) else { return };
        let pickers = pcb_commit::settle_every_net(&mut self.design);
        if pickers.is_empty() {
            return;
        }
        let diff = self.diff(&pickers);
        let clean = self.record(&pickers, &diff);
        let before = self.dirty_zones.clone();
        pcb_zone_damage::mark_dirty(&self.design, &pickers, &mut self.dirty_zones);
        let dirty = Dirty::between(before, self.dirty_zones.clone());
        self.edits.note(self.revision, Some(author.clone()), &label, &diff);
        let before = self.act_as(&actor);
        self.push_entry(label, author, pickers, Named::default(), dirty, clean);
        self.act_as(&before);
    }
}
