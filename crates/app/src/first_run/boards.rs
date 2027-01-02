use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use kelvin_app::canvas::fit_scale;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board as PcbBoard;
use kelvin_engine::project::carry_over::Found;
use kelvin_engine::settings::layer_ids::{LAYER_ANCHOR, LAYER_CURSOR, LAYER_DRAWINGSHEET, LAYER_DRAWINGSHEET_PAGE1, LAYER_DRAWINGSHEET_PAGEN, LAYER_PAGE_LIMITS, LAYER_POINTS, LAYER_RATSNEST};
use kelvin_render::fit_margin_px;
use kelvin_render::pcb::{BoardScene, Inputs, ViewOptions, Visibility};
use rune::{Pixels, Waker};

use crate::project_manager::plate;
use crate::project_manager::welcome::edited;
use crate::shell::open::Opening;
use crate::shell::{BOARD, State};

pub const SHOWN: usize = 5;
pub const TRAY: [f32; 2] = [104.0, 66.0];
const TRAY_ROOM: [f32; 2] = [92.0, 54.0];
const TRAY_MARGIN: f32 = 2.0;
const PADDING: [f64; 2] = [72.0, 56.0];

pub struct Thumb {
    pub pixels: Pixels,
    pub size: [f32; 2],
    pub facts: plate::Facts,
}

pub enum Plate {
    Drawing,
    Shown(Thumb),
    Missing,
    Denied,
}

pub enum Source {
    Demo,
    User(String),
}

pub struct Board {
    pub project: PathBuf,
    pub name: String,
    pub plate: Plate,
    pub source: Source,
}

impl Board {
    pub fn new(project: PathBuf) -> Board {
        let words = edited(&project.with_extension("kicad_pcb")).to_lowercase();
        let edited = match words.as_str() {
            "" => String::new(),
            _ => format!("edited {words}"),
        };
        Self::from_source(project, Source::User(edited))
    }

    pub fn demo(project: PathBuf) -> Board {
        Self::from_source(project, Source::Demo)
    }

    fn from_source(project: PathBuf, source: Source) -> Board {
        let name = project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        Board { project, name, plate: Plate::Drawing, source }
    }

    fn board_file(&self) -> PathBuf {
        self.project.with_extension("kicad_pcb")
    }
}

pub fn of(found: &Found) -> Vec<Board> {
    found.recent.present.iter().filter(|project| project.with_extension("kicad_pcb").is_file()).take(SHOWN).cloned().map(Board::new).collect()
}

fn plate_of(board_file: &Path, closed: Option<&std::sync::RwLock<bool>>) -> Plate {
    if std::fs::File::open(board_file).is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied) {
        return Plate::Denied;
    }
    let Some(picture) = plate::draw(board_file, TRAY_ROOM, TRAY_MARGIN, closed) else { return Plate::Missing };
    let pixels = Pixels::new();
    let size = picture.size.map(|side| side as f32 / plate::SCALE);
    pixels.set(picture.size[0], picture.size[1], picture.rgba);
    Plate::Shown(Thumb { pixels, size, facts: picture.facts })
}

#[derive(Default)]
pub struct Thumbs {
    asked: bool,
    drawn: Option<Receiver<(PathBuf, Plate)>>,
}

impl Thumbs {
    pub fn poll(&mut self, boards: &mut [Board], waker: Option<Waker>, closed: &std::sync::Arc<std::sync::RwLock<bool>>) -> bool {
        if !self.asked {
            let Some(waker) = waker else { return false };
            self.asked = true;
            let (send, drawn) = channel();
            self.drawn = Some(drawn);
            for board in boards.iter_mut().filter(|board| matches!(board.plate, Plate::Drawing)) {
                let (send, waker, file, project) = (send.clone(), waker.clone(), board.board_file(), board.project.clone());
                let closed = closed.clone();
                let spawned = rune::task::spawn("kelvin-first-run-picture", move || {
                    let _ = send.send((project, plate_of(&file, Some(&closed))));
                    waker();
                });
                if spawned.is_err() {
                    board.plate = Plate::Missing;
                }
            }
            return false;
        }
        let Some(drawn) = &self.drawn else { return false };
        let arrived: Vec<(PathBuf, Plate)> = drawn.try_iter().collect();
        let changed = !arrived.is_empty();
        for (project, plate) in arrived {
            if let Some(board) = boards.iter_mut().find(|board| board.project == project) {
                board.plate = plate;
            }
        }
        changed
    }

    pub fn draw_now(boards: &mut [Board]) {
        for board in boards {
            board.plate = plate_of(&board.board_file(), None);
        }
    }
}

type Loaded = (PcbBoard, V2, V2);

#[derive(Default)]
pub struct Preview {
    asked: Option<PathBuf>,
    pub shown: Option<PathBuf>,
    loading: Option<Receiver<(PathBuf, Option<Loaded>)>>,
}

fn show(s: &mut State, (board, low, high): Loaded) {
    let visibility = Visibility { hidden_elements: [LAYER_RATSNEST, LAYER_ANCHOR, LAYER_CURSOR, LAYER_POINTS, LAYER_DRAWINGSHEET, LAYER_DRAWINGSHEET_PAGE1, LAYER_DRAWINGSHEET_PAGEN, LAYER_PAGE_LIMITS].into_iter().collect(), ..Visibility::all() };
    let options = ViewOptions { visibility, palette: s.ui.layer_colors.board(s.theme.c.appearance), display: s.board_display_options(), theme: s.board_theme(), ..ViewOptions::default() };
    let canvas = &mut s.canvases[BOARD];
    let viewport = canvas.viewport();
    let scale = if viewport[0] > 0.0 { fit_scale(low, high, viewport, fit_margin_px(viewport)) } else { 1e-5 };
    canvas.scene = BoardScene::build(&board, &Inputs::default(), options, scale).scene;
    let [side, above] = PADDING.map(|padding| (padding - fit_margin_px(viewport)).max(0.0));
    canvas.fit(low, high, [side, above, side, above]);
}

fn wanted(s: &State) -> Option<PathBuf> {
    let open = s.first_run.as_ref()?;
    matches!(s.opening, Opening::Empty).then(|| open.board().map(Board::board_file))?
}

pub fn show_now(s: &mut State) {
    let Some(file) = s.first_run.as_ref().and_then(|open| open.board().map(Board::board_file)) else { return };
    let Some(loaded) = plate::load(&file) else { return };
    show(s, loaded);
    if let Some(open) = s.first_run.as_mut() {
        open.preview.asked = Some(file.clone());
        open.preview.shown = Some(file);
    }
}

pub fn poll_preview(s: &mut State, waker: Option<Waker>) -> bool {
    let want = wanted(s);
    let Some(open) = s.first_run.as_mut() else { return false };
    if want.is_some()
        && want != open.preview.asked
        && let (Some(file), Some(waker)) = (want, waker)
    {
        open.preview.asked = Some(file.clone());
        let (send, loading) = channel();
        open.preview.loading = Some(loading);
        let spawned = rune::task::spawn("kelvin-first-run-board", move || {
            let loaded = plate::load(&file);
            let _ = send.send((file, loaded));
            waker();
        });
        if spawned.is_err() {
            open.preview.loading = None;
        }
        return true;
    }
    let Some((file, loaded)) = open.preview.loading.as_ref().and_then(|loading| loading.try_recv().ok()) else { return false };
    open.preview.loading = None;
    open.preview.shown = Some(file);
    if let Some(loaded) = loaded {
        show(s, loaded);
    }
    true
}
