// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/api_handler_embed.cpp and
// common/backplane_embed.cpp for the symbol and footprint editors (lib_id, the library file on screen, its reload).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use kelvin_api::kiapi::backplane::embed::{self as pb, ConflictChoice, EventType, FrameKind, ReloadMode, ReloadResult};
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::server::{bad_request, status};
use kelvin_engine::core::design::SCHEMATIC_COPY;
use kelvin_engine::core::{DocId, Engine};

use super::Session;
use super::commands::{Answer, describe};
use super::reload::complete_sexpr;
use crate::shell::feedback::Kind;
use crate::shell::{BoardChange, State, View, tools, workspace};

const QUIET: f64 = 0.3;
const EDITORS: [FrameKind; 2] = [FrameKind::FkSymbolEditor, FrameKind::FkFootprintEditor];

type Version = (SystemTime, u64);

struct Seen {
    file: PathBuf,
    version: Option<Version>,
    pending: Option<(Version, f64)>,
}

#[derive(Default)]
pub struct Shelf([Option<Seen>; EDITORS.len()]);

pub fn is_library(kind: FrameKind) -> bool {
    EDITORS.contains(&kind)
}

pub fn title(kind: FrameKind) -> &'static str {
    if kind == FrameKind::FkSymbolEditor { "Symbol Editor" } else { "Footprint Editor" }
}

pub fn lib_id(s: &State, kind: FrameKind) -> String {
    if kind == FrameKind::FkFootprintEditor {
        return s.footprint_editor.open.clone().unwrap_or_default();
    }
    let copy = || {
        let design = s.engine.as_ref()?.design();
        design.lib(design.library(SCHEMATIC_COPY)?).symbols.first().map(|symbol| symbol.lib_id.format())
    };
    s.symbol_editor.schematic_symbol.and_then(|_| copy()).or_else(|| s.symbol_editor.open.clone()).unwrap_or_default()
}

pub fn document(s: &State, kind: FrameKind) -> Option<PathBuf> {
    let id = lib_id(s, kind);
    let (nickname, _) = id.split_once(':')?;
    let design = s.engine.as_ref()?.design();
    if kind == FrameKind::FkSymbolEditor {
        return match design.library(nickname) {
            Some(doc) => Some(design.file(doc).to_path_buf()).filter(|file| !file.as_os_str().is_empty()),
            None => s.symbol_library_file(nickname),
        };
    }
    let entry = design.library_footprint(s.footprint_document(&id)?);
    entry.target.in_library.then(|| entry.file())
}

fn unsaved(engine: &Engine, kind: FrameKind) -> Vec<DocId> {
    let design = engine.design();
    let of = |doc: &DocId| match doc {
        DocId::SymbolLib(_) => kind == FrameKind::FkSymbolEditor && !design.file(*doc).as_os_str().is_empty(),
        DocId::Footprint(_) => kind == FrameKind::FkFootprintEditor && design.library_footprint(*doc).footprint.is_some(),
        _ => false,
    };
    engine.modified().iter().copied().filter(of).collect()
}

fn schematic_copy_edited(s: &State, kind: FrameKind) -> bool {
    kind == FrameKind::FkSymbolEditor && s.symbol_editor.schematic_symbol.is_some() && s.symbol_editor.edited
}

pub fn modified(s: &State, kind: FrameKind) -> bool {
    schematic_copy_edited(s, kind) || s.engine.as_ref().is_some_and(|engine| !unsaved(engine, kind).is_empty())
}

pub fn turn_to(s: &mut State, kind: FrameKind) {
    match kind {
        FrameKind::FkSymbolEditor if s.ui.view != View::Symbol => s.show_symbol_editor(),
        FrameKind::FkFootprintEditor if s.ui.view != View::Footprint => s.show_footprint_editor(),
        _ => {}
    }
}

pub fn load(s: &mut State, kind: FrameKind, item: &str) {
    if item.is_empty() || lib_id(s, kind) == item || !item.contains(':') {
        return;
    }
    let item = item.to_owned();
    if kind == FrameKind::FkSymbolEditor {
        s.can_close_symbol_from_schematic(move |s| s.open_library_symbol(item, true));
    } else {
        s.open_library_footprint(item, true);
    }
}

