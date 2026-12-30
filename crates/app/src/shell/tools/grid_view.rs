// Port of KiCad 10.0.8 common/gal/opengl/opengl_gal.cpp (OPENGL_GAL::DrawGrid) and include/gal/graphics_abstraction_layer.h (GetVisibleGridSize): the grid of the editor as dots, lines or small crosses, every tenth line heavier; a grid too fine for the minimum spacing steps up by ten.

use kelvin_engine::geom::V2;
use kelvin_engine::settings::app_settings::{GridSettings, WindowSettings};
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::gerbview_settings::new_gerbview_settings;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::settings::symbol_editor_settings::new_symbol_editor_settings;
use kelvin_render::Turn;
use rune::{El, LineCap, Shape, canvas, el, memo};

use super::editor_of;
use crate::shell::grid_slot;
use crate::dialogs::save_app_settings;
use crate::shell::{GERBER, State, View};

const GERBER_NM_PER_IU: f64 = 10.0;

pub fn frame(s: &State) -> (usize, f64, V2) {
    frame_of(s, s.ui.view)
}

fn frame_of(s: &State, view: View) -> (usize, f64, V2) {
    match view {
        View::Gerber => (GERBER, GERBER_NM_PER_IU, V2::ZERO),
        _ => {
            let ed = editor_of(view);
            (ed.canvas(), ed.nm_per_iu(), ed.grid_origin(s))
        }
    }
}

const TICK: i64 = 10;
const MAX_MARKS: i64 = 40_000;
const STYLE_LINES: i32 = 1;
const STYLE_CROSSES: i32 = 2;

pub fn window(s: &State) -> Option<&WindowSettings> {
    window_of(s, s.ui.view)
}

fn window_of(s: &State, view: View) -> Option<&WindowSettings> {
    match view {
        View::Board => Some(&s.ui.pcbnew.base.window.inner),
        View::Footprint => Some(&s.ui.footprint_editor.base.window.inner),
        View::Schematic => Some(&s.ui.eeschema.base.window.inner),
        View::Symbol => Some(&s.ui.symbol_editor.base.window.inner),
        View::Gerber => Some(&s.gerbview.settings.base.window.inner),
        View::Board3d => None,
    }
}

pub fn window_mut(s: &mut State) -> Option<&mut WindowSettings> {
    match s.ui.view {
        View::Board => Some(&mut s.ui.pcbnew.base.window.inner),
        View::Footprint => Some(&mut s.ui.footprint_editor.base.window.inner),
        View::Schematic => Some(&mut s.ui.eeschema.base.window.inner),
        View::Symbol => Some(&mut s.ui.symbol_editor.base.window.inner),
        View::Gerber => Some(&mut s.gerbview.settings.base.window.inner),
        View::Board3d => None,
    }
}

pub fn save_window(s: &State) {
    match s.ui.view {
        View::Board => save_app_settings(new_pcbnew_settings, &s.ui.pcbnew),
        View::Footprint => save_app_settings(new_footprint_editor_settings, &s.ui.footprint_editor),
        View::Schematic => save_app_settings(new_eeschema_settings, &s.ui.eeschema),
        View::Symbol => save_app_settings(new_symbol_editor_settings, &s.ui.symbol_editor),
        View::Gerber => save_app_settings(new_gerbview_settings, &s.gerbview.settings),
        View::Board3d => {}
    }
}

pub fn shown(s: &State) -> bool {
    window(s).is_some_and(|window| window.grid.show)
}

pub fn snapping(s: &State) -> bool {
    window(s).is_none_or(|window| match window.grid.snap {
        0 => true,
        1 => window.grid.show,
        _ => false,
    })
}

pub fn toggle(s: &mut State) {
    if let Some(window) = window_mut(s) {
        window.grid.show ^= true;
        save_window(s);
    }
}

pub fn overridden(s: &State) -> bool {
    window(s).is_some_and(|window| window.grid.overrides_enabled)
}

pub fn toggle_overrides(s: &mut State) {
    if let Some(window) = window_mut(s) {
        window.grid.overrides_enabled ^= true;
        save_window(s);
    }
}

pub fn view(s: &State) -> Option<El> {
    view_of(s, s.ui.view)
}

