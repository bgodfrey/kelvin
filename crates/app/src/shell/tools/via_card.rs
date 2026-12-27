// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (ROUTER_TOOL::handleLayerSwitch, the SELECT_LAYER branch: the
// copper layers to choose from, the current layer left out for a blind or micro via) and pcbnew/sel_layer.cpp
// (PCB_ONE_LAYER_SELECTOR, the list of layers).

use rune::{Key, KeyEvent, El, Tx, el, row, spacer, text};

use super::super::chrome::{self, surface};
use super::super::{List, State, View};
use super::pair_card::names;
use super::route;
use super::size_card::menu_row;
use crate::theme::{motion, space, text as ty};

const CARD_W: f32 = 220.0;

pub fn open(s: &mut State, via_type: &'static str) {
    if s.ui.view == View::Board && route::routing_now(s) {
        s.tools.pair_card = false;
        s.tools.sizes = None;
        s.tools.via_card = Some(via_type);
    }
}

pub fn close(s: &mut State) {
    s.tools.via_card = None;
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tools.via_card.is_some() && s.ui.view == View::Board && route::routing_now(s) && ev.key == Key::Escape {
        tx.instant();
        close(s);
        return true;
    }
    false
}

fn title(via_type: &str) -> &'static str {
    match via_type {
        "blind" => "Blind or buried via to layer",
        "micro" => "Micro via to layer",
        _ => "Through via to layer",
    }
}

pub(super) fn origin(s: &State, rows: usize) -> [f32; 2] {
    let canvas = super::editor(s).canvas();
    let [at_x, at_y] = route::head_end(s).map_or([space::EDGE, crate::shell::frame::CANVAS_TOP - crate::shell::frame::BAR_H], |end| super::screen(s, end));
    let height = (rows as f32 + 1.0) * space::ROW_H + 9.0 + 8.0;
    let [viewport_w, viewport_h] = s.canvases[canvas].viewport();
    let [left, top] = crate::shell::frame::canvas_origin(s, canvas);
    let floor = viewport_h as f32 - crate::shell::frame::ABOVE_PALETTE;
    [left + at_x.min(viewport_w as f32 - CARD_W - space::EDGE).max(space::EDGE), top + at_y.min(floor - height).max(space::EDGE)]
}

pub fn view(s: &State) -> Option<El> {
    let via_type = s.tools.via_card?;
    if s.ui.view != View::Board || !route::routing_now(s) {
        return None;
    }
    let c = &s.theme.c;
    let current = s.shown_layer(s.active_layer()).map(|l| l.name.clone()).unwrap_or_default();
    let rows: Vec<El> = names(s)
        .into_iter()
        .filter(|(_, name)| via_type == "through" || *name != current)
        .map(|(layer, name)| {
            let target = name.clone();
            menu_row(s, format!("via-layer-{}", layer.0), name.clone(), name == current, move |s: &mut State| {
                close(s);
                route::place_via_on(s, via_type, &target);
            })
        })
        .collect();
    let [x, y] = origin(s, rows.len());
    let panel = surface(c)
        .key("via-card")
        .pin(Some(x), Some(y), None, None)
        .w(CARD_W)
        .padding(4.0)
        .role("menu")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(title(via_type)).font(ty::LABEL_STRONG).color(c.ink)).child(spacer()))
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(chrome::glide(List::RouteLayers, chrome::hovered(s, List::RouteLayers), space::ROW_H, rows.len(), rows, c));
    Some(panel)
}

pub(super) fn via_pair(s: &State) -> Option<(String, String)> {
    let copper: Vec<&str> = s.shown_layers().iter().filter(|row| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(row.id.0))).map(|row| row.name.as_str()).collect();
    let top = copper.iter().find(|name| **name == "F.Cu").or_else(|| copper.first())?;
    let bottom = copper.iter().find(|name| **name == "B.Cu").or_else(|| copper.last())?;
    Some((top.to_string(), bottom.to_string()))
}

pub(super) fn activate_via_copper(s: &mut State) {
    let active_copper = s.shown_layer(s.active_layer()).is_some_and(|row| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(row.id.0)));
    if active_copper {
        return;
    }
    let Some(top) = s.shown_layers().iter().find(|row| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(row.id.0))).map(|row| row.id) else { return };
    let was = s.shown_layer(s.active_layer()).map(|row| row.name.clone());
    s.set_active_layer(top);
    if let (Some(was), Some((top_name, bottom_name))) = (was, via_pair(s)) {
        s.say(crate::shell::feedback::Kind::Info, "Place Vias", format!("Vias use the copper pair {top_name}/{bottom_name}; the active layer was {was}."));
    }
}
