// Port of KiCad 10.0.8 pcbnew/sel_layer.cpp (ROUTER_TOOL::SelectCopperLayerPair and SELECT_COPPER_LAYERS_PAIR_DIALOG:
// the copper layers as two lists, the top and the bottom layer of the pair, and the preset pairs of the project)
// and pcbnew/tools/pcb_control.cpp (PCB_CONTROL::CycleLayerPresets).

use kelvin_engine::pcb::layer::{B_CU, F_CU, PcbLayerId};
use kelvin_engine::project::layer_pairs::{LayerPair, LayerPairInfo};
use rune::{Color, Cursor, El, Key, KeyEvent, TextEdit, Tx, col, edit_access, el, icon, row, spacer, text, text_input};
use serde_json::{Value, json};

use super::super::chrome::{self, Cut, surface};
use super::super::{List, State, View};
use super::route;
use super::size_card::{heading, menu_row};
use crate::theme::{motion, radius, space, text as ty};

const CARD_W: f32 = 420.0;
const TITLE: &str = "Layer pair";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Side {
    Top,
    Bottom,
}

pub fn open(s: &mut State) {
    if s.ui.view == View::Board && s.engine.is_some() {
        s.tools.via_card = None;
        s.tools.sizes = None;
        s.tools.pair_picker = None;
        s.tools.pair_card = true;
        sync_names(s);
    }
}

fn stored(s: &State) -> Vec<LayerPairInfo> {
    s.engine.as_ref().map(|engine| engine.route_layer_pairs().layer_pairs().to_vec()).unwrap_or_default()
}

fn sync_names(s: &mut State) {
    s.tools.pair_names = stored(s).iter().map(|info| TextEdit::new(info.name.as_deref().unwrap_or_default())).collect();
}

fn presets_json(s: &State, infos: &[LayerPairInfo]) -> Value {
    let layers = names(s);
    Value::Array(
        infos
            .iter()
            .map(|info| {
                let mut item = json!({ "top": name_of(&layers, info.pair.layer_a), "bottom": name_of(&layers, info.pair.layer_b), "enabled": info.enabled });
                if let Some(name) = &info.name {
                    item["name"] = json!(name);
                }
                item
            })
            .collect(),
    )
}

fn replace_presets(s: &mut State, infos: &[LayerPairInfo]) -> bool {
    let pairs = presets_json(s, infos);
    match route::session_step(s, "route.set_layer_pairs", json!({ "pairs": pairs }), TITLE) {
        Ok(()) => {
            s.doc.dirty = true;
            true
        }
        Err(error) => {
            s.say_refusal(TITLE, "route.set_layer_pair", &error);
            false
        }
    }
}

fn add_current(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let current = engine.route_layer_pairs().current_layer_pair();
    let mut infos = stored(s);
    if infos.iter().any(|info| info.pair.has_same_layers(&current)) {
        return;
    }
    infos.push(LayerPairInfo { pair: current, enabled: true, name: None });
    if replace_presets(s, &infos) {
        sync_names(s);
    }
}

fn remove(s: &mut State, index: usize) {
    let mut infos = stored(s);
    if index < infos.len() {
        infos.remove(index);
        if replace_presets(s, &infos) {
            sync_names(s);
        }
    }
}

fn toggle_enabled(s: &mut State, index: usize) {
    let mut infos = stored(s);
    if let Some(info) = infos.get_mut(index) {
        info.enabled = !info.enabled;
        replace_presets(s, &infos);
    }
}

fn rename(s: &mut State, index: usize) {
    let text = s.tools.pair_names.get(index).map(|edit| edit.text.trim().to_owned()).unwrap_or_default();
    let mut infos = stored(s);
    if let Some(info) = infos.get_mut(index) {
        info.name = (!text.is_empty()).then_some(text);
        replace_presets(s, &infos);
    }
}

pub fn close(s: &mut State) {
    s.tools.pair_picker = None;
    s.tools.pair_card = false;
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tools.pair_card && ev.key == Key::Escape {
        tx.instant();
        if s.tools.pair_picker.take().is_none() { close(s); }
        return true;
    }
    false
}

pub fn cycle(s: &mut State) {
    if s.ui.view == View::Board
        && let Err(error) = route::session_step(s, "route.cycle_layer_pair", json!({}), TITLE)
    {
        s.say_refusal(TITLE, "route.set_layer_pair", &error);
    }
}

fn pick(s: &mut State, top: &str, bottom: &str, close_after: bool) {
    match route::session_step(s, "route.set_layer_pair", json!({ "top": top, "bottom": bottom }), TITLE) {
        Ok(()) if close_after => close(s),
        Ok(()) => {}
        Err(error) => s.say_refusal(TITLE, "route.set_layer_pair", &error),
    }
}

