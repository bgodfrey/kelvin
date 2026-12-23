// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/api_handler_embed.cpp.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use kelvin_api::embed::Command;
use kelvin_api::kiapi::backplane::embed::{self as pb, CloseMode, EventType, FrameInfo, FrameKind, ThemeMode};
use kelvin_api::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use kelvin_api::server::{bad_request, status};
use kelvin_engine::core::DocId;
use kelvin_engine::kiid::Kiid;
use rune::Tx;

use super::checks::Checking;
use super::comment;
use super::keys::Chord;
use super::markers;
use super::plan;
use super::library;
use super::reload::Watch;
use super::selection::{self, Told};
use super::x11::KINDS;
use super::{SESSION, Session};
use crate::preferences::appearance::Choice;
use crate::shell::open::Opening;
use crate::shell::{State, View, leaving};
use crate::theme::Appearance;

const SAMPLE: f64 = 0.25;
const SETTLED: f64 = 0.25;
const REPLY_SENT: f64 = 0.1;

pub(super) type Answer<T> = Result<T, ApiResponseStatus>;

#[derive(Default)]
pub struct Main {
    ready: bool,
    view: Option<FrameKind>,
    undrawn: Option<(FrameKind, f64)>,
    sampled: f64,
    start_theme: Option<ThemeMode>,
    own_appearance: Option<Choice>,
    quit_at: Option<f64>,
    watch: Watch,
    told: Told,
    plan: plan::Told,
    coedit: kelvin_engine::core::CoEdit,
    pub(super) checking: Checking,
}

fn kind_of(view: View) -> Option<FrameKind> {
    match view {
        View::Board => Some(FrameKind::FkPcb),
        View::Schematic => Some(FrameKind::FkSch),
        View::Board3d => Some(FrameKind::FkPcb3d),
        View::Symbol => Some(FrameKind::FkSymbolEditor),
        View::Footprint => Some(FrameKind::FkFootprintEditor),
        View::Gerber => Some(FrameKind::FkGerbview),
    }
}

fn view_of(kind: FrameKind) -> Option<View> {
    [View::Board, View::Schematic, View::Board3d, View::Symbol, View::Footprint, View::Gerber].into_iter().find(|view| kind_of(*view) == Some(kind))
}

fn shown_kind(s: &State) -> Option<FrameKind> {
    if s.simulator_framed() { Some(FrameKind::FkSimulator) } else { kind_of(s.ui.view) }
}

pub(super) fn known(kind: i32) -> Answer<FrameKind> {
    let kind = FrameKind::try_from(kind).unwrap_or(FrameKind::FkUnknown);
    if KINDS.contains(&kind) { Ok(kind) } else { Err(status(ApiStatusCode::AsUnimplemented, format!("Kelvin does not embed {}", kind.as_str_name()))) }
}

fn window_error(error: impl std::fmt::Display) -> ApiResponseStatus {
    bad_request(format!("the window could not be changed: {error}"))
}

fn sheet_file(s: &State, index: usize) -> Option<&Path> {
    let schematic = s.engine.as_ref()?.design().schematic.as_ref()?;
    Some(&schematic.screens.get(schematic.hierarchy.get(index)?.screen)?.file)
}

fn document(s: &State, kind: FrameKind) -> Option<PathBuf> {
    match kind {
        _ if library::is_library(kind) => library::document(s, kind),
        FrameKind::FkGerbview | FrameKind::FkSimulator => None,
        FrameKind::FkSch => sheet_file(s, s.sheets.as_ref()?.current).map(Path::to_path_buf),
        _ => s.engine.as_ref()?.design().board.as_ref().map(|(path, _)| path.clone()),
    }
}

pub(super) fn modified(s: &State, kind: FrameKind) -> bool {
    if library::is_library(kind) {
        return library::modified(s, kind);
    }
    if kind == FrameKind::FkSimulator {
        return s.simulator_modified();
    }
    s.engine.as_ref().is_some_and(|engine| match kind {
        FrameKind::FkSch => engine.modified().iter().any(|doc| matches!(doc, DocId::Screen(_))),
        FrameKind::FkPcb => engine.modified().contains(&DocId::Board),
        _ => false,
    })
}

