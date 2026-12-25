// Port of KiCad 10.0.8 eeschema/sch_render_settings.cpp, common/render_settings.cpp and include/render_settings.h (the schematic subset),
// eeschema/schematic_settings.cpp (the drawing values a painter reads) and the eeschema appearance and selection
// settings that eeschema/sch_painter.cpp reads through eeconfig().

use std::collections::HashMap;

use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::sch::format::mils_to_iu;
use kelvin_engine::settings::builtin_color_themes::default_theme;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::eeschema_settings::EeschemaSettings;
use kelvin_engine::settings::layer_ids::*;

pub const DANGLING_SYMBOL_SIZE: i32 = 12;
pub const UNSELECTED_END_SIZE: i32 = 4;
pub const DEFAULT_LINE_WIDTH_MILS: f64 = 6.0;
pub const DEFAULT_WIRE_WIDTH_MILS: f64 = 6.0;
pub const DEFAULT_BUS_WIDTH_MILS: f64 = 12.0;
pub const DEFAULT_NOCONNECT_SIZE: f64 = 48.0;
pub const DEFAULT_TEXT_SIZE: f64 = 50.0;
pub const DEFAULT_TEXT_OFFSET_RATIO: f64 = 0.15;
pub const DEFAULT_LABEL_SIZE_RATIO: f64 = 0.375;
pub const EXCLUDE_FROM_SIMULATION_LINE_WIDTH_MILS: f64 = 25.0;

const HOPOVER_SIZE_MULT_LIST: [f64; 6] = [0.0, 1.7, 4.0, 6.0, 9.0, 12.0];
const JUNCTION_SIZE_MULT_LIST: [f64; 6] = [0.0, 1.7, 4.0, 6.0, 9.0, 12.0];

#[derive(Clone, Debug, PartialEq)]
pub struct SchematicSettings {
    pub default_line_width: i32,
    pub default_text_size: i32,
    pub label_size_ratio: f64,
    pub text_offset_ratio: f64,
    pub pin_symbol_size: i32,
    pub junction_size_choice: usize,
    pub hop_over_size_choice: usize,
    pub dash_length_ratio: f64,
    pub gap_length_ratio: f64,
    pub intersheet_refs_show: bool,
    pub default_wire_width: i32,
    pub default_bus_width: i32,
    pub text_vars: Vec<(String, String)>,
}

impl Default for SchematicSettings {
    fn default() -> SchematicSettings {
        SchematicSettings {
            default_line_width: mils_to_iu(DEFAULT_LINE_WIDTH_MILS),
            default_text_size: mils_to_iu(DEFAULT_TEXT_SIZE),
            label_size_ratio: DEFAULT_LABEL_SIZE_RATIO,
            text_offset_ratio: DEFAULT_TEXT_OFFSET_RATIO,
            pin_symbol_size: mils_to_iu(DEFAULT_TEXT_SIZE / 2.0),
            junction_size_choice: 3,
            hop_over_size_choice: 0,
            dash_length_ratio: 12.0,
            gap_length_ratio: 3.0,
            intersheet_refs_show: false,
            default_wire_width: mils_to_iu(DEFAULT_WIRE_WIDTH_MILS),
            default_bus_width: mils_to_iu(DEFAULT_BUS_WIDTH_MILS),
            text_vars: Vec::new(),
        }
    }
}

