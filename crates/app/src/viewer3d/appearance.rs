// Port of KiCad 10.0.8 3d-viewer/dialogs/appearance_controls_3D.cpp (s_layerSettings, rebuildLayers, UpdateLayerCtls,
// OnLayerVisibilityChanged, onColorSwatchChanged, rebuildLayerPresetsWidget, syncLayerPresetSelection,
// onLayerPresetChanged, doApplyLayerPreset) and 3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp (ToggleAppearanceManager,
// LoadSettings): the appearance manager of the 3D view.

use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{
    BoardAdapter, DEFAULT_BACKGROUND_BOT, DEFAULT_BACKGROUND_TOP, FOLLOW_PCB, FOLLOW_PLOT_SETTINGS, LEGACY_COLORS, LEGACY_PRESET_FLAG, LayerFlags,
};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::eda_3d_viewer_settings::{Eda3dViewerSettings, LayerPreset3d, new_eda_3d_viewer_settings};
use kelvin_engine::settings::layer_id::map_3d_layer_to_pcb_layer;
use kelvin_engine::settings::json_settings::JsonSettings;
use kelvin_engine::settings::layer_ids::*;
use rune::{Align, Cursor, El, Side, col, el, row, spacer, text};
use rune_kit::{RadioItem, glyphs};

use super::{Parts, Viewer3d, switcher::preset_label};
use crate::shell::chrome::{Cut, face, icon_button, panel, swap};
use crate::shell::inspector::color::{self, Host, Picker};
use crate::shell::keymap::Action;
use crate::shell::layers_panel::{check_row, disclosure};
use crate::shell::{State, View, icons};
use crate::theme::{motion, radius, space, text as ty};
use crate::shell::feedback::Kind;
use super::named_save::{NamedSave, save_row};

static PRESET: NamedSave = NamedSave {
    key: "preset3d",
    noun: "layer preset",
    label: "Layer preset name",
    save: State::save_layer_preset_3d,
    edit: |s| &mut s.viewer3d.preset_name,
    caption: |caption, label| caption.truncate().help_when_truncated(label),
};

const SWATCH: f32 = 14.0;

const IN_STACKUP_COLORS: [i32; 8] = [
    LAYER_3D_BOARD,
    LAYER_3D_COPPER_TOP,
    LAYER_3D_COPPER_BOTTOM,
    LAYER_3D_SOLDERPASTE,
    LAYER_3D_SILKSCREEN_TOP,
    LAYER_3D_SILKSCREEN_BOTTOM,
    LAYER_3D_SOLDERMASK_TOP,
    LAYER_3D_SOLDERMASK_BOTTOM,
];

struct Row {
    label: String,
    id: i32,
    tooltip: String,
    eye: bool,
}

struct Groups {
    board: Vec<Row>,
    models: Vec<Row>,
    text: Vec<Row>,
    other: Vec<Row>,
    options: Vec<Row>,
}

fn setting(board: &kelvin_engine::pcb::board::Board, label: &str, id: i32, tooltip: &str, eye: bool) -> Row {
    let pcb = map_3d_layer_to_pcb_layer(id);
    let label = if pcb == UNDEFINED_LAYER { label.to_owned() } else { board.layer_name(PcbLayerId(pcb)) };
    Row { label, id, tooltip: tooltip.to_owned(), eye }
}

