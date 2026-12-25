// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_migrate_3d_models.cpp.

use crate::core::FileArg;
use crate::core::ReadScope;
use std::collections::{BTreeSet, HashMap};

use serde_json::{json, Value};

use crate::kiid::Kiid;
use crate::pcb::model3d::resolver::{FilenameResolver, ModelOrigin};
use crate::pcb::model3d::substitution::{full_name, is_wrl_extension, normalize_stem, parent_dir_name, step_files};
use crate::project::env_vars::Environment;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_delete::modify_footprint;
use super::design::{DocId, Design};
use super::queries::QueryDef;
use super::{CommandError, Engine};

const MAX_CANDIDATES: usize = 15;

const DIRECTORIES: ArgDef = ArgDef::new(
    "directories",
    ArgKind::Texts,
    "Directories to search for STEP models besides the search paths of the 3D model resolver, the 3dshapes folder of the project and the extra directories of the settings.",
).file(FileArg::Reads);

const CHOICES: ArgDef = ArgDef::new(
    "choices",
    ArgKind::Json,
    "An object from the name of a missing VRML model to the file that replaces it; an empty text keeps the reference. A name without an entry takes the best candidate.",
);

pub(super) const MIGRATE_3D_MODELS: CommandDef = CommandDef {
    name: "board.migrate_3d_models",
    effects: &[],
    title: "Migrate 3D models",
    description: "Replaces the references of the footprints to VRML models that no search path resolves with STEP models, as the Replace button of \
                  KiCad's Migrate 3D Models dialog does. Each reference takes the file in its entry of choices, or else the best candidate of \
                  board.migrate_3d_models_missing; the new name is shortened with the variable of the search path that holds the file. The output \
                  holds the count of references and of names that were replaced, and changes: each footprint reference with its old and new \
                  name. To review before the change, read board.migrate_3d_models_missing; do {preview} shows which footprints would change.",
    args: &[CHOICES, DIRECTORIES],
    kicad_actions: &["pcbnew.GlobalEdit.migrate3DModels"],
    run: migrate_3d_models,
};

pub(super) const AUTO_MIGRATE_3D_MODELS: CommandDef = CommandDef {
    name: "board.auto_migrate_3d_models",
    effects: &[],
    title: "Auto-migrate 3D model references",
    description: "Replaces the references to VRML models that no search path resolves by the STEP model of the same file name, as the board editor \
                  does silently when it loads a board (AutoMigrateByFilename): the file in the folder with the name of the VRML folder, else \
                  the first file of that name under the search paths, the project 3dshapes folder and the extra directories. A name with no \
                  STEP file of the same name stays as it is. The output holds the count of references that were rewritten and changes: each \
                  footprint reference with its old and new name. To review before the change, run this with do {preview}, which shows which footprints would change.",
    args: &[DIRECTORIES],
    kicad_actions: &[],
    run: auto_migrate_3d_models,
};

pub(super) const UNRESOLVED_WRL_REFERENCES: QueryDef = QueryDef {
    name: "board.unresolved_wrl_references",
    effects: &[],
    scope: ReadScope::Board,
    title: "Count of VRML models that no search path resolves",
    description: "Counts the different VRML model names of the footprints that no search path resolves (CountUnresolvedWrlReferences), for the \
                  board editor's load notice. The result holds the count and has_unresolved, which is true for a count over zero \
                  (BoardHasUnresolvedWrlReferences). For the names and their STEP candidates, read board.migrate_3d_models_missing instead; \
                  its length is this count.",
    args: &[],
    run: unresolved_wrl_references,
};

pub(super) const MIGRATE_3D_MODELS_MISSING: QueryDef = QueryDef {
    name: "board.migrate_3d_models_missing",
    effects: &[],
    scope: ReadScope::Board,
    title: "Missing VRML models and their STEP candidates",
    description: "Lists the VRML models of the footprints that no search path resolves, sorted by name, each with up to 15 candidates from \
                  the STEP, IGES and compressed files under the search paths (a file with the same name and folder first), as KiCad's \
                  Migrate 3D Models dialog shows them. Each entry holds the name, the candidates (path, display, score) and the chosen path.",
    args: &[DIRECTORIES],
    run: missing_models_query,
};

