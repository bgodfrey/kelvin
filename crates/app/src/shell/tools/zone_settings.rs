use kelvin_engine::geom::V2;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::{Value, json};

use super::super::{BOARD, State};
use super::draw::Kind;
use super::Active;
use crate::shell::palette::form::Creating;

fn selected_net(s: &State) -> Option<i32> {
    let board = s.board()?;
    s.selected.iter().find_map(|id| match board.tracks.iter().find(|t| t.uuid() == *id)? {
        BoardTrack::Track(t) => Some(t.net),
        BoardTrack::Via(v) => Some(v.net),
    })
    .filter(|net| *net > 0)
}

pub fn start_net(s: &State) -> Option<i32> {
    s.net.filter(|net| *net > 0).or_else(|| selected_net(s)).or(s.tools.zone_net)
}

fn net_under(s: &State, at: V2) -> Option<i32> {
    let pcb = s.pcb.as_ref()?;
    let canvas = &s.canvases[BOARD];
    let slop = (4.0 / canvas.points_per_nm).round() as i32;
    pcb.net_at(&canvas.scene, pcb.board(), at, slop)
}

pub fn ask(s: &mut State) {
    if s.ui.view == crate::shell::View::Footprint {
        return;
    }
    let Some(Active::Draw(d)) = &s.tools.active else { return };
    let (kind, Some(first)) = (d.kind(), d.first_corner()) else { return };
    let rule_area = kind == Kind::RuleArea;
    let Some(row) = s.doc.layer(s.doc.active_layer) else { return };
    let (layer, name) = (PcbLayerId(i32::from(row.id.0)), row.name.clone());
    let Some(template) = s.engine.as_ref().and_then(|engine| engine.zone_template(layer, rule_area)) else { return };
    let corner = |dx: i32, dy: i32| json!([first.x + dx, first.y + dy]);
    let base = json!({ "layer": name, "points": [corner(0, 0), corner(1_000_000, 0), corner(0, 1_000_000)] });
    let net = if rule_area || !template.is_on_copper_layer() { 0 } else { net_under(s, first).or_else(|| start_net(s)).unwrap_or(0) };
    let command = if rule_area { "board.add_rule_area" } else { "board.add_zone" };
    let dialog = match (rule_area, template.is_on_copper_layer()) {
        (true, _) => &crate::dialogs::pcb::RULE_AREA_PROPERTIES,
        (false, true) => &crate::dialogs::pcb::COPPER_ZONE_PROPERTIES,
        (false, false) => &crate::dialogs::pcb::NON_COPPER_ZONE_PROPERTIES,
    };
    crate::dialogs::open_new(s, dialog, Creating { command, base, layer, net, flat: false });
}

pub fn settled(s: &mut State, settings: Value) {
    let net = settings["net"].as_str().and_then(|name| s.doc.nets.iter().find(|n| n.name == name)).map(|n| n.code);
    if let Some(Active::Draw(d)) = &mut s.tools.active {
        d.set_settings(settings, net);
    }
}

pub fn abandon(s: &mut State) {
    if let Some(Active::Draw(d)) = &mut s.tools.active {
        d.abandon_outline();
    }
}
