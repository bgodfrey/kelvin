use super::*;
use crate::assembly::{confined, validate};
use kelvin_engine::assembly::{self, Assembly, Shape};

pub(super) fn read(path: &Path) -> Result<Assembly, String> {
    let model = assembly::read(path).map_err(|e| e.to_string())?;
    let root = path.parent().ok_or("Choose an assembly file.")?;
    validate(root, &model)?;
    Ok(model)
}

pub(crate) fn board(path: &Path, id: &str) -> Result<PathBuf, String> {
    let model = read(path)?;
    let link = model.boards.iter().find(|link| link.id == id).ok_or_else(|| format!("No board named {id}. Read the assembly first."))?;
    let root = path.parent().ok_or("Choose an assembly file.")?;
    confined(root, &root.join(&link.project))
}

fn relative(root: &Path, path: &Path) -> Result<PathBuf, String> {
    path.strip_prefix(root).map(Path::to_owned).map_err(|_| format!("{} is outside {}.", path.display(), root.display()))
}

pub(super) fn capture(path: &Path, target: Option<&Path>) -> Result<(PathBuf, Snapshot, Snapshot), String> {
    let root = path.parent().ok_or("Choose an assembly file.")?;
    let entry = relative(root, path)?;
    let model = read(path)?;
    let mut docs = Snapshot::new();
    let mut extra = Snapshot::new();
    extra.insert(entry.clone(), serde_json::to_string(&model).map_err(|e| e.to_string())?);
    for link in &model.boards {
        let file = root.join(&link.project);
        let folder = file.parent().ok_or("Choose a board project.")?;
        let prefix = relative(root, &folder.canonicalize().map_err(|e| e.to_string())?)?;
        let engine = Engine::open(&file).map_err(|e| words("open", &file, e))?;
        let (_, design, settings) = held(&engine, &file)?;
        for (files, out) in [(design, &mut docs), (settings, &mut extra)] {
            for (name, text) in files {
                let source = folder.join(&name);
                if source.is_file() { confined(root, &source)?; }
                let dest = prefix.join(name);
                if let Some(other) = out.insert(dest.clone(), text.clone()) && other != text {
                    return Err(format!("Two boards disagree about {}.", dest.display()));
                }
            }
        }
        if let Some(target) = target {
            let dest = target.join(&prefix);
            directory(&dest, true).map_err(|e| words("make", &dest, e))?;
            library_inputs(&engine, &dest)?;
            copy_pin(folder, &dest)?;
        }
    }
    if let Some(target) = target {
        copy_pin(root, target)?;
        for thing in &model.things {
            if let Some(Shape::Step { file }) = &thing.shape {
                let source = confined(root, &root.join(file))?;
                let dest = target.join(relative(root, &source)?);
                directory(dest.parent().unwrap_or(target), true).map_err(|e| words("make", &dest, e))?;
                fs::copy(&source, &dest).map_err(|e| words("copy", &source, e))?;
            }
        }
    }
    Ok((entry, docs, extra))
}

pub(super) fn copy_pin(folder: &Path, dest: &Path) -> Result<(), String> {
    let name = ".kelvin/agent-level";
    let pin = folder.join(name);
    if pin.try_exists().map_err(|e| words("find", &pin, e))? {
        confined(folder, &pin)?;
        directory(&dest.join(".kelvin"), true).map_err(|e| words("make", dest, e))?;
        fs::copy(&pin, dest.join(name)).map_err(|e| words("copy", &pin, e))?;
    }
    Ok(())
}

pub(super) fn prepare(base: &Snapshot, ours: &Snapshot, theirs: &Snapshot, takes: &BTreeMap<PathBuf, Take>, clashes: &mut Vec<(PathBuf, Clash)>) -> Result<Snapshot, String> {
    let mut merged = ours.clone();
    for (path, old) in base {
        let incoming = theirs.get(path).ok_or_else(|| format!("{} was removed. Restore it before merging.", path.display()))?;
        if old == incoming { continue; }
        let current = ours.get(path).ok_or_else(|| format!("{} is missing. Restore it before merging.", path.display()))?;
        let joined = kelvin_engine::vcs::three_way::merge_texts(path, old, current, incoming, takes.get(path).unwrap_or(&Take::default()))?;
        clashes.extend(joined.clashes.into_iter().filter(|c| c.taken.is_none()).map(|c| (path.clone(), c)));
        merged.insert(path.clone(), joined.text);
    }
    if theirs.keys().any(|key| !base.contains_key(key)) {
        return Err("A helper added a board. Link the board in the lead copy first.".into());
    }
    Ok(merged)
}

