use std::fmt;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::datasheet_check::{Finding, Unchecked};

const FORMAT: u32 = 1;
const SUFFIX: &str = "kelvin-review.json";
const LOCK_WAIT: Duration = Duration::from_secs(20);
const LOCK_ABANDONED: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub id: u32,
    pub file: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub author: String,
    pub note: String,
    pub created: u64,
    #[serde(default)]
    pub resolved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<Box<Finding>>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    pins: Vec<Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unchecked: Option<Vec<Unchecked>>,
}

#[derive(Debug)]
pub enum ReviewError {
    Io { path: PathBuf, error: std::io::Error },
    Format { path: PathBuf, message: String },
    NoPin(u32),
    Finding(u32),
    Locked(PathBuf),
    NoFile { file: String, known: Vec<String> },
    Empty,
}

impl fmt::Display for ReviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewError::Io { path, error } => write!(f, "{}: {error}", path.display()),
            ReviewError::Format { path, message } => write!(f, "{} is not a review file of this version: {message}", path.display()),
            ReviewError::NoPin(id) => write!(f, "no review pin has id {id}; vcs.review lists the pins"),
            ReviewError::Finding(id) => write!(f, "pin {id} is a finding of the datasheet check; only the user can dismiss it, in Checks or with `kelvin check dismiss`"),
            ReviewError::Locked(path) => write!(f, "another writer holds {}; try again, or delete that file if no Kelvin process is saving pins", path.display()),
            ReviewError::NoFile { file, known } => write!(f, "{file} is not a board or schematic sheet of this project; give `file` as one of: {}", known.join(", ")),
            ReviewError::Empty => f.write_str("a review pin needs a note"),
        }
    }
}

impl std::error::Error for ReviewError {}

#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    pub path: PathBuf,
    pub pins: Vec<Pin>,
    pub unchecked: Option<Vec<Unchecked>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewPin {
    pub file: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub author: String,
    pub note: String,
}

impl Review {
    pub fn sidecar(project_dir: &Path, project_name: &str) -> PathBuf {
        project_dir.join(format!("{project_name}.{SUFFIX}"))
    }

    pub fn beside(design_file: &Path) -> PathBuf {
        let name = design_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        Review::sidecar(design_file.parent().unwrap_or(Path::new(".")), &name)
    }

    pub fn load(path: &Path) -> Result<Review, ReviewError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Review { path: path.to_path_buf(), pins: Vec::new(), unchecked: None }),
            Err(error) => return Err(ReviewError::Io { path: path.to_path_buf(), error }),
        };
        let format = |message: String| ReviewError::Format { path: path.to_path_buf(), message };
        let stored: Stored = serde_json::from_str(&text).map_err(|error| format(error.to_string()))?;
        if stored.version != FORMAT {
            return Err(format(format!("version {}", stored.version)));
        }
        Ok(Review { path: path.to_path_buf(), pins: stored.pins, unchecked: stored.unchecked })
    }

    pub fn add(&mut self, pin: NewPin) -> Result<u32, ReviewError> {
        let note = pin.note.trim();
        if note.is_empty() {
            return Err(ReviewError::Empty);
        }
        let id = self.pins.iter().map(|pin| pin.id).max().unwrap_or(0) + 1;
        let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let round = |mm: f64| (mm * 10_000.0).round() / 10_000.0;
        self.pins.push(Pin { id, file: pin.file, x_mm: round(pin.x_mm), y_mm: round(pin.y_mm), author: pin.author, note: note.to_string(), created, resolved: false, finding: None });
        Ok(id)
    }

    fn pin(&mut self, id: u32) -> Result<usize, ReviewError> {
        self.pins.iter().position(|pin| pin.id == id).ok_or(ReviewError::NoPin(id))
    }

    pub fn resolve(&mut self, id: u32, resolved: bool) -> Result<(), ReviewError> {
        let at = self.pin(id)?;
        self.pins[at].resolved = resolved;
        Ok(())
    }

    pub fn remove(&mut self, id: u32) -> Result<(), ReviewError> {
        let at = self.pin(id)?;
        self.pins.remove(at);
        Ok(())
    }

    pub fn update<T>(path: &Path, apply: impl FnOnce(&mut Review) -> Result<T, ReviewError>) -> Result<T, ReviewError> {
        let _held = Lock::take(path)?;
        let mut review = Review::load(path)?;
        let value = apply(&mut review)?;
        review.save()?;
        Ok(value)
    }

    fn save(&self) -> Result<(), ReviewError> {
        let io = |error| ReviewError::Io { path: self.path.clone(), error };
        if self.pins.is_empty() && self.unchecked.is_none() {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io(error)),
                _ => Ok(()),
            };
        }
        let stored = Stored { version: FORMAT, pins: self.pins.clone(), unchecked: self.unchecked.clone() };
        let text = serde_json::to_string_pretty(&stored).expect("pins serialise") + "\n";
        let temporary = self.path.with_extension(format!("json.{}.tmp", std::process::id()));
        let written = std::fs::File::create(&temporary).and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        });
        written.and_then(|()| std::fs::rename(&temporary, &self.path)).map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            io(error)
        })
    }
}

struct Lock(PathBuf);

impl Lock {
    fn take(sidecar: &Path) -> Result<Lock, ReviewError> {
        let path = sidecar.with_extension("json.lock");
        let started = Instant::now();
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Lock(path)),
                Err(error) if matches!(error.kind(), ErrorKind::AlreadyExists | ErrorKind::PermissionDenied) => {
                    if started.elapsed() >= LOCK_WAIT {
                        return Err(ReviewError::Locked(path));
                    }
                    let abandoned = std::fs::metadata(&path).and_then(|data| data.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LOCK_ABANDONED));
                    if abandoned {
                        let _ = std::fs::remove_file(&path);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(ReviewError::Io { path, error }),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
