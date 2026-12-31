use super::*;
use kelvin_engine::assembly::{self, Loaded, Severity};
use kelvin_engine::project::backup::sha256_hex;

pub enum ProductResult {
    Conflicts(u64, Vec<(PathBuf, Clash)>),
    Applied,
}

fn split(files: &Snapshot) -> (Snapshot, Snapshot) {
    files.clone().into_iter().partition(|(path, _)| matches!(path.extension().and_then(|s| s.to_str()), Some("kicad_sch" | "kicad_pcb")))
}

fn stamp(files: &Snapshot) -> Result<u64, String> {
    let bytes = serde_json::to_vec(files).map_err(|e| e.to_string())?;
    u64::from_str_radix(&sha256_hex(&bytes)[..16], 16).map_err(|e| e.to_string())
}

fn current_files(path: &Path) -> Result<Snapshot, String> {
    let (_, mut docs, extra) = product::capture(path, None)?;
    docs.extend(extra);
    Ok(docs)
}

#[derive(Serialize, Deserialize)]
struct Undo {
    file: PathBuf,
    after: u64,
    before: Snapshot,
    outputs: Vec<OutputUndo>,
}

fn write_set(root: &Path, old: &Snapshot, new: &Snapshot) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    if !old.keys().eq(new.keys()) { return Err("The set of project files changed. Review the linked boards again.".into()); }
    let mut writes = Vec::new();
    for (path, text) in new {
        if old.get(path) == Some(text) { continue; }
        let full = root.join(path);
        if crate::assembly::confined(root, &full)? != full { return Err(format!("{} is a link. Use the original file.", full.display())); }
        writes.push((full, Some(text.clone())));
    }
    Ok(writes)
}

pub fn undo_product(crew_dir: &Path) -> Result<(), String> {
    let mut journal = Journal::open(crew_dir).map_err(|e| e.to_string())?;
    let _guard = journal.locked().map_err(|e| e.to_string())?;
    let undo = crew_dir.join("product-undo.json");
    let saved: Undo = load(&undo)?.ok_or("There is no assembly change to undo.")?;
    let current = current_files(&saved.file)?;
    if stamp(&current)? != saved.after { return Err("The assembly changed after delivery. Keep the newer changes and review the files.".into()); }
    let root = saved.file.parent().ok_or("Missing assembly folder.")?;
    let mut writes = write_set(root, &current, &saved.before)?;
    writes.push((undo, None));
    let mut outputs = vec![];
    for file in &saved.outputs {
        let target = output_target(root, &file.path)?;
        if made::read(&target)?.as_deref().map(sha256_hex) != file.after {
            return Err(format!("{} changed since delivery. Keep the newer file.", file.path.display()));
        }
        outputs.push(stage_output(&target, file.before.as_deref())?);
    }
    commit_with_outputs(&mut journal, vec![], writes, outputs)
}