fn title(file: &Path, kind: FrameKind) -> String {
    let editor = match kind {
        FrameKind::FkSch => "Schematic Editor",
        FrameKind::FkPcb3d => "3D Viewer",
        _ => "PCB Editor",
    };
    format!("{} \u{2014} {editor}", file.file_stem().unwrap_or_default().to_string_lossy())
}

pub(super) fn describe(s: &State, kind: FrameKind, frame: &mut FrameInfo) {
    let file = document(s, kind).unwrap_or_default();
    if library::is_library(kind) {
        frame.title = library::title(kind).to_owned();
        frame.lib_id = library::lib_id(s, kind);
    } else if kind == FrameKind::FkGerbview {
        frame.title = s.gerber_title();
    } else if kind == FrameKind::FkSimulator {
        frame.title = s.simulator_title();
    } else {
        frame.title = title(&file, kind);
    }
    frame.document = file.display().to_string();
    frame.modified = modified(s, kind);
}

fn open(s: &State, session: &Session, kind: FrameKind) -> Answer<()> {
    if let Opening::Failed { message, .. } = &s.opening {
        return Err(bad_request(message.clone()));
    }
    let needed = if kind == FrameKind::FkSimulator { FrameKind::FkSch } else { kind };
    if !library::is_library(kind) && kind != FrameKind::FkGerbview && document(s, needed).is_none() {
        let what = if needed == FrameKind::FkSch { "schematic" } else { "board" };
        return Err(bad_request(format!("the project has no {what}")));
    }
    if session.link.frame(kind).is_none() {
        let mut frame = FrameInfo { kind: kind as i32, window: session.windows.frame(kind), frame_name: kind.as_str_name().to_owned(), realized: true, ..FrameInfo::default() };
        describe(s, kind, &mut frame);
        if let Err(error) = session.windows.name(&frame) {
            eprintln!("kelvin embed: the window has no name: {error}");
        }
        session.link.open(frame);
    }
    Ok(())
}

fn components(s: &State, references: &[String]) -> (HashSet<Kiid>, Vec<String>, Vec<String>) {
    let (mut ids, mut found, mut missing) = (HashSet::new(), Vec::new(), Vec::new());
    for reference in references {
        let before = ids.len();
        for component in s.doc.components.iter().filter(|component| component.reference == *reference) {
            ids.extend(component.symbols.iter().map(|symbol| symbol.id).chain(component.footprint_id));
        }
        if ids.len() > before { found.push(reference.clone()) } else { missing.push(reference.clone()) }
    }
    (ids, found, missing)
}

impl Main {
    pub fn starting_in(theme: ThemeMode) -> Main {
        Main { start_theme: Some(theme), ..Main::default() }
    }

    fn show(&mut self, s: &mut State, session: &Session, request: &pb::ShowFrame, now: f64) -> Answer<pb::ShowFrameResponse> {
        let kind = known(request.kind)?;
        open(s, session, kind)?;
        let rect = (request.width > 0 && request.height > 0).then_some([request.x, request.y, request.width, request.height]);
        if !request.prewarm {
            self.turn_to(s, kind);
            if kind == FrameKind::FkSch && !request.document.is_empty() {
                let wanted = Path::new(&request.document);
                let sheets = s.sheets.as_ref().map_or(0, |sheets| sheets.entries.len());
                if let Some(index) = (0..sheets).find(|index| sheet_file(s, *index) == Some(wanted)) {
                    s.go_to_sheet(index);
                }
            }
            if library::is_library(kind) {
                library::load(s, kind, &request.item);
                session.link.update(kind, |frame| describe(s, kind, frame));
            } else if !request.item.is_empty() {
                let (ids, _, _) = components(s, std::slice::from_ref(&request.item));
                if !ids.is_empty() {
                    s.select_from_the_host(ids, true);
                }
            }
            session.windows.show(kind, rect, request.focus).map_err(window_error)?;
            session.link.update(kind, |frame| frame.shown = true);
            self.undrawn = Some((kind, now));
        }
        Ok(pb::ShowFrameResponse { frame: session.link.frame(kind), frames: session.link.frames() })
    }

