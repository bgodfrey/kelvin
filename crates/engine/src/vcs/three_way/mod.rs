mod git;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::core::{Call, Engine};

pub use git::DesignMerge;
pub use tree::{Clash, Joined, Side, Take, Version};

pub fn is_design_file(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| ["kicad_pcb", "kicad_sch", "kicad_sym", "kicad_mod"].contains(&extension))
}

fn extension(path: &Path) -> &str {
    path.extension().and_then(|extension| extension.to_str()).unwrap_or_default()
}

fn version(text: &str) -> Option<&str> {
    text.split_once("(version ").and_then(|(_, rest)| rest.split_once(')')).map(|(version, _)| version.trim())
}

fn outdated(texts: [&str; 3]) -> bool {
    let numbered = |text: &str| text.contains("\n\t(net 0 \"\")") || text.contains("\n  (net 0 \"\")");
    version(texts[0]) != version(texts[1]) || version(texts[1]) != version(texts[2]) || texts.iter().any(|text| numbered(text))
}

fn current(kind: &str, text: &str) -> Result<String, String> {
    match kind {
        "kicad_pcb" => crate::pcb::parse_board(text).map(|board| crate::pcb::write_board(&board)).map_err(|error| error.to_string()),
        "kicad_sch" => crate::sch::parse_schematic(text).map(|screen| crate::sch::write_schematic(&screen)).map_err(|error| error.to_string()),
        _ => Ok(text.to_owned()),
    }
}

fn readable(kind: &str, text: &str) -> Result<(), String> {
    match kind {
        "kicad_pcb" => crate::pcb::parse_board(text).map(drop).map_err(|error| error.to_string()),
        "kicad_sch" => crate::sch::parse_schematic(text).map(drop).map_err(|error| error.to_string()),
        _ => crate::sexpr::parse(text).map(drop).map_err(|error| error.to_string()),
    }
}

pub fn merge_texts(path: &Path, base: &str, ours: &str, theirs: &str, take: &Take) -> Result<Joined, String> {
    let kept = |text: &str| Ok(Joined { text: text.to_owned(), clashes: Vec::new() });
    if ours == theirs || base == theirs {
        return kept(ours);
    }
    if base == ours {
        return kept(theirs);
    }
    let kind = extension(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut texts = [base.to_owned(), ours.to_owned(), theirs.to_owned()];
    if outdated([base, ours, theirs]) {
        for (text, which) in texts.iter_mut().zip(["the common start", "your version", "their version"]) {
            *text = current(kind, text).map_err(|error| format!("{name}: {which} does not read: {error}"))?;
        }
    }
    if version(&texts[1]) != version(&texts[2]) {
        return Err(format!("{name}: your version and their version have different file formats. Save both with the same version of KiCad or Kelvin, then join them. Nothing was written."));
    }
    if kind == "kicad_pcb" {
        for text in &mut texts {
            *text = tree::without_fills(text).map_err(|error| format!("{name} does not read: {error}"))?;
        }
    }
    let [base, ours, theirs] = &texts;
    let joined = tree::join_tree(base, ours, theirs, take).map_err(|error| format!("{name} does not read: {error}"))?;
    readable(kind, &joined.text).map_err(|error| {
        format!("{name}: the joined file would not open ({error}). Nothing was written. Take all of one side instead.")
    })?;
    Ok(joined)
}

pub fn refilled(board: &Path, text: &str) -> Result<String, String> {
    if !text.contains("(zone") {
        return Ok(text.to_owned());
    }
    let board = std::path::absolute(board).map_err(|error| error.to_string())?;
    let board = crate::sch::hierarchy::normalize(&board);
    let draft = BTreeMap::from([(board.clone(), text.as_bytes().to_vec())]);
    let mut engine = Engine::open_draft(&board, &draft)?;
    engine.apply_batch(&[Call { command: "zone.fill".to_owned(), args: json!({}) }]).map_err(|error| error.to_string())?;
    let Some((_, filled)) = &engine.design().board else { return Ok(text.to_owned()) };
    tree::with_fills(text, &crate::pcb::write_board(filled))
}

pub fn check_errors(path: &Path) -> Result<BTreeSet<String>, String> {
    let query = match extension(path) {
        "kicad_pcb" => "drc.markers",
        "kicad_sch" => "erc.markers",
        _ => return Ok(BTreeSet::new()),
    };
    let engine = Engine::open(&project_of(path)).map_err(|error| error.to_string())?;
    let found = engine.query(query, &json!({ "severities": ["error"] })).map_err(|error| error.to_string())?;
    let unconnected = |page: usize| query == "drc.markers" && page == 1;
    let pages = found["pages"].as_array().into_iter().flatten().enumerate();
    Ok(pages.flat_map(|(at, page)| page["markers"].as_array().into_iter().flatten().map(move |marker| if unconnected(at) { open_net(marker) } else { described(marker) })).collect())
}

fn open_net(marker: &Value) -> String {
    let item = marker["items"][0]["text"].as_str().unwrap_or_default();
    let net = item.split_once('[').and_then(|(_, rest)| rest.split_once(']')).map_or(item, |(net, _)| net);
    format!("Missing connection on net {net}")
}

fn project_of(path: &Path) -> PathBuf {
    if extension(path) != "kicad_sch" || path.with_extension("kicad_pro").is_file() {
        return path.to_owned();
    }
    let projects = path.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    let mut projects = projects.map(|entry| entry.path()).filter(|path| extension(path) == "kicad_pro");
    match (projects.next(), projects.next()) {
        (Some(only), None) => only,
        _ => path.to_owned(),
    }
}

fn described(marker: &Value) -> String {
    let mut items: Vec<&str> = marker["items"].as_array().into_iter().flatten().filter_map(|item| item["text"].as_str()).collect();
    items.sort_unstable();
    format!("{}: {}", marker["text"].as_str().unwrap_or_default(), items.join("; "))
}

pub fn errors_neither_had(design: &Path, merged: &Path, ours: &str, theirs: &str) -> Result<Vec<String>, String> {
    let merged = std::fs::read_to_string(merged).map_err(|error| error.to_string())?;
    let scratch = Scratch::new()?;
    let mut known = check_errors(&scratch.project_with(design, "ours", ours)?)?;
    known.append(&mut check_errors(&scratch.project_with(design, "theirs", theirs)?)?);
    let found = check_errors(&scratch.project_with(design, "merged", &merged)?)?;
    Ok(found.difference(&known).cloned().collect())
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        let dir = std::env::temp_dir().join(format!("kelvin-merge-{}", crate::kiid::Kiid::random()));
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        Ok(Scratch(dir))
    }

    fn project_with(&self, design: &Path, side: &str, text: &str) -> Result<PathBuf, String> {
        let into = self.0.join(side);
        let from = design.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
        copy_project(from, &into, 3).map_err(|error| error.to_string())?;
        let copy = into.join(design.file_name().unwrap_or_default());
        std::fs::write(&copy, text).map_err(|error| error.to_string())?;
        Ok(copy)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_project(from: &Path, into: &Path, depth: u8) -> std::io::Result<()> {
    std::fs::create_dir_all(into)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let text = name.to_string_lossy();
        if text.starts_with('.') {
            continue;
        }
        if path.is_dir() && depth > 0 {
            copy_project(&path, &into.join(&name), depth - 1)?;
        } else if path.is_file() && (text.ends_with("-lib-table") || path.extension().is_some_and(|extension| extension.to_string_lossy().starts_with("kicad_"))) {
            std::fs::copy(&path, into.join(&name))?;
        }
    }
    Ok(())
}
