use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use kelvin_app::canvas::{GpuParts, Prepared};
use kelvin_engine::core::Engine;
use kelvin_engine::core::listing::board_layers;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::eeschema_settings::EeschemaSettings;
use kelvin_render::Scene;
use kelvin_render::pcb::{Palette, ViewOptions, Visibility};
use rune::Waker;

use super::first_picture::Lookup;
use super::layers_panel::Appearance;
use super::model::{Document, LayerId, LayerRow, layer_rows, layer_rows_of};
use super::ratsnest::Rules;
use super::pcb::{Connected, Pcb, board_page_sheet, board_page_source, spawn_connectivity, visible_layers};
use super::sheets::Sheets;

pub struct Opened {
    pub appearance: crate::theme::Appearance,
    pub engine: Engine,
    pub requested_view: Option<super::View>,
    pub as_opened: crate::autosave::AsOpened,
    pub sheets: Option<Sheets>,
    pub sheet_scene: Option<Scene>,
    pub pcb: Option<(Pcb, Scene)>,
    pub connecting: Option<Receiver<Connected>>,
    pub connected: bool,
    pub doc: Document,
    pub doc_board: Option<std::sync::Arc<kelvin_engine::pcb::board::Board>>,
    pub net_classes: Option<super::model::NetClassCache>,
    pub board_ready: Option<Prepared>,
    pub sheet_ready: Option<Prepared>,
    pub parse_ms: f64,
    pub scene_ms: f64,
    pub board_ms: f64,
}

pub enum Opening {
    Empty,
    Loading { path: PathBuf, result: Receiver<Result<Opened, String>>, gpu: Option<Sender<GpuParts>>, picture: Lookup, clock: Clock },
    Failed { path: PathBuf, message: String },
    Ready,
}

pub enum Clock {
    Running { since: f64, tenths: u64 },
    Staged(f64),
}

impl Clock {
    pub fn started(since: f64) -> Self {
        Self::Running { since, tenths: 0 }
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        match self {
            Self::Running { since, .. } => now - since,
            Self::Staged(seconds) => *seconds,
        }
    }

    pub fn tick(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let Self::Running { since, tenths } = self else { return false };
        let elapsed = now - *since;
        if elapsed < 1.0 {
            tx.wake_at(*since + 1.0);
            return false;
        }
        let next = (elapsed * 10.0) as u64;
        tx.wake_at(*since + (next + 1) as f64 / 10.0);
        std::mem::replace(tenths, next) != next
    }
}

impl super::State {
    pub fn reopen(&mut self) {
        self.finish_saving();
        let Some(engine) = self.engine.as_ref() else { return };
        let file = super::workspace::opened_file(self).unwrap_or_else(|| engine.design().file(kelvin_engine::core::DocId::DrawingSheet).to_path_buf());
        crate::project_manager::demo::reopen(self, file, Self::reload_file);
    }

    fn reload_file(&mut self, file: PathBuf) {
        super::workspace::shared::forget(self);
        match self.waker.clone() {
            Some(waker) if !rune::is_headless() => self.opening = spawn(file, self.look(), waker, self.ui.now),
            _ => match open(&file, self.look(), None) {
                Ok(opened) => self.install(opened),
                Err(message) => self.opening = Opening::Failed { path: file, message },
            },
        }
    }
}

enum BoardScene {
    Started(JoinHandle<(Pcb, Scene)>),
    Later(ViewOptions),
}

pub struct Look {
    pub appearance: crate::theme::Appearance,
    pub sheet_colors: Vec<(i32, Color4d)>,
    pub palette: Palette,
    pub theme: Option<super::layers_panel::colors::Theme>,
    pub viewport: [f64; 2],
    pub eeschema: EeschemaSettings,
    pub display: kelvin_render::pcb::DisplayOptions,
    pub hi_contrast_factor: f64,
    pub ratsnest_global: bool,
    pub ratsnest_curved: bool,
}