    fn open_gerbers(&mut self, s: &mut State, session: &Session, request: &pb::OpenGerbers, now: f64) -> Answer<pb::OpenGerbersResponse> {
        let kind = FrameKind::FkGerbview;
        open(s, session, kind)?;
        let mut response = pb::OpenGerbersResponse::default();
        for (file, outcome) in request.files.iter().zip(s.open_gerbers_for_the_host(&request.files)) {
            match outcome {
                Ok(()) => response.loaded.push(file.clone()),
                Err(error) => {
                    response.failed.push(file.clone());
                    response.errors.push(error);
                }
            }
        }
        if request.show {
            let (x, y, width, height) = (request.x, request.y, request.width, request.height);
            self.show(s, session, &pb::ShowFrame { kind: kind as i32, x, y, width, height, ..pb::ShowFrame::default() }, now)?;
        }
        session.link.update(kind, |frame| describe(s, kind, frame));
        response.frame = session.link.frame(kind);
        Ok(response)
    }

    fn turn_to(&mut self, s: &mut State, kind: FrameKind) {
        if kind == FrameKind::FkSimulator {
            s.simulator_show_frame();
            self.view = Some(kind);
        } else if let Some(view) = view_of(kind) {
            s.simulator_leave_frame();
            match view {
                View::Board3d => s.show_3d_view(),
                _ if library::is_library(kind) => library::turn_to(s, kind),
                _ => s.set_view(view),
            }
            self.view = Some(kind);
        }
    }

    fn close(&mut self, s: &mut State, session: &Session, request: &pb::Close, now: f64) -> Answer<pb::CloseResponse> {
        let one = if request.window != 0 {
            let frame = session.link.frames().into_iter().find(|frame| frame.window == request.window);
            Some(known(frame.ok_or_else(|| bad_request("no such frame"))?.kind)?)
        } else if request.kind != 0 {
            Some(known(request.kind)?)
        } else {
            None
        };
        let unsaved: Vec<FrameInfo> = [FrameKind::FkPcb, FrameKind::FkSch, FrameKind::FkSymbolEditor, FrameKind::FkFootprintEditor, FrameKind::FkSimulator]
            .into_iter()
            .filter(|kind| one.is_none_or(|one| one == *kind) && modified(s, *kind))
            .map(|kind| {
                let mut frame = session.link.frame(kind).unwrap_or(FrameInfo { kind: kind as i32, ..FrameInfo::default() });
                describe(s, kind, &mut frame);
                frame
            })
            .collect();
        let dirty = !unsaved.is_empty() || (one.is_none() && s.unsaved_work());
        if dirty {
            let names: Vec<&str> = unsaved.iter().map(|frame| if frame.document.is_empty() { frame.title.as_str() } else { frame.document.as_str() }).collect();
            let modified_simulator = one.is_none_or(|one| one == FrameKind::FkSimulator) && s.simulator_modified();
            let library = one.filter(|kind| library::is_library(*kind));
            match (request.mode(), library) {
                (CloseMode::CmFailIfModified, _) => return Err(bad_request(format!("unsaved changes: {}", names.join(", ")))),
                (CloseMode::CmSave, Some(kind)) => library::save(s, kind)?,
                (CloseMode::CmDiscard, Some(kind)) => library::discard(s, kind)?,
                (CloseMode::CmSave, _) if modified_simulator && !save_workbook(s) => return Err(bad_request("the workbook could not be saved")),
                (CloseMode::CmSave | CloseMode::CmDiscard, None) if one == Some(FrameKind::FkSimulator) => {}
                (CloseMode::CmSave, None) if !s.save_now() || s.unsaved_work() => return Err(bad_request("the changes could not be saved")),
                (CloseMode::CmDiscard, None) if one.is_some() => return Err(status(ApiStatusCode::AsUnimplemented, "Kelvin drops unsaved changes only when it closes every editor")),
                (CloseMode::CmSave | CloseMode::CmDiscard, None) => {}
            }
        }
        match one {
            Some(kind) => {
                session.windows.hide(kind).map_err(window_error)?;
                session.link.close(kind);
                if kind == FrameKind::FkSimulator && s.simulator.is_some() {
                    s.close_simulator();
                    self.view = shown_kind(s);
                }
            }
            None => self.quit_at = Some(now + REPLY_SENT),
        }
        Ok(pb::CloseResponse { modified: unsaved, exiting: one.is_none() })
    }

