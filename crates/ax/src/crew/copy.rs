use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use kelvin_engine::core::task_merge::{self, Capture, Prepared, Snapshot};
use kelvin_engine::core::{Author, Call, DocId, Engine};
use kelvin_engine::datasheet_check::sheets;
use kelvin_engine::library::TABLE_ROW_TYPE;
use kelvin_engine::project::library_table::{LibraryTable, LibraryTableType};
use kelvin_engine::sexpr::{self, List};
use kelvin_engine::vcs::three_way::{Clash, Side, Take};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::journal::{Error, Journal, directory, now};
use super::tool::{Caller, current, word};
use super::{Crew, Event, Member, Message, Party, Phase, Pointer};
use crate::access::{Job, Level};
use crate::ax::{Syntax, create_project};

const NAMED: usize = 8;
const LIBRARY_TABLES: [(&str, LibraryTableType); 2] = [
    ("sym-lib-table", LibraryTableType::Symbol),
    ("fp-lib-table", LibraryTableType::Footprint),
];

#[derive(Serialize, Deserialize)]
struct Basis {
    from: PathBuf,
    entry: PathBuf,
    docs: Snapshot,
    extra: Snapshot,
    #[serde(default)]
    made: made::Hashes,
}

#[derive(Clone)]
pub struct Changes {
    pub original: Snapshot,
    pub proposed: Snapshot,
    pub files: Vec<MadeFile>,
}

#[derive(Serialize, Deserialize)]
struct Swap {
    line: u64,
    events: Vec<Event>,
    files: Vec<(PathBuf, bool)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Choices {
    names: Vec<(String, PathBuf, String)>,
    taken: BTreeMap<String, bool>,
}

struct Open {
    file: PathBuf,
    id: String,
    item: String,
    mine: String,
    theirs: String,
}

fn words(what: &str, path: &Path, error: impl std::fmt::Display) -> String {
    format!("Cannot {what} {}: {error}", path.display())
}

fn staged(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(".take");
    PathBuf::from(name)
}

fn load<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| words("read", path, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(words("read", path, error)),
    }
}

fn store(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).expect("the value serializes");
    kelvin_engine::atomic_file::write(path, &bytes).map_err(|error| words("write", path, error))
}

fn basis(task: &Path) -> Result<Basis, String> {
    load(&task.join("base.json"))?.ok_or_else(|| format!("{} has no private copy.", task.display()))
}

fn held(engine: &Engine, file: &Path) -> Result<(PathBuf, Snapshot, Snapshot), String> {
    let (entry, docs, extra) = Capture::new(engine).files()?;
    for extension in ["kicad_pcb", "kicad_sch"] {
        if file.with_extension(extension).is_file() && !docs.keys().any(|path| path.extension().is_some_and(|found| found == extension)) {
            return Err(format!("{} cannot be read, so nothing was copied or merged. {}", file.with_extension(extension).display(), engine.load_errors().join(" ")));
        }
    }
    Ok((entry, docs, extra))
}

fn opened(file: &Path) -> Result<(Engine, Snapshot, Snapshot), String> {
    if crate::assembly::is_file(file) {
        let (_, docs, extra) = product::capture(file, None)?;
        return Ok((Engine::in_folder(file.parent().unwrap_or(Path::new("")).to_owned()), docs, extra));
    }
    let engine = Engine::open(file).map_err(|error| words("open", file, error))?;
    let (_, docs, extra) = held(&engine, file)?;
    Ok((engine, docs, extra))
}

