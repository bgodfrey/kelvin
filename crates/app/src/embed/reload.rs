// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_embed.cpp (pollFiles,
// externalChange, Reload, ResolveConflict).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use kelvin_api::kiapi::backplane::embed::{self as pb, ConflictChoice, EventType, FrameKind, ReloadMode, ReloadResult};
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::server::{bad_request, status};
use kelvin_engine::core::{Engine, Stamp};
use rune::Tx;

use super::Session;
use super::commands::{Answer, known};
use super::library::{self, Shelf};
use crate::shell::feedback::Kind;
use crate::shell::open::Opening;
use crate::shell::workspace::{self, shared};
use crate::shell::{State, tools, view_only};

const LOOK: f64 = 0.5;
const QUIET: f64 = 0.3;
const REFUSED: &str = "Changed on disk, not reloaded";

type Version = Vec<(PathBuf, Option<(SystemTime, u64)>)>;

struct Reading {
    over: Stamp,
    files: Vec<PathBuf>,
    version: Version,
    result: Receiver<Result<Engine, String>>,
}

#[derive(Default)]
pub struct Watch {
    pending: Option<(Version, f64)>,
    settled: Option<Version>,
    reading: Option<Reading>,
    reselect: bool,
    shelf: Shelf,
}

fn version(files: &[PathBuf]) -> Version {
    let of = |file: &PathBuf| std::fs::metadata(file).ok().and_then(|data| Some((data.modified().ok()?, data.len())));
    files.iter().map(|file| (file.clone(), of(file))).collect()
}

pub(super) fn complete_sexpr(text: &[u8]) -> bool {
    let text = text.trim_ascii_start();
    let (mut depth, mut in_string) = (0_usize, false);
    let mut bytes = text.iter();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' if in_string => drop(bytes.next()),
            b'"' => in_string = !in_string,
            b'(' if !in_string => depth += 1,
            b')' if !in_string => match depth.checked_sub(1) {
                Some(left) => depth = left,
                None => return false,
            },
            _ => {}
        }
    }
    text.first() == Some(&b'(') && depth == 0 && !in_string
}

fn complete(file: &Path) -> bool {
    let Ok(text) = std::fs::read(file) else { return false };
    match kind_of_file(file) {
        Some(_) => complete_sexpr(&text),
        None => file.extension().is_none_or(|extension| extension != "kicad_pro" && extension != "kicad_plan") || serde_json::from_slice::<serde_json::Value>(&text).is_ok(),
    }
}

fn kind_of_file(file: &Path) -> Option<FrameKind> {
    match file.extension()?.to_str()? {
        "kicad_pcb" => Some(FrameKind::FkPcb),
        "kicad_sch" => Some(FrameKind::FkSch),
        _ => None,
    }
}

fn library_file(file: &Path) -> bool {
    file.extension().is_some_and(|extension| extension == "kicad_sym" || extension == "kicad_mod")
}

fn read(file: &Path, known: &[String]) -> Result<Engine, String> {
    let engine = Engine::open(file).map_err(|error| error.to_string())?;
    let new: Vec<String> = engine.load_errors().into_iter().filter(|error| !known.contains(error)).collect();
    if new.is_empty() { Ok(engine) } else { Err(new.join("\n")) }
}

fn post(session: &Session, event: EventType, files: &[PathBuf]) {
    for file in files {
        session.link.post(event, kind_of_file(file).and_then(|kind| session.link.frame(kind)), file.display().to_string());
    }
}

fn adopt(s: &mut State, session: &Session, engine: Engine, files: &[PathBuf]) {
    if tools::any_active(s) {
        tools::cancel(s);
    }
    shared::withdraw(s);
    let footprint = s.footprint_editor.open.clone();
    replace_engine(s, engine);
    library::reopen(s, footprint);
    workspace::sync::baseline(s);
    s.vcs_refresh();
    s.ui.toasts.retain(|toast| toast.title != REFUSED);
    post(session, EventType::EtDocumentReloaded, files);
}

fn replace_engine(s: &mut State, mut engine: Engine) {
    view_only::carry(s.engine.as_ref(), &mut engine);
    if let Some(previous) = s.engine.replace(engine) {
        s.after_revert(previous, "Reloaded from disk");
    }
}

fn free(s: &State) -> bool {
    !workspace::busy(s) && !tools::any_active(s)
}

fn settings_wait(s: &State, files: &[PathBuf]) -> bool {
    let settings = s.engine.as_ref().map(Engine::settings_files).unwrap_or_default();
    !free(s) && files.iter().any(|file| settings.contains(file))
}