    fn theme(&mut self, s: &mut State, session: &Session, request: &pb::SetTheme) -> pb::SetThemeResponse {
        let own = *self.own_appearance.get_or_insert_with(|| s.appearance_choice());
        let (choice, detail) = match request.mode() {
            ThemeMode::TmLight => (Choice::Light, "light"),
            ThemeMode::TmDark => (Choice::Dark, "dark"),
            ThemeMode::TmKicad => (own, "kicad"),
        };
        s.show_appearance_choice(choice);
        session.link.set_theme(request.mode);
        session.link.post(EventType::EtThemeChanged, None, detail.to_owned());
        let icons = if s.theme.c.appearance == Appearance::Cold { "dark" } else { "light" };
        pb::SetThemeResponse { mode: request.mode, gtk_dark: icons == "dark", icon_theme: icons.to_owned(), ..pb::SetThemeResponse::default() }
    }

    fn command(&mut self, s: &mut State, session: &Session, command: Command, now: f64) -> Vec<u8> {
        let link = &session.link;
        match command {
            Command::OpenGerbers(request) => link.answer(self.open_gerbers(s, session, &request, now)),
            Command::Show(request) => link.answer(self.show(s, session, &request, now)),
            Command::Close(request) => link.answer(self.close(s, session, &request, now)),
            Command::Theme(request) => link.answer(Ok(self.theme(s, session, &request))),
            Command::Hide(request) => link.answer(hide(session, &request)),
            Command::Attach(request) => link.answer(attach(session, &request)),
            Command::ReservedKeys(request) => link.answer(reserve(session, &request)),
            Command::Select(request) => link.answer(selection::select(s, session, &request)),
            Command::Reload(request) => link.answer(self.watch.reload(s, session, &request)),
            Command::Resolve(request) => link.answer(self.watch.resolve(s, session, &request)),
            Command::RunChecks(request) => link.answer(self.checking.run(s, session, &request, now)),
            Command::CancelProgress(request) => link.answer(Ok(self.checking.cancel(&request))),
            Command::GetMarkers(request) => link.answer(markers::list(s, session, &mut self.checking, &request)),
            Command::SetHostMarkers(request) => link.answer(markers::set(s, session, request)),
            Command::ClickMarker(request) => link.answer(markers::click(s, session, &mut self.checking, &request)),
            Command::SelectPlan(request) => link.answer(plan::select(s, &request)),
            Command::Comment(_) => unreachable!("answered by its own thread"),
        }
    }

    fn report_view(&mut self, s: &State, session: &Session) {
        let shown = shown_kind(s);
        if std::mem::replace(&mut self.view, shown) == shown {
            return;
        }
        let Some(kind) = shown.filter(|kind| open(s, session, *kind).is_ok()) else { return };
        session.link.update(kind, |frame| describe(s, kind, frame));
        if session.link.frame(kind).is_some_and(|frame| !frame.shown) {
            session.link.post(EventType::EtShowRequested, session.link.frame(kind), String::new());
        }
        if library::is_library(kind) {
            session.link.post(EventType::EtEditorRequested, session.link.frame(kind), String::new());
        }
    }

    fn sample(&mut self, s: &State, session: &Session, now: f64, tx: &mut Tx) {
        if now - self.sampled < SAMPLE {
            tx.wake_at(self.sampled + SAMPLE);
            return;
        }
        self.sampled = now;
        for frame in session.link.frames() {
            if let Ok(kind) = known(frame.kind) {
                session.link.update(kind, |frame| describe(s, kind, frame));
            }
        }
    }

    fn on_screen(&self, s: &State) -> Option<FrameKind> {
        let (kind, _) = self.undrawn?;
        let drawn = match kind {
            FrameKind::FkPcb => s.board_drawn(),
            _ => true,
        };
        (shown_kind(s) == Some(kind) && s.first_frame && drawn).then_some(kind)
    }

    fn report_drawn(&mut self, s: &State, session: &Session) {
        if let Some(kind) = self.on_screen(s) {
            self.undrawn = None;
            session.link.post(EventType::EtFrameDrawn, session.link.frame(kind), String::new());
        }
    }
}

fn save_workbook(s: &mut State) -> bool {
    s.simulator_save_workbook();
    !s.simulator_modified()
}

fn hide(session: &Session, request: &pb::HideFrame) -> Answer<pb::HideFrameResponse> {
    let frame = session.link.frames().into_iter().find(|frame| if request.window != 0 { frame.window == request.window } else { frame.kind == request.kind });
    let kind = known(frame.ok_or_else(|| bad_request("no such frame"))?.kind)?;
    session.windows.hide(kind).map_err(window_error)?;
    session.link.update(kind, |frame| frame.shown = false);
    Ok(pb::HideFrameResponse { frames: session.link.frames() })
}