fn project_name(words: &str) -> String {
    const ASKING: [&str; 26] = ["a", "an", "and", "build", "can", "complete", "create", "design", "draw", "from", "help", "i", "make", "me", "my", "need", "new", "nothing", "please", "scratch", "simple", "small", "the", "want", "with", "you"];
    let kept = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let split: Vec<&str> = words.split(|c: char| !kept(c)).filter(|word| word.chars().any(char::is_alphanumeric)).collect();
    let lower: Vec<String> = split.iter().map(|word| word.to_lowercase()).collect();
    let file = lower.windows(2).position(|two| matches!(two[1].as_str(), "kicad_pro" | "kicad_pcb" | "kicad_sch"));
    let said = (2..split.len()).find(|&at| match [lower[at - 2].as_str(), lower[at - 1].as_str()] {
        ["call" | "name", "it"] => true,
        [before, "called" | "named"] => matches!(before, "project" | "board" | "it" | "design"),
        ["the", "name"] => lower[at] != "of" && lower[at.saturating_sub(8)..at].iter().any(|word| matches!(word.as_str(), "project" | "board" | "design")),
        _ => false,
    });
    let picked: Vec<&str> = match said.or(file) {
        Some(at) => vec![split[at]],
        None => split.into_iter().skip_while(|word| ASKING.contains(&word.to_lowercase().as_str())).take_while(|word| !matches!(word.to_lowercase().as_str(), "from" | "that" | "which" | "with" | "using" | "and" | "for")).take(5).collect(),
    };
    let name: String = picked.join("-").chars().take(40).collect();
    if name.is_empty() { "board".to_owned() } else { name }
}

pub fn create(task: &Path, from_words: &str) -> Result<PathBuf, String> {
    let design = task.join("design");
    if let Some(made) = load::<Basis>(&task.join("base.json"))? {
        return Ok(design.join(made.entry));
    }
    clear(task, &design)?;
    directory(&design, true).map_err(|error| words("make", &design, error))?;
    let name = project_name(from_words);
    let path = design.join(&name).with_extension("kicad_pro");
    drop(create_project(json!({"path": path}), Syntax::Mcp)?);
    if let Some(stock) = kelvin_engine::project::env_vars::stock_data_dir() {
        let settings = kelvin_engine::project::user_settings_dir();
        for (name, _) in LIBRARY_TABLES {
            let template = stock.join("template").join(name);
            let target = design.join(name);
            if template.is_file() && !target.exists() && !settings.as_ref().is_some_and(|dir| dir.join(name).is_file()) {
                fs::copy(&template, &target).map_err(|error| words("copy", &template, error))?;
            }
        }
    }
    let path = fs::canonicalize(&path).map_err(|error| words("find", &path, error))?;
    let mut engine = Engine::open(&path).map_err(|error| words("open", &path, error))?;
    let title = name.replace(['_', '-'], " ");
    let calls = ["schematic.set_page_settings", "board.set_page_settings"].map(|command| Call { command: command.into(), args: json!({"title": title}) });
    engine.apply_batch(&calls).map_err(|error| error.to_string())?;
    engine.save().map_err(|error| words("save", &path, error))?;
    let (entry, docs, extra) = held(&engine, &path)?;
    let made = design.join(&entry);
    store(&task.join("base.json"), &Basis { from: path, entry, docs, extra, made: Default::default() })?;
    Ok(made)
}

fn clear(task: &Path, design: &Path) -> Result<(), String> {
    directory(task, true).map_err(|error| words("make", task, error))?;
    if design.symlink_metadata().is_ok() {
        fs::remove_dir_all(design).map_err(|error| words("clear", design, error))?;
    }
    Ok(())
}

mod apply;
pub use apply::{ProductResult, apply_product, undo_product};
mod delivery;
pub(super) mod product;
mod made;
pub use made::{MadeFile, put_files};
pub use delivery::{SaveIntent, deliver, save_with_intent, saved_project};

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    for entry in fs::read_dir(from).map_err(|error| words("read", from, error))? {
        let entry = entry.map_err(|error| words("read", from, error))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(|error| words("read", &source, error))?;
        let lock = entry.file_name().to_str().is_some_and(|name| name.starts_with('~') && name.ends_with(".lck"));
        if kind.is_dir() {
            fs::create_dir(&target).map_err(|error| words("make", &target, error))?;
            copy_folder(&source, &target)?;
        } else if kind.is_file() && !lock {
            let bytes = fs::read(&source).map_err(|error| words("read", &source, error))?;
            kelvin_engine::atomic_file::write(&target, &bytes).map_err(|error| words("write", &target, error))?;
        }
    }
    Ok(())
}

