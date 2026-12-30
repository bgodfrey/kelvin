// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/settings/json_settings.cpp (mergeDisk,
// MergeFromDisk) and pcbnew/pcb_edit_frame.cpp (EmbedSyncSideFiles, ProjectSettingsMerged).

use std::path::PathBuf;

use serde_json::{Value, json};

use super::coedit::{Change, Notice};
use super::commit::Picker;
use super::Engine;
use crate::backplane::merge::{Conflict, merge_json, merge_rules, same};
use crate::project::project_file::ProjectFile;

#[derive(Debug, Default)]
pub(super) struct Read {
    project: Option<Value>,
    before_the_write: Option<Option<Value>>,
    rules: String,
}

impl Read {
    pub(super) fn wrote_project(&mut self, text: &str) {
        self.project = serde_json::from_str(text).ok();
        self.before_the_write = None;
    }

    pub(super) fn will_write_project(&mut self, text: &str) {
        let before = self.project.take();
        self.wrote_project(text);
        self.before_the_write = Some(before);
    }

    pub(super) fn project_not_written(&mut self) {
        if let Some(before) = self.before_the_write.take() {
            self.project = before;
        }
    }

    pub(super) fn wrote_rules(&mut self, text: Option<&str>) {
        self.rules = text.unwrap_or_default().to_owned();
    }
}

fn text_of(rules: String) -> Option<String> {
    (!rules.is_empty()).then_some(rules)
}

fn paths(conflicts: &[Conflict]) -> Vec<String> {
    conflicts.iter().map(|conflict| conflict.path.clone()).collect()
}

impl Engine {
    pub(super) fn note_settings_read(&mut self) {
        if !crate::backplane::compatible() {
            return;
        }
        let project = self.project.as_ref().and_then(|project| std::fs::read_to_string(&project.path).ok());
        self.settings_read.wrote_project(&project.unwrap_or_default());
        self.settings_read.wrote_rules(self.design.drc_rules.as_deref());
    }

    pub fn settings_files(&self) -> Vec<PathBuf> {
        self.project.iter().map(|project| project.path.clone()).chain(self.design.drc_rules_file()).collect()
    }

    pub fn merge_settings_from_disk(&mut self) -> bool {
        if !crate::backplane::compatible() || self.drafting() {
            return false;
        }
        let mut merged = false;
        for file in self.disk.changed(&self.settings_files()) {
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            let taken = if self.design.drc_rules_file().as_ref() == Some(&file) {
                let conflicts = self.take_rules(&text);
                self.post_conflicts("rules_conflict", "rules", "", &conflicts);
                self.record_from_file("rules", "custom rules changed on disk; reloaded", &conflicts);
                true
            } else {
                self.take_project(&text)
            };
            if taken {
                self.disk.note([file.as_path()]);
                merged = true;
            }
        }
        merged
    }

    pub fn post_conflicts(&self, kind: &'static str, doc: &'static str, actor: &str, conflicts: &[Conflict]) {
        if conflicts.is_empty() {
            return;
        }
        let [path, kept, file] = if doc == "rules" { ["rule", "kept_yours", "file_had"] } else { ["path", "kept", "file"] };
        let details = conflicts.iter().map(|conflict| json!({ path: conflict.path, kept: conflict.ours, file: conflict.theirs })).collect();
        self.coedit.log().post(Notice { kind, actor: actor.to_owned(), doc, details });
    }

    fn record_from_file(&self, doc: &'static str, description: &str, conflicts: &[Conflict]) {
        self.record_settings_change(doc, "file", description, conflicts);
    }

    pub fn record_settings_change(&self, doc: &'static str, actor: &str, description: &str, conflicts: &[Conflict]) {
        self.coedit.log().record(Change { doc, actor: actor.to_owned(), description: description.to_owned(), modified: paths(conflicts), ..Change::default() });
    }

    fn take_project(&mut self, text: &str) -> bool {
        let Ok(disk) = ProjectFile::parse(text).map(|file| file.document().clone()) else { return false };
        let Some(base) = self.settings_read.project.replace(disk.clone()) else { return false };
        self.settings_read.before_the_write = None;
        let Some(project) = self.project.as_ref().filter(|_| !same(&base, &disk)) else { return true };
        let mut conflicts = Vec::new();
        let ours = project.file.document();
        let merged = merge_json(&base, ours, &disk, &mut conflicts, "");
        let unsaved = self.project_modified && !same(&merged, &disk);
        let changed = !same(&merged, ours);
        for picker in self.undo.iter_mut().chain(&mut self.redo).flat_map(|entry| &mut entry.pickers) {
            if let Picker::Project { other } = picker {
                *other = ProjectFile::of(merge_json(&base, other.document(), &disk, &mut Vec::new(), ""));
            }
        }
        if changed {
            let pickers = self.put_back(vec![Picker::Project { other: ProjectFile::of(merged) }]);
            let damaged = self.damaged_zones(&pickers);
            self.dirty_zones.extend(damaged);
            let diff = self.diff(&pickers);
            self.record(&pickers, &diff);
            self.edits.note(self.revision, None, "Project settings merged from disk", &diff);
            self.post_conflicts("settings_conflict", "project", "", &conflicts);
            self.record_from_file("project", "project settings merged from disk", &conflicts);
        }
        self.project_modified = unsaved;
        true
    }

    pub(super) fn take_rules(&mut self, disk: &str) -> Vec<Conflict> {
        let base = std::mem::replace(&mut self.settings_read.rules, disk.to_owned());
        let mut conflicts = Vec::new();
        let ours = self.design.drc_rules.clone().unwrap_or_default();
        let merged = if self.drc_rules_modified { merge_rules(&base, &ours, disk, &mut conflicts) } else { disk.to_owned() };
        for picker in self.undo.iter_mut().chain(&mut self.redo).flat_map(|entry| &mut entry.pickers) {
            if let Picker::DrcRules { other } = picker {
                *other = text_of(merge_rules(&base, other.as_deref().unwrap_or_default(), disk, &mut Vec::new()));
            }
        }
        let unsaved = merged != disk;
        let pickers = self.put_back(vec![Picker::DrcRules { other: text_of(merged) }]);
        let damaged = self.damaged_zones(&pickers);
        self.dirty_zones.extend(damaged);
        let diff = self.diff(&pickers);
        self.record(&pickers, &diff);
        self.edits.note(self.revision, None, "Design rules read from disk", &diff);
        self.drc_rules_modified = unsaved;
        conflicts
    }
}