pub fn apply_product(crew_dir: &Path, path: &Path, changes: &Changes, choices: &BTreeMap<PathBuf, Take>, revision: Option<u64>) -> Result<ProductResult, String> {
    let mut journal = Journal::open(crew_dir).map_err(|e| e.to_string())?;
    let _guard = journal.locked().map_err(|e| e.to_string())?;
    if let Some(why) = journal.broken() { return Err(why.into()); }
    let lead = journal.crew().lead().ok_or("No lead.")?;
    let (task, private) = copy_of(&tasks(&journal)?, lead)?;
    product::reviewed(&private, &task)?;
    let path = path.canonicalize().map_err(|e| words("find", path, e))?;
    if path != basis(&task)?.from && saved_path(crew_dir)?.as_ref() != Some(&path) {
        return Err("This result belongs to another assembly.".into());
    }
    if current_files(&private)? != changes.proposed { return Err("The proposal changed. Review the latest result.".into()); }
    let root = path.parent().ok_or("Missing assembly folder.")?;
    let scope = crate::access::Access::new(Level::Project).entering(&path).map_err(|e| e.to_string())?;
    if scope.level() < Level::Design { return Err("The assembly or one of its boards is read-only.".into()); }
    let current = current_files(&path)?;
    let nonce = stamp(&current)?;
    let empty = BTreeMap::new();
    let takes = if revision == Some(nonce) { choices } else { &empty };
    let (base, settings) = split(&changes.original);
    let (ours, mine) = split(&current);
    let (proposed, theirs) = split(&changes.proposed);
    let (updates, mut clashes) = task_merge::merge_settings(&settings, &mine, &theirs, takes)?;
    let mut merged = product::prepare(&base, &ours, &proposed, takes, &mut clashes)?;
    if !clashes.is_empty() { return Ok(ProductResult::Conflicts(nonce, clashes)); }
    merged.extend(mine);
    for (name, text) in updates { merged.insert(name, text.ok_or("Restore the deleted settings before merging.")?); }
    let entry = path.file_name().map(PathBuf::from).ok_or("Missing assembly file.")?;
    let mut model: assembly::Assembly = serde_json::from_str(merged.get(&entry).ok_or("Missing assembly.")?).map_err(|e| e.to_string())?;
    let mut existing = model.clone();
    existing.things.retain(|thing| !matches!(&thing.shape, Some(assembly::Shape::Step { file }) if changes.files.iter().any(|output| output.data.is_some() && output.path == Path::new(file))));
    crate::assembly::validate(root, &existing)?;
    if merged != changes.proposed {
        let mut loaded = Loaded::of(root.to_owned(), model.clone());
        for board in loaded.boards.values_mut() {
            let name = board.file.strip_prefix(root).map_err(|e| e.to_string())?;
            let text = merged.get(name).ok_or_else(|| format!("Missing {}.", name.display()))?;
            board.board = std::sync::Arc::new(kelvin_engine::pcb::parse_board(text).map_err(|e| e.to_string())?);
        }
        let report = crate::assembly::check(&loaded);
        if report.findings.iter().any(|f| f.severity == Severity::Error) {
            return Err(format!("Repair the merged assembly first. {}", json!(report.findings)));
        }
        model.accepted = None;
        merged.insert(entry, serde_json::to_string(&model).map_err(|e| e.to_string())?);
    }
    let mut writes = write_set(root, &current, &merged)?;
    let mut outputs = Vec::new();
    let mut staged_files = Vec::new();
    for file in &changes.files {
        let dest = output_target(root, &file.path)?;
        let before = made::read(&dest)?;
        if before == file.data { continue; }
        if before.as_deref().map(sha256_hex) != file.before {
            return Err(format!("{} changed since the job started. Review the output before merging.", file.path.display()));
        }
        outputs.push(OutputUndo { path: file.path.clone(), before, after: file.data.as_deref().map(sha256_hex) });
        staged_files.push(stage_output(&dest, file.data.as_deref())?);
    }
    if current_files(&path)? != current { return Err("A board changed during review. Check it again.".into()); }
    let undo = Undo { file: path, after: stamp(&merged)?, before: current, outputs };
    writes.push((crew_dir.join("product-undo.json"), Some(serde_json::to_string(&undo).map_err(|e| e.to_string())?)));
    commit_with_outputs(&mut journal, vec![], writes, staged_files)?;
    Ok(ProductResult::Applied)
}

fn saved_path(dir: &Path) -> Result<Option<PathBuf>, String> {
    Ok(load::<Value>(&dir.join("project.json"))?.and_then(|v| v["path"].as_str().map(PathBuf::from)))
}

#[derive(Serialize, Deserialize)]
struct OutputUndo {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<String>,
}

fn output_target(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative.components().any(|part| !matches!(part, Component::Normal(_)))
        || !matches!(relative.iter().next().and_then(|s| s.to_str()), Some("case" | "fab" | "firmware")) {
        return Err(format!("{} is outside the output folders.", relative.display()));
    }
    let mut dest = root.to_owned();
    for component in relative {
        dest.push(component);
        if dest.is_symlink() { return Err(format!("{} is a link. Choose a local output folder.", dest.display())); }
    }
    Ok(dest)
}

fn stage_output(path: &Path, data: Option<&[u8]>) -> Result<(PathBuf, bool), String> {
    if let Some(data) = data {
        let folder = path.parent().ok_or("Missing output folder.")?;
        directory(folder, true).map_err(|e| words("make", folder, e))?;
        kelvin_engine::atomic_file::write(&staged(path), data).map_err(|e| words("stage", path, e))?;
    }
    Ok((path.to_owned(), data.is_none()))
}