impl Watch {
    pub fn reselecting(&self) -> bool {
        self.reselect
    }

    pub fn poll(&mut self, s: &mut State, session: &Session, now: f64, tx: &mut Tx) -> bool {
        tx.wake_at(now + LOOK);
        if self.reselect && !s.rebuilding_board() {
            self.reselect = false;
            s.reselect_existing();
            return true;
        }
        if let Some(reading) = &self.reading {
            let result = match reading.result.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err("The files could not be read.".to_owned()),
                Ok(result) => result,
            };
            return self.reading.take().is_some_and(|reading| self.finish(s, session, reading, result));
        }
        if !matches!(s.opening, Opening::Ready) || workspace::away_or_saving(s) {
            return false;
        }
        if self.shelf.poll(s, session, now) {
            return true;
        }
        let Some(engine) = s.engine.as_ref() else { return false };
        let files: Vec<PathBuf> = engine.disk_changes().into_iter().filter(|file| file.exists() && !library_file(file)).collect();
        if files.is_empty() {
            (self.pending, self.settled) = (None, None);
            return false;
        }
        let version = version(&files);
        if self.settled.as_ref() == Some(&version) {
            return false;
        }
        let since = match &self.pending {
            Some((pending, since)) if *pending == version => *since,
            _ => now,
        };
        self.pending = Some((version.clone(), since));
        if now - since < QUIET {
            tx.wake_at(since + QUIET);
            return false;
        }
        if !files.iter().all(|file| complete(file)) {
            self.pending = Some((version, now));
            return false;
        }
        if settings_wait(s, &files) {
            return false;
        }
        if self.merge_settings(s, session, &files) {
            return true;
        }
        if s.unsaved_work() {
            self.settled = Some(version);
            shared::external(s, &files);
            post(session, EventType::EtReloadConflict, &files);
            return true;
        }
        if free(s) {
            self.start(s, files, version);
        }
        false
    }

    fn merge_settings(&mut self, s: &mut State, session: &Session, files: &[PathBuf]) -> bool {
        let free = free(s);
        let unsaved = s.unsaved_work();
        let Some(engine) = s.engine.as_mut().filter(|_| free) else { return false };
        let (settings, others): (Vec<PathBuf>, Vec<PathBuf>) = files.iter().cloned().partition(|file| engine.settings_files().contains(file));
        if settings.is_empty() || (!unsaved && !others.is_empty()) || !engine.merge_settings_from_disk() {
            return false;
        }
        self.pending = None;
        s.show_layers();
        s.rebuild_sheet();
        post(session, EventType::EtDocumentReloaded, &settings);
        true
    }

    fn start(&mut self, s: &State, files: Vec<PathBuf>, version: Version) {
        let (Some(engine), Some(file)) = (s.engine.as_ref(), workspace::opened_file(s)) else { return };
        let (known, waker, (send, result)) = (engine.load_errors(), s.waker.clone(), channel());
        self.reading = Some(Reading { over: engine.stamp(), files, version, result });
        std::thread::spawn(move || {
            let _ = send.send(read(&file, &known));
            if let Some(waker) = waker {
                waker();
            }
        });
    }

    fn finish(&mut self, s: &mut State, session: &Session, reading: Reading, result: Result<Engine, String>) -> bool {
        let same = s.engine.as_ref().is_some_and(|engine| engine.stamp() == reading.over);
        if !same || s.unsaved_work() || workspace::busy(s) || tools::any_active(s) {
            return false;
        }
        match result {
            Ok(engine) => {
                adopt(s, session, engine, &reading.files);
                self.reselect = true;
            }
            Err(error) => {
                self.settled = Some(reading.version);
                s.say(Kind::LoadFailed, REFUSED, error);
            }
        }
        true
    }

    fn reload_now(&mut self, s: &mut State, session: &Session, asked: Vec<PathBuf>) -> Answer<()> {
        let failed = |error: String| bad_request(format!("the reload failed: {error}"));
        let (Some(engine), Some(file)) = (s.engine.as_ref(), workspace::opened_file(s)) else { return Err(bad_request("no project is open")) };
        if engine.drafting() || workspace::away_or_saving(s) {
            return Err(status(ApiStatusCode::AsBusy, "a job is using the design"));
        }
        let changed = engine.disk_changes();
        let files = if changed.is_empty() { asked } else { changed };
        let engine = read(&file, &engine.load_errors()).map_err(failed)?;
        self.reading = None;
        adopt(s, session, engine, &files);
        self.reselect = true;
        Ok(())
    }

    pub fn reload(&mut self, s: &mut State, session: &Session, request: &pb::ReloadDocument) -> Answer<pb::ReloadDocumentResponse> {
        if let Some(kind) = self.shelf.kind_of(s, request.kind, &request.path) {
            return self.shelf.reload(s, session, kind, request.mode());
        }
        let (kind, file) = find(s, session, request.kind, &request.path)?;
        let unsaved = s.unsaved_work();
        let result = if unsaved && request.mode() == ReloadMode::RmIfClean {
            ReloadResult::RrConflict
        } else if !unsaved && s.engine.as_ref().is_some_and(|engine| engine.disk_changes().is_empty()) {
            ReloadResult::RrUnchanged
        } else {
            self.reload_now(s, session, vec![file])?;
            ReloadResult::RrReloaded
        };
        Ok(pb::ReloadDocumentResponse { result: result as i32, frame: kind.and_then(|kind| session.link.frame(kind)) })
    }

    pub fn resolve(&mut self, s: &mut State, session: &Session, request: &pb::ResolveConflict) -> Answer<pb::ResolveConflictResponse> {
        if let Some(kind) = self.shelf.kind_of(s, request.kind, &request.path) {
            return self.shelf.resolve(s, session, kind, request.choice());
        }
        let (kind, file) = find(s, session, request.kind, &request.path)?;
        let result = match request.choice() {
            ConflictChoice::CcUnknown => return Err(bad_request("choice must be CC_KEEP or CC_RELOAD")),
            ConflictChoice::CcReload => {
                self.reload_now(s, session, vec![file])?;
                ReloadResult::RrReloaded
            }
            ConflictChoice::CcKeep => {
                shared::keep(s);
                ReloadResult::RrUnchanged
            }
        };
        Ok(pb::ResolveConflictResponse { result: result as i32, frame: kind.and_then(|kind| session.link.frame(kind)) })
    }

    pub fn after_the_dialog(&mut self, s: &mut State, session: &Session) {
        let asked = self.settled.take().unwrap_or_default().into_iter().map(|(file, _)| file).collect();
        if let Err(error) = self.reload_now(s, session, asked) {
            s.say(Kind::LoadFailed, "Not reloaded", error.error_message);
        }
    }
}