fn groups(adapter: &BoardAdapter) -> Groups {
    let board = &adapter.board;
    let row = |label: &str, id: i32, tooltip: &str| setting(board, label, id, tooltip, true);
    let mut other = vec![
        row("Adhesive", LAYER_3D_ADHESIVE, "Show adhesive"),
        row("User.Drawings", LAYER_3D_USER_DRAWINGS, "Show user drawings layer"),
        row("User.Comments", LAYER_3D_USER_COMMENTS, "Show user comments layer"),
        row("User.Eco1", LAYER_3D_USER_ECO1, "Show user ECO1 layer"),
        row("User.Eco2", LAYER_3D_USER_ECO2, "Show user ECO2 layer"),
    ];
    for layer in (LAYER_3D_USER_1..=LAYER_3D_USER_45).filter(|layer| board.is_layer_enabled(PcbLayerId(map_3d_layer_to_pcb_layer(*layer)))) {
        let number = layer - LAYER_3D_USER_1 + 1;
        other.push(row(&format!("User.{number}"), layer, &format!("Show user defined layer {number}")));
    }
    Groups {
        board: vec![
            row("F.Silkscreen", LAYER_3D_SILKSCREEN_TOP, "Show front silkscreen"),
            row("F.Mask", LAYER_3D_SOLDERMASK_TOP, "Show front solder mask"),
            row("F.Cu", LAYER_3D_COPPER_TOP, "Show front copper / surface finish color"),
            row("Board Body", LAYER_3D_BOARD, "Show board body"),
            row("B.Cu", LAYER_3D_COPPER_BOTTOM, "Show back copper / surface finish color"),
            row("B.Mask", LAYER_3D_SOLDERMASK_BOTTOM, "Show back solder mask"),
            row("B.Silkscreen", LAYER_3D_SILKSCREEN_BOTTOM, "Show back silkscreen"),
            row("Solder Paste", LAYER_3D_SOLDERPASTE, "Show solder paste"),
            row("Plated Barrels", LAYER_3D_PLATED_BARRELS, "Show barrels of plated through-holes and vias"),
        ],
        models: vec![
            row("Through-hole", LAYER_3D_TH_MODELS, "Show through-hole models"),
            row("SMD", LAYER_3D_SMD_MODELS, "Show SMD models"),
            row("Virtual", LAYER_3D_VIRTUAL_MODELS, "Show virtual models"),
            row("Not in POS file", LAYER_3D_MODELS_NOT_IN_POS, "Show models not in the POS file"),
            row("Marked DNP", LAYER_3D_MODELS_MARKED_DNP, "Show models marked DNP"),
            row("Bounding boxes", LAYER_3D_BOUNDING_BOXES, "Show model bounding boxes"),
        ],
        text: vec![
            row("Values", LAYER_FP_VALUES, "Show footprint values"),
            row("References", LAYER_FP_REFERENCES, "Show footprint references"),
            row("Footprint Text", LAYER_FP_TEXT, "Show all footprint text"),
            row("Off-board Silkscreen", LAYER_3D_OFF_BOARD_SILK, "Do not clip silk layers to board outline"),
        ],
        other,
        options: vec![
            row("3D Navigator", LAYER_3D_NAVIGATOR, "Show the 3D navigator"),
            setting(board, "Background Start", LAYER_3D_BACKGROUND_TOP, "Background gradient start color", false),
            setting(board, "Background End", LAYER_3D_BACKGROUND_BOTTOM, "Background gradient end color", false),
        ],
    }
}

fn change_visibility(visible: &mut LayerFlags, layer: i32, shown: bool) -> (bool, bool) {
    match layer {
        LAYER_FP_TEXT => {
            if !shown {
                visible.set(LAYER_FP_REFERENCES, false);
                visible.set(LAYER_FP_VALUES, false);
            }
            visible.set(LAYER_FP_TEXT, shown);
            (true, false)
        }
        LAYER_FP_REFERENCES | LAYER_FP_VALUES => {
            if shown {
                visible.set(LAYER_FP_TEXT, true);
            }
            visible.set(layer, shown);
            (true, false)
        }
        LAYER_3D_BOARD | LAYER_3D_COPPER_TOP | LAYER_3D_COPPER_BOTTOM | LAYER_3D_PLATED_BARRELS | LAYER_3D_SILKSCREEN_BOTTOM
        | LAYER_3D_SILKSCREEN_TOP | LAYER_3D_SOLDERMASK_BOTTOM | LAYER_3D_SOLDERMASK_TOP | LAYER_3D_SOLDERPASTE | LAYER_3D_ADHESIVE
        | LAYER_3D_USER_COMMENTS | LAYER_3D_USER_DRAWINGS | LAYER_3D_USER_ECO1 | LAYER_3D_USER_ECO2 => {
            visible.set(layer, shown);
            (true, false)
        }
        LAYER_3D_TH_MODELS | LAYER_3D_SMD_MODELS | LAYER_3D_VIRTUAL_MODELS | LAYER_3D_MODELS_NOT_IN_POS | LAYER_3D_MODELS_MARKED_DNP => {
            visible.set(layer, shown);
            (false, true)
        }
        _ => {
            visible.set(layer, shown);
            ((LAYER_3D_USER_1..=LAYER_3D_USER_45).contains(&layer), false)
        }
    }
}