pub fn view_of(s: &State, view: View) -> Option<El> {
    let settings = &window_of(s, view).filter(|window| window.grid.show)?.grid;
    let (index, nm_per_iu, origin) = frame_of(s, view);
    let canvas = &s.canvases[index];
    let viewport = canvas.viewport();
    if viewport[0] <= 0.0 {
        return None;
    }
    let slot = grid_slot(view);
    let grid_nm = s.ui.grids[slot].get(s.ui.grid[slot]).copied().unwrap_or(0);
    if grid_nm <= 0 {
        return None;
    }
    let lattice = Lattice {
        viewport, o: canvas.unmirrored_at([0.0; 2]), per: canvas.points_per_nm, turn: canvas.turn(),
        size: grid_nm as f64 / nm_per_iu, origin: (f64::from(origin.x), f64::from(origin.y)),
    };
    paint(settings, &lattice, s.theme.c.ink.alpha(0.28))
}

pub struct Lattice {
    pub viewport: [f64; 2],
    pub o: [f64; 2],
    pub per: f64,
    pub turn: Turn,
    pub size: f64,
    pub origin: (f64, f64),
}

pub fn paint(settings: &GridSettings, lattice: &Lattice, color: rune::Color) -> Option<El> {
    let Lattice { viewport, o, per, turn, size, origin: (ox, oy) } = *lattice;
    if per <= 0.0 {
        return None;
    }
    let mut step = size.max(100.0);
    let threshold = settings.min_spacing * if settings.style == STYLE_CROSSES { 2.0 } else { 1.0 };
    while step * per <= threshold {
        step *= TICK as f64;
    }
    let [width, height] = viewport;
    let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]].map(|[x, y]| {
        let [x, y] = turn.undo([x - o[0], y - o[1]]);
        [(x / per - ox) / step, (y / per - oy) / step]
    });
    let range = |axis: usize| {
        let (least, most) = corners.into_iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), at| (least.min(at[axis]), most.max(at[axis])));
        (least.floor() as i64 - 1, most.ceil() as i64 + 1)
    };
    let ((i0, i1), (j0, j1)) = (range(0), range(1));
    let turned = turn != Turn::NONE;
    if (i1 - i0 + 1) * (j1 - j0 + 1) > if turned { 2 * MAX_MARKS } else { MAX_MARKS } {
        return None;
    }
    let at = |i: i64, j: i64| {
        let [x, y] = turn.apply([(i as f64 * step + ox) * per, (j as f64 * step + oy) * per]);
        [(o[0] + x) as f32, (o[1] + y) as f32]
    };
    let width = settings.line_width.max(1.0) as f32;
    let version = ([step, ox, oy, per, turn.cos, turn.sin, viewport[0], viewport[1], o[0], o[1]].map(f64::to_bits), [width, color.r, color.g, color.b, color.a].map(f32::to_bits), [i0, i1, j0, j1], settings.style);
    Some(memo("grid", version, || {
        let grid = marks(settings.style, at, lattice, (i0, i1), (j0, j1), width, color);
        if turned { el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_rounded(0.0).inert().child(grid) } else { grid }
    }))
}

fn marks(style: i32, at: impl Fn(i64, i64) -> [f32; 2], lattice: &Lattice, (i0, i1): (i64, i64), (j0, j1): (i64, i64), width: f32, color: rune::Color) -> El {
    let room = (lattice.turn != Turn::NONE).then(|| lattice.viewport.map(|side| side as f32));
    let seen = |[x, y]: [f32; 2]| room.is_none_or(|[width, height]| x > -8.0 && y > -8.0 && x < width + 8.0 && y < height + 8.0);
    let heavy = |on: bool| if on { width * 2.0 } else { width };
    let mut shape = Shape::new();
    match style {
        STYLE_LINES => {
            for j in j0..=j1 {
                shape = shape.line(at(i0, j), at(i1, j), heavy(j % TICK == 0), LineCap::Butt, color);
            }
            for i in i0..=i1 {
                shape = shape.line(at(i, j0), at(i, j1), heavy(i % TICK == 0), LineCap::Butt, color);
            }
        }
        STYLE_CROSSES => {
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let [px, py] = at(i, j);
                    if !seen([px, py]) {
                        continue;
                    }
                    let w = heavy(i % TICK == 0 && j % TICK == 0);
                    let [x, y] = lattice.turn.apply([f64::from(2.0 * w), 0.0]).map(|v| v as f32);
                    shape = shape.line([px - x, py - y], [px + x, py + y], w, LineCap::Butt, color).line([px + y, py - x], [px - y, py + x], w, LineCap::Butt, color);
                }
            }
        }
        _ => {
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let p = at(i, j);
                    if !seen(p) {
                        continue;
                    }
                    shape = shape.line(p, [p[0] + 0.01, p[1]], heavy(i % TICK == 0 && j % TICK == 0), LineCap::Round, color);
                }
            }
        }
    }
    canvas(shape).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}
