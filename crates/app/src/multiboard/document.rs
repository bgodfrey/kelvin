// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_frame.cpp (MB_EDITOR): the open document of a
// multi-board editor, with an undo history, and the work that runs beside the window.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use kelvin_engine::atomic_file;
use kelvin_engine::multiboard::assembly::Assembly;
use kelvin_engine::multiboard::schematic::Schematic;

use rune::Waker;

use crate::shell::State;

const HISTORY: usize = 200;

pub(super) trait Model: Clone + PartialEq {
    const EXTENSION: &'static str;
    const KIND: &'static str;
    const UNTITLED: &'static str;
    fn blank(folder: &Path) -> Result<Self, String>;
    fn read(file: &Path) -> Result<Self, String>;
    fn text(&self) -> String;
}

fn based<T>(parsed: Result<T, String>, base: impl FnOnce(&mut T)) -> Result<T, String> {
    parsed.map(|mut model| {
        base(&mut model);
        model
    })
}

impl Model for Schematic {
    const EXTENSION: &'static str = "kicad_mbsch";
    const KIND: &'static str = "Multi-board schematic";
    const UNTITLED: &'static str = "system.kicad_mbsch";

    fn blank(folder: &Path) -> Result<Schematic, String> {
        based(Schematic::parse("(kicad_mbsch)"), |model| model.base_dir = folder.to_path_buf())
    }

    fn read(file: &Path) -> Result<Schematic, String> {
        Schematic::load(file)
    }

    fn text(&self) -> String {
        self.to_sexpr()
    }
}

impl Model for Assembly {
    const EXTENSION: &'static str = "kicad_mbasm";
    const KIND: &'static str = "Multi-board assembly";
    const UNTITLED: &'static str = "assembly.kicad_mbasm";

    fn blank(folder: &Path) -> Result<Assembly, String> {
        based(Assembly::parse("(kicad_mbasm)"), |model| model.base_dir = folder.to_path_buf())
    }

    fn read(file: &Path) -> Result<Assembly, String> {
        Assembly::load(file)
    }

    fn text(&self) -> String {
        self.to_sexpr()
    }
}

pub(super) type Stamp = Option<(SystemTime, u64)>;

pub(super) fn stamp(file: &Path) -> Stamp {
    let metadata = std::fs::metadata(file).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

pub(super) struct Document<D> {
    pub file: PathBuf,
    pub model: D,
    pub revision: u64,
    undo: Vec<D>,
    redo: Vec<D>,
    saved: Option<usize>,
    stamp: Stamp,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum OnDisk {
    Same,
    Reloaded,
    Conflict,
}

impl<D: Model> Document<D> {
    pub fn create(file: PathBuf) -> Result<Document<D>, String> {
        let model = D::blank(file.parent().unwrap_or(Path::new("")))?;
        Ok(Document { file, model, revision: 1, undo: Vec::new(), redo: Vec::new(), saved: None, stamp: None })
    }

    pub fn open(file: PathBuf) -> Result<Document<D>, String> {
        let stamp = stamp(&file);
        let model = D::read(&file)?;
        Ok(Document { file, model, revision: 1, undo: Vec::new(), redo: Vec::new(), saved: Some(0), stamp })
    }

    pub fn name(&self) -> String {
        self.file.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn modified(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn change<R>(&mut self, edit: impl FnOnce(&mut D) -> R) -> R {
        let before = self.model.clone();
        let answer = edit(&mut self.model);
        self.changed_from(before);
        answer
    }

    pub fn changed_from(&mut self, before: D) -> bool {
        if before == self.model {
            return false;
        }
        if self.saved.is_some_and(|saved| saved > self.undo.len()) {
            self.saved = None;
        }
        self.undo.push(before);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
            self.saved = self.saved.and_then(|saved| saved.checked_sub(1));
        }
        self.redo.clear();
        self.revision += 1;
        true
    }

    pub fn step(&mut self, back: bool) -> bool {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(model) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.model, model));
        self.revision += 1;
        true
    }

    pub fn save(&mut self) -> Result<(), String> {
        atomic_file::write_text(&self.file, &self.model.text()).map_err(|error| format!("{}: {error}", self.file.display()))?;
        self.saved = Some(self.undo.len());
        self.stamp = stamp(&self.file);
        Ok(())
    }

    pub fn changed_on_disk(&self) -> bool {
        self.stamp.is_some() && stamp(&self.file).is_some_and(|now| Some(now) != self.stamp)
    }

    pub fn follow_disk(&mut self) -> Result<OnDisk, String> {
        if !self.changed_on_disk() {
            return Ok(OnDisk::Same);
        }
        if self.modified() {
            return Ok(OnDisk::Conflict);
        }
        let now = stamp(&self.file);
        let model = D::read(&self.file)?;
        let before = std::mem::replace(&mut self.model, model);
        self.changed_from(before);
        self.saved = Some(self.undo.len());
        self.stamp = now;
        Ok(OnDisk::Reloaded)
    }
}

pub(super) struct Job<T>(Receiver<T>);

impl<T: Send + 'static> Job<T> {
    pub fn start(waker: Option<Waker>, work: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        let (send, receive) = channel();
        std::thread::Builder::new()
            .name("kelvin-multiboard".into())
            .spawn(move || {
                let _ = send.send(work());
                if let Some(waker) = waker {
                    waker();
                }
            })
            .expect("the multi-board thread starts");
        Job(receive)
    }

    pub fn take(&self) -> Option<Result<T, String>> {
        let received = if rune::is_headless() || cfg!(test) { self.0.recv().map_err(|_| TryRecvError::Disconnected) } else { self.0.try_recv() };
        match received {
            Ok(done) => Some(Ok(done)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("The work stopped before it finished.".to_owned())),
        }
    }
}

pub(super) fn waker(s: &State) -> Option<Waker> {
    s.waker.clone()
}