fn sync_layer_preset_selection(adapter: &mut BoardAdapter) {
    adapter.cfg.current_layer_preset = String::new();
    let visible = adapter.visible_layers();
    let colors = adapter.layer_colors();
    let use_stackup = adapter.cfg.use_stackup_colors;
    let found = adapter.cfg.layer_presets.0.iter().find(|preset| {
        if preset.name.to_lowercase() == LEGACY_COLORS && use_stackup {
            return false;
        }
        if (LAYER_3D_BOARD..LAYER_3D_END).any(|layer| preset.layers.test(layer) != visible.test(layer)) {
            return false;
        }
        if [LAYER_FP_REFERENCES, LAYER_FP_VALUES, LAYER_FP_TEXT].into_iter().any(|layer| preset.layers.test(layer) != visible.test(layer)) {
            return false;
        }
        (LAYER_3D_START + 1..LAYER_3D_END).all(|layer| match (preset.colors.get(&layer), colors.get(&layer)) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        })
    });
    if let Some(preset) = found {
        adapter.cfg.current_layer_preset = preset.name.clone();
    }
}

pub fn load_settings(studio: bool) -> Eda3dViewerSettings {
    let mut file = new_eda_3d_viewer_settings();
    file.write_file = false;
    if let Some(dir) = user_settings_dir() {
        let _ = file.load_from_file(Some(&dir));
    }
    let mut cfg = file.values;
    cfg.render_engine = 0;
    if cfg.current_layer_preset == LEGACY_PRESET_FLAG {
        cfg.use_stackup_colors &= studio;
        if cfg.find_preset(LEGACY_COLORS).is_none() {
            let theme = kelvin_engine::settings::color_settings::create_builtin_color_settings().remove(0).values;
            let mut preset = LayerPreset3d::new(LEGACY_COLORS);
            preset.layers = BoardAdapter::default_visible_layers();
            preset.colors = BoardAdapter::default_colors(&theme);
            cfg.layer_presets.0.push(preset);
        }
        cfg.current_layer_preset = FOLLOW_PLOT_SETTINGS.to_owned();
    }
    cfg
}

pub(super) fn save_settings(cfg: &Eda3dViewerSettings) -> bool {
    let Some(dir) = user_settings_dir() else { return false };
    let mut file = new_eda_3d_viewer_settings();
    let _ = file.load_from_file(Some(&dir));
    file.values = cfg.clone();
    file.save_to_file(Some(&dir), true)
}

impl State {
    pub fn viewer3d_for_preferences(&mut self) -> JsonSettings<Eda3dViewerSettings> {
        if !self.viewer3d.settings_loaded {
            self.viewer3d.cfg = if crate::dialogs::session_only() { Eda3dViewerSettings::default() } else { load_settings(self.viewer3d.look.studio) };
            self.viewer3d.settings_loaded = true;
        }
        let mut settings = new_eda_3d_viewer_settings();
        settings.write_file = false;
        settings.values = self.viewer3d.cfg.clone();
        settings.store();
        settings
    }

