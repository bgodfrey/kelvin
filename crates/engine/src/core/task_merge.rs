use std::collections::BTreeMap;
use std::path::{Component, PathBuf};

use serde_json::json;

use super::{Call, DocId, Engine, Parked};
use crate::sexpr::{self, FormatMode};
use crate::vcs::three_way::{Clash, Take, merge_texts};

mod settings;
pub(super) use settings::Setting;
pub use settings::{is_settings, merge_settings, settings_words};

pub type Snapshot = BTreeMap<PathBuf, String>;

pub enum Prepared {
    Ready(Parked),
    Conflicts(Vec<(PathBuf, Clash)>),
    Unchanged,
}

pub fn snapshot(engine: &Engine) -> Result<Snapshot, String> {
    documents(engine.design())
}

pub struct Capture {
    design: super::Design,
    project: Option<(PathBuf, String)>,
}

impl Capture {
    pub fn new(engine: &Engine) -> Self {
        Self {
            design: engine.design().snapshot(),
            project: engine.project.as_ref().map(|project| (project.path.clone(), project.file.write())),
        }
    }

    pub fn files(&self) -> Result<(PathBuf, Snapshot, Snapshot), String> {
        let docs = documents(&self.design)?;
        let mut extra = Snapshot::new();
        let entry = if let Some((path, contents)) = &self.project {
            let name = path.strip_prefix(&self.design.dir).map_err(|_| "The project file is outside the design folder.")?;
            if name.components().count() != 1 || !matches!(name.components().next(), Some(Component::Normal(_))) {
                return Err("Save the project beside its design before starting a task.".into());
            }
            extra.insert(name.to_owned(), contents.clone());
            name.to_owned()
        } else {
            docs.keys().find(|p| p.extension().is_some_and(|e| e == "kicad_pcb"))
                .or_else(|| docs.keys().next()).cloned().ok_or("Open a schematic or board first.")?
        };
        if let Some(rules) = &self.design.drc_rules {
            extra.insert(entry.with_extension("kicad_dru"), rules.clone());
        }
        if let Some((path, contents)) = self.design.distance_file() {
            let relative = path.strip_prefix(&self.design.dir).map_err(|_| "Distances are outside the design folder.")?;
            extra.insert(relative.to_owned(), contents);
        }
        Ok((entry, docs, extra))
    }
}

fn documents(design: &super::Design) -> Result<Snapshot, String> {
    let mut files = Snapshot::new();
    for doc in design.documents() {
        if !matches!(doc, DocId::Board | DocId::Screen(_)) {
            continue;
        }
        let name = design.name(doc);
        let path = PathBuf::from(&name);
        if path.components().any(|part| !matches!(part, Component::Normal(_))) || design.dir.join(&path) != design.file(doc) {
            return Err(format!("Design file outside the project or invalid path: {name}"));
        }
        if files.insert(path, design.render(doc)).is_some() {
            return Err(format!("Duplicate design path: {name}"));
        }
    }
    Ok(files)
}

pub fn prepare(engine: &mut Engine, base: &Snapshot, proposed: &Snapshot, choices: &BTreeMap<PathBuf, Take>, reviewed_revision: Option<u64>) -> Result<Prepared, String> {
    if engine.route.lent.is_some() || engine.route.tool.as_mut().is_some_and(|tool| tool.routing_in_progress()) {
        return Err("Finish routing before reviewing task changes".into());
    }
    let choices = (reviewed_revision == Some(engine.revision())).then_some(choices);
    let apart = |files: &Snapshot| files.clone().into_iter().partition::<Snapshot, _>(|(path, _)| is_settings(path));
    let ((base_settings, base), (new_settings, proposed)) = (apart(base), apart(proposed));
    let (base, proposed) = (&base, &proposed);
    let ours = snapshot(engine)?;
    if !base.keys().eq(proposed.keys()) || !base.keys().all(|path| ours.contains_key(path)) {
        return Err("Task merge cannot add, remove or rename design files".into());
    }
    let (writes, mut conflicts) = if base_settings == new_settings {
        Default::default()
    } else {
        let (_, _, our_settings) = Capture::new(engine).files()?;
        merge_settings(&base_settings, &our_settings, &new_settings, choices.unwrap_or(&BTreeMap::new()))?
    };
    let mut merged = Snapshot::new();
    for (path, text) in base {
        if text == &proposed[path] {
            continue;
        }
        let joined = merge_texts(path, text, &ours[path], &proposed[path], choices.and_then(|map| map.get(path)).unwrap_or(&Take::default()))?;
        conflicts.extend(joined.clashes.into_iter().filter(|c| c.taken.is_none()).map(|c| (path.clone(), c)));
        if joined.text != ours[path] {
            merged.insert(path.clone(), joined.text);
        }
    }
    if !conflicts.is_empty() {
        return Ok(Prepared::Conflicts(conflicts));
    }
    let settings = settings::settings_of(engine, writes)?;
    if merged.is_empty() && settings.is_empty() {
        return Ok(Prepared::Unchanged);
    }
    let mut calls = Vec::new();
    for (path, text) in &mut merged {
        if path.extension().is_some_and(|ext| ext == "kicad_pcb") && ours[path] != base[path] {
            restore_fills(&base[path], &ours[path], &proposed[path], text)?;
        }
        let name = path.to_string_lossy().replace('\\', "/");
        let before = sexpr::parse(&ours[path]).map_err(|e| e.to_string())?;
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        let sheets = |root: &sexpr::List| root.children().filter(|item| item.name() == "sheet").map(|item| item.span.clone()).collect::<Vec<_>>();
        if sheets(&before).into_iter().map(|span| &ours[path][span]).ne(sheets(&root).into_iter().map(|span| &text[span])) {
            return Err(format!("Task merge cannot change sheet references in {name}"));
        }
        let old = items(&before, &ours[path])?;
        let new = items(&root, text)?;
        let removed: Vec<_> = old.keys().filter(|id| !new.contains_key(*id)).collect();
        if !removed.is_empty() {
            calls.push(Call { command: "item.delete".into(), args: json!({"ids":removed}) });
        }
        let mut added = BTreeMap::new();
        for (id, (start, item)) in new {
            match old.get(id) {
                None => { added.insert(start, item); }
                Some((_, previous)) if previous != &item => calls.push(Call { command: "item.replace".into(), args: json!({"id":id,"text":item}) }),
                _ => {}
            }
        }
        if !added.is_empty() {
            let added: Vec<_> = added.into_values().collect();
            let libs = root.child("lib_symbols").map_or("", |list| &text[list.span.clone()]);
            calls.push(Call { command: "item.add".into(), args: json!({"document":name,"text":format!("{libs}\n{}",added.join("\n"))}) });
        }
    }
    let mut draft = engine.begin_draft().map_err(|e| e.to_string())?;
    let result = engine.extend_draft(&mut draft, &calls).map_err(|e| e.to_string()).and_then(|_| snapshot(engine)).and_then(|actual| {
        let configured = !settings.is_empty();
        engine.draft_settings(&mut draft, settings)?;
        for (path, before) in &ours {
            let expected = merged.get(path).unwrap_or(before);
            let Some(after) = actual.get(path) else { return Err(format!("Lost {}", path.display())) };
            if !same_edits(before, expected, after, base.get(path) != Some(before))? {
                return Err(format!("Unsupported task changes in {}. The edited design differs from the merge.", path.display()));
            }
        }
        if actual.len() != ours.len() {
            return Err("Task merge cannot create sheets".into());
        }
        let changed = configured || actual != ours;
        if changed && draft.damages_zones() {
            let refill = engine.refill_damaged(&mut draft, &crate::progress_reporter::ProgressReporter::default()).map_err(|e| e.to_string())?;
            if !refill.left_stale.is_empty() {
                return Err(format!("Could not refill {}", refill.left_stale.join(", ")));
            }
        }
        Ok(changed)
    });
    match result {
        Ok(true) => Ok(Prepared::Ready(engine.park_draft(draft))),
        other => {
            engine.abort_draft(draft);
            other.map(|_| Prepared::Unchanged)
        }
    }
}