fn attach(session: &Session, request: &pb::AttachToParent) -> Answer<pb::AttachToParentResponse> {
    let id = |window: u64| u32::try_from(window).map_err(|_| bad_request("not an X11 window id"));
    session.windows.attach(id(request.window)?, id(request.toplevel)?).map_err(window_error)?;
    let host = session.windows.host();
    session.link.set_host(host);
    if request.scale > 0.0 {
        session.link.set_scale(request.scale);
    }
    Ok(pb::AttachToParentResponse { holder: if host.parent == 0 { 0 } else { host.holder }, frames: session.link.frames() })
}

fn reserve(session: &Session, request: &pb::SetReservedKeys) -> Answer<pb::SetReservedKeysResponse> {
    let chords: Vec<Chord> = request.chords.iter().map(|chord| Chord::parse(chord).ok_or_else(|| bad_request(format!("'{chord}' is not a key chord")))).collect::<Answer<_>>()?;
    let names: Vec<String> = chords.iter().map(|chord| chord.name.clone()).collect();
    session.windows.reserve(chords).map_err(window_error)?;
    session.link.set_reserved_keys(names.clone());
    Ok(pb::SetReservedKeysResponse { chords: names })
}

impl State {
    pub(super) fn select_from_the_host(&mut self, ids: HashSet<Kiid>, zoom: bool) {
        self.set_selection(ids);
        if self.ui.view == View::Schematic {
            self.go_to_selected_sheet();
        }
        if zoom && self.selection_bounds().is_some() {
            self.cross_probe(false);
        }
    }
}

pub fn dress(s: &mut State) {
    let Some(session) = SESSION.get() else { return };
    let mut main = session.main.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(theme) = main.start_theme.take().filter(|theme| *theme != ThemeMode::TmKicad) {
        main.theme(s, session, &pb::SetTheme { mode: theme as i32, ..pb::SetTheme::default() });
    }
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let Some(session) = SESSION.get() else { return false };
    let mut main = session.main.lock().unwrap_or_else(PoisonError::into_inner);
    if main.quit_at.is_some_and(|at| now >= at) {
        main.quit_at = None;
        drop(main);
        leaving::leave_without_asking(s);
        return false;
    }
    if !main.ready && matches!(s.opening, Opening::Ready | Opening::Failed { .. }) {
        main.ready = true;
        main.view = shown_kind(s);
        session.link.set_ready();
    }
    if !main.ready {
        return false;
    }
    main.plan.report(s, &session.link);
    super::coedit::report(s, &main.coedit, &session.link);
    let mut changed = super::holds::apply_waiting(s) | super::agents::poll(s, session, now, tx);
    if !main.watch.reselecting() {
        main.told.report(s, session);
    }
    while let Some(kind) = { session.shown.lock().unwrap_or_else(PoisonError::into_inner).pop_front() } {
        if session.windows.at_home(kind) {
            changed |= shown_kind(s) != Some(kind);
            main.turn_to(s, kind);
        }
    }
    while let Some(asked) = { session.asked.lock().unwrap_or_else(PoisonError::into_inner).pop_front() } {
        changed = true;
        if let Command::Comment(request) = &asked.command {
            comment::answer(s, session, request, asked.reply);
            continue;
        }
        let reply = main.command(s, session, asked.command, now);
        let _ = asked.reply.send(reply);
    }
    changed |= main.watch.poll(s, session, now, tx);
    main.checking.report(s, session, now);
    if changed {
        main.told.is_the_host_s(s);
    }
    main.report_view(s, session);
    main.sample(s, session, now, tx);
    if let Some((_, since)) = main.undrawn {
        if now - since >= SETTLED { main.report_drawn(s, session) } else { tx.wake_at(since + SETTLED) }
    }
    if let Some(at) = main.quit_at {
        tx.wake_at(at);
    }
    changed
}

pub fn reload(s: &mut State) -> bool {
    let Some(session) = SESSION.get() else { return false };
    session.main.lock().unwrap_or_else(PoisonError::into_inner).watch.after_the_dialog(s, session);
    true
}

pub fn drawn(s: &State) {
    if let Some(session) = SESSION.get() {
        session.main.lock().unwrap_or_else(PoisonError::into_inner).report_drawn(s, session);
    }
}