    pub fn apply_viewer3d_options(&mut self, source: &JsonSettings<Eda3dViewerSettings>, paths: &[&'static str]) {
        let mut live = new_eda_3d_viewer_settings();
        live.write_file = false;
        live.values = self.viewer3d.cfg.clone();
        live.store();
        for path in paths {
            if let Some(value) = source.doc.get_json(path) {
                live.doc.set(path, value.clone());
            }
        }
        live.load();
        self.viewer3d.cfg = live.values;
        self.viewer3d.tracing.invalidate();
        if self.viewer3d.built.is_some() || self.viewer3d.running.is_some() {
            self.new_3d_display();
        }
    }

    fn with_adapter<R>(&mut self, change: impl FnOnce(&mut BoardAdapter) -> R) -> Option<R> {
        let built = self.viewer3d.built.as_mut()?;
        let result = change(&mut built.adapter);
        self.viewer3d.cfg = built.adapter.cfg.clone();
        self.viewer3d.color_settings = built.adapter.color_settings.clone();
        Some(result)
    }

    pub fn toggle_appearance_manager(&mut self) {
        let shown = !self.viewer3d.cfg.aui_show_layer_manager;
        self.viewer3d.cfg.aui_show_layer_manager = shown;
        if let Some(built) = &mut self.viewer3d.built {
            built.adapter.cfg.aui_show_layer_manager = shown;
        }
    }

    pub fn set_layer_shown_3d(&mut self, layer: i32, shown: bool) {
        let fast = self.with_adapter(|adapter| {
            let mut visible = adapter.visible_layers();
            let colors = adapter.layer_colors();
            let (kill_follow, fast) = change_visibility(&mut visible, layer, shown);
            adapter.set_visible_layers(&visible);
            adapter.set_layer_colors(&colors);
            let following = adapter.cfg.current_layer_preset == FOLLOW_PCB || adapter.cfg.current_layer_preset == FOLLOW_PLOT_SETTINGS;
            if !following || kill_follow {
                sync_layer_preset_selection(adapter);
            }
            fast
        });
        let Some(fast) = fast else { return };
        if !fast || self.viewer3d.built.as_ref().is_some_and(|built| !built.lists.has_models()) {
            self.new_3d_display();
        }
    }

    pub fn set_layer_color_3d(&mut self, layer: i32, color: Color4d) {
        self.with_adapter(|adapter| {
            let visible = adapter.visible_layers();
            let mut colors = adapter.layer_colors();
            adapter.set_visible_layers(&visible);
            colors.insert(layer, color.clone());
            let copper = [LAYER_3D_COPPER_TOP, LAYER_3D_COPPER_BOTTOM, LAYER_3D_PLATED_BARRELS];
            if copper.contains(&layer) {
                for other in copper {
                    if other != layer && colors.contains_key(&other) {
                        colors.insert(other, color.clone());
                    }
                }
            }
            adapter.set_layer_colors(&colors);
            let current = adapter.cfg.current_layer_preset.clone();
            if current != FOLLOW_PCB && current != FOLLOW_PLOT_SETTINGS {
                sync_layer_preset_selection(adapter);
            }
        });
        self.new_3d_display();
    }

    pub fn apply_layer_preset_3d(&mut self, name: &str) {
        self.use_preset_3d(name);
        let applied = self.with_adapter(|adapter| {
            if name == FOLLOW_PCB || name == FOLLOW_PLOT_SETTINGS {
                adapter.cfg.current_layer_preset = name.to_owned();
                let visible = adapter.visible_layers();
                adapter.set_visible_layers(&visible);
                return true;
            }
            let Some(preset) = adapter.cfg.find_preset(name).cloned() else { return false };
            adapter.cfg.current_layer_preset = name.to_owned();
            adapter.set_visible_layers(&preset.layers);
            adapter.set_layer_colors(&preset.colors);
            if preset.name.to_lowercase() == LEGACY_COLORS {
                adapter.cfg.use_stackup_colors = false;
            }
            true
        });
        if applied == Some(true) {
            self.new_3d_display();
        }
    }

    pub fn save_layer_preset_3d(&mut self) {
        let name = self.viewer3d.preset_name.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.with_adapter(|adapter| {
            let layers = adapter.visible_layers();
            let colors = adapter.layer_colors();
            match adapter.cfg.find_preset_mut(&name) {
                Some(preset) => {
                    preset.layers = layers;
                    preset.colors = colors;
                }
                None => adapter.cfg.layer_presets.0.push(LayerPreset3d { name: name.clone(), layers, colors }),
            }
            adapter.cfg.current_layer_preset = name.clone();
        });
        self.viewer3d.preset_name = rune::TextEdit::new("");
        self.use_preset_3d(&name);
        if !save_settings(&self.viewer3d.cfg) {
            self.say(Kind::Refusal { near: None }, "Layer preset", "The layer preset could not be written to the settings file.");
        }
    }

    pub fn save_viewer3d_settings(&mut self) {
        if !crate::dialogs::session_only() && !save_settings(&self.viewer3d.cfg) {
            self.say(Kind::Refusal { near: None }, "3D viewer settings", "The export size could not be written to the settings file.");
        }
    }

    pub fn delete_layer_preset_3d(&mut self, name: &str) {
        self.with_adapter(|adapter| {
            adapter.cfg.layer_presets.0.retain(|preset| preset.name != name);
            if adapter.cfg.current_layer_preset == name {
                adapter.cfg.current_layer_preset = String::new();
            }
        });
        self.viewer3d.preset_mru.retain(|used| used != name);
        if !save_settings(&self.viewer3d.cfg) {
            self.say(Kind::Refusal { near: None }, "Layer preset", "The layer preset could not be removed from the settings file.");
        }
    }

    pub fn set_stackup_colors_3d(&mut self, on: bool) {
        self.with_adapter(|adapter| adapter.cfg.use_stackup_colors = on);
        self.new_3d_display();
    }

    pub fn set_editor_copper_colors_3d(&mut self, on: bool) {
        self.with_adapter(|adapter| adapter.cfg.render_use_board_editor_copper_colors = on);
        self.new_3d_display();
    }

    fn press_swatch_3d(&mut self, layer: i32) {
        let Some(built) = &self.viewer3d.built else { return };
        let adapter = &built.adapter;
        if adapter.cfg.use_stackup_colors && IN_STACKUP_COLORS.contains(&layer) {
            self.say(Kind::Refusal { near: None }, "Colors from the board stackup", "Uncheck 'Use board stackup colors' to allow color editing.");
            return;
        }
        let current = colors_as_drawn(adapter).get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED);
        let default = BoardAdapter::default_colors(&adapter.color_settings).get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED);
        self.ui.layer_picker = Some(Box::new(Picker::new(current, default, Host::Viewer3d(layer))));
    }

    pub fn apply_viewer3d_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::Viewer3d(layer) = picker.host else { return };
        self.set_layer_color_3d(layer, picker.color());
    }
}