fn local_input(root: &Path, path: &Path) -> Result<bool, String> {
    let Ok(relative) = path.strip_prefix(root) else { return Ok(false) };
    if !relative.components().all(|part| matches!(part, Component::Normal(_))) { return Ok(false); }
    match fs::canonicalize(path) {
        Ok(actual) if actual.starts_with(root) => Ok(true),
        Ok(_) => Err(format!("{} points outside the project.", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(words("find", path, error)),
    }
}

fn library_inputs(engine: &Engine, design: &Path) -> Result<(), String> {
    let root = &engine.design().dir;
    let mut files = BTreeSet::new();
    let mut pending = Vec::from(LIBRARY_TABLES.map(|(name, kind)| (root.join(name), kind)));
    while let Some((table, kind)) = pending.pop() {
        if !local_input(root, &table)? || !files.insert(table.clone()) { continue; }
        let rows = LibraryTable::read(&table, kind).map_err(|error| words("read", &table, error))?.rows;
        for row in rows.into_iter().filter(|row| !row.disabled) {
            let path = row.resolved_uri(&engine.libraries().environment, table.parent().unwrap_or(root));
            if row.library_type == TABLE_ROW_TYPE {
                pending.push((path, kind));
                continue;
            }
            if row.library_type != "KiCad" || !local_input(root, &path)? { continue; }
            match (kind, path.extension().and_then(|extension| extension.to_str())) {
                (LibraryTableType::Symbol, Some("kicad_sym")) => { files.insert(path); }
                (LibraryTableType::Footprint, Some("pretty")) => {
                    for entry in fs::read_dir(&path).map_err(|error| words("read", &path, error))? {
                        let file = entry.map_err(|error| words("read", &path, error))?.path();
                        if file.extension().is_some_and(|ext| ext == "kicad_mod") { files.insert(file); }
                    }
                }
                _ => {}
            }
        }
    }
    for source in files {
        match source.symlink_metadata() {
            Ok(info) if info.is_file() => {
                let target = design.join(source.strip_prefix(root).map_err(|error| words("copy", &source, error))?);
                directory(target.parent().unwrap_or(design), true).map_err(|error| words("make", &target, error))?;
                fs::copy(&source, target).map_err(|error| words("copy", &source, error))?;
            }
            Ok(_) => return Err(format!("{} must be a regular library file.", source.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(words("read", &source, error)),
        }
    }
    Ok(())
}

fn pass_downloads(from: &Path, design: &Path) -> Result<(), String> {
    if let Some(owner) = from.parent().filter(|owner| sheets::downloads_allowed(owner)) {
        sheets::allow_downloads(design).map_err(|error| format!("The lookups you allowed for {} could not be passed on: {error}", owner.display()))?;
    }
    Ok(())
}

pub fn make(task: &Path, from: &Path) -> Result<PathBuf, String> {
    let design = task.join("design");
    if let Some(made) = load::<Basis>(&task.join("base.json"))? {
        pass_downloads(&made.from, &design)?;
        return Ok(design.join(made.entry));
    }
    let from = fs::canonicalize(from).map_err(|error| words("find", from, error))?;
    clear(task, &design)?;
    let (entry, docs, extra) = if crate::assembly::is_file(&from) {
        product::capture(&from, Some(&design))?
    } else {
        let engine = Engine::open(&from).map_err(|error| words("open", &from, error))?;
        directory(&design, true).map_err(|e| words("make", &design, e))?;
        product::copy_pin(from.parent().unwrap_or(Path::new("")), &design)?;
        library_inputs(&engine, &design)?;
        held(&engine, &from)?
    };
    for (file, text) in docs.iter().chain(&extra) {
        if file.components().any(|part| !matches!(part, Component::Normal(_))) {
            return Err(format!("{} is outside the project.", file.display()));
        }
        let target = design.join(file);
        directory(target.parent().unwrap_or(&design), true).map_err(|error| words("make", &target, error))?;
        if crate::assembly::is_file(file) {
            kelvin_engine::assembly::write(&target, &product::read(&from)?).map_err(|e| e.to_string())?;
            continue;
        }
        kelvin_engine::atomic_file::write(&target, text.as_bytes()).map_err(|error| words("write", &target, error))?;
    }
    pass_downloads(&from, &design)?;
    let made = design.join(&entry);
    let files = made::copy_in(from.parent().unwrap_or(Path::new("")), &design)?;
    store(&task.join("base.json"), &Basis { from, entry, docs, extra, made: files })?;
    Ok(made)
}

fn tasks(journal: &Journal) -> Result<PathBuf, String> {
    let work = journal.dir().parent().and_then(Path::parent).ok_or("This crew has no work folder.")?;
    Ok(work.join("tasks"))
}

fn task_of(tasks: &Path, run: &str) -> Result<PathBuf, String> {
    let mut parts = Path::new(run).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(name)), None) => Ok(tasks.join(name)),
        _ => Err("This job has no private copy.".to_owned()),
    }
}

fn copy_of(tasks: &Path, member: &Member) -> Result<(PathBuf, PathBuf), String> {
    project_of(tasks, &member.seat.run)
}

pub fn working_project(work: &Path, run: &str) -> Result<PathBuf, String> {
    project_of(&work.join("tasks"), run).map(|(_, path)| path)
}

fn project_of(tasks: &Path, run: &str) -> Result<(PathBuf, PathBuf), String> {
    let task = task_of(tasks, run)?;
    let entry = task.join("design").join(basis(&task)?.entry);
    Ok((task, entry))
}

pub fn proposal(crew_dir: &Path) -> Result<Changes, String> {
    let mut journal = Journal::open(crew_dir).map_err(|error| error.to_string())?;
    let _guard = journal.locked().map_err(|error| error.to_string())?;
    let saved = delivery::receipt(&mut journal, false)?;
    let lead = journal.crew().lead().ok_or("This crew has no lead.")?;
    let (task, file) = copy_of(&tasks(&journal)?, lead)?;
    if crate::assembly::is_file(&file) { product::reviewed(&file, &task)?; }
    let mut known = basis(&task)?.made;
    known.extend(made::delivered(crew_dir)?.unwrap_or_default());
    let files = made::changed(&known, &task.join("design"), Some(lead.seat.access))?;
    let (mut original, settings) = match saved {
        Some(saved) => (saved.docs, saved.settings),
        None => {
            let base = basis(&task)?;
            (base.docs, Some(base.extra))
        }
    };
    let (_, mut proposed, extra) = opened(&file)?;
    allowed(lead.seat.access, &original, &proposed)?;
    if let Some(settings) = settings {
        may_set(lead.seat.access, &settings, &extra)?;
        original.extend(settings);
        proposed.extend(extra);
    }
    Ok(Changes { original, proposed, files })
}

fn allowed(access: Job, before: &Snapshot, after: &Snapshot) -> Result<(), String> {
    for (path, text) in after {
        let doc = match path.extension().and_then(|extension| extension.to_str()) {
            Some("kicad_pcb") => DocId::Board,
            _ => DocId::Screen(0),
        };
        if before.get(path) != Some(text) && !access.allows_document(doc) {
            return Err(format!("A {} job may not change {}. Nothing was taken.", access.name(), path.display()));
        }
    }
    Ok(())
}

pub fn level(job: Job, whole_folder_travels: bool) -> Level {
    if job.sets_project() && !whole_folder_travels { Level::Design } else { job.ceiling() }
}

fn may_set(access: Job, before: &Snapshot, after: &Snapshot) -> Result<(), String> {
    if before == after || access.sets_project() || access == Job::Case && product::case_only(before, after)? { Ok(()) } else { Err(format!("A {} job may not change the project settings. Nothing was taken.", access.name())) }
}

fn plain(item: &List, text: &str) -> String {
    if item.name() != "zone" {
        return text[item.span.clone()].to_owned();
    }
    item.children().filter(|child| !matches!(child.name(), "filled_polygon" | "fill_segments")).map(|child| &text[child.span.clone()]).collect()
}

fn base_fills(base: &str, theirs: &str) -> Result<String, String> {
    let zones = |text: &str| -> Result<Vec<(String, std::ops::Range<usize>, String)>, String> {
        let root = sexpr::parse(text).map_err(|error| error.to_string())?;
        Ok(root.children().filter(|item| item.name() == "zone").filter_map(|zone| {
            let id = zone.child("uuid")?.atom(0)?.text().into_owned();
            Some((id, zone.span.clone(), plain(&zone, text)))
        }).collect())
    };
    let original: BTreeMap<String, (std::ops::Range<usize>, String)> = zones(base)?.into_iter().map(|(id, span, shape)| (id, (span, shape))).collect();
    let mut joined = theirs.to_owned();
    for (id, span, shape) in zones(theirs)?.into_iter().rev() {
        if let Some((was, _)) = original.get(&id).filter(|(_, known)| *known == shape) {
            joined.replace_range(span, &base[was.clone()]);
        }
    }
    Ok(joined)
}

fn items(text: &str) -> Result<BTreeMap<String, (String, String)>, String> {
    let root = sexpr::parse(text).map_err(|error| error.to_string())?;
    let mut found = BTreeMap::new();
    for item in root.children() {
        let Some(id) = item.child("uuid").and_then(|uuid| uuid.atom(0)) else { continue };
        let reference = item.children()
            .find(|child| child.name() == "property" && child.atom(0).is_some_and(|name| name.text() == "Reference"))
            .and_then(|child| child.atom(1))
            .map(|value| value.text().into_owned());
        let label = reference
            .or_else(|| item.atom(0).filter(|atom| atom.quoted).map(|atom| atom.text().chars().take(40).collect()))
            .unwrap_or_else(|| item.name().to_owned());
        found.insert(id.text().into_owned(), (label, plain(&item, text)));
    }
    Ok(found)
}

fn changed(before: &Snapshot, after: &Snapshot) -> Result<Vec<Pointer>, String> {
    let mut found = Vec::new();
    for (path, text) in after {
        let Some(old) = before.get(path).filter(|old| *old != text) else { continue };
        let (old, new) = (items(old)?, items(text)?);
        let ids: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        for id in ids {
            let (a, b) = (old.get(id), new.get(id));
            if a.map(|item| &item.1) != b.map(|item| &item.1) {
                let label = b.or(a).map(|item| item.0.clone()).unwrap_or_default();
                found.push(Pointer::Item { document: path.to_string_lossy().replace('\\', "/"), id: id.clone(), label });
            }
        }
    }
    Ok(found)
}

fn named(items: &[&Pointer]) -> Vec<String> {
    let labels: BTreeSet<&str> = items.iter().map(|item| item.label()).collect();
    labels.into_iter().take(NAMED).map(str::to_owned).collect()
}

fn item_ids(pointers: &[Pointer]) -> BTreeSet<&str> {
    pointers.iter().filter_map(|pointer| match pointer {
        Pointer::Item { id, .. } => Some(id.as_str()),
        _ => None,
    }).collect()
}

fn their_edits(tasks: &Path, member: &Member) -> Vec<Pointer> {
    let edits = || -> Result<Vec<Pointer>, String> {
        let task = task_of(tasks, &member.seat.run)?;
        let base = basis(&task)?;
        let mut now = Snapshot::new();
        for path in base.docs.keys() {
            let file = task.join("design").join(path);
            now.insert(path.clone(), fs::read_to_string(&file).map_err(|error| words("read", &file, error))?);
        }
        changed(&base.docs, &now)
    };
    edits().unwrap_or_default()
}

fn told(crew: &Crew, tasks: &Path, me: &str, from: &str, items: &[Pointer]) -> Vec<Message> {
    let mut messages = Vec::new();
    for member in crew.members() {
        let name = &member.seat.name;
        if name == me || name == from || member.phase.ended() {
            continue;
        }
        let edited = their_edits(tasks, member);
        let mut theirs = item_ids(&edited);
        for message in crew.messages().iter().filter(|message| message.to == Party::Bot(name.clone())) {
            theirs.extend(item_ids(&message.about));
        }
        let hit: Vec<&Pointer> = items.iter().filter(|item| matches!(item, Pointer::Item { id, .. } if theirs.contains(id.as_str()))).collect();
        if hit.is_empty() {
            continue;
        }
        let named = named(&hit);
        let text = format!("{me} took the changes of {from}. Changed items you also have: {} ({} in all). Read them again before you change them.", named.join(", "), hit.len());
        messages.push(Message {
            number: (crew.messages().len() + messages.len()) as u64 + 1, from: Party::Kelvin, to: Party::Bot(name.clone()), text, ask: false, answers: None,
            about: hit.into_iter().take(NAMED).cloned().collect(), choices: Vec::new(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None,
        });
    }
    messages
}

pub(super) fn finish(journal: &mut Journal) -> Result<(), Error> {
    let list = journal.dir().join("take.json");
    let broken = |path: &Path, error: io::Error| Error::Io(path.to_owned(), error);
    let Some(swap) = load::<Swap>(&list).map_err(|why| broken(&list, io::Error::other(why)))? else { return Ok(()) };
    for (target, delete) in &swap.files {
        let done = if *delete {
            fs::remove_file(target)
        } else {
            fs::rename(staged(target), target)
        };
        match done {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(broken(target, error)),
            _ => {}
        }
        #[cfg(unix)]
        if let Some(folder) = target.parent() {
            fs::File::open(folder).and_then(|folder| folder.sync_all()).map_err(|error| broken(folder, error))?;
        }
    }
    if journal.lines() == swap.line {
        journal.append(now(), &swap.events)?;
    }
    fs::remove_file(&list).map_err(|error| broken(&list, error))
}

fn commit(journal: &mut Journal, events: Vec<Event>, writes: Vec<(PathBuf, Option<String>)>) -> Result<(), String> {
    commit_with_outputs(journal, events, writes, vec![])
}

fn commit_with_outputs(journal: &mut Journal, events: Vec<Event>, writes: Vec<(PathBuf, Option<String>)>, mut files: Vec<(PathBuf, bool)>) -> Result<(), String> {
    for (target, text) in &writes {
        if let Some(text) = text {
            let path = staged(target);
            if crate::assembly::is_file(target) {
                let model = serde_json::from_str(text).map_err(|e| words("read", target, e))?;
                kelvin_engine::assembly::write(&path, &model).map_err(|e| words("write", target, e))?;
                continue;
            }
            kelvin_engine::atomic_file::write(&path, text.as_bytes()).map_err(|error| words("write", &path, error))?;
        }
    }
    files.extend(writes.into_iter().map(|(target, text)| (target, text.is_none())));
    let swap = Swap { line: journal.lines(), events, files };
    store(&journal.dir().join("take.json"), &swap)?;
    finish(journal).map_err(|error| error.to_string())
}

struct Sources {
    mine: PathBuf,
    base: Basis,
    base_file: PathBuf,
    theirs: PathBuf,
    access: Option<Job>,
}

fn sources(crew: &Crew, tasks: &Path, me: &Member, project: Option<&Path>, from: &str) -> Result<Sources, String> {
    let my_name = &me.seat.name;
    let pulling = me.parent.as_deref().is_some_and(|parent| from == parent || from == "lead");
    let (mine, my_task) = if me.seat.run.is_empty() {
        let project = project.ok_or("Open a project first.")?;
        (project.to_owned(), None)
    } else {
        let (task, file) = copy_of(tasks, me)?;
        (file, Some(task))
    };
    let other = if pulling {
        let starter = me.parent.as_deref().and_then(|name| crew.member(name)).ok_or("You have no starter.")?;
        let theirs = if starter.seat.run.is_empty() {
            let project = starter.seat.project.as_deref().ok_or_else(|| format!("{} has no project to take from.", starter.seat.name))?;
            crate::ax::design_file(project).unwrap_or_else(|| project.to_owned())
        } else {
            copy_of(tasks, starter)?.1
        };
        let task = my_task.ok_or("You work in the starter's files already.")?;
        (basis(&task)?, task.join("base.json"), theirs, None)
    } else {
        let member = crew.member(from).filter(|_| crew.below(my_name).iter().any(|below| below.seat.name == from))
            .ok_or_else(|| format!("{from} is not your helper. take takes a finished helper, or lead for your starter's present design."))?;
        if !matches!(member.phase, Phase::Done | Phase::Short | Phase::Stopped) {
            return Err(format!("{from} is {}. take waits for a helper that is done, short or stopped.", word(&member.phase)));
        }
        let (task, file) = copy_of(tasks, member)?;
        (basis(&task)?, task.join("base.json"), file, Some(member.seat.access))
    };
    let (base, base_file, theirs, access) = other;
    let (mut mine, mut theirs) = (mine, theirs);
    let owner = if pulling { &mut theirs } else { &mut mine };
    if crate::assembly::is_file(owner) && !crate::assembly::is_file(&base.from) {
        let model = product::read(owner)?;
        let linked = model.boards.iter().any(|b| product::board(owner, &b.id).is_ok_and(|path| path == base.from));
        if linked { *owner = base.from.clone(); }
    }
    let same = fs::canonicalize(&*owner).is_ok_and(|owner| owner == base.from);
    if !same {
        return Err(format!("The copy of {from} was made from another project, so it cannot be merged."));
    }
    Ok(Sources { mine, base, base_file, theirs, access })
}

pub fn take(journal: &mut Journal, caller: &Caller, project: Option<&Path>, from: &str, choose: &BTreeMap<String, String>) -> Result<Value, String> {
    let _guard = journal.locked().map_err(|error| error.to_string())?;
    if let Some(why) = journal.broken() {
        return Err(format!("Nothing was taken. The crew is read-only: {why}. Tell the person."));
    }
    let crew = journal.crew().clone();
    let me = current(&crew, caller).map_err(|fault| fault.to_string())?;
    let tasks = tasks(journal)?;
    let pair = sources(&crew, &tasks, me, project, from)?;
    let (mut engine, mine_docs, mine_extra) = opened(&pair.mine)?;
    let (_, their_docs, their_extra) = opened(&pair.theirs)?;
    if let Some(access) = pair.access {
        allowed(access, &pair.base.docs, &their_docs)?;
        may_set(access, &pair.base.extra, &their_extra)?;
    }

    let memory = journal.dir().join(format!("clashes-{}-{from}.json", me.seat.name));
    let mut choices: Choices = load(&memory)?.unwrap_or_default();
    for (name, side) in choose {
        if !choices.names.iter().any(|(known, ..)| known == name) {
            return Err(format!("No clash is called {name}. Call take without choose to see them."));
        }
        let theirs = match side.as_str() {
            "theirs" => true,
            "mine" => false,
            _ => return Err(format!("choose {name} with \"mine\" or \"theirs\".")),
        };
        choices.taken.insert(name.clone(), theirs);
    }
    let mut takes: BTreeMap<PathBuf, Take> = BTreeMap::new();
    for (name, file, id) in &choices.names {
        if let Some(&theirs) = choices.taken.get(name) {
            takes.entry(file.clone()).or_default().each.insert(id.clone(), if theirs { Side::Theirs } else { Side::Ours });
        }
    }

    let (mut writes, clashes) = task_merge::merge_settings(&pair.base.extra, &mine_extra, &their_extra, &takes)?;
    let shown = |(file, clash): (PathBuf, Clash)| {
        let [mine, theirs] = clash.excerpts();
        Open { file, id: clash.id, item: clash.name, mine, theirs }
    };
    let mut clashes = clashes;
    let revision = engine.revision();
    let mut proposed = their_docs.clone();
    for (path, text) in &mut proposed {
        if path.extension().is_some_and(|extension| extension == "kicad_pcb")
            && let Some(before) = pair.base.docs.get(path)
        {
            *text = base_fills(before, text)?;
        }
    }
    let mut product_merge = None;
    let parked = if crate::assembly::is_file(&pair.mine) {
        product_merge = Some(product::prepare(&pair.base.docs, &mine_docs, &proposed, &takes, &mut clashes)?);
        None
    } else { match task_merge::prepare(&mut engine, &pair.base.docs, &proposed, &takes, Some(revision))? {
        Prepared::Conflicts(found) => {
            clashes.extend(found);
            None
        }
        Prepared::Ready(parked) => Some(parked),
        Prepared::Unchanged => None,
    }};
    let open: Vec<Open> = clashes.into_iter().map(shown).collect();
    if !open.is_empty() {
        let mut shown = Map::new();
        for clash in open {
            let name = match choices.names.iter().find(|(_, file, id)| *file == clash.file && *id == clash.id) {
                Some((name, ..)) => name.clone(),
                None => {
                    let name = format!("c{}", choices.names.len() + 1);
                    choices.names.push((name.clone(), clash.file.clone(), clash.id.clone()));
                    name
                }
            };
            shown.insert(name, json!({"in": clash.file, "item": clash.item, "mine": clash.mine, "theirs": clash.theirs}));
        }
        store(&memory, &choices)?;
        return Ok(json!({"clashes": shown, "then": format!("Nothing changed yet. Call take \"{from}\" again with choose, naming \"mine\" or \"theirs\" for each, e.g. {{\"c1\":\"theirs\"}}.")}));
    }

    let merged = match parked {
        Some(parked) => {
            engine.commit_parked(parked, "take", Author::Agent { name: me.seat.name.clone() })?;
            task_merge::snapshot(&engine)?
        }
        None => product_merge.unwrap_or_else(|| mine_docs.clone()),
    };
    if pair.access.is_some() {
        allowed(me.seat.access, &mine_docs, &merged)?;
    }
    let items = changed(&mine_docs, &merged)?;
    let folder = pair.mine.parent().ok_or("The project has no folder.")?;
    let theirs = pair.theirs.parent().ok_or("The project has no folder.")?;
    let made = made::changed(&pair.base.made, theirs, pair.access)?;
    let kept = made::put(&made, folder)?;
    writes.extend(merged.iter().filter(|(path, text)| mine_docs.get(*path) != Some(*text)).map(|(path, text)| (path.clone(), Some(text.clone()))));
    let files: Vec<PathBuf> = writes.iter().map(|(path, _)| path.clone()).collect();
    let mut writes: Vec<(PathBuf, Option<String>)> = writes.into_iter().map(|(path, text)| (folder.join(path), text)).collect();
    if their_docs != pair.base.docs || their_extra != pair.base.extra || !made.is_empty() {
        let advanced = Basis { from: pair.base.from.clone(), entry: pair.base.entry.clone(), docs: their_docs, extra: their_extra, made: made::hashes(theirs)? };
        writes.push((pair.base_file, Some(serde_json::to_string(&advanced).expect("the basis serializes"))));
    }

    let mut events = Vec::new();
    if !files.is_empty() {
        events.push(Event::Taken { by: me.seat.name.clone(), from: from.to_owned(), items: items.iter().take(64).cloned().collect() });
        if pair.access.is_some() {
            events.extend(told(&crew, &tasks, &me.seat.name, from, &items).into_iter().map(Event::Said));
        }
    }
    let mut tried = crew.clone();
    for event in &events {
        tried.apply(now(), event.clone()).map_err(|fault| fault.to_string())?;
    }
    commit(journal, events, writes)?;
    match fs::remove_file(&memory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(words("remove", &memory, error)),
        _ => {}
    }
    let made: Vec<_> = made.iter().map(|file| file.path.to_string_lossy().replace('\\', "/")).collect();
    if files.is_empty() && made.is_empty() {
        return Ok(json!({"took": from, "changed": "nothing: you already have its changes"}));
    }
    let named = named(&items.iter().collect::<Vec<_>>());
    let mut reply = json!({"took": from, "files": files, "items": items.len(), "such as": named, "reloaded": true});
    if !made.is_empty() { reply["made"] = json!(made); }
    if !kept.is_empty() { reply["kept yours"] = json!(kept); }
    Ok(reply)
}