pub fn suffix(s: &State) -> String {
    let Some(engine) = s.engine.as_ref() else { return String::new() };
    let pair = engine.route_layer_pairs().current_layer_pair();
    if pair.has_same_layers(&LayerPair::new(F_CU, B_CU)) {
        return String::new();
    }
    let layers = names(s);
    format!(" · {} / {}", name_of(&layers, pair.layer_a), name_of(&layers, pair.layer_b))
}

pub(super) fn names(s: &State) -> Vec<(PcbLayerId, String)> {
    let Some(board) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, b)| b) else { return Vec::new() };
    board.enabled_layers.cu_stack().into_iter().map(|layer| (layer, board.layer_name(layer))).collect()
}

fn layer_picker(s: &State, side: Side, name: String) -> El {
    let c = &s.theme.c;
    let label = if side == Side::Top { "Top layer" } else { "Bottom layer" };
    let open = s.tools.pair_picker == Some(side);
    row().key(format!("pair-{label}")).h(space::FIELD_H).grow(1.0).min_w(0.0)
        .px(space::ROW_PAD).gap(space::BUTTON_GAP).items_center().radius(radius::ROW)
        .fill(if open { c.active } else { c.hover }).press(c.pressed)
        .role("button").label(format!("{label}: {name}")).cursor(Cursor::Pointer).focusable(true)
        .on_press(move |s: &mut State| s.tools.pair_picker = (!open).then_some(side))
        .child(text(name.clone()).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0).truncate().help_when_truncated(name))
        .child(icon(&rune_kit::glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted))
}

fn layer_list(s: &State, layers: &[(PcbLayerId, String)], current: LayerPair, side: Side) -> El {
    let top = side == Side::Top;
    let chosen = if top { current.layer_a } else { current.layer_b };
    let rows = layers.iter().map(|(layer, name)| {
        let a = if top { name.clone() } else { name_of(layers, current.layer_a) };
        let b = if top { name_of(layers, current.layer_b) } else { name.clone() };
        menu_row(s, format!("pair-layer-{}", layer.0), name.clone(), *layer == chosen, move |s: &mut State| {
            pick(s, &a, &b, false);
            s.tools.pair_picker = None;
        })
    });
    chrome::scrolled(chrome::glide(List::RouteLayers, chrome::hovered(s, List::RouteLayers), space::ROW_H, layers.len(), rows, &s.theme.c)
        .max_h(space::ROW_H * 8.0))
}

fn name_of(layers: &[(PcbLayerId, String)], layer: PcbLayerId) -> String {
    layers.iter().find(|(l, _)| *l == layer).map(|(_, name)| name.clone()).unwrap_or_default()
}

pub fn view(s: &State) -> Option<El> {
    if !s.tools.pair_card || s.ui.view != View::Board {
        return None;
    }
    let c = &s.theme.c;
    let settings = s.engine.as_ref()?.route_layer_pairs();
    let current = settings.current_layer_pair();
    let layers = names(s);
    let presets = settings.layer_pairs();
    let preset_rows = presets.iter().enumerate().map(|(i, info)| preset_row(s, &layers, i, info, info.pair.has_same_layers(&current)));
    let presets_block = (!presets.is_empty()).then(|| col().child(heading(s, "Presets")).children(preset_rows).child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule)));
    let add_exists = presets.iter().any(|info| info.pair.has_same_layers(&current));
    let add = row().px(space::ROW_PAD).py(4.0).child(add_button(s, add_exists));
    let selectors = row().px(space::ROW_PAD).h(space::ROW_H).gap(space::BUTTON_GAP).items_center()
        .child(text("Route between").font(ty::LABEL_STRONG).color(c.ink))
        .child(layer_picker(s, Side::Top, name_of(&layers, current.layer_a)))
        .child(text("and").font(ty::LABEL).color(c.ink_muted))
        .child(layer_picker(s, Side::Bottom, name_of(&layers, current.layer_b)));
    let picker = s.tools.pair_picker.map(|side| layer_list(s, &layers, current, side));
    let warning = (current.layer_a == current.layer_b).then(|| row().px(space::ROW_PAD).py(4.0).child(text("Top and bottom layers are the same.").font(ty::MICRO).color(c.warning)));
    let panel = surface(c)
        .key("pair-card")
        .w(CARD_W)
        .padding(space::ROW_PAD)
        .role("menu")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(selectors)
        .children(picker)
        .children(warning)
        .children(presets_block)
        .child(row().items_center().child(add).child(spacer()).child(
            chrome::button(&s.theme.kit, "pair-done", "Done", chrome::Weight::Primary).mx(space::ROW_PAD).on_press(close),
        ));
    let [left, top, width, height] = crate::shell::frame::Frame::of(s, s.ui.window_size).focus_rect(s);
    let [x, y, ..] = rune::memo::layout("board-tools").unwrap_or([left, top + height - crate::shell::frame::ABOVE_PALETTE, 0.0, 0.0]);
    let x = x.clamp(left, left + (width - CARD_W).max(0.0));
    let bottom = s.ui.window_size[1] - y + space::BUTTON_GAP;
    Some(chrome::scrolled(panel.max_h((y - top - space::DIALOG_PAD).max(space::ROW_H)))
        .pin(Some(x), None, None, Some(bottom)))
}

