use std::collections::BTreeMap;
use std::path::{Component, PathBuf};

use serde_json::json;

use super::{Call, DocId, Engine, Parked};
use crate::core::design::{BoardSettings, ScreenSettings};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::project::project_file::ProjectFile;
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

fn is_teardrop_zone(node: &sexpr::List<'_>) -> bool {
    node.name() == "zone" && node.child("attr").and_then(|attr| attr.child("teardrop")).is_some()
}

fn headers<'a>(root: &sexpr::List<'a>, text: &'a str) -> Vec<&'a str> {
    root.children()
        .filter(|node| !matches!(node.name(), "version" | "generator" | "generator_version" | "uuid"))
        .filter(|node| node.child("uuid").is_none() && !is_teardrop_zone(node))
        .map(|node| &text[node.span.clone()])
        .collect()
}

fn design_doc(engine: &Engine, path: &std::path::Path) -> Option<DocId> {
    let name = path.to_string_lossy().replace('\\', "/");
    engine
        .design()
        .documents()
        .into_iter()
        .find(|doc| engine.design().name(*doc) == name)
}

fn project_after(engine: &Engine, settings: &[Setting]) -> Option<ProjectFile> {
    settings
        .iter()
        .find_map(|setting| match setting {
            Setting::Project(file) => Some(file.clone()),
            _ => None,
        })
        .or_else(|| engine.project.as_ref().map(|project| project.file.clone()))
}

fn header_settings(
    engine: &Engine,
    path: &std::path::Path,
    text: &str,
    project: Option<&ProjectFile>,
) -> Result<Vec<Setting>, String> {
    let name = path.to_string_lossy().replace('\\', "/");
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("kicad_pcb") => {
            let mut parsed = crate::pcb::parse_board(text).map_err(|error| {
                format!("Cannot read the merged board header of {name}: {error}")
            })?;
            BoardDesignSettings::load(project, &parsed).write_margins_to(&mut parsed);
            let settings = BoardSettings::from(&parsed);
            Ok((settings != engine.design().board_settings())
                .then_some(vec![Setting::BoardSettings(settings)])
                .unwrap_or_default())
        }
        Some("kicad_sch") => {
            let Some(DocId::Screen(index)) = design_doc(engine, path) else {
                return Err(format!("Task merge cannot find the schematic {name}"));
            };
            let parsed = crate::sch::parse_schematic(text).map_err(|error| {
                format!("Cannot read the merged schematic header of {name}: {error}")
            })?;
            let mut settings = Vec::new();
            let screen = ScreenSettings {
                page: parsed.page.clone(),
                title_block: parsed.title_block.clone(),
                root_page: parsed.root_page.clone(),
            };
            if screen != engine.design().screen_settings(index) {
                settings.push(Setting::ScreenSettings {
                    index,
                    settings: screen,
                });
            }
            let current = &engine.design().screen(DocId::Screen(index)).lib_symbols;
            let names: std::collections::BTreeSet<_> =
                current.keys().chain(parsed.lib_symbols.keys()).collect();
            for name in names {
                let symbol = parsed.lib_symbols.get(name).cloned();
                if current.get(name) != symbol.as_ref() {
                    settings.push(Setting::LibSymbol {
                        doc: DocId::Screen(index),
                        name: name.clone(),
                        symbol,
                    });
                }
            }
            Ok(settings)
        }
        _ => Ok(Vec::new()),
    }
}

fn ordered_teardrops(text: &str) -> Result<String, String> {
    let root = sexpr::parse(text).map_err(|e| e.to_string())?;
    let slots: Vec<_> = root.children().filter(|node| is_teardrop_zone(node)).map(|node| node.span.clone()).collect();
    if slots.len() < 2 {
        return Ok(text.to_owned());
    }
    let mut zones: Vec<_> = slots.iter().map(|span| &text[span.clone()]).collect();
    zones.sort_unstable();
    let mut ordered = String::with_capacity(text.len());
    let mut from = 0;
    for (span, zone) in slots.into_iter().zip(zones) {
        ordered.push_str(&text[from..span.start]);
        ordered.push_str(zone);
        from = span.end;
    }
    ordered.push_str(&text[from..]);
    Ok(ordered)
}

