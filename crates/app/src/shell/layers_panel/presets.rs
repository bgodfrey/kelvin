// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (the built-in layer presets, loadDefaultLayerPresets, SetUserLayerPresets, syncLayerPresetSelection, onLayerPresetChanged, doApplyLayerPreset, the MRU of the presets) and of common/dialogs/eda_view_switcher.cpp (the popup of the presets in the order of use, advanced by Tab) as used by pcbnew/pcb_base_edit_frame.cpp (PCB_BASE_EDIT_FRAME::TryBefore), and of pcbnew/footprint_edit_frame.cpp (the presets and the active preset of the footprint editor, read from its settings when it opens and written when it closes).

use kelvin_engine::core::Call;
use kelvin_engine::pcb::layer::{PCB_LAYER_ID_COUNT, B_CRTYD, B_FAB, B_MASK, B_SILKS, EDGE_CUTS, F_CRTYD, F_FAB, F_MASK, F_SILKS, Lset, PcbLayerId};
use kelvin_engine::project::project_file::LayerPreset;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::layer_ids::{LAYER_BOARD_OUTLINE_AREA, LAYER_DRC_EXCLUSION, LAYER_GRID};
use kelvin_engine::settings::layer_settings_utils::{VISIBILITY_LAYERS, render_layer_from_visibility_string};
use rune::{Cursor, El, Key, KeyEvent, Tx, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;
use serde_json::json;

use super::super::chrome::{Cut, icon_button, surface};
use super::super::model::LayerId;
use super::super::tools::{grid_shown, toggle_grid};
use super::super::{State, View};
use super::objects::FOOTPRINT_EDITOR;
use crate::dialogs::{app_settings, practice, save_app_settings, session_only};
use crate::theme::{motion, radius, space, text as ty};
use crate::shell::feedback::Kind;

const SWITCHER_W: f32 = 280.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Visible {
    Every,
    Only(Lset),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub visible: Visible,
    pub active: Option<PcbLayerId>,
    pub flip: bool,
    pub objects: Option<Vec<i32>>,
    pub builtin: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Switcher {
    pub viewports: bool,
    pub items: Vec<String>,
    pub selected: usize,
}

fn default_visible_objects() -> Vec<i32> {
    VISIBILITY_LAYERS.iter().map(|&(_, layer)| layer).filter(|layer| ![LAYER_DRC_EXCLUSION, LAYER_BOARD_OUTLINE_AREA].contains(layer)).collect()
}

fn builtins() -> Vec<Preset> {
    let edge = Lset::of(&[EDGE_CUTS]);
    let built = |name: &str, visible: Visible, active: Option<PcbLayerId>, flip: bool| Preset { name: name.to_owned(), visible, active, flip, objects: Some(default_visible_objects()), builtin: true };
    vec![
        built("No Layers", Visible::Only(Lset::EMPTY), None, false),
        built("All Layers", Visible::Every, None, false),
        built("All Copper Layers", Visible::Only(Lset::all_cu().or(edge)), None, false),
        built("Inner Copper Layers", Visible::Only(Lset::internal_cu().or(edge)), None, false),
        built("Front Layers", Visible::Only(Lset::front_mask().or(edge)), None, false),
        built("Front Assembly View", Visible::Only(Lset::of(&[F_SILKS, F_MASK, F_FAB, F_CRTYD]).or(edge)), Some(F_SILKS), false),
        built("Back Layers", Visible::Only(Lset::back_mask().or(edge)), None, true),
        built("Back Assembly View", Visible::Only(Lset::of(&[B_SILKS, B_MASK, B_FAB, B_CRTYD]).or(edge)), Some(B_SILKS), true),
    ]
}

pub fn all(s: &State) -> Vec<Preset> {
    let mut presets = builtins();
    for preset in stored(s) {
        if presets.iter().any(|known| known.name == preset.name) {
            continue;
        }
        let layers: Vec<PcbLayerId> = preset.layers.iter().map(|&id| PcbLayerId(id as i32)).collect();
        presets.push(Preset {
            name: preset.name,
            visible: Visible::Only(Lset::of(&layers)),
            active: (preset.active_layer >= 0).then_some(PcbLayerId(preset.active_layer as i32)),
            flip: preset.flip_board,
            objects: Some(preset.render_layers.iter().filter_map(|name| render_layer_from_visibility_string(name)).collect()),
            builtin: false,
        });
    }
    presets.sort_by(|a, b| a.name.cmp(&b.name));
    presets
}

fn shows(preset: &Preset, layer: PcbLayerId) -> bool {
    match &preset.visible {
        Visible::Every => true,
        Visible::Only(set) => set.contains(layer),
    }
}

fn layer_of(id: LayerId) -> PcbLayerId {
    PcbLayerId(i32::from(id.0))
}

fn layer_mask() -> u128 {
    u128::MAX
}

fn visible_bits(s: &State) -> u128 {
    let project = || s.engine.as_ref().filter(|_| s.ui.view != View::Footprint).map(super::appearance::project_layer_bits);
    let mut bits = s.shown_appearance().layer_bits.or_else(project).unwrap_or(u128::MAX);
    for row in s.shown_layers() {
        let bit = 1u128 << row.id.0;
        if row.visible { bits |= bit } else { bits &= !bit }
    }
    bits & layer_mask()
}

fn preset_bits(preset: &Preset) -> u128 {
    match &preset.visible {
        Visible::Every => layer_mask(),
        Visible::Only(set) => (0..PCB_LAYER_ID_COUNT).filter(|&id| set.contains(PcbLayerId(id))).fold(0u128, |bits, id| bits | 1u128 << id),
    }
}

fn object_visible(s: &State, layer: i32) -> bool {
    if s.ui.view == View::Footprint && layer == LAYER_GRID { grid_shown(s) } else { s.shown_appearance().visible(layer) }
}

fn visible_objects(s: &State) -> Vec<i32> {
    VISIBILITY_LAYERS.iter().map(|&(_, layer)| layer).filter(|&layer| object_visible(s, layer)).collect()
}

fn same_objects(s: &State, objects: Option<&Vec<i32>>, shown: &[i32]) -> bool {
    let Some(objects) = objects else { return true };
    if s.ui.view == View::Footprint {
        return FOOTPRINT_EDITOR.iter().all(|layer| objects.contains(layer) == shown.contains(layer));
    }
    objects.len() == shown.len() && shown.iter().all(|layer| objects.contains(layer))
}

fn compared_layers(s: &State) -> u128 {
    if s.ui.view != View::Footprint {
        return layer_mask();
    }
    s.shown_layers().iter().fold(0, |bits, row| bits | 1u128 << row.id.0)
}

pub fn current(s: &State) -> Option<String> {
    let shown = visible_objects(s);
    let presets = all(s);
    let compared = compared_layers(s);
    let bits = visible_bits(s) & compared;
    let a = s.shown_appearance();
    let layers_match = |preset: &Preset| preset.flip == a.flipped && bits == preset_bits(preset) & compared;
    let exact = presets.iter().find(|preset| layers_match(preset) && same_objects(s, preset.objects.as_ref(), &shown));
    let chosen = || presets.iter().find(|preset| s.ui.view == View::Footprint && preset.builtin && a.mru.first() == Some(&preset.name) && layers_match(preset) && same_objects(s, a.last_builtin_objects.as_ref(), &shown));
    exact.or_else(chosen).map(|preset| preset.name.clone())
}

pub fn mru(s: &State) -> Vec<String> {
    let names: Vec<String> = all(s).into_iter().map(|preset| preset.name).collect();
    let mut ordered: Vec<String> = s.shown_appearance().mru.iter().filter(|name| names.contains(name)).cloned().collect();
    let rest: Vec<String> = names.into_iter().filter(|name| !ordered.contains(name)).collect();
    ordered.extend(rest);
    ordered
}

fn show(s: &mut State, name: &str) -> bool {
    let presets = all(s);
    let Some(preset) = presets.iter().find(|preset| preset.name == name).cloned() else { return false };
    let selected = current(s).or_else(|| s.shown_appearance().mru.first().cloned());
    if selected.is_none_or(|selected| presets.iter().any(|known| known.name == selected && known.builtin)) {
        s.shown_appearance_mut().last_builtin_objects = Some(visible_objects(s));
    }
    let objects = if preset.builtin { s.shown_appearance().last_builtin_objects.clone().or(preset.objects.clone()) } else { preset.objects.clone() };
    let before = s.active_layer();
    for layer in s.shown_layers_mut() {
        layer.visible = shows(&preset, layer_of(layer.id));
    }
    let first_visible = s.shown_layers().iter().filter(|layer| layer.visible).map(|layer| layer.id).min_by_key(|id| id.0);
    let explicit = preset.active.and_then(|wanted| s.shown_layers().iter().find(|layer| layer_of(layer.id) == wanted)).map(|layer| layer.id);
    let current_visible = s.shown_layers().iter().any(|layer| layer.id == before && layer.visible);
    if let Some(id) = explicit {
        s.set_active_layer(id);
    } else if !current_visible && let Some(id) = first_visible {
        s.set_active_layer(id);
    }
    s.shown_appearance_mut().layer_bits = Some(preset_bits(&preset));
    s.redraw_layers();
    if let Some(objects) = &objects {
        let hidden = &mut s.shown_appearance_mut().hidden;
        for &(_, layer) in &VISIBILITY_LAYERS {
            if objects.contains(&layer) { hidden.remove(&layer) } else { hidden.insert(layer) };
        }
        s.show_shown_appearance();
        if s.ui.view == View::Footprint && grid_shown(s) != objects.contains(&LAYER_GRID) {
            toggle_grid(s);
        }
    }
    if s.shown_appearance().flipped != preset.flip {
        s.flip_shown();
    }
    used(s, name);
    true
}

fn used(s: &mut State, name: &str) {
    let mut order = mru(s);
    order.retain(|known| known != name);
    order.insert(0, name.to_owned());
    s.shown_appearance_mut().mru = order;
}

impl State {
    pub(crate) fn restore_footprint_preset(&mut self) {
        let name = self.ui.footprint_editor.pcb_display_active_layer_preset.clone();
        show(self, &name);
    }

    pub(crate) fn remember_footprint_preset(&mut self) {
        if self.ui.view != View::Footprint || self.footprint_editor.layers.is_empty() {
            return;
        }
        let name = current(self).unwrap_or_default();
        if self.ui.footprint_editor.pcb_display_active_layer_preset != name {
            self.ui.footprint_editor.pcb_display_active_layer_preset = name;
            save_app_settings(new_footprint_editor_settings, &self.ui.footprint_editor);
        }
    }
}

pub fn apply(s: &mut State, name: &str) {
    if !show(s, name) {
        return;
    }
    let count = s.shown_layers().iter().filter(|layer| layer.visible).count();
    let noun = if count == 1 { "layer" } else { "layers" };
    let show = super::super::keymap::Action::ShowAllBoardLayers;
    s.ui.toasts.retain(|toast| !toast.action.is_some_and(|(_, action)| action == show));
    s.say_with_action(format!("{name} preset"), format!("{count} {noun} shown"), ("Show all layers", show));
}

fn stored(s: &State) -> Vec<LayerPreset> {
    if s.ui.view == View::Footprint {
        return serde_json::from_value(s.ui.footprint_editor.pcb_display_layer_presets.clone()).unwrap_or_default();
    }
    s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.file.layer_presets()).unwrap_or_default()
}

fn write(s: &mut State, presets: &[LayerPreset]) -> bool {
    if s.ui.view == View::Footprint {
        let mut presets = presets.to_vec();
        presets.sort_by(|a, b| a.name.cmp(&b.name));
        for preset in &mut presets {
            preset.render_layers.sort_by_key(|name| render_layer_from_visibility_string(name));
        }
        let wanted = json!(presets);
        let before = std::mem::replace(&mut s.ui.footprint_editor.pcb_display_layer_presets, wanted.clone());
        save_app_settings(new_footprint_editor_settings, &s.ui.footprint_editor);
        if session_only() || practice() || app_settings(new_footprint_editor_settings).pcb_display_layer_presets == wanted {
            return true;
        }
        s.ui.footprint_editor.pcb_display_layer_presets = before;
        s.say(Kind::Refusal { near: None }, "Layer presets", "The settings of the footprint editor (fpedit.json) could not be written, so nothing was changed.");
        return false;
    }
    let call = Call { command: "layer_presets.set".into(), args: json!({ "presets": presets }) };
    match s.engine_apply(call) {
        Ok(_) => true,
        Err(message) => {
            s.say(Kind::Refusal { near: None }, "Layer presets", &message);
            false
        }
    }
}

pub fn save_current(s: &mut State) {
    let name = s.shown_appearance().preset_name.text.trim().to_owned();
    if name.is_empty() || s.engine.is_none() {
        return;
    }
    if builtins().iter().any(|preset| preset.name == name) {
        s.say(Kind::Refusal { near: None }, "Save Layer Preset", "Default presets cannot be modified.
Please use a different name.");
        return;
    }
    let saved = LayerPreset {
        name: name.clone(),
        active_layer: -2,
        flip_board: s.shown_appearance().flipped,
        layers: (0..PCB_LAYER_ID_COUNT).filter(|&id| visible_bits(s) >> id & 1 == 1).map(i64::from).collect(),
        render_layers: VISIBILITY_LAYERS.iter().filter(|&&(_, layer)| object_visible(s, layer)).map(|&(visibility, _)| visibility.to_owned()).collect(),
    };
    let mut user = stored(s);
    match user.iter_mut().find(|preset| preset.name == name) {
        Some(existing) => *existing = saved,
        None => user.push(saved),
    }
    if write(s, &user) {
        s.shown_appearance_mut().preset_name = rune::TextEdit::new("");
        used(s, &name);
    }
}

pub fn delete(s: &mut State, name: &str) {
    let mut user = stored(s);
    user.retain(|preset| preset.name != name);
    if write(s, &user) {
        s.shown_appearance_mut().mru.retain(|known| known != name);
    }
}

pub fn open_switcher(s: &mut State) {
    if !matches!(s.ui.view, View::Board | View::Footprint) || s.engine.is_none() || s.shown_layers().is_empty() {
        return;
    }
    if s.shown_appearance().switcher.is_some() {
        advance(s, true);
        return;
    }
    let items: Vec<_> = all(s).into_iter().map(|preset| preset.name).collect();
    if items.is_empty() {
        return;
    }
    let selected = current(s).and_then(|name| items.iter().position(|item| *item == name)).unwrap_or(0);
    s.shown_appearance_mut().switcher = Some(Switcher { viewports: false, items, selected });
}

fn advance(s: &mut State, forward: bool) {
    if let Some(switcher) = s.shown_appearance_mut().switcher.as_mut() {
        let count = switcher.items.len();
        switcher.selected = if forward { (switcher.selected + 1) % count } else { (switcher.selected + count - 1) % count };
    }
}

fn accept(s: &mut State) {
    if let Some(switcher) = s.shown_appearance_mut().switcher.take()
        && let Some(name) = switcher.items.get(switcher.selected)
    {
        if switcher.viewports {
            super::viewports::apply(s, name);
        } else {
            apply(s, name);
        }
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.shown_appearance().switcher.is_none() {
        return false;
    }
    tx.instant();
    match ev.key {
        Key::Escape => s.shown_appearance_mut().switcher = None,
        Key::Enter => accept(s),
        Key::Tab => advance(s, !ev.mods.shift),
        Key::Down => advance(s, true),
        Key::Up => advance(s, false),
        _ => return false,
    }
    true
}

pub fn view(s: &State) -> Option<El> {
    let switcher = s.shown_appearance().switcher.as_ref().filter(|_| matches!(s.ui.view, View::Board | View::Footprint))?;
    let c = &s.theme.c;
    let applied = if switcher.viewports { super::viewports::current(s) } else { current(s) };
    let rows = switcher.items.iter().enumerate().map(|(index, name)| {
        let lit = applied.as_ref() == Some(name);
        let focused = index == switcher.selected;
        row().key(format!("preset-switch-{index}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(8.0)
            .items_center()
            .radius(radius::ROW)
            .fill(if lit { c.active } else { rune::Color::TRANSPARENT })
            .border(1.0, if focused && !lit { c.ink_muted } else { rune::Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .motion(motion::FAST)
            .cursor(Cursor::Pointer)
            .role("menuitemradio").checked(lit).label(name)
            .on_press(move |s: &mut State| {
                if let Some(switcher) = s.shown_appearance_mut().switcher.as_mut() {
                    switcher.selected = index;
                }
                accept(s);
            })
            .child(el().w(space::DIALOG_PAD).children(lit.then(|| icon(&glyphs::CHECK, 14.0).color(c.ink))))
            .child(Cut::Middle.text(name).font(if lit { ty::LABEL_STRONG } else { ty::LABEL }).color(if lit { c.ink } else { c.ink_muted }))
            .child(spacer())
    });
    let panel = surface(c)
        .key("preset-switcher")
        .w(SWITCHER_W)
        .padding(4.0)
        .role("menu")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(if switcher.viewports { "Viewports" } else { "Layer presets" }).font(ty::LABEL_STRONG).color(c.ink)).child(spacer()))
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .children(rows);
    Some(row().key("preset-switcher-row").pin(Some(0.0), Some(crate::shell::frame::CANVAS_TOP), Some(0.0), None).justify_center().child(panel))
}

fn save_row(s: &State) -> El {
    let exists = all(s).iter().any(|preset| preset.name == s.shown_appearance().preset_name.text.trim());
    name_row(s, "preset", "Layer preset name", "Save preset", &s.shown_appearance().preset_name, |s| &mut s.shown_appearance_mut().preset_name, exists, save_current)
}

pub(super) fn name_row(s: &State, key: &str, placeholder: &str, idle: &str, value: &rune::TextEdit, edit: fn(&mut State) -> &mut rune::TextEdit, exists: bool, save: fn(&mut State)) -> El {
    let c = &s.theme.c;
    let empty = value.text.trim().is_empty();
    let label = match (empty, exists) {
        (true, _) => idle,
        (false, true) => "Overwrite",
        (false, false) => "Save",
    };
    let field = text_input(value, ty::LABEL)
        .color(c.ink)
        .key(format!("{key}-name"))
        .label(placeholder)
        .placeholder(placeholder, c.ink_muted.alpha(0.7))
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .py(4.0)
        .radius(radius::KEYCAP)
        .fill(c.well)
        .border(0.5, c.edge)
        .caret(c.accent, c.text_selection)
        .on_edit(edit)
        .on_input_key(move |s: &mut State, ev, _| match ev.key {
            Key::Enter => {
                save(s);
                true
            }
            _ => false,
        });
    row().key(format!("{key}-save-row"))
        .h(space::ROW_H)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .child(field)
        .child(
            el().key(format!("{key}-save"))
                .h(24.0)
                .px(10.0)
                .center()
                .radius(radius::TIP)
                .fill(c.well)
                .border(0.5, c.edge)
                .hover(c.hover)
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(label)
                .on_press(move |s: &mut State| save(s))
                .child(text(label).font(ty::LABEL_STRONG).color(if empty { c.ink_muted } else { c.ink })),
        )
}

pub fn rows(s: &State) -> Vec<El> {
    let c = &s.theme.c;
    let chosen = current(s);
    let mut rows: Vec<El> = all(s)
        .into_iter()
        .map(|preset| {
            let on = chosen.as_deref() == Some(preset.name.as_str());
            let name = preset.name.clone();
            let removed = preset.name.clone();
            row().key(format!("preset-{}", preset.name))
                .h(space::ROW_H)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(radius::ROW)
                .cursor(Cursor::Pointer)
                .hover(c.hover).press(c.pressed)
                .on_press(move |s: &mut State| apply(s, &name))
                .child(el().w(16.0).children(on.then(|| icon(&glyphs::CHECK, 14.0).color(c.ink))))
                .child(Cut::Middle.text(preset.name).font(ty::LABEL).color(c.ink))
                .child(spacer())
                .children((!preset.builtin).then(|| {
                    icon_button(c, format!("preset-delete-{removed}"), &glyphs::CLOSE, 24.0, false)
                        .help(format!("Delete preset {removed}"))
                        .on_press(move |s: &mut State| delete(s, &removed))
                }))
        })
        .collect();
    rows.push(save_row(s));
    rows
}

pub fn count(s: &State) -> usize {
    all(s).len()
}

pub fn scene(s: &mut State, switcher: bool) {
    s.set_view(View::Board);
    s.ui.layers_open = true;
    s.appearance.presets_open = true;
    apply(s, "Front Layers");
    apply(s, "Back Assembly View");
    s.appearance.preset_name = rune::TextEdit::new("Assembly review");
    save_current(s);
    apply(s, "Assembly review");
    s.appearance.preset_name = rune::TextEdit::new("Back copper");
    if switcher {
        open_switcher(s);
    }
}
