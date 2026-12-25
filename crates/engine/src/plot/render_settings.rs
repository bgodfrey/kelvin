// Port of KiCad 10.0.8 common/render_settings.cpp and include/render_settings.h (the state that plotting reads).

use std::collections::BTreeMap;

use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::{LAYER_GLOBLABEL, LAYER_INTERSHEET_REFS};

const CORRECTION: f64 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct RenderSettings {
    pub layer_colors: BTreeMap<i32, Color4d>,
    pub background_color: Color4d,
    pub layer_name: String,
    pub drawing_sheet_line_width: f32,
    pub default_pen_width: i32,
    pub min_pen_width: i32,
    pub dash_length_ratio: f64,
    pub gap_length_ratio: f64,
    pub default_font: String,
    pub is_printing: bool,
    pub print_black_and_white: bool,
}

impl Default for RenderSettings {
    fn default() -> RenderSettings {
        RenderSettings {
            layer_colors: BTreeMap::new(),
            background_color: Color4d::BLACK,
            layer_name: String::new(),
            drawing_sheet_line_width: 100000.0,
            default_pen_width: 0,
            min_pen_width: 0,
            dash_length_ratio: 12.0,
            gap_length_ratio: 3.0,
            default_font: String::new(),
            is_printing: false,
            print_black_and_white: false,
        }
    }
}

impl RenderSettings {
    pub fn dash_length(&self, line_width: i32) -> f64 {
        (self.dash_length_ratio - CORRECTION).max(1.0) * f64::from(line_width)
    }

    pub fn dot_length(&self, line_width: i32) -> f64 {
        (1.0 - CORRECTION).max(0.2) * f64::from(line_width)
    }

    pub fn gap_length(&self, line_width: i32) -> f64 {
        (self.gap_length_ratio + CORRECTION).max(1.0) * f64::from(line_width)
    }

    pub fn layer_color(&self, layer: i32) -> Color4d {
        let layer = if layer == LAYER_INTERSHEET_REFS { LAYER_GLOBLABEL } else { layer };
        self.layer_colors.get(&layer).cloned().unwrap_or(Color4d::BLACK)
    }
}
