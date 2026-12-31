use super::*;
use std::sync::{Arc, atomic::{AtomicU8, Ordering}};

const PUBLISHING: u8 = 1;
const CANCELLED: u8 = 2;
const REVOKED: &str = "Full access is off. Save the project manually.";

#[derive(Clone)]
pub struct SaveIntent(Option<Arc<AtomicU8>>);

impl SaveIntent {
    pub const MANUAL: Self = Self(None);

    pub fn automatic() -> Self {
        Self(Some(Arc::default()))
    }

    pub fn cancel_before_publish(&self) {
        if let Some(state) = &self.0 { state.fetch_or(CANCELLED, Ordering::AcqRel); }
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Saved {
    path: PathBuf,
    result: u64,
    pub(super) docs: Snapshot,
    #[serde(default)]
    pub(super) settings: Option<Snapshot>,
    pending: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Receipt {
    Saved(Saved),
    Legacy(PathBuf),
}

fn marker(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!(".kelvin-save-{id}"))
}

fn complete(file: &Path, saved: &mut Saved) -> Result<(), String> {
    let Some(id) = saved.pending.take() else { return Ok(()) };
    let folder = saved.path.parent().ok_or("The project has no folder.")?;
    #[cfg(unix)]
    {
        let parent = folder.parent().ok_or("The project has no parent folder.")?;
        fs::File::open(parent).and_then(|dir| dir.sync_all()).map_err(|error| words("sync", parent, error))?;
    }
    store(file, saved)?;
    let flag = marker(folder, &id);
    fs::remove_file(&flag).map_err(|error| words("remove", &flag, error))
}

fn interrupt(journal: &mut Journal, result: u64) -> Result<(), String> {
    if journal.crew().full_at_finish() && journal.crew().lead().is_some_and(|lead| lead.result == result) {
        if let Some(why) = journal.broken() { return Err(why.to_owned()); }
        journal.append(now(), &[Event::Full { on: false }]).map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(super) fn receipt(journal: &mut Journal, resave: bool) -> Result<Option<Saved>, String> {
    let file = journal.dir().join("project.json");
    let Some(record) = load::<Receipt>(&file)? else { return Ok(None) };
    let missing = |path: &Path| -> Result<Option<Saved>, String> {
        if resave && !path.try_exists().map_err(|error| words("find", path, error))? { return Ok(None); }
        Err(format!("Cannot find the saved project at {}. Choose a folder to save another copy.", path.display()))
    };
    let mut saved = match record {
        Receipt::Saved(saved) => saved,
        Receipt::Legacy(path) => {
            if !path.is_file() { return missing(&path); }
            let lead = journal.crew().lead().ok_or("This crew has no lead.")?;
            let (_, private) = copy_of(&tasks(journal)?, lead)?;
            let (_, docs, settings) = opened(&private)?;
            let saved = Saved { path, docs, settings: Some(settings), result: lead.result, pending: None };
            store(&file, &saved)?;
            saved
        }
    };
    if let Some(id) = &saved.pending {
        if kelvin_engine::kiid::Kiid::parse(id).is_none() { return Err("Invalid project save receipt.".into()); }
        let folder = saved.path.parent().ok_or("The project has no folder.")?;
        let flag = marker(folder, id);
        let published = match folder.symlink_metadata() {
            Ok(meta) => meta.is_dir() && flag.try_exists().map_err(|error| words("find", &flag, error))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(words("find", folder, error)),
        };
        if !published {
            interrupt(journal, saved.result)?;
            let stage = marker(folder.parent().ok_or("The project has no parent folder.")?, id);
            if stage.symlink_metadata().is_ok_and(|meta| meta.is_dir()) && marker(&stage, id).is_file() {
                fs::remove_dir_all(&stage).map_err(|error| words("clear", &stage, error))?;
            }
            return Ok(None);
        }
        complete(&file, &mut saved)?;
    }
    if !saved.path.is_file() { return missing(&saved.path); }
    Ok(Some(saved))
}

pub fn saved_project(journal: &mut Journal) -> Result<Option<(PathBuf, u64)>, String> {
    let _guard = journal.locked().map_err(|error| error.to_string())?;
    Ok(receipt(journal, false)?.map(|saved| (saved.path, saved.result)))
}

pub fn save_with_intent(crew_dir: &Path, result: u64, to: &Path, intent: SaveIntent) -> Result<(PathBuf, u64), String> {
    let mut journal = Journal::open(crew_dir).map_err(|error| error.to_string())?;
    let _guard = journal.locked().map_err(|error| error.to_string())?;
    if let Some(why) = journal.broken() { return Err(why.to_owned()); }
    let crew = journal.crew();
    let lead = crew.lead().ok_or("This crew has no lead.")?;
    if let Some(state) = &intent.0 && (!crew.full_at_finish() || state.load(Ordering::Acquire) != 0) {
        interrupt(&mut journal, result)?;
        return Err(REVOKED.into());
    }
    if lead.phase != Phase::Done || lead.result != result || lead.seat.project.is_some() || !super::super::at_rest(crew)
        || !crew.plan().is_some_and(|plan| plan.can_deliver()) || !crew.open_parts().is_empty()
    {
        return Err("The design changed. Check the latest result before saving.".into());
    }
    if let Some(saved) = receipt(&mut journal, intent.0.is_none())? { return Ok((saved.path, saved.result)); }
    if intent.0.is_some() && !journal.crew().full_at_finish() { return Err(REVOKED.into()); }
    let path = deliver_copy(&journal, to, Some(result), intent)?;
    Ok((path, result))
}

pub fn deliver(crew_dir: &Path, to: &Path) -> Result<PathBuf, String> {
    let mut journal = Journal::open(crew_dir).map_err(|error| error.to_string())?;
    let _guard = journal.locked().map_err(|error| error.to_string())?;
    deliver_copy(&journal, to, None, SaveIntent::MANUAL)
}

fn publish(stage: &Path, folder: &Path, intent: &SaveIntent) -> io::Result<()> {
    if let Some(state) = &intent.0 {
        state.compare_exchange(0, PUBLISHING, Ordering::AcqRel, Ordering::Acquire).map_err(|_| io::Error::other(REVOKED))?;
    }
    #[cfg(windows)]
    let result = fs::rename(stage, folder);
    #[cfg(not(windows))]
    let result = kelvin_engine::fs_retry::rename_new(stage, folder);
    if let Some(state) = &intent.0 {
        state.fetch_and(!PUBLISHING, Ordering::Release);
    }
    result
}

fn deliver_copy(journal: &Journal, to: &Path, result: Option<u64>, intent: SaveIntent) -> Result<PathBuf, String> {
    let lead = journal.crew().lead().ok_or("This crew has no lead.")?;
    let (task, file) = copy_of(&tasks(journal)?, lead)?;
    if crate::assembly::is_file(&file) { product::reviewed(&file, &task)?; }
    let design = task.join("design");
    let base = basis(&task)?;
    let source = fs::canonicalize(&design).map_err(|error| words("find", &design, error))?;
    if !base.from.starts_with(&source) {
        return Err("This project is already in your own folder.".to_owned());
    }
    let name = file.file_stem().and_then(|name| name.to_str()).ok_or("The project has no name.")?;
    let mut record = if let Some(result) = result {
        let (_, docs, settings) = opened(&file)?;
        allowed(lead.seat.access, &base.docs, &docs)?;
        if base.docs == docs { return Err("The crew has not drawn anything yet.".into()); }
        Some(Saved { path: PathBuf::new(), result, docs, settings: Some(settings), pending: None })
    } else { None };
    fs::create_dir_all(to).map_err(|error| words("make", to, error))?;
    if fs::canonicalize(to).map_err(|error| words("find", to, error))?.starts_with(source) {
        return Err("Choose a folder outside the working copy.".into());
    }
    let id = kelvin_engine::kiid::Kiid::random().to_string();
    let stage = marker(to, &id);
    fs::create_dir(&stage).map_err(|error| words("make", &stage, error))?;
    let receipt = journal.dir().join("project.json");
    let staged = (|| {
        let entry = if crate::assembly::is_file(&base.entry) { base.entry.clone() } else { base.entry.with_extension("kicad_pro") };
        if let Some(saved) = &mut record {
            saved.pending = Some(id.clone());
            saved.path = to.join(name).join(&entry);
            store(&receipt, saved)?;
            let flag = marker(&stage, &id);
            fs::File::create_new(&flag).map_err(|error| words("make", &flag, error))?;
        }
        copy_folder(&design, &stage)?;
        let project = stage.join(&entry);
        if !project.is_file() { return Err(words("save", &project, "missing project file")); }
        if let Some(saved) = &record && opened(&project)?.1 != saved.docs {
            return Err("The design changed while it was being saved.".into());
        }
        for number in 1.. {
            let folder = if number == 1 { to.join(name) } else { to.join(format!("{name}-{number}")) };
            if folder.symlink_metadata().is_ok() { continue; }
            let path = folder.join(&entry);
            if let Some(saved) = &mut record && saved.path != path {
                saved.path.clone_from(&path);
                store(&receipt, saved)?;
            }
            match publish(&stage, &folder, &intent) {
                Ok(()) => return Ok((path, record)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(words("save", &folder, error)),
            }
        }
        unreachable!()
    })();
    if staged.is_err() {
        fs::remove_dir_all(&stage).map_err(|error| words("clear", &stage, error))?;
    }
    let (path, record) = staged?;
    made::deliver(journal.dir(), &made::hashes(path.parent().ok_or("The project has no folder.")?)?)?;
    if let Some(mut saved) = record {
        complete(&receipt, &mut saved).map_err(|error| format!("Saved {}. {error}", path.display()))?;
    }
    Ok(path)
}