fn first_difference(expected: &str, actual: &str) -> Option<String> {
    let expected = sexpr::prettify(expected, FormatMode::Normal);
    let actual = sexpr::prettify(actual, FormatMode::Normal);
    let expected = ordered_teardrops(&expected).ok()?;
    let actual = ordered_teardrops(&actual).ok()?;
    let expected_root = sexpr::parse(&expected).ok()?;
    let actual_root = sexpr::parse(&actual).ok()?;
    let parts = |root: &sexpr::List<'_>, text: &str| {
        root.children()
            .map(|node| (node.name().to_owned(), text[node.span.clone()].to_owned()))
            .collect::<Vec<_>>()
    };
    let expected = parts(&expected_root, &expected);
    let actual = parts(&actual_root, &actual);
    for index in 0..expected.len().max(actual.len()) {
        match (expected.get(index), actual.get(index)) {
            (Some(a), Some(b)) if a == b => {}
            (Some((name, _)), _) | (None, Some((name, _))) => return Some(name.clone()),
            _ => {}
        }
    }
    None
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
    let mut zone_choices = Vec::new();
    let mut refill = Vec::new();
    for (path, text) in base {
        if text == &proposed[path] {
            continue;
        }
        let mut joined = merge_texts(path, text, &ours[path], &proposed[path], choices.and_then(|map| map.get(path)).unwrap_or(&Take::default()))?;
        if path.extension().is_some_and(|ext| ext == "kicad_pcb") && ours[path] != *text && ours[path] != proposed[path]
            && [text, &ours[path], &proposed[path]].iter().any(|board| board.contains("(filled_polygon") || board.contains("(fill_segments"))
        {
            restore_fills(&ours[path], &proposed[path], &mut joined.text, joined.clashes.is_empty(), &mut refill).map_err(|why| format!("{}: {why} Ask the bot to redo the zone edit on the current board.", path.display()))?;
            zone_choices.extend(joined.open_clashes().filter(|clash| clash.kind == "zone").map(|clash| (path.clone(), clash.clone())));
        }
        conflicts.extend(joined.clashes.into_iter().filter(|c| c.taken.is_none()).map(|c| (path.clone(), c)));
        if joined.text != ours[path] {
            merged.insert(path.clone(), joined.text);
        }
    }
    if !zone_choices.is_empty() {
        return Ok(Prepared::Conflicts(zone_choices));
    }
    if !conflicts.is_empty() {
        return Ok(Prepared::Conflicts(conflicts));
    }
    let mut settings = settings::settings_of(engine, writes)?;
    if merged.is_empty() && settings.is_empty() {
        return Ok(Prepared::Unchanged);
    }
    let project = project_after(engine, &settings);
    let mut calls = Vec::new();
    for (path, text) in &merged {
        let name = path.to_string_lossy().replace('\\', "/");
        let before = sexpr::parse(&ours[path]).map_err(|e| e.to_string())?;
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        if headers(&before, &ours[path]) != headers(&root, text) {
            settings.extend(header_settings(engine, path, text, project.as_ref())?);
        }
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
    let configured = !settings.is_empty();
    let mut draft = engine.begin_draft().map_err(|e| e.to_string())?;
    let result = engine.draft_settings(&mut draft, settings).and_then(|_| {
        engine.extend_draft(&mut draft, &calls).map_err(|e| e.to_string())?;
        let actual = snapshot(engine)?;
        for (path, before) in &ours {
            let expected = merged.get(path).unwrap_or(before);
            let Some(after) = actual.get(path) else { return Err(format!("Lost {}", path.display())) };
            if !same_edits(before, expected, after, base.get(path) != Some(before))? {
                let at = first_difference(expected, after).map(|name| format!(" at {name}")).unwrap_or_default();
                return Err(format!("Unsupported task changes in {}. The edited design differs from the merge{}.", path.display(), at));
            }
        }
        if actual.len() != ours.len() {
            return Err("Task merge cannot create sheets".into());
        }
        let changed = configured || actual != ours;
        if !refill.is_empty() {
            let applied = engine.extend_draft(&mut draft, &[Call { command: "zone.fill_selected".into(), args: json!({ "zones": refill }) }]).map_err(|e| e.to_string())?;
            if applied.output.iter().filter_map(|row| row["filled"].as_array()).flatten().count() != refill.len() {
                return Err("Could not refill every changed copper zone.".into());
            }
        }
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
    if expected == actual {
        return Ok(true);
    }
    let expected = ordered_teardrops(&expected)?;
    let actual = ordered_teardrops(&actual)?;
    if expected == actual || !concurrent {
        return Ok(expected == actual);
    }
    let before = ordered_teardrops(before)?;
    let base = sexpr::parse(&before).map_err(|e| e.to_string())?;
    let existing = items(&base, &before)?;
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

fn restore_fills(ours: &str, proposed: &str, merged: &mut String, disjoint: bool, refill: &mut Vec<String>) -> Result<(), String> {
    let zones = |text: &str| {
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        let mut zones = BTreeMap::new();
        for zone in root.children().filter(|item| item.name() == "zone") {
            let id = zone.child("uuid").and_then(|u| u.atom(0)).ok_or("A copper zone has no UUID.")?;
            if zones.insert(id.raw.to_owned(), zone.span.clone()).is_some() {
                return Err(format!("Duplicate copper zone {}", id.raw));
            }
        }
        Ok::<_, String>(zones)
    };
    let mut live = zones(ours)?;
    let theirs = zones(proposed)?;
    let mut joined: Vec<_> = zones(merged)?.into_iter().collect();
    joined.sort_unstable_by_key(|(_, span)| span.start);
    let blocked = |id: &str| format!("The bot changed copper zone {id} while you edited this filled board.");
    for (id, target) in joined.into_iter().rev() {
        let source = live.remove(&id);
        let zone = match source.as_ref() {
            Some(span) => &ours[span.clone()],
            None => &proposed[theirs.get(&id).ok_or_else(|| blocked(&id))?.clone()],
        };
        let root = sexpr::parse(zone).map_err(|e| e.to_string())?;
        let mut stripped = String::new();
        let mut start = 0;
        for fill in root.children().filter(|item| matches!(item.name(), "filled_polygon" | "fill_segments")) {
            stripped.push_str(zone[start..fill.span.start].trim_end());
            start = fill.span.end;
        }
        stripped.push_str(&zone[start..]);
        if source.is_some() && stripped == merged[target.clone()] {
            merged.replace_range(target, zone);
        } else if !disjoint {
            return Err(blocked(&id));
        } else if start != 0 || theirs.get(&id).is_some_and(|span| {
            let other = &proposed[span.clone()];
            other.contains("(filled_polygon") || other.contains("(fill_segments")
        }) {
            refill.push(id);
        }
    }
    if !disjoint && let Some(id) = live.keys().next() {
        return Err(blocked(id));
    }
    Ok(())
}