pub(crate) fn private(journal: &Journal, caller: &Caller) -> Result<PathBuf, String> {
    let me = current(journal.crew(), caller).map_err(|e| e.to_string())?;
    if me.seat.run.is_empty() { return Err("Start a private job for this assembly.".into()); }
    copy_of(&tasks(journal)?, me).map(|(_, path)| path)
}

pub(crate) fn interface(model: &Assembly) -> Result<String, String> {
    serde_json::to_string(&model.links).map_err(|e| e.to_string())
}

pub(crate) fn accept(journal: &mut Journal, caller: &Caller) -> Result<Value, String> {
    let _guard = super::super::tool::hold(journal, caller)?;
    let crew = journal.crew();
    let me = current(crew, caller).map_err(|e| e.to_string())?;
    let lead = crew.lead().ok_or("There is no lead.")?;
    if me.seat.bot != "reviewer" || me.parent.as_ref() != Some(&lead.seat.name) || !lead.seat.access.sets_project() {
        return Err("Ask the lead's Reviewer to accept the assembly.".into());
    }
    let (task, _) = copy_of(&tasks(journal)?, me)?;
    let base = basis(&task)?;
    let (owner, path) = copy_of(&tasks(journal)?, lead)?;
    if !crate::assembly::is_file(&path) || path.canonicalize().map_err(|e| e.to_string())? != base.from {
        return Err("Review the lead's assembly first.".into());
    }
    let mut model = read(&path)?;
    let permissions = crate::access::Access::new(Level::Project).entering(&path).map_err(|e| e.to_string())?;
    if permissions.level() < Level::Design { return Err("The assembly or a linked board is read-only.".into()); }
    let expected = crew.notes().iter().rev().find(|n| n.key == "interface" && n.by == Party::Bot(lead.seat.name.clone()));
    if let Some(note) = expected && note.text != interface(&model)? {
        return Err(format!("The pin map changed. Compare the links with the agreed interface: {}", note.text));
    }
    let loaded = assembly::Loaded::open(&path).map_err(|e| e.to_string())?;
    let report = crate::assembly::check(&loaded);
    let (_, docs, extra) = capture(&path, None)?;
    let changed: Vec<_> = docs.iter().chain(&extra).filter(|(path, text)| base.docs.get(*path).or_else(|| base.extra.get(*path)) != Some(*text)).map(|(path, _)| path).collect();
    if docs != base.docs || extra != base.extra || report.findings.iter().any(|f| f.severity == assembly::Severity::Error) {
        return Err(format!("Review refused. Repair the errors and review the latest copy. Changed files: {changed:?}. Findings: {}", json!(report.findings)));
    }
    model.accepted = Some(assembly::revision::accept(&loaded, &report, now().to_string()));
    assembly::write(&path, &model).map_err(|e| e.to_string())?;
    let (_, _, extra) = capture(&path, None)?;
    let hash = review_stamp(&path, &docs, &extra)?;
    store(&owner.join("review.json"), &hash)?;
    Ok(json!({"accepted":true, "findings":report.findings}))
}