impl SchematicSettings {
    pub fn from_project(project: &ProjectFile) -> SchematicSettings {
        let mut settings = SchematicSettings::default();
        let drawing = project.schematic_drawing();
        if let Some(v) = drawing.default_line_thickness {
            settings.default_line_width = mils_to_iu(v);
        }
        if let Some(v) = drawing.default_text_size {
            settings.default_text_size = mils_to_iu(v);
        }
        if let Some(v) = drawing.label_size_ratio {
            settings.label_size_ratio = v.clamp(0.0, 2.0);
        }
        if let Some(v) = drawing.text_offset_ratio {
            settings.text_offset_ratio = v.clamp(0.0, 2.0);
        }
        if let Some(v) = drawing.pin_symbol_size {
            settings.pin_symbol_size = mils_to_iu(v);
        }
        if let Some(v) = drawing.junction_size_choice {
            settings.junction_size_choice = (v.max(0) as usize).min(JUNCTION_SIZE_MULT_LIST.len() - 1);
        }
        if let Some(v) = drawing.hop_over_size_choice {
            settings.hop_over_size_choice = (v.max(0) as usize).min(HOPOVER_SIZE_MULT_LIST.len() - 1);
        }
        if let Some(v) = drawing.dashed_lines_dash_length_ratio {
            settings.dash_length_ratio = v;
        }
        if let Some(v) = drawing.dashed_lines_gap_length_ratio {
            settings.gap_length_ratio = v;
        }
        if let Some(v) = drawing.intersheets_ref_show {
            settings.intersheet_refs_show = v;
        }
        let net_settings = project.net_settings();
        if let Some(default) = net_settings.classes.iter().find(|class| class.is_default()) {
            if let Some(v) = default.wire_width {
                settings.default_wire_width = mils_to_iu(v);
            }
            if let Some(v) = default.bus_width {
                settings.default_bus_width = mils_to_iu(v);
            }
        }
        settings.text_vars = project.text_variables().into_iter().collect();
        settings
    }

    pub fn junction_size(&self) -> i32 {
        let multiplier = JUNCTION_SIZE_MULT_LIST[self.junction_size_choice];
        ((f64::from(self.default_wire_width) * multiplier).round() as i32).max(1)
    }

    pub fn hop_over_scale(&self) -> f64 {
        HOPOVER_SIZE_MULT_LIST[self.hop_over_size_choice]
    }
}

#[derive(Clone, Debug)]
pub struct SchRenderSettings {
    pub layer_colors: HashMap<i32, Color4d>,
    pub override_item_colors: bool,
    pub default_pen_width: i32,
    pub label_size_ratio: f64,
    pub text_offset_ratio: f64,
    pub pin_symbol_size: i32,
    pub dash_length_ratio: f64,
    pub gap_length_ratio: f64,
    pub is_printing: bool,
    pub print_black_and_white: bool,
    pub plotter_black_and_white: bool,
    pub show_unit: i32,
    pub show_body_style: i32,
    pub show_pins_electrical_type: bool,
    pub show_pin_alt_icons: bool,
    pub show_disabled: bool,
    pub show_graphics_disabled: bool,
    pub show_hidden_pins: bool,
    pub show_hidden_fields: bool,
    pub show_directive_labels: bool,
    pub show_erc_errors: bool,
    pub show_erc_warnings: bool,
    pub show_erc_exclusions: bool,
    pub show_page_limits: bool,
    pub tag_parts: bool,
    pub tag_pins: bool,
    pub mark_sim_exclusions: bool,
    pub draw_selected_children: bool,
    pub selection_fill_shapes: bool,
    pub selection_thickness_mils: i32,
    pub highlight_thickness_mils: i32,
    pub highlight_netclass_colors: bool,
    pub highlight_netclass_colors_thickness_mils: i32,
    pub highlight_netclass_colors_alpha: f64,
    pub default_font: String,
    pub world_per_pixel: f64,
    pub halo_limit: f64,
}

