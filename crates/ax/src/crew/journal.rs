use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Crew, Event, Fault, Seat};

const SUM: &str = ",\"sum\":\"";

#[derive(Debug)]
pub enum Error {
    Fault(Fault),
    ReadOnly(String),
    Io(PathBuf, io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Fault(fault) => fault.fmt(f),
            Error::ReadOnly(why) => write!(f, "The crew is read-only: {why}. Finish your own work without the crew and tell the person."),
            Error::Io(path, error) => write!(f, "The crew file {} cannot be used: {error}. Try once more, then tell the person.", path.display()),
        }
    }
}

impl From<Fault> for Error {
    fn from(fault: Fault) -> Error {
        Error::Fault(fault)
    }
}

#[derive(Serialize)]
struct Line<'a> {
    n: u64,
    at: u64,
    events: &'a [Event],
}

#[derive(Deserialize)]
struct Stored {
    n: u64,
    at: u64,
    events: Vec<Value>,
}

pub struct Guard {
    _held: File,
}

pub struct Journal {
    dir: PathBuf,
    crew: Crew,
    offset: u64,
    lines: u64,
    sum: String,
    broken: Option<String>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn sum_of(before: &str, body: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(before.as_bytes());
    hash.update(body.as_bytes());
    hash.finalize().iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

fn checked(line: &[u8], before: &str) -> Option<(String, String)> {
    let line = std::str::from_utf8(line).ok()?.strip_suffix("\"}")?;
    let (body, sum) = line.rsplit_once(SUM)?;
    let body = format!("{body}}}");
    (sum_of(before, &body) == sum).then(|| (body, sum.to_owned()))
}

pub(super) fn directory(dir: &Path, make: bool) -> io::Result<()> {
    if make {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if let Some(parent) = dir.parent() {
            builder.recursive(true).create(parent)?;
        }
        if let Err(error) = builder.recursive(false).create(dir)
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error);
        }
    }
    if dir.symlink_metadata()?.is_dir() { Ok(()) } else { Err(io::Error::new(io::ErrorKind::InvalidInput, "not a local folder")) }
}