pub fn colors_as_drawn(adapter: &BoardAdapter) -> std::collections::BTreeMap<i32, Color4d> {
    let mut colors = adapter.layer_colors();
    for (layer, default, drawn) in [(LAYER_3D_BACKGROUND_TOP, DEFAULT_BACKGROUND_TOP, adapter.bg_color_top), (LAYER_3D_BACKGROUND_BOTTOM, DEFAULT_BACKGROUND_BOT, adapter.bg_color_bot)] {
        if colors.get(&layer).is_some_and(|color| [color.r as f32, color.g as f32, color.b as f32, color.a as f32] == default.map(|v| v as f32)) {
            colors.insert(layer, Color4d::new(f64::from(drawn[0]), f64::from(drawn[1]), f64::from(drawn[2]), f64::from(drawn[3])));
        }
    }
    colors
}

fn row_key(layer: i32) -> String {
    format!("appearance3d{layer}")
}

pub fn overlay(s: &State) -> Option<El> {
    let picker = s.ui.layer_picker.as_ref()?;
    let Host::Viewer3d(layer) = picker.host else { return None };
    if !s.ui.panels || s.ui.view != View::Board3d {
        return None;
    }
    Some(color::view(picker, &s.theme).anchored_fit(row_key(layer), Side::Right, Align::Start, 12.0).modal(true, |s: &mut State| s.ui.layer_picker = None))
}