fn preset_row(s: &State, layers: &[(PcbLayerId, String)], index: usize, info: &LayerPairInfo, current: bool) -> El {
    let c = &s.theme.c;
    let (top, bottom) = (name_of(layers, info.pair.layer_a), name_of(layers, info.pair.layer_b));
    let label = format!("{top} / {bottom}");
    let mark = el()
        .size(14.0, 14.0)
        .center()
        .radius(radius::TIP)
        .fill(if info.enabled { c.ink } else { Color::TRANSPARENT })
        .border(if info.enabled { 0.0 } else { 1.0 }, c.edge)
        .child(icon(&rune_kit::glyphs::CHECK, 12.0).color(c.panel).opacity(if info.enabled { 1.0 } else { 0.0 }));
    let enable = row()
        .key(format!("pair-enable-{index}"))
        .size(24.0, space::ROW_H)
        .items_center()
        .justify_center()
        .cursor(Cursor::Pointer)
        .focusable(true).role("checkbox")
        .checked(info.enabled)
        .label("Enabled")
        .on_press(move |s: &mut State| toggle_enabled(s, index))
        .child(mark);
    let activate = row()
        .key(format!("pair-preset-{index}"))
        .h(space::ROW_H)
        .w(200.0)
        .px(6.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if current { c.hover } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .focusable(true).role("menuitem")
        .on_press(move |s: &mut State| pick(s, &top, &bottom, true))
        .child(Cut::Tail.text(label).font(ty::LABEL).color(c.ink));
    let name_edit = text_input(s.tools.pair_names.get(index).unwrap_or(&s.palette.spare), ty::BODY)
        .color(c.ink)
        .key(format!("pair-name-{index}"))
        .label("Preset name")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(move |s: &mut State| match s.tools.pair_names.get_mut(index) {
            Some(edit) => edit,
            None => &mut s.palette.spare,
        }))
        .on_input_change(move |s: &mut State, _| rename(s, index));
    let name_box = row().h(24.0).grow(1.0).min_w(0.0).px(6.0).items_center().fill(c.well).radius(radius::ROW).border(0.5, c.edge).focus_within_ring(1.0, -1.0, c.accent).child(name_edit);
    let remove_button = el()
        .key(format!("pair-remove-{index}"))
        .size(24.0, 24.0)
        .center()
        .radius(radius::TIP)
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true).role("button")
        .label("Delete preset")
        .on_press(move |s: &mut State| remove(s, index))
        .child(icon(&rune_kit::glyphs::CLOSE, 14.0).color(c.ink_muted));
    row().px(space::ROW_PAD).gap(6.0).items_center().child(enable).child(activate).child(name_box).child(remove_button)
}

fn add_button(s: &State, exists: bool) -> El {
    let button = chrome::button_if(&s.theme.kit, "pair-add", "Add to presets", chrome::Weight::Secondary, !exists);
    if exists { button } else { button.on_press(add_current) }
}

pub fn scene(s: &mut State, kind: &str) {
    s.ui.view = View::Board;
    open(s);
    if kind == "presets" {
        pick(s, "F.Cu", "B.Cu", false);
        add_current(s);
        s.tools.pair_names[0] = TextEdit::new("Outer");
        rename(s, 0);
        pick(s, "B.Cu", "B.Cu", false);
        add_current(s);
        toggle_enabled(s, 1);
        pick(s, "F.Cu", "B.Cu", false);
    }
    if kind == "inner" {
        let layers = names(s);
        if let (Some((_, top)), Some((_, bottom))) = (layers.get(1), layers.last()) {
            let (top, bottom) = (top.clone(), bottom.clone());
            pick(s, &top, &bottom, false);
            s.tools.pair_picker = Some(Side::Top);
        }
    }
}

#[cfg(test)]
mod tests {
    

    use super::*;

    #[test]
    fn a_change_of_the_project_file_alone_is_unsaved_work_and_leaving_asks_first() {
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("rv-fix4-project-only");
        open(&mut s);
        assert!(!s.unsaved_work() && !s.doc.dirty);
        pick(&mut s, "F.Cu", "B.Cu", false);
        add_current(&mut s);
        let engine = s.engine.as_ref().unwrap();
        assert!(engine.project_modified() && engine.modified().is_empty(), "only the project file changed");
        assert!(s.unsaved_work(), "closing must ask");
        assert!(s.doc.dirty, "the window shows the change");
        assert!(crate::shell::model::Document::from_engine(engine, &[]).dirty, "and a rebuilt view keeps showing it");
        let left = std::rc::Rc::new(std::cell::Cell::new(false));
        let gone = left.clone();
        s.before_leaving_the_project(move |_| gone.set(true));
        assert!(!left.get(), "leaving waits for the answer");
        assert!(s.save_now());
        assert!(!s.unsaved_work() && !s.doc.dirty, "a save clears it");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
