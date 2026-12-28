use std::fs;
use std::path::{Component, Path, PathBuf};

use kelvin_ax::access::{Job, Level};
use kelvin_engine::core::task_merge::{Capture, Snapshot};
use serde::{Deserialize, Serialize};

use super::{Record, Stage};

pub(super) enum Source {
    Idea,
    Design(Capture),
    Proposal(Record),
}

#[derive(Serialize, Deserialize)]
struct Basis {
    entry: PathBuf,
    docs: Snapshot,
    extra: Snapshot,
    job: Job,
    writable: bool,
}

pub(super) struct Changes {
    pub original: Snapshot,
    pub proposed: Snapshot,
}

#[derive(Clone)]
pub(super) struct Folder {
    root: PathBuf,
}

fn directory(path: &Path, fresh: bool) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(error) = builder.create(path) {
        if fresh || error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(format!("Cannot make {}. {error}", path.display()));
        }
    }
    if !path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(format!("{} must be a local folder.", path.display()));
    }
    Ok(())
}

fn child(root: &Path, relative: &Path, write: bool) -> Result<PathBuf, String> {
    let mut result = root.to_owned();
    if relative.as_os_str().is_empty() {
        return Err("This task has an empty file name.".into());
    }
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(format!("{} is outside the task.", relative.display()));
        };
        result.push(name);
        if parts.peek().is_some() {
            if write {
                directory(&result, false)?;
            } else if !result.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                return Err(format!("Missing task folder {}.", relative.display()));
            }
        }
    }
    Ok(result)
}

fn read(root: &Path, path: &Path) -> Result<String, String> {
    let file = child(root, path, false)?;
    let meta = fs::symlink_metadata(&file).map_err(|e| format!("Cannot inspect {}. {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file.", path.display()));
    }
    fs::read_to_string(file).map_err(|e| format!("Cannot read {}. {e}", path.display()))
}

fn write(root: &Path, path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let file = child(root, path, true)?;
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.write(true).create_new(true).open(file).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    }).map_err(|e| format!("Cannot prepare {}. {e}", path.display()))
}

impl Folder {
    pub fn new(work: &Path, run: &str) -> Result<Self, String> {
        if run.len() != 32 || !run.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("The saved task name is invalid.".into());
        }
        Ok(Self { root: work.join("tasks").join(run) })
    }

    pub(super) fn attempt(&self, number: u8, fresh: bool) -> Result<PathBuf, String> {
        if !(1..=2).contains(&number) {
            return Err("The saved attempt number is invalid.".into());
        }
        let dir = self.root.join(format!("build-{number}"));
        if fresh { directory(&dir, true)?; }
        Ok(dir)
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("session")
    }

    pub fn design(&self) -> PathBuf {
        self.root.join("design")
    }

    pub fn prepare(&self, source: Source, job: Job, level: Level) -> Result<Option<PathBuf>, String> {
        let tasks = self.root.parent().expect("tasks directory");
        let work = tasks.parent().expect("work directory");
        fs::create_dir_all(work).map_err(|e| e.to_string())?;
        directory(tasks, false)?;
        directory(&self.root, true)?;
        directory(&self.work(), true)?;
        let (entry, docs, extra) = match source {
            Source::Idea => return Ok(None),
            Source::Design(capture) => capture.files()?,
            Source::Proposal(record) => {
                if job != Job::Read || record.stage != Stage::Review {
                    return Err("Choose a proposal for a read-only second opinion.".into());
                }
                let other = Self::new(work, &record.run)?;
                let (old, proposed) = other.inspect(record.job)?;
                (old.entry, proposed, old.extra)
            }
        };
        let design = self.design();
        directory(&design, true)?;
        for (file, text) in docs.iter().chain(&extra) {
            write(&design, file, text)?;
        }
        if matches!(job, Job::Whole | Job::Design | Job::Layout | Job::Schematic) {
            write(&design, Path::new(kelvin_ax::attach::activity::MARK), "")?;
        }
        let basis = Basis { entry, docs, extra, job, writable: level >= Level::Design };
        let manifest = serde_json::to_string(&basis).map_err(|e| e.to_string())?;
        write(&self.root, Path::new("base.json"), &manifest)?;
        child(&design, &basis.entry, false).map(Some)
    }

    fn inspect(&self, job: Job) -> Result<(Basis, Snapshot), String> {
        for folder in [self.root.parent().expect("tasks directory"), self.root.as_path(), &self.design()] {
            if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                return Err("This task copy is missing. Your design is unchanged.".into());
            }
        }
        let basis: Basis = serde_json::from_str(&read(&self.root, Path::new("base.json"))?).map_err(|e| format!("Cannot read the original design. {e}"))?;
        if basis.job != job || !basis.docs.contains_key(&basis.entry) && !basis.extra.contains_key(&basis.entry) {
            return Err("This work belongs to a different task.".into());
        }
        let mut proposed = Snapshot::new();
        for (path, before) in &basis.docs {
            let text = read(&self.design(), path)?;
            let allowed = match path.extension().and_then(|ext| ext.to_str()) {
                Some("kicad_pcb") => matches!(job, Job::Layout | Job::Design | Job::Whole),
                Some("kicad_sch") => matches!(job, Job::Schematic | Job::Design | Job::Whole),
                _ => false,
            };
            if &text != before && !(basis.writable && allowed) {
                return Err(format!("This task cannot change {}. Your design is unchanged.", path.display()));
            }
            proposed.insert(path.clone(), text);
        }
        Ok((basis, proposed))
    }

    pub fn changes(&self, job: Job) -> Result<Changes, String> {
        let (basis, mut proposed) = self.inspect(job)?;
        let engine = kelvin_engine::core::Engine::open(&self.design().join(&basis.entry)).map_err(|error| error.to_string())?;
        let (_, _, settings) = Capture::new(&engine).files()?;
        if settings != basis.extra && !(basis.writable && job.sets_project()) {
            return Err("This task cannot change the project settings. Your design is unchanged.".into());
        }
        proposed.extend(settings);
        let original = basis.docs.into_iter().chain(basis.extra).collect();
        Ok(Changes { original, proposed })
    }
}
