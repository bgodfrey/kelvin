// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (PCB_RENDER_SETTINGS::LoadColors, GetColor).

use std::collections::{HashMap, HashSet};

use kelvin_engine::settings::builtin_color_themes::{classic_theme, default_theme};
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::kelvin;
use super::layers::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Palette {
    #[default]
    Kelvin,
    Porcelain,
    KiCad,
    KiCadClassic,
}

impl Palette {
    pub fn is_kelvin(self) -> bool {
        matches!(self, Palette::Kelvin | Palette::Porcelain)
    }

    pub fn theme(self) -> HashMap<i32, Color4d> {
        match self {
            Palette::Porcelain => kelvin::porcelain_theme(),
            Palette::KiCad => default_theme().into_iter().collect(),
            Palette::KiCadClassic => classic_theme().into_iter().collect(),
            Palette::Kelvin => kelvin::theme(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum HighContrastMode {
    #[default]
    Normal,
    Dimmed,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemClass {
    Track,
    Via,
    PadKeyline,
    Pad,
    Zone,
    Teardrop,
    Image,
    FilledShape,
    CopperShape,
    Text,
    Field,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opacities {
    pub track: f64,
    pub via: f64,
    pub pad: f64,
    pub zone: f64,
    pub image: f64,
    pub filled_shape: f64,
}

impl Default for Opacities {
    fn default() -> Opacities {
        Opacities { track: 1.0, via: 1.0, pad: 1.0, zone: 1.0, image: 1.0, filled_shape: 1.0 }
    }
}

pub fn takes_net_color(layer: i32) -> bool {
    is_copper_layer(layer) || is_pad_copper_layer(layer) || is_via_copper_layer(layer) || is_clearance_layer(layer) || is_track_border_layer(layer) || is_zone_fill_layer(layer)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Paint {
    pub layer: i32,
    pub class: ItemClass,
    pub inactive: bool,
    pub opaque: bool,
    pub net_color: u16,
    pub transparency: u8,
    pub tint: u32,
}

#[derive(Clone)]
pub struct RenderSettings {
    pub colors: HashMap<i32, Color4d>,
    legacy_text: bool,
    pub background: Color4d,
    pub high_contrast: HighContrastMode,
    pub high_contrast_layers: HashSet<i32>,
    pub active_layer: i32,
    pub hi_contrast_factor: f64,
    pub opacity: Opacities,
    pub zone_fill_mix: Option<f64>,
    pub faint_text_alpha: f64,
    pub net_color_table: Vec<Color4d>,
}

fn contrast_ink(background: &Color4d) -> Color4d {
    if background.relative_luminance() > 0.179 { Color4d::BLACK } else { Color4d::WHITE }
}

fn readable(ink: &Color4d, background: &Color4d) -> bool {
    let a = ink.mix(background, ink.a).relative_luminance();
    let b = background.relative_luminance();
    (a.max(b) + 0.05) >= 4.5 * (a.min(b) + 0.05)
}

impl RenderSettings {
    pub fn new(palette: Palette) -> RenderSettings {
        let mut settings = RenderSettings::load(palette, &palette.theme());
        settings.legacy_text = !palette.is_kelvin();
        settings
    }

    pub fn load(palette: Palette, theme: &HashMap<i32, Color4d>) -> RenderSettings {
        let get = |l: i32| theme.get(&l).cloned().unwrap_or(Color4d::UNSPECIFIED);
        let mut colors = HashMap::new();
        let background = get(LAYER_PCB_BACKGROUND);
        for i in 0..PCB_LAYER_ID_COUNT {
            let mut c = get(i);
            if c.a < 0.2 {
                c.a = 0.2;
            }
            colors.insert(i, c);
        }
        for i in GAL_LAYER_ID_START..GAL_LAYER_ID_END {
            colors.insert(i, get(i));
        }
        if !palette.is_kelvin() {
            colors.insert(LAYER_PAD_PLATEDHOLES, get(LAYER_PCB_BACKGROUND));
        }
        colors.insert(LAYER_PAD_NETNAMES, get(NETNAMES_LAYER_ID_START));
        let light = get(NETNAMES_LAYER_ID_START);
        let dark = light.inverted();
        for l in (0..PCB_LAYER_ID_COUNT).filter(|&l| is_copper_layer(l)) {
            let label = if colors[&l].get_brightness() > 0.5 { dark.clone() } else { light.clone() };
            colors.insert(netname_layer(l), label);
        }
        RenderSettings {
            colors,
            legacy_text: false,
            background,
            high_contrast: HighContrastMode::Normal,
            high_contrast_layers: HashSet::new(),
            active_layer: F_CU,
            hi_contrast_factor: 1.0 - 0.8,
            opacity: Opacities::default(),
            zone_fill_mix: palette.is_kelvin().then_some(kelvin::ZONE_FILL_MIX),
            faint_text_alpha: if palette.is_kelvin() { kelvin::FAINT_TEXT_ALPHA } else { 1.0 },
            net_color_table: Vec::new(),
        }
    }

    pub fn set_active_layer(&mut self, layer: i32, mode: HighContrastMode) {
        self.active_layer = layer;
        self.high_contrast = mode;
        self.high_contrast_layers = high_contrast_layers(layer);
    }

    pub fn layer_color(&self, layer: i32) -> Color4d {
        self.colors.get(&layer).cloned().unwrap_or(Color4d::WHITE)
    }

    pub fn get_color(&self, paint: Paint) -> Color4d {
        let original = paint.layer;
        let mut layer = paint.layer;
        if layer == LAYER_MARKER_SHADOWS {
            return self.background.with_alpha(0.6);
        }
        if layer == LAYER_LOCKED_ITEM_SHADOW {
            return self.layer_color(layer);
        }
        if layer == LAYER_PAD_FR_NETNAMES {
            layer = netname_layer(F_CU);
        } else if layer == LAYER_PAD_BK_NETNAMES {
            layer = netname_layer(B_CU);
        }
        if matches!(paint.class, ItemClass::Zone | ItemClass::Teardrop) && is_zone_fill_layer(layer) {
            layer -= LAYER_ZONE_START;
        }
        if is_points_layer(layer) {
            layer = LAYER_POINTS;
        }
        if is_pad_copper_layer(layer) {
            layer -= LAYER_PAD_COPPER_START;
        } else if is_via_copper_layer(layer) {
            layer -= LAYER_VIA_COPPER_START;
        } else if is_clearance_layer(layer) {
            layer -= LAYER_CLEARANCE_START;
        } else if is_track_border_layer(layer) {
            layer -= TRACK_BORDER_START;
        } else if layer == LAYER_PAD_HOLEWALLS {
            layer = LAYER_VIA_HOLES;
        }
        let mut color = self.layer_color(layer);
        if paint.net_color != 0 && is_copper_layer(layer) {
            if let Some(net_color) = self.net_color_table.get(usize::from(paint.net_color) - 1) {
                color = net_color.clone();
            }
        }
        if paint.opaque && is_netname_layer(layer) && matches!(paint.class, ItemClass::Pad | ItemClass::PadKeyline) {
            let ink = contrast_ink(&self.layer_color(layer - NETNAMES_LAYER_ID_START));
            color = if paint.class == ItemClass::Pad {
                ink
            } else if ink.relative_luminance() < 0.5 {
                Color4d::WHITE
            } else {
                Color4d::BLACK
            };
        }
        if self.legacy_text && matches!(paint.class, ItemClass::Text | ItemClass::Field) && !readable(&color, &self.background) {
            let ink = contrast_ink(&self.background);
            let muted = ink.mix(&self.background, 0.65);
            color = if paint.class == ItemClass::Field && readable(&muted, &self.background) { muted } else { ink };
        }
        if let Some(mix) = self.zone_fill_mix.filter(|_| paint.class == ItemClass::Zone && is_zone_fill_layer(original)) {
            color = color.mix(&self.background, mix);
        }
        if self.high_contrast != HighContrastMode::Normal && !self.high_contrast_layers.is_empty() {
            let mut active = self.high_contrast_layers.contains(&layer) && !paint.inactive;
            if matches!(original, LAYER_PAD_PLATEDHOLES | LAYER_PAD_HOLEWALLS | LAYER_NON_PLATEDHOLES) {
                if !is_physical_layer(self.active_layer) {
                    active = false;
                }
            }
            if matches!(original, LAYER_DRC_ERROR | LAYER_DRC_WARNING | LAYER_DRC_EXCLUSION | LAYER_DRC_SHAPES) {
                active = true;
            }
            if !active {
                let edge_factor = self.hi_contrast_factor.max(0.3);
                if self.high_contrast == HighContrastMode::Hidden || is_netname_layer(layer) {
                    color = if original == EDGE_CUTS { color.mix(&self.background, edge_factor) } else { Color4d::CLEAR };
                } else {
                    color = color.mix(&self.background, if original == EDGE_CUTS { edge_factor } else { self.hi_contrast_factor });
                    if paint.class == ItemClass::Image {
                        color.a *= self.hi_contrast_factor;
                    }
                }
            }
        }
        color.a *= match paint.class {
            ItemClass::Track if is_track_border_layer(original) => self.opacity.track.sqrt(),
            ItemClass::Track | ItemClass::Teardrop | ItemClass::CopperShape => self.opacity.track,
            ItemClass::Via => self.opacity.via,
            ItemClass::Pad | ItemClass::PadKeyline => self.opacity.pad,
            ItemClass::Zone => self.opacity.zone,
            ItemClass::Image => self.opacity.image,
            ItemClass::FilledShape => self.opacity.filled_shape,
            ItemClass::Text | ItemClass::Field | ItemClass::Other => 1.0,
        };
        if paint.tint != 0 {
            let tint = Color4d::new(
                f64::from((paint.tint >> 16) & 0xff) / 255.0,
                f64::from((paint.tint >> 8) & 0xff) / 255.0,
                f64::from(paint.tint & 0xff) / 255.0,
                1.0,
            );
            color = color.mix(&tint, 0.5);
        }
        if paint.transparency > 0 {
            color.a *= 1.0 - f64::from(paint.transparency) / 100.0;
        }
        if paint.opaque && color.a > 0.0 {
            color.a = 1.0;
        }
        color
    }
}