pub fn project_file(arg: &Path) -> Result<PathBuf, String> {
    if !arg.is_dir() {
        return Ok(arg.to_path_buf());
    }
    let entries = std::fs::read_dir(arg).map_err(|error| format!("{}: {error}", arg.display()))?;
    let mut projects: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| kelvin_engine::vcs::is_project_file(p)).collect();
    projects.sort();
    projects.into_iter().next().ok_or_else(|| format!("{} holds no .kicad_pro file", arg.display()))
}

pub fn open(path: &Path, look: Look, waker: Option<Waker>) -> Result<Opened, String> {
    open_on(path, look, waker, None)
}

fn open_on(path: &Path, look: Look, waker: Option<Waker>, gpu: Option<Receiver<GpuParts>>) -> Result<Opened, String> {
    kelvin_engine::trace::mark("open_on: start");
    let started = Instant::now();
    let in_the_app = waker.is_some();
    let (board_renderer, sheet_renderer) = match gpu {
        Some(parts) => {
            let ((board_send, board_renderer), (sheet_send, sheet_renderer)) = (channel(), channel());
            std::thread::Builder::new()
                .name("kelvin-open-gpu".into())
                .spawn(move || {
                    let Ok(parts) = parts.recv() else { return };
                    kelvin_engine::trace::mark("gpu thread: parts received");
                    let _ = board_send.send((parts.clone(), parts.renderer()));
                    kelvin_engine::trace::mark("gpu thread: board renderer made");
                    let _ = sheet_send.send((parts.clone(), parts.renderer()));
                    kelvin_engine::trace::mark("gpu thread: sheet renderer made");
                })
                .expect("the renderer thread starts");
            (Some(board_renderer), Some(sheet_renderer))
        }
        None => (None, None),
    };
    let file = project_file(path)?;
    let Look { appearance, sheet_colors, palette, theme, viewport, eeschema, display, hi_contrast_factor, ratsnest_global, ratsnest_curved } = look;
    let base = ViewOptions { palette, theme, display, hi_contrast_factor, ..ViewOptions::default() };
    let board_view = |(layers, active_layer): (Vec<LayerRow>, LayerId), drawing_sheet, file_name| ViewOptions {
        visibility: Visibility { layers: visible_layers(&layers), ..Visibility::all() },
        active_layer: i32::from(active_layer.0),
        drawing_sheet,
        file_name,
        ..base.clone()
    };
    let (engine, early) = Engine::open_with(&file, |early| {
        let scene = early.board.map(|(file, board)| {
            let view = board_view(layer_rows_of(&board_layers(&board, early.project)), board_page_sheet(early.project), file.to_string_lossy().into_owned());
            let seen = board.clone();
            let scene = std::thread::Builder::new()
                .name("kelvin-board-scene".into())
                .spawn(move || {
                    kelvin_engine::trace::mark("board scene: start");
                    let made = Pcb::opened(&board, view, viewport);
                    kelvin_engine::trace::mark("board scene: built");
                    made
                })
                .expect("the board scene thread starts");
            (seen, scene)
        });
        let sheets = early.schematic.map(|schematic| Sheets::new(schematic, early.project));
        (scene, sheets)
    })
    .map_err(|error| error.to_string())?;
    kelvin_engine::trace::mark("open_on: engine opened");
    let (early_scene, early_sheets) = early.unwrap_or((None, None));
    let mut as_opened = crate::autosave::as_opened(&engine, in_the_app);
    engine.prepare_board_lookups_later();
    let built = engine.design().board.as_ref().zip(engine.design().connectivity());
    kelvin_engine::trace::mark("open_on: connectivity ready");
    let connecting = match built {
        Some(_) => None,
        None => engine.design().board.as_ref().map(|(_, board)| spawn_connectivity(board.clone(), waker)),
    };
    let connected = built.is_some();
    let rules = Rules { global: ratsnest_global, mode: Appearance::from_engine(&engine).ratsnest_mode, curved: ratsnest_curved };
    let parse_ms = started.elapsed().as_secs_f64() * 1000.0;
    let board = engine.design().board.as_ref().map(|(_, board)| match early_scene {
        Some((seen, scene)) if Arc::ptr_eq(&seen, board) => (board, BoardScene::Started(scene)),
        _ => {
            let (drawing_sheet, file_name) = board_page_source(&engine);
            (board, BoardScene::Later(board_view(layer_rows(&engine), drawing_sheet, file_name)))
        }
    });
    let (board_side, (sheets, doc, net_classes, sheet_scene, sheet_ready, scene_ms)) = std::thread::scope(|s| {
        let board_side = s.spawn(move || {
            let started = Instant::now();
            let mut pcb = board.map(|(board, scene)| {
                let (connected, (mut pcb, mut scene)) = std::thread::scope(|inner| {
                    let connected = built.map(|(_, connectivity)| inner.spawn(|| Connected::from_connectivity(&board, connectivity)));
                    let made = match scene {
                        BoardScene::Later(view) => Pcb::opened(&board, view, viewport),
                        BoardScene::Started(early) => early.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                    };
                    (connected.map(|connected| connected.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))), made)
                });
                kelvin_engine::trace::mark("open_on: scene joined");
                if let Some(connected) = connected {
                    pcb.set_ratsnest_rules(&mut scene, rules);
                    pcb.connect(&mut scene, &board, connected);
                }
                kelvin_engine::trace::mark("open_on: connected");
                (pcb, scene)
            });
            let board_ms = started.elapsed().as_secs_f64() * 1000.0;
            let board_ready = pcb.as_mut().and_then(|(_, scene)| {
                let indexed = scene.clone();
                std::thread::scope(|inner| {
                    let indexed = inner.spawn(move || {
                        indexed.build_hit_index();
                        indexed
                    });
                    kelvin_engine::trace::mark("open_on: waiting for renderer");
                    let ready = board_renderer.and_then(|made| made.recv().ok()).map(|(parts, renderer)| parts.uploaded(renderer, scene));
                    kelvin_engine::trace::mark("open_on: uploaded");
                    scene.adopt_hit_index(indexed.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
                    ready
                })
            });
            (pcb, board_ready, board_ms)
        });
        let started = Instant::now();
        let mut sheets = early_sheets.or_else(|| engine.design().schematic.as_ref().map(|schematic| Sheets::new(schematic, engine.project.as_ref())));
        let mut net_classes = None;
        let doc = Document::from_engine_keeping(&engine, &sheets.as_ref().map(|s| s.entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>()).unwrap_or_default(), None, None, &mut net_classes);
        let sheet_scene = match (engine.design().schematic.as_ref(), sheets.as_mut()) {
            (Some(_), Some(sheets)) => Some(sheets.build(engine.design(), sheet_colors, &eeschema)),
            _ => None,
        };
        let scene_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut sheet_scene = sheet_scene;
        let sheet_ready = sheet_scene.as_mut().zip(sheet_renderer.and_then(|made| made.recv().ok())).map(|(scene, (parts, renderer))| parts.uploaded(renderer, scene));
        (board_side.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)), (sheets, doc, net_classes, sheet_scene, sheet_ready, scene_ms))
    });
    let (pcb, board_ready, board_ms) = board_side;
    let doc_board = engine.design().board_snapshot();
    as_opened.wait_until_read();
    kelvin_engine::trace::mark("open_on: done");
    let requested_view = path.extension().and_then(|ext| {
        if ext.eq_ignore_ascii_case("kicad_sch") {
            Some(super::View::Schematic)
        } else if ext.eq_ignore_ascii_case("kicad_pcb") {
            Some(super::View::Board)
        } else {
            None
        }
    });
    Ok(Opened { appearance, engine, requested_view, as_opened, sheets, sheet_scene, pcb, connecting, connected, doc, doc_board, net_classes, board_ready, sheet_ready, parse_ms, scene_ms, board_ms })
}

pub fn spawn(path: PathBuf, look: Look, waker: Waker, since: f64) -> Opening {
    let (send, result) = channel();
    let (gpu, parts) = channel();
    let from = path.clone();
    let picture = Lookup::start(&path, &look, waker.clone());
    std::thread::Builder::new()
        .name("kelvin-open".into())
        .spawn(move || {
            let _ = send.send(open_on(&from, look, Some(waker.clone()), Some(parts)));
            waker();
        })
        .expect("the open thread starts");
    Opening::Loading { path, result, gpu: Some(gpu), picture, clock: Clock::started(since) }
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