pub fn reopen(s: &mut State, footprint: Option<String>) {
    if let Some(footprint) = footprint.filter(|_| s.footprint_editor.open.is_none()) {
        let view = s.canvases[View::Footprint as usize].destination();
        s.open_library_footprint(footprint, false);
        s.canvases[View::Footprint as usize].jump_to(view);
    }
}

pub fn save(s: &mut State, kind: FrameKind) -> Answer<()> {
    let failed = |error: String| bad_request(format!("the changes could not be saved: {error}"));
    if schematic_copy_edited(s, kind) {
        s.save_open_symbol();
    }
    let docs = s.engine.as_ref().map(|engine| unsaved(engine, kind)).unwrap_or_default();
    let mut written = Vec::new();
    for doc in docs {
        let Some(engine) = s.engine.as_mut() else { break };
        if matches!(doc, DocId::Footprint(_)) && engine.design().library_footprint(doc).board_origin.is_some() {
            if engine.design().name(doc) == s.footprint_editor.open.clone().unwrap_or_default() {
                s.save_open_footprint();
            }
            continue;
        }
        let saved = if matches!(doc, DocId::Footprint(_)) { engine.save_footprint(doc) } else { engine.save_library(doc) };
        written.extend(saved.map_err(|error| failed(error.to_string()))?);
    }
    s.autosave_saved(&written);
    s.refresh(BoardChange::None);
    if modified(s, kind) { Err(failed(title(kind).to_owned())) } else { Ok(()) }
}

fn read_again(s: &mut State, kind: FrameKind, docs: Vec<DocId>) -> Answer<()> {
    let from_board = |doc| s.engine.as_ref().is_some_and(|engine| engine.design().library_footprint(doc).board_origin.is_some());
    let footprint = s.footprint_editor.open.clone().filter(|id| !s.footprint_document(id).is_some_and(from_board));
    let copy = s.symbol_editor.schematic_symbol;
    let Some(engine) = s.engine.as_mut() else { return Err(bad_request("no project is open")) };
    for doc in docs {
        engine.drop_library(doc);
    }
    if kind == FrameKind::FkSymbolEditor {
        if let Some(id) = copy {
            engine.open_schematic_symbol(id).map_err(|error| bad_request(error.to_string()))?;
        }
        s.symbol_rows();
        s.rebuild_symbol(false);
    } else {
        s.footprint_editor.open_footprint = None;
        s.footprint_editor.open = None;
        reopen(s, footprint);
    }
    s.refresh(BoardChange::None);
    Ok(())
}

pub fn discard(s: &mut State, kind: FrameKind) -> Answer<()> {
    let docs = s.engine.as_ref().map(|engine| unsaved(engine, kind)).unwrap_or_default();
    read_again(s, kind, docs)
}

fn on_screen(s: &State, kind: FrameKind) -> Vec<DocId> {
    let id = lib_id(s, kind);
    let doc = match kind {
        FrameKind::FkFootprintEditor => s.footprint_document(&id),
        _ => id.split_once(':').and_then(|(nickname, _)| s.engine.as_ref()?.design().library(nickname)),
    };
    doc.into_iter().collect()
}

fn version(file: &Path) -> Option<Version> {
    let data = std::fs::metadata(file).ok()?;
    Some((data.modified().ok()?, data.len()))
}

fn busy(s: &State) -> bool {
    workspace::away_or_saving(s) || workspace::busy(s) || tools::any_active(s)
}

fn answer(s: &State, session: &Session, kind: FrameKind, result: ReloadResult) -> (i32, Option<pb::FrameInfo>) {
    session.link.update(kind, |frame| describe(s, kind, frame));
    (result as i32, session.link.frame(kind))
}

impl Shelf {
    pub fn kind_of(&self, s: &State, kind: i32, path: &str) -> Option<FrameKind> {
        EDITORS.into_iter().find(|editor| if path.is_empty() { *editor as i32 == kind } else { document(s, *editor).is_some_and(|file| file == Path::new(path)) })
    }

    fn accept(&mut self, s: &State, kind: FrameKind) {
        let file = document(s, kind);
        self.0[usize::from(kind == EDITORS[1])] = file.map(|file| Seen { version: version(&file), file, pending: None });
    }