fn layer_row(s: &State, row_: &Row, adapter: &BoardAdapter, visible: &LayerFlags, colors: &std::collections::BTreeMap<i32, Color4d>, swatches: bool) -> El {
    let c = &s.theme.c;
    let Row { label, id, tooltip, eye } = row_;
    let id = *id;
    let shown = visible.test(id);
    let swatch = match colors.get(&id) {
        Some(color) => {
            let readonly = adapter.cfg.use_stackup_colors && IN_STACKUP_COLORS.contains(&id);
            color::swatch(color, SWATCH, c)
                .key(format!("swatch3d{id}"))
                .label(format!("{label} color"))
                .cursor(if readonly { Cursor::Default } else { Cursor::Pointer })
                .help(if readonly { "Color from the board stackup" } else { "Change color" })
                .opacity(if shown || !*eye { 1.0 } else { 0.35 })
                .on_press(move |s: &mut State| s.press_swatch_3d(id))
                .on_middle_press(move |s: &mut State, _| s.press_swatch_3d(id))
        }
        None => el().w(SWATCH),
    };
    let toggle = eye.then(|| {
        el().key(format!("eye3d{id}"))
            .size(space::ICON_BUTTON, space::ICON_BUTTON)
            .focusable(true)
            .focus_ring(crate::theme::stroke::RING, 1.0, c.focus_ring)
            .center()
            .radius(radius::TIP)
            .cursor(Cursor::Pointer)
            .hover(c.hover).press(c.pressed)
            .help(format!("Show or hide {label}"))
            .role("button")
            .label(format!("{} {label}", if shown { "Hide" } else { "Show" }))
            .on_press(move |s: &mut State| s.set_layer_shown_3d(id, !shown))
            .child(swap(&glyphs::EYE, &glyphs::EYE_OFF, !shown, 16.0, if shown { c.ink_muted } else { c.ink_muted.alpha(0.7) }))
    });
    row().key(row_key(id))
        .h(space::ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(10.0)
        .items_center()
        .radius(radius::ROW)
        .children(swatches.then_some(swatch))
        .child(el().grow(1.0).min_w(0.0).help(tooltip.clone()).child(Cut::Tail.text(label).font(ty::LABEL).color(if shown || !*eye { c.ink } else { c.ink_muted })))
        .children(toggle)
}

fn group(s: &State, key: &str, title: &str, rows: &[Row], open: bool, swatches: bool, toggle: fn(&mut State), adapter: &BoardAdapter, visible: &LayerFlags, colors: &std::collections::BTreeMap<i32, Color4d>) -> El {
    col().child(disclosure(s, key, title, Some(rows.len()), open, toggle))
        .children(open.then(|| col().key(format!("{key}-body")).transition(motion::fade(motion::FAST, motion::FAST_EXIT)).children(rows.iter().map(|row| layer_row(s, row, adapter, visible, colors, swatches)))))
}

fn preset_row(s: &State, name: &str, current: bool, removable: bool) -> El {
    let c = &s.theme.c;
    let label = preset_label(name);
    let applied = name.to_owned();
    let chosen = name.to_owned();
    let removed = name.to_owned();
    row().key(format!("preset3d-{name}"))
        .h(space::ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .on_press(move |s: &mut State| s.apply_layer_preset_3d(&applied))
        .child(RadioItem::new(label.to_owned(), current).on_select(move |s: &mut State| s.apply_layer_preset_3d(&chosen)).build(&s.theme.kit).key(format!("preset3d-{name}-box")))
        .child(spacer())
        .children(removable.then(|| {
            icon_button(c, format!("preset3d-delete-{name}"), &glyphs::CLOSE, 24.0, false)
                .help(format!("Delete layer preset {name}"))
                .on_press(move |s: &mut State| s.delete_layer_preset_3d(&removed))
        }))
}

fn presets(s: &State, adapter: &BoardAdapter) -> El {
    let current = adapter.cfg.current_layer_preset.as_str();
    let user = adapter.cfg.layer_presets.0.iter().map(|preset| preset_row(s, &preset.name, current == preset.name, true));
    let open = s.viewer3d.presets_open;
    let shown = if current.is_empty() { "Custom" } else { preset_label(current) };
    let header = disclosure(s, "presets3d", "Layer preset", None, open, |s| s.viewer3d.presets_open = !s.viewer3d.presets_open);
    let value = row().px(8.0).pb(2.0).child(text(shown.to_owned()).font(ty::LABEL).color(s.theme.c.ink).shrink().truncate().help_when_truncated(shown.to_owned()));
    col().child(header)
        .children((!open).then_some(value))
        .children(open.then(|| {
            col().key("presets3d-body")
                .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
                .child(preset_row(s, FOLLOW_PCB, current == FOLLOW_PCB, false))
                .child(preset_row(s, FOLLOW_PLOT_SETTINGS, current == FOLLOW_PLOT_SETTINGS, false))
                .children(user)
                .child(save_row(&s.theme.c, &s.viewer3d.preset_name, |name| s.viewer3d.cfg.find_preset(name).is_some(), &PRESET))
        }))
}

fn studio_subject(s: &State) -> El {
    use crate::shell::chrome::{Weight, button};
    use kelvin_render::export::Composition;
    let v = &s.viewer3d;
    let selected = v.built.as_ref().and_then(|built| {
        let mut parts = built.adapter.board.footprints.iter().filter(|fp| s.selected.contains(&fp.uuid));
        let part = parts.next()?;
        parts.next().is_none().then(|| part.reference().to_owned())
    });
    let shot = v.pending_shot.unwrap_or(v.studio_shot);
    let label = selected.as_ref().map_or_else(|| "Hero".to_owned(), |name| format!("Hero · {name}"));
    row().px(8.0).gap(space::STRIP_GAP)
        .child(button(&s.theme.kit, "studio-product", "Product", Weight::of(shot == Composition::Product))
            .help("Show the whole board. Capture saves the product and hero images.")
            .on_press(|s: &mut State| s.run(Action::V3dProduct)))
        .child(button(&s.theme.kit, "studio-hero", &label, Weight::of(shot == Composition::Hero && selected == v.studio_reference))
            .help("Select one part on the board to focus on it. Clear the selection for automatic focus.")
            .on_press(move |s: &mut State| {
                s.viewer3d.studio_reference = selected.clone();
                s.run(Action::V3dHero);
            }))
}

fn hero_glow(v: &Viewer3d) -> bool {
    let mask = v.built.as_ref().map_or([0.0, 0.3, 0.0, 1.0], |b| b.studio.mask_color[usize::from(v.camera.view_matrix[2][2] < 0.0)]);
    v.effects.glow.unwrap_or_else(|| v.look.preset.hero_glow(mask))
}

fn studio_finish(s: &State) -> El {
    use crate::shell::chrome::{Weight, button};
    let v = &s.viewer3d;
    col().child(row().px(8.0).gap(space::STRIP_GAP).items_center()
        .child(text("Mask").font(ty::LABEL).color(s.theme.c.ink))
        .child(spacer())
        .child(button(&s.theme.kit, "studio-built", "As built", Weight::of(!v.effects.black_mask))
            .help("Use the design’s solder mask.").on_press(|s: &mut State| s.viewer3d.effects.black_mask = false))
        .child(button(&s.theme.kit, "studio-black", "Black", Weight::of(v.effects.black_mask))
            .help("Show black solder mask in Studio only.").on_press(|s: &mut State| s.viewer3d.effects.black_mask = true)))
        .child(check_row(s, "studio-glow", "Artistic glow on Hero", hero_glow(v), Vec::new(), |s| {
            s.viewer3d.effects.glow = Some(!hero_glow(&s.viewer3d));
        }).help("Light the underside of the featured part in Hero stills. The board file stays unchanged."))
}

fn studio_fill(s: &State) -> El {
    let c = &s.theme.c;
    let step = |key: &str, name: &str, delta: i8| {
        let icon = if delta < 0 { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_UP };
        icon_button(c, key.into(), icon, 24.0, false).label(name.to_owned()).help(name.to_owned())
            .on_press(move |s: &mut State| {
                let v = &mut s.viewer3d;
                v.studio_fill = v.studio_fill.saturating_add_signed(delta).clamp(50, 95);
                let (preset, shot) = (v.look.preset, v.studio_shot);
                s.compose_studio(preset, shot);
            })
    };
    row().px(8.0).items_center()
        .child(text("Fill").font(ty::LABEL).color(c.ink))
        .child(spacer())
        .child(text(format!("{}%", s.viewer3d.studio_fill)).font(ty::LABEL).color(c.ink))
        .child(step("studio-fill-less", "Decrease frame fill", -1))
        .child(step("studio-fill-more", "Increase frame fill", 1))
}

fn missing_model_rows(s: &State) -> El {
    let parts = s.viewer3d.parts;
    let fill = (!s.viewer3d.studio_shown()).then(|| {
        check_row(s, "fill-models3d", "Fill in missing models", parts.fill_missing, Vec::new(), |s| {
            let parts = s.viewer3d.parts;
            s.set_missing_model_parts(Parts { fill_missing: !parts.fill_missing, hide_synthesized: false });
        })
        .help("Look in the installed KiCad libraries, then use a synthesized part if no model is available.")
    });
    let hide = s.viewer3d.shown_parts().fill_missing.then(|| {
        check_row(s, "hide-synthesized3d", "Hide synthesized parts", parts.hide_synthesized, Vec::new(), |s| {
            let parts = s.viewer3d.parts;
            s.set_missing_model_parts(Parts { hide_synthesized: !parts.hide_synthesized, ..parts });
        })
        .help("Keeps the models found in the installed libraries and leaves out the parts that Kelvin built.")
    });
    let names = s.viewer3d.studio_shown().then(|| {
        check_row(s, "dress-parts3d", "Dress parts", s.viewer3d.dress_parts, Vec::new(), |s| {
            s.viewer3d.dress_parts = !s.viewer3d.dress_parts;
        })
        .help("Adds rounded edges, surface textures, resistor bands and labels from design values to stills. Live views and turntables omit them.")
    });
    col().key("missing-models3d").children(fill).children(s.viewer3d.studio_shown().then(|| studio_subject(s))).children(s.viewer3d.studio_shown().then(|| studio_finish(s))).children(s.viewer3d.studio_shown().then(|| studio_fill(s))).children(names).children(hide)
}

pub fn view(s: &State, room: f32) -> Option<El> {
    let c = &s.theme.c;
    let built = s.viewer3d.built.as_ref()?;
    let adapter = &built.adapter;
    let visible = adapter.visible_layers();
    let colors = colors_as_drawn(adapter);
    let groups = groups(adapter);
    let header = crate::shell::parts::header_bar(
        c,
        text("Appearance").font(ty::BODY_STRONG).color(c.ink),
        icon_button(c, "appearance3d-hide".into(), &icons::PANEL_HIDE, space::ICON_BUTTON, false)
            .label("Hide Appearance Manager")
            .help("Hide Appearance Manager")
            .on_press(|s: &mut State| s.run(Action::V3dShowLayersManager)),
    );
    let stackup = check_row(s, "stackup-colors3d", "Use board stackup colors", adapter.cfg.use_stackup_colors, Vec::new(), |s| {
        let on = !s.viewer3d.cfg.use_stackup_colors;
        s.set_stackup_colors_3d(on);
    });
    let copper = check_row(s, "editor-copper3d", "Use PCB editor copper colors", adapter.cfg.render_use_board_editor_copper_colors, Vec::new(), |s| {
        let on = !s.viewer3d.cfg.render_use_board_editor_copper_colors;
        s.set_editor_copper_colors_3d(on);
    });
    let options_open = s.viewer3d.options_open;
    let options = col().px(space::ROW_PAD)
        .border_sides([crate::theme::stroke::HAIRLINE, 0.0, 0.0, 0.0], c.rule)
        .child(disclosure(s, "options3d", "Display Options", None, options_open, |s| s.viewer3d.options_open = !s.viewer3d.options_open));
    let options = options.children(options_open.then(|| {
        col().key("options3d-body")
            .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
            .child(stackup)
            .child(copper)
            .children(groups.options.iter().map(|row| layer_row(s, row, adapter, &visible, &colors, true)))
    }));
    let list = col()
        .key("appearance3d-list")
        .px(space::ROW_PAD)
        .pb(space::ROW_PAD)
        .children(groups.board.iter().map(|row| layer_row(s, row, adapter, &visible, &colors, true)))
        .child(group(s, "models3d", "Models", &groups.models, s.viewer3d.models_open, false, |s| s.viewer3d.models_open = !s.viewer3d.models_open, adapter, &visible, &colors))
        .child(missing_model_rows(s))
        .child(group(s, "text3d", "Text", &groups.text, s.viewer3d.text_open, false, |s| s.viewer3d.text_open = !s.viewer3d.text_open, adapter, &visible, &colors))
        .child(group(s, "other3d", "Other Layers", &groups.other, s.viewer3d.other_open, true, |s| s.viewer3d.other_open = !s.viewer3d.other_open, adapter, &visible, &colors))
        .child(presets(s, adapter))
        .child(super::viewports::section(s));
    let list = crate::shell::chrome::scrolled(list.grow(1.0).min_h(0.0));
    Some(
        panel(c)
            .key("appearance3d")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(face(col().h_full().min_h(0.0).max_h(room), "appearance3d-face").child(header).child(list).child(options)),
    )
}

impl Viewer3d {
    pub fn panel_shown(&self) -> bool {
        self.cfg.aui_show_layer_manager
    }
}
