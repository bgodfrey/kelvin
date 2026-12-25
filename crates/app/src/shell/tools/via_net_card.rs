// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (VIA_PLACER::selectPossibleNetsByPopupMenu: the menu "Select Net:"
// that opens when filled zones of more than one net cover the via, numbered 1 to 9 as KiCad numbers its rows).

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use rune::{El, Key, KeyEvent, Tx, el, row, spacer, text};
use serde_json::json;

use super::super::chrome::{self, surface};
use super::super::{List, State, View};
use super::size_card::menu_row;
use crate::theme::{motion, space, text as ty};

const CARD_W: f32 = 240.0;

pub struct ViaNets {
    at: V2,
    nets: Vec<String>,
}

pub fn ask(s: &mut State, at: V2) -> bool {
    let nets = s.engine.as_ref().map(|engine| engine.via_zone_nets(at)).unwrap_or_default();
    if nets.is_empty() {
        return false;
    }
    s.tools.via_nets = Some(ViaNets { at, nets });
    true
}

pub fn close(s: &mut State) -> bool {
    s.tools.via_nets.take().is_some()
}

fn pick(s: &mut State, index: usize) {
    let Some(card) = s.tools.via_nets.take() else { return };
    let Some(net) = card.nets.get(index) else { return };
    let mut args = super::draw::via_args(s, card.at);
    args["net"] = json!(net);
    s.engine_send(Call { command: "board.add_via".into(), args }, crate::shell::engine_away::Preview::None, |_| {});
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tools.via_nets.is_none() || s.ui.view != View::Board {
        return false;
    }
    tx.instant();
    match &ev.key {
        Key::Escape => {
            close(s);
        }
        Key::Text(digits) => {
            if let Some(index) = digits.chars().next().and_then(|c| c.to_digit(10)).and_then(|d| d.checked_sub(1)) {
                pick(s, index as usize);
            }
        }
        _ => {}
    }
    true
}

pub fn view(s: &State) -> Option<El> {
    let card = s.tools.via_nets.as_ref()?;
    if s.ui.view != View::Board {
        return None;
    }
    let c = &s.theme.c;
    let rows = card.nets.iter().enumerate().map(|(i, net)| {
        let label = if i < 9 { format!("{}  {}", i + 1, super::super::net_name::display_net(net)) } else { super::super::net_name::display_net(net) };
        menu_row(s, format!("via-net-{i}"), label, false, move |s: &mut State| pick(s, i))
    });
    let panel = surface(c)
        .key("via-net-card")
        .w(CARD_W)
        .padding(4.0)
        .role("menu")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text("Select Net:").font(ty::LABEL_STRONG).color(c.ink)).child(spacer()))
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(chrome::glide(List::ViaNets, chrome::hovered(s, List::ViaNets), space::ROW_H, card.nets.len(), rows, c));
    let placed = rune::memo::layout_size("shell").map(|[width, height]| {
        let canvas = &s.canvases[super::super::BOARD];
        let [origin_x, origin_y] = super::super::frame::canvas_origin(s, super::super::BOARD);
        let [local_x, local_y] = super::screen(s, card.at);
        let x = origin_x + if canvas.scene.mirror { canvas.viewport()[0] as f32 - local_x } else { local_x };
        let y = origin_y + local_y;
        let h = 45.0 + card.nets.len() as f32 * space::ROW_H;
        let clear = [width, (origin_y + canvas.viewport()[1] as f32 - crate::shell::frame::ABOVE_PALETTE + space::EDGE).min(height)];
        super::super::palette::menu::place_popup([x, y, x, y], [CARD_W, h], None, clear)
    });
    match placed {
        Some([x, y]) => Some(el().key("via-net-row").pin(Some(x), Some(y), None, None).child(panel)),
        None => Some(row().key("via-net-row").pin(Some(0.0), Some(crate::shell::frame::CANVAS_TOP), Some(0.0), None).justify_center().child(panel)),
    }
}

pub fn scene(s: &mut State) {
    super::draw_scene(s, "via", "started");
    let nets: Vec<String> = s.doc.nets.iter().filter(|net| !net.name.is_empty()).take(3).map(|net| net.name.clone()).collect();
    let at = super::draw_tool(s).map(|d| d.end).unwrap_or_default();
    s.tools.via_nets = Some(ViaNets { at, nets });
}
