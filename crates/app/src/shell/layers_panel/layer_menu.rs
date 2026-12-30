// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (rebuildLayerContextMenu, OnLayerContextMenu, and the built-in layer presets that the menu applies).

use kelvin_engine::pcb::layer::{B_CRTYD, B_FAB, B_MASK, B_SILKS, EDGE_CUTS, F_CRTYD, F_FAB, F_MASK, F_SILKS, Lset, PcbLayerId};
use kelvin_engine::pcb::layer_direction::{TrackDirection, TrackDirections};
use kelvin_engine::settings::layer_id::is_copper_layer;
use serde_json::json;

use super::super::State;
use super::super::palette::menu::{Menu, Pick, Row};
use super::super::model::LayerId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerPick {
    ShowAllCopper,
    HideAllCopper,
    HideAllButActive,
    ShowAllNonCopper,
    HideAllNonCopper,
    ShowAll,
    HideAll,
    FrontAssembly,
    Front,
    InnerCopper,
    Back,
    BackAssembly,
    Direction(LayerId, Option<TrackDirection>),
}

fn item(label: &str, pick: LayerPick) -> Row {
    Row::Item { label: label.to_owned(), keys: Vec::new(), pick: Pick::Layer(pick), disabled: None, checked: None }
}

pub fn direction(s: &State, id: LayerId) -> Option<TrackDirection> {
    let project = s.engine.as_ref()?.project.as_ref()?;
    TrackDirections::read(Some(&project.file)).get(PcbLayerId(i32::from(id.0)))
}

pub fn open_on(s: &mut State, at: [f32; 2], id: LayerId) {
    open(s, at);
    let current = direction(s, id);
    let choices = [("No Preferred Direction", None), ("Prefer Horizontal Tracks", Some(TrackDirection::Horizontal)), ("Prefer Vertical Tracks", Some(TrackDirection::Vertical))];
    let rows = choices.map(|(label, choice)| Row::Item { label: label.to_owned(), keys: Vec::new(), pick: Pick::Layer(LayerPick::Direction(id, choice)), disabled: None, checked: Some(choice == current) });
    if let Some(menu) = &mut s.palette.menu {
        menu.rows.splice(0..0, rows.into_iter().chain([Row::Separator]));
    }
}

pub fn open(s: &mut State, at: [f32; 2]) {
    let inner = s.shown_layers().iter().filter(|l| is_copper_layer(i32::from(l.id.0))).count() > 2;
    let mut rows = vec![
        item("Show All Copper Layers", LayerPick::ShowAllCopper),
        item("Hide All Copper Layers", LayerPick::HideAllCopper),
        Row::Separator,
        item("Hide All Layers But Active", LayerPick::HideAllButActive),
        Row::Separator,
        item("Show All Non Copper Layers", LayerPick::ShowAllNonCopper),
        item("Hide All Non Copper Layers", LayerPick::HideAllNonCopper),
        Row::Separator,
        item("Show All Layers", LayerPick::ShowAll),
        item("Hide All Layers", LayerPick::HideAll),
        Row::Separator,
        item("Show Only Front Assembly Layers", LayerPick::FrontAssembly),
        item("Show Only Front Layers", LayerPick::Front),
    ];
    if inner {
        rows.push(item("Show Only Inner Layers", LayerPick::InnerCopper));
    }
    rows.push(item("Show Only Back Layers", LayerPick::Back));
    rows.push(item("Show Only Back Assembly Layers", LayerPick::BackAssembly));
    s.palette.menu = Some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

fn preset(pick: LayerPick) -> Lset {
    let edge = Lset::of(&[EDGE_CUTS]);
    match pick {
        LayerPick::FrontAssembly => Lset::of(&[F_SILKS, F_MASK, F_FAB, F_CRTYD]).or(edge),
        LayerPick::Front => Lset::front_mask().or(edge),
        LayerPick::InnerCopper => Lset::internal_cu().or(edge),
        LayerPick::Back => Lset::back_mask().or(edge),
        LayerPick::BackAssembly => Lset::of(&[B_SILKS, B_MASK, B_FAB, B_CRTYD]).or(edge),
        _ => Lset::EMPTY,
    }
}

fn copper_and_edge() -> Lset {
    Lset::all_cu().or(Lset::of(&[EDGE_CUTS]))
}

pub fn pick(s: &mut State, pick: LayerPick) {
    if let LayerPick::Direction(id, choice) = pick {
        s.run_command("board_layers.set_track_direction", json!({ "layer": PcbLayerId(i32::from(id.0)).name(), "direction": choice.map_or("none", TrackDirection::name) }));
        return;
    }
    let current = s.active_layer();
    let mut shown: Vec<(LayerId, bool)> = s.shown_layers().iter().map(|l| (l.id, l.visible)).collect();
    let layer = |id: LayerId| PcbLayerId(i32::from(id.0));
    let all_copper = copper_and_edge();
    for (id, on) in &mut shown {
        let was = *on;
        *on = match pick {
            LayerPick::ShowAll => true,
            LayerPick::HideAll => false,
            LayerPick::ShowAllCopper => was || all_copper.contains(layer(*id)),
            LayerPick::HideAllCopper => was && !all_copper.contains(layer(*id)),
            LayerPick::HideAllNonCopper => was && all_copper.contains(layer(*id)),
            LayerPick::ShowAllNonCopper => was || !all_copper.contains(layer(*id)),
            LayerPick::HideAllButActive => *id == current,
            preset_pick => preset(preset_pick).contains(layer(*id)),
        };
    }
    let first_visible = shown.iter().filter(|(_, on)| *on).map(|(id, _)| *id).min_by_key(|id| id.0);
    if matches!(pick, LayerPick::HideAllCopper | LayerPick::HideAllNonCopper) && !shown.iter().any(|(id, on)| *id == current && *on) {
        if let Some(first) = first_visible {
            s.set_active_layer(first);
        }
    }
    for layer_row in s.shown_layers_mut() {
        if let Some((_, on)) = shown.iter().find(|(id, _)| *id == layer_row.id) {
            layer_row.visible = *on;
        }
    }
    s.redraw_layers();
}