pub(crate) fn reviewed(path: &Path, task: &Path) -> Result<(), String> {
    let (_, docs, extra) = capture(path, None)?;
    let saved: Option<String> = load(&task.join("review.json"))?;
    if saved != Some(review_stamp(path, &docs, &extra)?) {
        return Err("Ask the Reviewer to check and accept the final assembly again.".into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewProduct {
    name: String,
    boards: Vec<NewBoard>,
    links: Vec<assembly::Link>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewBoard {
    id: String,
    at: [f64; 3],
    #[serde(default)]
    turn: [f64; 3],
}

pub(crate) fn create(journal: &mut Journal, caller: &Caller, request: NewProduct) -> Result<Value, String> {
    let _guard = super::super::tool::hold(journal, caller)?;
    let me = current(journal.crew(), caller).map_err(|e| e.to_string())?;
    if me.parent.is_some() || me.seat.project.is_some() || !matches!(me.seat.access, Job::Whole | Job::Design) || journal.dir().join("project.json").exists() {
        return Err("Start a new design chat before creating a product.".into());
    }
    let (task, starter) = copy_of(&tasks(journal)?, me)?;
    if crate::assembly::is_file(&starter) { return Err("A product already exists. Edit its links instead.".into()); }
    let mut names = BTreeSet::new();
    if request.boards.len() < 2 || request.boards.len() > 24 || request.boards.iter().any(|b| b.id.is_empty() || b.id.len() > 64 || !b.id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) || !names.insert(b.id.to_ascii_lowercase())) {
        return Err("Give 2 to 24 distinct board ids with letters, numbers, hyphens or underscores.".into());
    }
    let root = starter.parent().ok_or("Missing project folder.")?;
    let file = starter.with_extension(assembly::EXTENSION);
    let mut model = Assembly { name: request.name, version: 1, links: request.links, ..Assembly::default() };
    for (index, board) in request.boards.into_iter().enumerate() {
        let project = if index == 0 {
            relative(root, &starter)?
        } else {
            let dir = root.join(&board.id);
            fs::create_dir(&dir).map_err(|e| words("create", &dir, e))?;
            let path = dir.join(&board.id).with_extension("kicad_pro");
            drop(create_project(json!({"path":path}), Syntax::Mcp)?);
            relative(root, &path)?
        };
        model.boards.push(assembly::BoardLink {
            id: board.id, project: project.to_string_lossy().replace('\\', "/"), origin: [0.; 2],
            pose: assembly::Pose { at: board.at, turn: board.turn },
        });
    }
    validate(root, &model)?;
    assembly::write(&file, &model).map_err(|e| e.to_string())?;
    let (entry, docs, extra) = capture(&file, None)?;
    store(&task.join("base.json"), &Basis { from: file.clone(), entry, docs, extra, made: made::hashes(root)? })?;
    Ok(json!({"assembly":file,"boards":model.boards,"reloaded":true}))
}

pub(super) fn case_only(before: &Snapshot, after: &Snapshot) -> Result<bool, String> {
    if !before.keys().eq(after.keys()) { return Ok(false); }
    for (file, original) in before {
        if original == &after[file] { continue; }
        if !crate::assembly::is_file(file) { return Ok(false); }
        let normalized = |text: &str| -> Result<Assembly, String> {
            let mut model: Assembly = serde_json::from_str(text).map_err(|e| e.to_string())?;
            model.things.retain(|thing| !match &thing.shape {
                Some(Shape::Step { file }) => thing.role == assembly::Role::Case && thing.id.strip_prefix("case-").is_some_and(|name| file == &format!("case/{name}.step")),
                Some(Shape::Screw { thread, length, .. }) => thing.role == assembly::Role::Screw && thing.id == format!("case-screw-{thread}-{length}"),
                _ => false,
            });
            for thing in &mut model.things {
                if thing.role == assembly::Role::Screw { thing.grips.retain(|grip| grip != "case-base"); }
            }
            Ok(model)
        };
        if normalized(original)? != normalized(&after[file])? { return Ok(false); }
    }
    Ok(true)
}

fn review_stamp(path: &Path, docs: &Snapshot, settings: &Snapshot) -> Result<String, String> {
    use kelvin_engine::project::backup::sha256_hex;
    let folder = path.parent().ok_or("Missing assembly folder.")?;
    let mut models = BTreeMap::new();
    for thing in read(path)?.things {
        if let Some(Shape::Step { file }) = thing.shape {
            let source = folder.join(&file);
            let data = fs::read(&source).map_err(|e| words("read", &source, e))?;
            models.insert(file, sha256_hex(&data));
        }
    }
    let bytes = serde_json::to_vec(&(docs, settings, models)).map_err(|e| e.to_string())?;
    Ok(sha256_hex(&bytes))
}
