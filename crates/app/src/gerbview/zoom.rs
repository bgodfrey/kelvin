use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::gerbview_settings::new_gerbview_settings;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::settings::symbol_editor_settings::new_symbol_editor_settings;

use crate::dialogs::app_settings;
use crate::shell::{BOARD, FOOTPRINT, GERBER, SHEET, SYMBOL, State, View};

const SCREEN_DPI: f64 = 91.0;
const MM_PER_INCH: f64 = 25.4;

fn zoom_factor(points_per_unit: f64, iu_per_mm: f64) -> f64 {
    points_per_unit * iu_per_mm * MM_PER_INCH / SCREEN_DPI
}

fn points_per_unit(zoom: f64, iu_per_mm: f64) -> f64 {
    zoom * SCREEN_DPI / (iu_per_mm * MM_PER_INCH)
}

impl State {
    fn zoom_window(&self) -> Option<(usize, f64, Vec<f64>)> {
        Some(match self.ui.view {
            View::Gerber => (GERBER, 1e5, app_settings(new_gerbview_settings).base.window.inner.zoom_factors),
            View::Board => (BOARD, 1e6, app_settings(new_pcbnew_settings).base.window.inner.zoom_factors),
            View::Footprint => (FOOTPRINT, 1e6, app_settings(new_footprint_editor_settings).base.window.inner.zoom_factors),
            View::Schematic => (SHEET, 1e4, app_settings(new_eeschema_settings).base.window.inner.zoom_factors),
            View::Symbol => (SYMBOL, 1e4, app_settings(new_symbol_editor_settings).base.window.inner.zoom_factors),
            View::Board3d => return None,
        })
    }

    pub fn zoom_factors(&self) -> Vec<f64> {
        self.zoom_window().map(|(_, _, factors)| factors).unwrap_or_default()
    }

    pub fn zoom_indicator(&self) -> f64 {
        self.zoom_window().map_or(1.0, |(canvas, iu_per_mm, _)| zoom_factor(self.canvases[canvas].points_per_nm, iu_per_mm))
    }

    pub fn warp_pointer(&mut self, point: [f32; 2]) {
        let window = self.place_pointer(point);
        self.pointer_warp = Some(window);
    }

    pub fn place_pointer(&mut self, point: [f32; 2]) -> [f32; 2] {
        let [offset_x, offset_y] = self.ui.pointer.zip(self.ui.pointer_window).map_or_else(|| crate::shell::frame::canvas_origin(self, self.ui.view.canvas()), |(local, window)| [window[0] - local[0], window[1] - local[1]]);
        let window = [point[0] + offset_x, point[1] + offset_y];
        self.ui.pointer = Some(point);
        self.ui.pointer_window = Some(window);
        window
    }

    pub fn zoom_step_factor(&self, zoom_in: bool) -> f64 {
        let factors = self.zoom_factors();
        let current = self.zoom_indicator();
        let wanted = if zoom_in { current * 1.3 } else { current / 1.3 };
        let index = if zoom_in {
            factors.iter().position(|&factor| factor >= wanted).or(factors.len().checked_sub(1))
        } else {
            factors.iter().rposition(|&factor| factor <= wanted).or(Some(0).filter(|_| !factors.is_empty()))
        };
        index.map_or(wanted / current, |index| factors[index] / current)
    }

    pub fn zoom_preset(&mut self, index: usize) {
        let Some((canvas, iu_per_mm, factors)) = self.zoom_window() else { return };
        let Some(&factor) = factors.get(index) else { return };
        let canvas = &mut self.canvases[canvas];
        canvas.jump_to((canvas.center, points_per_unit(factor, iu_per_mm)));
        if self.ui.view == View::Gerber {
            self.show_gerbers();
        }
    }
}
