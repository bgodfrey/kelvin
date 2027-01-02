use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::Snapshot;
use crate::core::Engine;
use crate::core::design::{BoardSettings, ScreenSettings};
use crate::core::DocId;
use crate::sch::LibSymbol;
use crate::core::distances::Distance;
use crate::project::project_file::ProjectFile;
use crate::vcs::three_way::{Clash, Side, Take, Version};

const WHOLE: &str = "file";

pub(in crate::core) enum Setting {
    Project(ProjectFile),
    Rules(Option<String>),
    Distances(Vec<Distance>),
    BoardSettings(BoardSettings),
    ScreenSettings { index: usize, settings: ScreenSettings },
    LibSymbol { doc: DocId, name: String, symbol: Option<LibSymbol> },
}

pub fn is_settings(path: &Path) -> bool {
    !matches!(path.extension().and_then(|extension| extension.to_str()), Some("kicad_pcb" | "kicad_sch"))
}

pub fn settings_words(path: &Path, id: &str) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("kicad_dru") => "the custom design rules",
        Some("kicad_pro") if id.starts_with("net_settings") => "the net classes",
        Some("kicad_pro") if id.starts_with("board.design_settings") => "the board rules",
        Some("kicad_pro") if id.starts_with("erc") => "the schematic rules",
        Some("kicad_pro") => "the project settings",
        _ => "the kept distances",
    }
}

fn clash(path: &Path, id: &str, ours: Option<String>, theirs: Option<String>) -> Clash {
    let version = |text| Version { text, at: None };
    Clash { id: id.to_owned(), kind: "settings".to_owned(), name: settings_words(path, id).to_owned(), fields: Vec::new(), ours: version(ours), theirs: version(theirs), taken: None }
}

struct Join<'a> {
    file: &'a Path,
    take: &'a Take,
    clashes: Vec<Clash>,
}

impl Join<'_> {
    fn chosen(&mut self, id: &str, ours: Option<String>, theirs: Option<String>) -> Side {
        self.take.each.get(id).copied().or(self.take.all).unwrap_or_else(|| {
            self.clashes.push(clash(self.file, id, ours, theirs));
            Side::Ours
        })
    }

    fn json(&mut self, path: &str, base: Option<&Value>, ours: Option<&Value>, theirs: Option<&Value>) -> Option<Value> {
        if ours == theirs || theirs == base || path == "schematic.used_designators" {
            return ours.cloned();
        }
        if ours == base {
            return theirs.cloned();
        }
        let base = base.filter(|base| !base.is_null());
        let none = Map::new();
        if let (Some(a), Some(Value::Object(b)), Some(Value::Object(c))) = (base.map_or(Some(&none), Value::as_object), ours, theirs) {
            let mut joined = Map::new();
            for key in b.keys().chain(c.keys().filter(|key| !b.contains_key(*key))) {
                let at = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                if let Some(value) = self.json(&at, a.get(key), b.get(key), c.get(key)) {
                    joined.insert(key.clone(), value);
                }
            }
            return Some(Value::Object(joined));
        }
        if let (Some(a), Some(b), Some(c)) = (base.map_or(Some(Vec::new()), named), ours.and_then(named), theirs.and_then(named)) {
            let find = |rows: &[(String, &'_ Value)], name: &str| rows.iter().find(|row| row.0 == name).map(|row| row.1.clone());
            let names = b.iter().chain(c.iter().filter(|row| !b.iter().any(|mine| mine.0 == row.0))).map(|row| row.0.clone());
            let rows = names.filter_map(|name| {
                let (was, mine, other) = (find(&a, &name), find(&b, &name), find(&c, &name));
                self.json(&format!("{path}.{name}"), was.as_ref(), mine.as_ref(), other.as_ref())
            });
            return Some(Value::Array(rows.collect()));
        }
        let text = |value: Option<&Value>| value.map(Value::to_string);
        if self.chosen(path, text(ours), text(theirs)) == Side::Theirs { theirs.cloned() } else { ours.cloned() }
    }
}

fn named(list: &Value) -> Option<Vec<(String, &Value)>> {
    let rows: Vec<(String, &Value)> = list.as_array()?.iter().map(|row| {
        let name = row["name"].as_str().map(str::to_owned);
        name.or_else(|| Some(format!("{}={}", row["pattern"].as_str()?, row["netclass"].as_str()?))).map(|name| (name, row))
    }).collect::<Option<_>>()?;
    let names: BTreeSet<&String> = rows.iter().map(|row| &row.0).collect();
    (names.len() == rows.len()).then_some(rows)
}

type Merged = (Vec<(PathBuf, Option<String>)>, Vec<(PathBuf, Clash)>);

pub fn merge_settings(base: &Snapshot, ours: &Snapshot, theirs: &Snapshot, takes: &BTreeMap<PathBuf, Take>) -> Result<Merged, String> {
    let (mut writes, mut clashes) = (Vec::new(), Vec::new());
    let files: BTreeSet<&PathBuf> = base.keys().chain(ours.keys()).chain(theirs.keys()).collect();
    for file in files {
        let (was, mine, other) = (base.get(file), ours.get(file), theirs.get(file));
        if other == was || other == mine {
            continue;
        }
        if mine == was {
            writes.push((file.clone(), other.cloned()));
            continue;
        }
        let none = Take::default();
        let mut join = Join { file, take: takes.get(file).unwrap_or(&none), clashes: Vec::new() };
        let joined = match (was, mine, other) {
            (Some(was), Some(mine), Some(other)) if file.extension().is_some_and(|extension| extension == "kicad_pro") => {
                let parsed = |text: &str| serde_json::from_str::<Value>(text).map_err(|error| format!("Cannot read {}: {error}", file.display()));
                let text = join.json("", Some(&parsed(was)?), Some(&parsed(mine)?), Some(&parsed(other)?)).unwrap_or_default().to_string();
                Some(project_file(file, &text)?.write())
            }
            _ if join.chosen(WHOLE, mine.cloned(), other.cloned()) == Side::Theirs => other.cloned(),
            _ => mine.cloned(),
        };
        if joined.as_ref() != mine {
            writes.push((file.clone(), joined));
        }
        clashes.extend(join.clashes.into_iter().map(|clash| (file.clone(), clash)));
    }
    Ok((writes, clashes))
}

fn project_file(path: &Path, text: &str) -> Result<ProjectFile, String> {
    ProjectFile::parse(text).map_err(|error| format!("Cannot read {}: {error:?}", path.display()))
}

pub(super) fn settings_of(engine: &mut Engine, writes: Vec<(PathBuf, Option<String>)>) -> Result<Vec<Setting>, String> {
    if writes.iter().any(|(path, _)| path.extension().is_some_and(|extension| extension == "kicad_pro")) {
        engine.start_board_project();
    }
    let project = engine.project.as_ref().and_then(|project| project.path.file_name());
    writes.into_iter().map(|(path, text)| match (path.extension().and_then(|extension| extension.to_str()), text) {
        (Some("kicad_pro"), Some(text)) if path.file_name() == project => Ok(Setting::Project(project_file(&path, &text)?)),
        (Some("kicad_dru"), text) => Ok(Setting::Rules(text)),
        (Some("json"), text) => text.map_or_else(|| Ok(Vec::new()), |text| serde_json::from_str(&text).map_err(|error| format!("Cannot read {}: {error}", path.display()))).map(Setting::Distances),
        _ => Err(format!("Task merge cannot change {}", path.display())),
    }).collect()
}
