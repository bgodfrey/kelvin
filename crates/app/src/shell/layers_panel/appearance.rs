// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (onObjectVisibilityChanged, onObjectOpacitySlider, the
// layer display options) and of the board keys that common/project/project_local_settings.cpp keeps for it.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::layer::{Lset, parse_hex_bits};
use kelvin_engine::project::local_settings::{LocalSettings, Opacity, visible_items_names, visible_user_layers};
use kelvin_engine::settings::layer_ids::*;
use kelvin_engine::settings::layer_settings_utils::VISIBILITY_LAYERS;
use kelvin_render::pcb::{HighContrastMode, Opacities, ZoneDisplayMode};
use serde::Deserialize;

use super::super::State;
use super::super::model::LayerRow;
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Layers,
    Objects,
    Nets,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub tab: Tab,
    pub options_open: bool,
    pub net_display_open: bool,
    pub unconnected_open: bool,
    pub hidden: HashSet<i32>,
    pub hidden_nets: BTreeSet<String>,
    pub hidden_netclasses: BTreeSet<String>,
    pub opacity: Opacity,
    pub high_contrast: HighContrastMode,
    pub flipped: bool,
    pub exact_labels: bool,
    pub zone_display: ZoneDisplayMode,
    pub ratsnest_mode: super::super::ratsnest::Mode,
    pub net_color_mode: super::super::ratsnest::NetColorMode,
    pub presets_open: bool,
    pub mru: Vec<String>,
    pub last_builtin_objects: Option<Vec<i32>>,
    pub layer_bits: Option<u128>,
    pub preset_name: rune::TextEdit,
    pub viewports: Box<Viewports>,
    pub switcher: Option<super::presets::Switcher>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Viewports {
    pub open: bool,
    pub name: rune::TextEdit,
    pub mru: Vec<String>,
}

impl Default for Viewports {
    fn default() -> Self {
        Self { open: false, name: rune::TextEdit::new(""), mru: Vec::new() }
    }
}

impl Default for Appearance {
    fn default() -> Appearance {
        Appearance {
            tab: Tab::Layers,
            options_open: false,
            net_display_open: false,
            unconnected_open: false,
            hidden: HashSet::from([LAYER_DRC_EXCLUSION]),
            hidden_nets: BTreeSet::new(),
            hidden_netclasses: BTreeSet::new(),
            opacity: Opacity::default(),
            high_contrast: HighContrastMode::Normal,
            flipped: false,
            exact_labels: false,
            zone_display: ZoneDisplayMode::default(),
            ratsnest_mode: super::super::ratsnest::Mode::default(),
            net_color_mode: super::super::ratsnest::NetColorMode::default(),
            presets_open: false,
            mru: Vec::new(),
            last_builtin_objects: None,
            layer_bits: None,
            preset_name: rune::TextEdit::new(""),
            viewports: Box::default(),
            switcher: None,
        }
    }
}

pub fn mode_from_index(index: i64) -> HighContrastMode {
    match index {
        1 => HighContrastMode::Dimmed,
        2 => HighContrastMode::Hidden,
        _ => HighContrastMode::Normal,
    }
}

pub fn mode_index(mode: HighContrastMode) -> i64 {
    match mode {
        HighContrastMode::Normal => 0,
        HighContrastMode::Dimmed => 1,
        HighContrastMode::Hidden => 2,
    }
}

pub fn slider_opacity(percent: u8) -> f64 {
    f64::from(f32::from(percent) / 100.0)
}

pub fn slider_percent(opacity: f64) -> u8 {
    (opacity * 100.0) as u8
}