pub(super) struct Candidate {
    pub(super) path: String,
    pub(super) display: String,
    pub(super) score: i64,
}

pub(super) struct Missing {
    pub(super) name: String,
    pub(super) candidates: Vec<Candidate>,
}

impl Missing {
    pub(super) fn chosen(&self) -> Option<&str> {
        self.candidates.first().filter(|candidate| !candidate.path.is_empty()).map(|candidate| candidate.path.as_str())
    }
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() || b.is_empty() {
        return a.len().max(b.len());
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        current[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            current[j] = (current[j - 1] + 1).min(previous[j] + 1).min(previous[j - 1] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

struct CatalogEntry {
    path: String,
    stem: String,
    parent: String,
}

fn rank_candidates(catalog: &[CatalogEntry], wrl_file_name: &str) -> Vec<Candidate> {
    let wrl_stem = normalize_stem(full_name(wrl_file_name));
    let wrl_chars: Vec<char> = wrl_stem.chars().collect();
    let wrl_parent = parent_dir_name(wrl_file_name);
    let mut ranked = Vec::new();
    for entry in catalog {
        let score = if entry.stem == wrl_stem {
            if !wrl_parent.is_empty() && entry.parent.eq_ignore_ascii_case(wrl_parent) { 1000 } else { 800 }
        } else {
            let distance = levenshtein(&entry.stem.chars().collect::<Vec<_>>(), &wrl_chars);
            let allowed = 2.max(wrl_chars.len() / 4);
            if distance <= allowed { 500 - distance as i64 * 10 } else { 0 }
        };
        if score > 0 {
            ranked.push(Candidate { path: entry.path.clone(), display: format!("{}   \u{2014}   {}", full_name(&entry.path), entry.parent), score });
        }
    }
    ranked.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.display.to_lowercase().cmp(&b.display.to_lowercase())));
    ranked.truncate(MAX_CANDIDATES);
    ranked.push(Candidate { path: String::new(), display: "(keep existing reference)".to_string(), score: 0 });
    ranked
}

fn resolver_of(design: &Design, project: Option<&crate::project::Project>) -> FilenameResolver {
    let environment = project.map_or_else(Environment::from_process, |project| project.environment.clone());
    FilenameResolver::new(environment, design.file(DocId::Board).parent())
}

fn unresolved_names(design: &Design, resolver: &FilenameResolver) -> BTreeSet<String> {
    let origin = ModelOrigin { folder: resolver.project_path().to_string(), owner: None };
    let mut names = BTreeSet::new();
    for footprint in &design.pcb().footprints {
        for model in &footprint.models {
            if model.filename.is_empty() || !is_wrl_extension(&model.filename) || names.contains(&model.filename) {
                continue;
            }
            if resolver.resolve_path(&model.filename, &origin).is_none() {
                names.insert(model.filename.clone());
            }
        }
    }
    names
}

fn unresolved_wrl_references(engine: &Engine, _args: &Args) -> Result<Value, CommandError> {
    let resolver = resolver_of(engine.design(), engine.project.as_ref());
    let count = unresolved_names(engine.design(), &resolver).len();
    Ok(json!({ "count": count, "has_unresolved": count > 0 }))
}

fn replace_models(commit: &mut Commit, replacements: &HashMap<String, String>) -> Result<Vec<Value>, CommandError> {
    let ids: Vec<Kiid> = commit
        .design()
        .pcb()
        .footprints
        .iter()
        .filter(|footprint| footprint.models.iter().any(|model| replacements.contains_key(&model.filename)))
        .map(|footprint| footprint.uuid)
        .collect();
    let mut changes = Vec::new();
    for id in ids {
        modify_footprint(commit, id, |footprint| {
            let reference = footprint.reference().to_string();
            for model in &mut footprint.models {
                if let Some(new_name) = replacements.get(&model.filename) {
                    changes.push(json!({ "reference": reference, "old": model.filename, "new": new_name }));
                    model.filename = new_name.clone();
                }
            }
        })?;
    }
    Ok(changes)
}

fn auto_migrate_3d_models(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let resolver = resolver_of(commit.design(), commit.project());
    let origin = ModelOrigin { folder: resolver.project_path().to_string(), owner: None };
    let mut seen = BTreeSet::new();
    let mut unresolved: Vec<String> = Vec::new();
    for footprint in &commit.design().pcb().footprints {
        for model in &footprint.models {
            if model.filename.is_empty() || !is_wrl_extension(&model.filename) || !seen.insert(model.filename.clone()) {
                continue;
            }
            if resolver.resolve_path(&model.filename, &origin).is_none() {
                unresolved.push(model.filename.clone());
            }
        }
    }
    let mut replacements: HashMap<String, String> = HashMap::new();
    if !unresolved.is_empty() {
        let mut search: Vec<String> = resolver.search_directories();
        search.extend(args.texts("directories").iter().cloned());
        let mut by_stem: HashMap<String, Vec<String>> = HashMap::new();
        for file in step_files(&origin.folder, &search) {
            let path = file.to_string_lossy().into_owned();
            let stem = normalize_stem(full_name(&path));
            if !stem.is_empty() {
                by_stem.entry(stem).or_default().push(path);
            }
        }
        for name in unresolved {
            let stem = normalize_stem(full_name(&name));
            let Some(found) = by_stem.get(&stem).filter(|found| !found.is_empty()) else { continue };
            let parent = parent_dir_name(&name);
            let matched = if parent.is_empty() { None } else { found.iter().find(|path| parent_dir_name(path).eq_ignore_ascii_case(parent)) };
            let matched = matched.unwrap_or(&found[0]);
            let shortened = resolver.shorten_path(matched);
            replacements.insert(name, if shortened.is_empty() { matched.clone() } else { shortened });
        }
    }
    let changes = replace_models(commit, &replacements)?;
    commit.output(json!({ "rewritten": changes.len(), "changes": changes }));
    Ok(())
}

pub(super) fn missing_models(design: &Design, resolver: &FilenameResolver, directories: &[String]) -> Vec<Missing> {
    let origin = ModelOrigin { folder: resolver.project_path().to_string(), owner: None };
    let names = unresolved_names(design, resolver);
    if names.is_empty() {
        return Vec::new();
    }
    let mut search: Vec<String> = resolver.search_directories();
    search.extend(directories.iter().cloned());
    let catalog: Vec<CatalogEntry> = step_files(&origin.folder, &search)
        .into_iter()
        .map(|file| {
            let path = file.to_string_lossy().into_owned();
            CatalogEntry { stem: normalize_stem(full_name(&path)), parent: parent_dir_name(&path).to_string(), path }
        })
        .collect();
    names.into_iter().map(|name| Missing { candidates: rank_candidates(&catalog, &name), name }).collect()
}

fn missing_models_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    engine.design().open_board()?;
    let resolver = resolver_of(engine.design(), engine.project.as_ref());
    let missing = missing_models(engine.design(), &resolver, args.texts("directories"));
    Ok(json!(missing
        .iter()
        .map(|entry| json!({
            "name": entry.name,
            "chosen": entry.chosen(),
            "candidates": entry.candidates.iter().map(|candidate| json!({ "path": candidate.path, "display": candidate.display, "score": candidate.score })).collect::<Vec<_>>(),
        }))
        .collect::<Vec<_>>()))
}

fn migrate_3d_models(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let resolver = resolver_of(commit.design(), commit.project());
    let missing = missing_models(commit.design(), &resolver, args.texts("directories"));
    let choices = args.opt_json("choices");
    let mut replacements: HashMap<String, String> = HashMap::new();
    for entry in &missing {
        let path = match choices.and_then(|choices| choices.get(&entry.name)) {
            Some(Value::String(path)) => (!path.is_empty()).then_some(path.as_str()),
            Some(_) => return Err(CommandError::argument("choices", format!("the choice for {} is a file name", entry.name))),
            None => entry.chosen(),
        };
        if let Some(path) = path {
            let shortened = resolver.shorten_path(path);
            replacements.insert(entry.name.clone(), shortened);
        }
    }
    let changes = replace_models(commit, &replacements)?;
    commit.output(json!({ "replaced": changes.len(), "names": replacements.len(), "changes": changes }));
    Ok(())
}