fn open_file(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file")),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

impl Journal {
    fn empty(dir: &Path) -> Journal {
        Journal { dir: dir.to_owned(), crew: Crew::default(), offset: 0, lines: 0, sum: String::new(), broken: None }
    }

    pub fn create(dir: &Path, seat: Seat, at: u64) -> Result<Journal, Error> {
        directory(dir, true).map_err(|error| Error::Io(dir.to_owned(), error))?;
        let mut journal = Journal::empty(dir);
        journal.write_at(at, |crew| if crew.lead().is_none() { Ok(vec![Event::Opened { seat }]) } else { Err(Fault::Taken(seat.name)) })?;
        Ok(journal)
    }

    pub fn open(dir: &Path) -> Result<Journal, Error> {
        let mut journal = Journal::empty(dir);
        let path = journal.path();
        directory(dir, false).and_then(|()| path.symlink_metadata().map(drop)).map_err(|error| Error::Io(path, error))?;
        drop(journal.locked()?);
        Ok(journal)
    }

    pub fn crew(&self) -> &Crew {
        &self.crew
    }

    pub fn broken(&self) -> Option<&str> {
        self.broken.as_deref()
    }

    fn path(&self) -> PathBuf {
        self.dir.join("journal")
    }

    fn lock(&self) -> Result<Guard, Error> {
        let path = self.dir.join("journal.lock");
        directory(&self.dir, false)
            .and_then(|()| open_file(&path, OpenOptions::new().create(true).truncate(false).write(true)))
            .and_then(|file| file.lock().map(|()| Guard { _held: file }))
            .map_err(|error| Error::Io(path, error))
    }

    pub(crate) fn locked(&mut self) -> Result<Guard, Error> {
        let guard = self.lock()?;
        self.read(true)?;
        if self.broken.is_none() {
            super::copy::finish(self)?;
        }
        Ok(guard)
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(super) fn lines(&self) -> u64 {
        self.lines
    }

    pub fn refresh(&mut self) -> Result<bool, Error> {
        self.read(false)
    }

    fn read(&mut self, locked: bool) -> Result<bool, Error> {
        if self.broken.is_some() {
            return Ok(false);
        }
        let path = self.path();
        let mut bytes = Vec::new();
        match open_file(&path, OpenOptions::new().read(true)) {
            Ok(mut file) => file.seek(SeekFrom::Start(self.offset)).and_then(|_| file.read_to_end(&mut bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.offset == 0 => Ok(0),
            Err(error) => Err(error),
        }
        .map_err(|error| Error::Io(path.clone(), error))?;
        let mut rest = bytes.as_slice();
        let mut changed = false;
        while let Some(end) = rest.iter().position(|&byte| byte == b'\n') {
            let (line, after) = (&rest[..end], &rest[end + 1..]);
            let number = self.lines + 1;
            let Some((body, sum)) = checked(line, &self.sum) else {
                if after.contains(&b'\n') {
                    self.broken = Some(format!("line {number} of the journal is damaged"));
                    return Ok(changed);
                }
                break;
            };
            match self.replayed(&body, number) {
                Ok(crew) => self.crew = crew,
                Err(why) => {
                    self.broken = Some(why);
                    return Ok(changed);
                }
            }
            (self.lines, self.sum) = (number, sum);
            self.offset += end as u64 + 1;
            changed = true;
            rest = after;
        }
        if locked && !rest.is_empty() {
            open_file(&path, OpenOptions::new().write(true))
                .and_then(|file| file.set_len(self.offset).and_then(|()| file.sync_data()))
                .map_err(|error| Error::Io(path, error))?;
        }
        Ok(changed)
    }

    fn replayed(&self, body: &str, number: u64) -> Result<Crew, String> {
        let line: Stored = serde_json::from_str(body).map_err(|_| format!("line {number} of the journal is damaged"))?;
        if line.n != number {
            return Err(format!("line {number} of the journal is out of order"));
        }
        let mut crew = self.crew.clone();
        for value in line.events {
            let event: Event = serde_json::from_value(value).map_err(|_| format!("line {number} of the journal was written by a newer Kelvin"))?;
            crew.apply(line.at, event).map_err(|_| format!("line {number} of the journal does not follow the lines before it"))?;
        }
        Ok(crew)
    }

    pub fn write(&mut self, decide: impl FnOnce(&Crew) -> Result<Vec<Event>, Fault>) -> Result<(), Error> {
        self.write_at(now(), decide)
    }

    pub fn write_at(&mut self, at: u64, decide: impl FnOnce(&Crew) -> Result<Vec<Event>, Fault>) -> Result<(), Error> {
        let _guard = self.locked()?;
        if let Some(why) = &self.broken {
            return Err(Error::ReadOnly(why.clone()));
        }
        let events = decide(&self.crew)?;
        self.append(at, &events)
    }

    pub(super) fn append(&mut self, at: u64, events: &[Event]) -> Result<(), Error> {
        if events.is_empty() {
            return Ok(());
        }
        let mut crew = self.crew.clone();
        for event in events {
            crew.apply(at, event.clone())?;
        }
        let body = serde_json::to_string(&Line { n: self.lines + 1, at, events }).expect("events serialize");
        let sum = sum_of(&self.sum, &body);
        let line = format!("{}{SUM}{sum}\"}}\n", &body[..body.len() - 1]);
        let path = self.path();
        open_file(&path, OpenOptions::new().create(true).append(true))
            .and_then(|mut file| file.write_all(line.as_bytes()).and_then(|()| file.sync_data()))
            .map_err(|error| Error::Io(path, error))?;
        self.crew = crew;
        self.offset += line.len() as u64;
        self.lines += 1;
        self.sum = sum;
        Ok(())
    }
}