impl Appearance {
    pub fn from_engine(engine: &Engine) -> Appearance {
        let layers = engine.query("layers", &serde_json::json!({})).expect("the layers query answers");
        let items: Vec<String> = layers["visible_items"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        let visible = visible_user_layers(&items);
        Appearance {
            hidden: VISIBILITY_LAYERS.iter().map(|&(_, layer)| layer).filter(|layer| !visible.contains(layer)).collect(),
            hidden_nets: engine.project.as_ref().and_then(|project| project.local_settings.as_ref()).map(|local| local.board().hidden_nets.into_iter().collect()).unwrap_or_default(),
            hidden_netclasses: engine.project.as_ref().and_then(|project| project.local_settings.as_ref()).map(|local| local.board().hidden_netclasses.into_iter().collect()).unwrap_or_default(),
            opacity: Deserialize::deserialize(&layers["opacity"]).unwrap_or_default(),
            high_contrast: mode_from_index(layers["high_contrast_mode"].as_i64().unwrap_or(0)),
            net_color_mode: engine.project.as_ref().and_then(|project| project.local_settings.as_ref()).map(|local| super::super::ratsnest::NetColorMode::from_index(local.board().net_color_mode)).unwrap_or_default(),
            ..Appearance::default()
        }
    }

    pub fn opacities(&self) -> Opacities {
        let o = &self.opacity;
        Opacities { track: o.tracks, via: o.vias, pad: o.pads, zone: o.zones, image: o.images, filled_shape: o.shapes }
    }

    pub fn visible(&self, layer: i32) -> bool {
        !self.hidden.contains(&layer)
    }

    pub fn set_visible(&mut self, layer: i32, visible: bool) {
        let mut set = |l: i32| {
            if visible {
                self.hidden.remove(&l);
            } else {
                self.hidden.insert(l);
            }
        };
        set(layer);
        match layer {
            LAYER_FP_TEXT => {
                set(LAYER_FP_REFERENCES);
                set(LAYER_FP_VALUES);
            }
            LAYER_FP_REFERENCES | LAYER_FP_VALUES if visible => set(LAYER_FP_TEXT),
            _ => {}
        }
    }

    pub fn opacity_mut(&mut self, layer: i32) -> Option<&mut f64> {
        opacity_field(&mut self.opacity, layer)
    }

    pub fn opacity(&self, layer: i32) -> Option<f64> {
        opacity_field(&mut self.opacity.clone(), layer).copied()
    }
}

fn opacity_field(o: &mut Opacity, layer: i32) -> Option<&mut f64> {
    match layer {
        LAYER_TRACKS => Some(&mut o.tracks),
        LAYER_VIAS => Some(&mut o.vias),
        LAYER_PADS => Some(&mut o.pads),
        LAYER_ZONES => Some(&mut o.zones),
        LAYER_DRAW_BITMAPS => Some(&mut o.images),
        LAYER_FILLED_SHAPES => Some(&mut o.shapes),
        _ => None,
    }
}

pub fn sync_visible_items(engine: &mut Engine, appearance: &Appearance) {
    let Some(project) = engine.project.as_mut() else { return };
    let visible: BTreeSet<i32> = VISIBILITY_LAYERS.iter().map(|&(_, layer)| layer).filter(|&layer| appearance.visible(layer)).collect();
    if project.local_settings.is_none() && visible.len() == VISIBILITY_LAYERS.len() {
        return;
    }
    let file_name = format!("{}.kicad_prl", project.name);
    let local = project.local_settings.get_or_insert_with(|| LocalSettings::new_default(&file_name));
    let mut board = local.board();
    board.visible_items = visible_items_names(&visible);
    local.set_board(&board);
}

pub fn project_layer_bits(engine: &Engine) -> u128 {
    let text = engine.project.as_ref().and_then(|project| project.local_settings.as_ref()).map(|local| local.board().visible_layers);
    text.and_then(|text| parse_hex_bits(&text, PCB_LAYER_ID_COUNT as u32)).unwrap_or(u128::MAX)
}

#[cfg(test)]
pub fn save_local(engine: &mut Engine, appearance: &Appearance, layers: &[LayerRow], active: i32) -> Result<Option<PathBuf>, String> {
    let Some((path, text)) = local_text(engine, appearance, layers, active)? else { return Ok(None) };
    write_local(&path, &text)?;
    Ok(Some(path))
}

fn write_local(path: &Path, text: &str) -> Result<(), String> {
    kelvin_engine::atomic_file::write(path, text.as_bytes()).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
pub fn local_text(engine: &mut Engine, appearance: &Appearance, layers: &[LayerRow], active: i32) -> Result<Option<(PathBuf, String)>, String> {
    Ok(local_settings(engine, appearance, layers, active)?.map(|(path, local)| (path, local.write())))
}

pub fn local_settings(engine: &mut Engine, appearance: &Appearance, layers: &[LayerRow], active: i32) -> Result<Option<(PathBuf, LocalSettings)>, String> {
    let Some(project) = engine.project.as_mut() else { return Ok(None) };
    let existed = project.local_settings.is_some();
    let file_name = format!("{}.kicad_prl", project.name);
    let local = project.local_settings.get_or_insert_with(|| LocalSettings::new_default(&file_name));
    let board = local.board();
    let mut bits = appearance.layer_bits.unwrap_or_else(|| parse_hex_bits(&board.visible_layers, PCB_LAYER_ID_COUNT as u32).unwrap_or(u128::MAX));
    for row in layers {
        let bit = 1u128 << row.id.0;
        if row.visible { bits |= bit } else { bits &= !bit }
    }
    let visible: BTreeSet<i32> = VISIBILITY_LAYERS.iter().map(|&(_, layer)| layer).filter(|&layer| appearance.visible(layer)).collect();
    let mut saved = board.clone();
    saved.visible_layers = Lset(bits).fmt_hex();
    saved.visible_items = visible_items_names(&visible);
    saved.active_layer = i64::from(active);
    saved.opacity = appearance.opacity;
    saved.hidden_nets = appearance.hidden_nets.iter().cloned().collect();
    saved.hidden_netclasses = appearance.hidden_netclasses.iter().cloned().collect();
    saved.high_contrast_mode = mode_index(appearance.high_contrast);
    saved.net_color_mode = appearance.net_color_mode.index();
    if existed && saved == board {
        return Ok(None);
    }
    local.set_board(&saved);
    let path = project.path.with_extension("kicad_prl");
    Ok(Some((path, local.clone())))
}

impl State {
    pub(crate) fn write_view_settings(&mut self) {
        self.remember_footprint_preset();
        if rune::is_headless() {
            return;
        }
        if let Some(failure) = self.take_view_settings_failure() {
            eprintln!("kelvin: the layer view could not be saved: {failure}");
            self.say(Kind::Refusal { near: None }, "Layer view not saved", format!("{failure}. The view shows as it did when the project was opened."));
        }
    }

    fn take_view_settings_failure(&mut self) -> Option<String> {
        let engine = self.engine.as_mut().filter(|engine| !engine.view_only())?;
        let existed = engine.project.as_ref().is_some_and(|project| project.local_settings.is_some());
        let file_name = engine.project.as_ref().map(|project| format!("{}.kicad_prl", project.name));
        match local_settings(engine, &self.appearance, &self.doc.layers, i32::from(self.doc.active_layer.0)) {
            Ok(Some((path, local))) => {
                if !existed && file_name.as_deref().is_some_and(|name| local.board() == LocalSettings::new_default(name).board()) {
                    if let Some(project) = engine.project.as_mut() {
                        project.local_settings = None;
                    }
                    return None;
                }
                write_local(&path, &local.write()).err()
            }
            Ok(None) => None,
            Err(error) => Some(error),
        }
    }
}