fn find(s: &State, session: &Session, kind: i32, path: &str) -> Answer<(Option<FrameKind>, PathBuf)> {
    let none = || bad_request("no frame has that document");
    if path.is_empty() {
        let kind = known(kind)?;
        if kind == FrameKind::FkPcb3d {
            return Err(status(ApiStatusCode::AsUnimplemented, "this frame has no document to reload"));
        }
        return Ok((Some(kind), session.link.frame(kind).ok_or_else(none)?.document.into()));
    }
    let file = PathBuf::from(path);
    if s.engine.as_ref().is_some_and(|engine| engine.holds_any(std::slice::from_ref(&file))) { Ok((kind_of_file(&file), file)) } else { Err(none()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(name: &str) -> (PathBuf, State) {
        let folder = crate::test_ref::scratch(name);
        std::fs::write(folder.join("t.kicad_pro"), "{\"meta\":{\"filename\":\"t.kicad_pro\",\"version\":3}}").unwrap();
        std::fs::write(folder.join("t.kicad_pcb"), "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
        let mut s = State::blank();
        s.engine = Some(Engine::open(&folder.join("t.kicad_pro")).unwrap());
        (folder, s)
    }

    #[test]
    fn a_reload_keeps_view_only() {
        let (folder, mut s) = opened("reload-view-only");
        s.set_view_only(true).unwrap();
        replace_engine(&mut s, Engine::open(&folder.join("t.kicad_pro")).unwrap());
        assert!(s.view_only());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn changed_settings_wait_for_the_tool_and_a_changed_board_does_not() {
        let (folder, mut s) = opened("reload-settings-wait");
        let (project, board) = (folder.join("t.kicad_pro"), folder.join("t.kicad_pcb"));
        assert!(!settings_wait(&s, std::slice::from_ref(&project)), "nothing is in use, so they are merged now");
        s.tools.active = Some(tools::Active::Route(Default::default()));
        assert!(settings_wait(&s, &[board.clone(), project]));
        assert!(!settings_wait(&s, &[board]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_still_being_written_is_not_complete() {
        assert!(complete_sexpr(b"\n(kicad_pcb (net 0 \"a)\\\"(\"))\n"));
        for partial in ["", "(kicad_pcb (net 0", "(kicad_pcb \"a)", "(a))", "x (a)"] {
            assert!(!complete_sexpr(partial.as_bytes()), "{partial}");
        }
    }
}
