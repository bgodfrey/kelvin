// Port of KiCad 10.0.8 common/gal/opengl/opengl_gal.cpp (OPENGL_GAL::blitCursor) and common/gal/graphics_abstraction_layer.cpp (GAL::getCursorColor), include/gal/graphics_abstraction_layer.h (IsCursorEnabled), pcbnew/pcb_painter.h, gerbview/gerbview_painter.h and include/sch_render_settings.h (GetCursorColor): the crosshairs at the snapped pointer in the theme's Cursor colour, small, full-window or at 45 degrees; shown while a tool runs or when Always Show Crosshairs is on, and dimmed by half when only that setting shows them.

use std::sync::OnceLock;

use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::{LAYER_CURSOR, LAYER_SCHEMATIC_CURSOR};
use rune::{Color, El, LineCap, Shape, canvas};

use super::grid_view::{frame, save_window, window, window_mut};
use super::screen;
use crate::shell::layers_panel::colors::Theme;
use crate::shell::look::shown_color;
use crate::shell::{State, View};
use crate::theme::LayerPalette;
use crate::theme::schematic::sheet_colors;

const SMALL_CROSS_SIZE: f32 = 80.0;
const FULLSCREEN_CROSS: i32 = 1;
const FULLSCREEN_DIAGONAL: i32 = 2;

fn settings(s: &State) -> Option<(i32, bool)> {
    let cursor = &window(s)?.cursor;
    Some((cursor.cross_hair_mode, cursor.always_show_cursor))
}

pub fn set_mode(s: &mut State, mode: i32) {
    if let Some(window) = window_mut(s) {
        window.cursor.cross_hair_mode = mode;
        save_window(s);
    }
}

pub fn toggle_always(s: &mut State) {
    if let Some(window) = window_mut(s) {
        window.cursor.always_show_cursor ^= true;
        save_window(s);
    }
}

fn tool_runs(s: &State) -> bool {
    s.tools.active.is_some() || (s.ui.view == View::Gerber && s.gerbview.measure.is_some())
}

pub fn visible(s: &State) -> bool {
    crate::shell::plan::view(s).is_none() && settings(s).is_some_and(|(_, always)| always || tool_runs(s))
}

fn sheet_cursor(s: &State, (palette, user): (LayerPalette, Option<Theme>)) -> Option<Color4d> {
    static DEFAULT: OnceLock<Option<Color4d>> = OnceLock::new();
    static CLASSIC: OnceLock<Option<Color4d>> = OnceLock::new();
    let cached = match palette {
        LayerPalette::Kelvin => return None,
        LayerPalette::User => {
            if let Some(color) = user.as_ref().and_then(|theme| theme.get(&LAYER_SCHEMATIC_CURSOR)) {
                return Some(color.clone());
            }
            &DEFAULT
        }
        LayerPalette::KiCad => &DEFAULT,
        LayerPalette::KiCadClassic => &CLASSIC,
    };
    cached.get_or_init(|| sheet_colors(palette, &s.theme.c, None).into_iter().find(|(layer, _)| *layer == LAYER_SCHEMATIC_CURSOR).map(|(_, color)| color)).clone()
}

fn color(s: &State) -> Color {
    let own = match s.ui.view {
        View::Board => s.pcb.as_ref().map(|pcb| pcb.layer_color(LAYER_CURSOR)),
        View::Footprint => s.footprint_editor.pcb.as_ref().map(|pcb| pcb.layer_color(LAYER_CURSOR)),
        View::Schematic => sheet_cursor(s, (s.ui.layer_colors, s.ui.user_theme.clone())),
        View::Symbol => sheet_cursor(s, s.symbol_palette()),
        View::Gerber => s.gerbview.theme.get(&LAYER_CURSOR).cloned(),
        View::Board3d => None,
    };
    own.filter(|color| *color != Color4d::UNSPECIFIED).map_or(s.theme.c.ink, |own| shown_color(&own))
}

pub fn view(s: &State) -> Option<El> {
    let (mode, _) = settings(s)?;
    if !visible(s) {
        return None;
    }
    let tool_runs = tool_runs(s);
    let viewport = s.canvases[frame(s).0].viewport();
    if s.tour_over_margin(s.ui.pointer?) || s.tour_keyboard_owns() {
        return None;
    }
    let mut p = super::draw_marks::via_target(s).or_else(|| s.tools.snapped.pointer(s).map(|at| screen(s, at)))?;
    if s.ui.view == View::Gerber {
        let [w, h] = viewport.map(|v| v as f32);
        if s.gerbview.flip {
            p[0] = w - p[0];
        }
        if !(0.0..w).contains(&p[0]) || !(0.0..h).contains(&p[1]) {
            return None;
        }
        return Some(rune::el().pin(Some(0.0), Some(0.0), None, None).size(w, h).clip_rounded(0.0)
            .inert().child(paint(mode, viewport, p, color(s), tool_runs)));
    }
    if s.tools.snapped.pointer(s).is_some_and(|at| s.tour_disc_at(at).is_some()) {
        return None;
    }
    Some(paint(mode, viewport, p, color(s), tool_runs))
}

pub fn paint(mode: i32, [width, height]: [f64; 2], [px, py]: [f32; 2], cursor: Color, tool_runs: bool) -> El {
    let color = if tool_runs { cursor } else { cursor.alpha(cursor.a * 0.5) };
    let line = |shape: Shape, a: [f32; 2], b: [f32; 2]| shape.line(a, b, 1.0, LineCap::Butt, color);
    let (w, h) = (width as f32, height as f32);
    let shape = match mode {
        FULLSCREEN_DIAGONAL => {
            let rising = line(Shape::new(), [0.0, py - px], [w, py + w - px]);
            line(rising, [0.0, py + px], [w, py + px - w])
        }
        FULLSCREEN_CROSS => line(line(Shape::new(), [px, 0.0], [px, h]), [0.0, py], [w, py]),
        _ => {
            let half = SMALL_CROSS_SIZE / 2.0;
            line(line(Shape::new(), [px, py - half], [px, py + half]), [px - half, py], [px + half, py])
        }
    };
    canvas(shape).key("cursor").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}