    fn reload_now(&mut self, s: &mut State, session: &Session, kind: FrameKind) -> Answer<()> {
        if s.engine.as_ref().is_none_or(Engine::drafting) || workspace::away_or_saving(s) {
            return Err(status(ApiStatusCode::AsBusy, "a job is using the design"));
        }
        let file = document(s, kind).ok_or_else(|| bad_request("this frame has no document to reload"))?;
        if !std::fs::read(&file).is_ok_and(|text| complete_sexpr(&text)) {
            return Err(bad_request(format!("the reload failed: {} cannot be read", file.display())));
        }
        read_again(s, kind, on_screen(s, kind))?;
        self.accept(s, kind);
        session.link.update(kind, |frame| describe(s, kind, frame));
        session.link.post(EventType::EtDocumentReloaded, session.link.frame(kind), file.display().to_string());
        Ok(())
    }

    pub fn poll(&mut self, s: &mut State, session: &Session, now: f64) -> bool {
        let mut changed = false;
        for (at, kind) in EDITORS.into_iter().enumerate() {
            let Some(file) = document(s, kind).filter(|_| session.link.frame(kind).is_some()) else {
                self.0[at] = None;
                continue;
            };
            let Some(seen) = self.0[at].as_mut().filter(|seen| seen.file == file) else {
                self.accept(s, kind);
                continue;
            };
            let Some(version) = version(&file).filter(|version| seen.version != Some(*version)) else {
                seen.pending = None;
                continue;
            };
            let since = seen.pending.filter(|(pending, _)| *pending == version).map_or(now, |(_, since)| since);
            seen.pending = Some((version, since));
            if now - since < QUIET || busy(s) {
                continue;
            }
            if s.engine.as_ref().is_some_and(|engine| engine.wrote(&file)) {
                self.accept(s, kind);
                continue;
            }
            if !std::fs::read(&file).is_ok_and(|text| complete_sexpr(&text)) {
                seen.pending = Some((version, now));
                continue;
            }
            changed = true;
            if modified(s, kind) {
                self.accept(s, kind);
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                s.say(Kind::Info, "This file changed on disk", format!("{name} was not reloaded, because the editor has unsaved changes."));
                session.link.post(EventType::EtReloadConflict, session.link.frame(kind), file.display().to_string());
            } else if let Err(error) = self.reload_now(s, session, kind) {
                self.accept(s, kind);
                s.say(Kind::LoadFailed, "Changed on disk, not reloaded", error.error_message);
            }
        }
        changed
    }

    pub fn reload(&mut self, s: &mut State, session: &Session, kind: FrameKind, mode: ReloadMode) -> Answer<pb::ReloadDocumentResponse> {
        let file = document(s, kind).ok_or_else(|| bad_request("no frame has that document"))?;
        let unsaved = modified(s, kind);
        let known = self.0.iter().flatten().find(|seen| seen.file == file).and_then(|seen| seen.version);
        let result = if unsaved && mode == ReloadMode::RmIfClean {
            ReloadResult::RrConflict
        } else if !unsaved && known.is_some() && known == version(&file) {
            ReloadResult::RrUnchanged
        } else {
            self.reload_now(s, session, kind)?;
            ReloadResult::RrReloaded
        };
        let (result, frame) = answer(s, session, kind, result);
        Ok(pb::ReloadDocumentResponse { result, frame })
    }

    pub fn resolve(&mut self, s: &mut State, session: &Session, kind: FrameKind, choice: ConflictChoice) -> Answer<pb::ResolveConflictResponse> {
        let result = match choice {
            ConflictChoice::CcUnknown => return Err(bad_request("choice must be CC_KEEP or CC_RELOAD")),
            ConflictChoice::CcReload => {
                self.reload_now(s, session, kind)?;
                ReloadResult::RrReloaded
            }
            ConflictChoice::CcKeep => {
                if let (Some(engine), Some(file)) = (s.engine.as_ref(), document(s, kind)) {
                    engine.accept_disk_change(&file);
                }
                self.accept(s, kind);
                ReloadResult::RrUnchanged
            }
        };
        let (result, frame) = answer(s, session, kind, result);
        Ok(pb::ResolveConflictResponse { result, frame })
    }
}