fn same_edits(before: &str, expected: &str, actual: &str, concurrent: bool) -> Result<bool, String> {
    if expected == actual {
        return Ok(true);
    }
    let expected = sexpr::prettify(expected, FormatMode::Normal);
    let actual = sexpr::prettify(actual, FormatMode::Normal);
    if expected == actual || !concurrent {
        return Ok(expected == actual);
    }
    let base = sexpr::parse(before).map_err(|e| e.to_string())?;
    let existing = items(&base, before)?;
    let apart = |text: &str| {
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        let mut added = BTreeMap::new();
        let mut rest = String::new();
        let mut from = 0;
        for node in root.children() {
            let Some(id) = node.child("uuid").and_then(|u| u.atom(0)) else { continue };
            if existing.contains_key(id.raw) { continue; }
            rest.push_str(text[from..node.span.start].trim_end());
            from = node.span.end;
            if added.insert(id.raw.to_owned(), text[node.span.clone()].to_owned()).is_some() {
                return Err(format!("Duplicate item {}", id.raw));
            }
        }
        rest.push_str(&text[from..]);
        Ok((rest, added))
    };
    Ok(apart(&expected)? == apart(&actual)?)
}

fn items<'a>(root: &sexpr::List<'a>, text: &'a str) -> Result<BTreeMap<&'a str, (usize, &'a str)>, String> {
    let mut items = BTreeMap::new();
    for list in root.children() {
        if let Some(id) = list.child("uuid").and_then(|uuid| uuid.atom(0))
            && items.insert(id.raw, (list.span.start, &text[list.span.clone()])).is_some()
        {
            return Err(format!("Duplicate item {}", id.raw));
        }
    }
    Ok(items)
}

fn restore_fills(base: &str, ours: &str, proposed: &str, merged: &mut String) -> Result<(), String> {
    if ![base, ours, proposed].iter().any(|text| text.contains("(filled_polygon") || text.contains("(fill_segments")) {
        return Ok(());
    }
    let zones = |text: &str| {
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        Ok::<_, String>(root.children().filter(|item| item.name() == "zone").map(|item| item.span.clone()).collect::<Vec<_>>())
    };
    let live = zones(ours)?;
    let joined = zones(merged)?;
    let mut original: Vec<_> = zones(base)?.into_iter().map(|s| &base[s]).collect();
    let mut edited: Vec<_> = zones(proposed)?.into_iter().map(|s| &proposed[s]).collect();
    original.sort_unstable();
    edited.sort_unstable();
    if live.len() != joined.len() || original != edited {
        return Err("Cannot combine a zone edit with concurrent edits on a filled board".into());
    }
    for (source, target) in live.into_iter().zip(joined).rev() {
        let zone = &ours[source];
        let root = sexpr::parse(zone).map_err(|e| e.to_string())?;
        let mut stripped = String::new();
        let mut start = 0;
        for fill in root.children().filter(|item| matches!(item.name(), "filled_polygon" | "fill_segments")) {
            stripped.push_str(zone[start..fill.span.start].trim_end());
            start = fill.span.end;
        }
        stripped.push_str(&zone[start..]);
        if stripped != merged[target.clone()] {
            return Err("Cannot match the merged copper zone to the live board".into());
        }
        merged.replace_range(target, zone);
    }
    Ok(())
}