impl SchRenderSettings {
    pub fn editor(schematic: &SchematicSettings) -> SchRenderSettings {
        SchRenderSettings {
            layer_colors: default_theme().into_iter().collect(),
            override_item_colors: false,
            default_pen_width: schematic.default_line_width,
            label_size_ratio: schematic.label_size_ratio,
            text_offset_ratio: schematic.text_offset_ratio,
            pin_symbol_size: schematic.pin_symbol_size,
            dash_length_ratio: schematic.dash_length_ratio,
            gap_length_ratio: schematic.gap_length_ratio,
            is_printing: false,
            print_black_and_white: false,
            plotter_black_and_white: false,
            show_unit: 0,
            show_body_style: 0,
            show_pins_electrical_type: false,
            show_pin_alt_icons: true,
            show_disabled: false,
            show_graphics_disabled: false,
            show_hidden_pins: false,
            show_hidden_fields: false,
            show_directive_labels: true,
            show_erc_errors: true,
            show_erc_warnings: true,
            show_erc_exclusions: false,
            show_page_limits: true,
            tag_parts: false,
            tag_pins: false,
            mark_sim_exclusions: true,
            draw_selected_children: true,
            selection_fill_shapes: false,
            selection_thickness_mils: 3,
            highlight_thickness_mils: 2,
            highlight_netclass_colors: false,
            highlight_netclass_colors_thickness_mils: 15,
            highlight_netclass_colors_alpha: 0.6,
            default_font: "KiCad Font".to_string(),
            world_per_pixel: 0.0,
            halo_limit: f64::INFINITY,
        }
    }

    pub fn apply_appearance(&mut self, cfg: &EeschemaSettings) {
        self.default_font = cfg.appearance_default_font.clone();
        self.show_hidden_pins = cfg.appearance_show_hidden_pins;
        self.show_hidden_fields = cfg.appearance_show_hidden_fields;
        self.show_directive_labels = cfg.appearance_show_directive_labels;
        self.show_erc_warnings = cfg.appearance_show_erc_warnings;
        self.show_erc_errors = cfg.appearance_show_erc_errors;
        self.show_erc_exclusions = cfg.appearance_show_erc_exclusions;
        self.show_pin_alt_icons = cfg.appearance_show_pin_alt_icons;
        self.mark_sim_exclusions = cfg.appearance_mark_sim_exclusions;
        self.show_page_limits = cfg.appearance_show_page_limits;
        self.draw_selected_children = cfg.selection_draw_selected_children;
        self.selection_fill_shapes = cfg.selection_fill_shapes;
        self.selection_thickness_mils = cfg.selection_thickness;
        self.highlight_thickness_mils = cfg.selection_highlight_thickness;
        self.highlight_netclass_colors = cfg.selection_highlight_netclass_colors;
        self.highlight_netclass_colors_thickness_mils = cfg.selection_highlight_netclass_colors_thickness;
        self.highlight_netclass_colors_alpha = cfg.selection_highlight_netclass_colors_alpha;
    }

    pub fn black_and_white_plot(schematic: &SchematicSettings) -> SchRenderSettings {
        let mut settings = SchRenderSettings::editor(schematic);
        for color in settings.layer_colors.values_mut() {
            *color = Color4d::BLACK;
        }
        settings.layer_colors.insert(LAYER_SCHEMATIC_BACKGROUND, Color4d::WHITE);
        settings.is_printing = true;
        settings.print_black_and_white = true;
        settings.plotter_black_and_white = true;
        settings.show_page_limits = false;
        settings.mark_sim_exclusions = false;
        settings
    }

    pub fn layer_color(&self, layer: i32) -> Color4d {
        let layer = if layer == LAYER_INTERSHEET_REFS { LAYER_GLOBLABEL } else { layer };
        self.layer_colors.get(&layer).cloned().unwrap_or(Color4d::WHITE)
    }

    pub fn background(&self) -> Color4d {
        self.layer_colors.get(&LAYER_SCHEMATIC_BACKGROUND).cloned().unwrap_or(Color4d::BLACK)
    }

    pub fn dangling_indicator_thickness(&self) -> f64 {
        f64::from(self.default_pen_width) / 3.0
    }

    pub fn dash_ratios(&self) -> super::stroke::DashRatios {
        super::stroke::DashRatios { dash: self.dash_length_ratio, gap: self.gap_length_ratio }
    }
}
