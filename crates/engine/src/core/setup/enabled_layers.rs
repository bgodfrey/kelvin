// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleSetBoardEnabledLayers), pcbnew/board.cpp (BOARD::RemoveAllItemsOnLayer,
// BOARD::HasItemsOnLayer) and pcbnew/board_design_settings.cpp (BOARD_DESIGN_SETTINGS::SetEnabledLayers).

use serde_json::Value;

use crate::kiid::Kiid;
use crate::pcb::layer::{Lset, PcbLayerId, B_CRTYD, B_CU, EDGE_CUTS, F_CRTYD, F_CU, MARGIN};
use crate::pcb::track::{BoardTrack, ViaType};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::pcb_item::BoardItem;
use super::super::CommandError;
use super::layers::has_items_on_layer;

pub const SET_ENABLED_LAYERS: CommandDef = CommandDef {
    name: "board.set_enabled_layers",
    effects: &[],
    title: "Set the enabled layers of the board",
    description: "Sets the enabled layers and the number of copper layers as the IPC API command SetBoardEnabledLayers does: the courtyards, \
                  Edge.Cuts and Margin are always enabled, the copper layers are the first copper_layers of the stack, and the stackup \
                  is not changed. The items on a layer that is no longer enabled are removed, except footprints, their children, and \
                  through vias; a zone loses the layer, and a blind or buried via is removed when one of its end layers goes. Groups, \
                  generators, markers and points on a removed layer stay.",
    args: &[
        ArgDef::new("layers", ArgKind::Json, "The layers to enable: a list of layer names such as User.1.").required(),
        ArgDef::new("copper_layers", ArgKind::Integer, "The number of copper layers, an even number from 0 to 32.").required(),
    ],
    kicad_actions: &[],
    run: set_enabled_layers,
};

fn sanitized(requested: Lset, copper_layers: i64) -> Lset {
    let mut enabled = requested.or(Lset::of(&[EDGE_CUTS, MARGIN, F_CRTYD, B_CRTYD]));
    enabled = enabled.without(Lset::all_cu());
    enabled.or(Lset::all_cu_mask(copper_layers as i32))
}

fn set_enabled_layers(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Array(names) = args.json("layers") else {
        return Err(CommandError::bad_argument("layers", "the value is a list"));
    };
    let count = args.int("copper_layers");
    if !(0..=32).contains(&count) || count % 2 != 0 {
        return Err(CommandError::bad_argument("copper_layers", "the value is an even number from 0 to 32"));
    }
    let mut requested = Lset::EMPTY;
    for (index, name) in names.iter().enumerate() {
        let name = name.as_str().unwrap_or_default();
        let layer = PcbLayerId::name_to_layer(name).ok_or_else(|| CommandError::argument(&format!("layers[{index}]"), format!("no layer is named {name:?}")))?;
        requested.set(layer);
    }
    let enabled = sanitized(requested, count);
    let board = commit.design().pcb();
    let previous = board.enabled_layers;
    let removed: Vec<PcbLayerId> = previous.without(enabled).seq().filter(|&layer| has_items_on_layer(board, layer)).collect();
    let mut mask = enabled;
    for layer in [F_CU, B_CU, F_CRTYD, B_CRTYD, EDGE_CUTS, MARGIN] {
        mask.set(layer);
    }
    let copper_count = mask.and(Lset::all_cu()).count() as i32;
    commit.edit_board_settings(|settings| {
        settings.enabled_layers = mask;
        settings.copper_layer_count = copper_count;
        Ok(())
    })?;
    commit.output(serde_json::json!({ "removed_layers": removed.iter().map(|layer| layer.name()).collect::<Vec<_>>() }));
    for layer in removed {
        remove_all_items_on_layer(commit, layer)?;
    }
    Ok(())
}

pub(super) fn remove_all_items_on_layer(commit: &mut Commit, layer: PcbLayerId) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let (count, front, back) = (board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back);
    let mut gone: Vec<Kiid> = Vec::new();
    let mut reduced: Vec<(Kiid, Lset)> = Vec::new();
    for drawing in &board.drawings {
        if drawing.layer_set().contains(layer) && !drawing.layer_set().without(Lset::of(&[layer])).any() {
            gone.push(drawing.uuid());
        }
    }
    for track in &board.tracks {
        match track {
            BoardTrack::Via(via) if via.via_type == ViaType::Through => {}
            BoardTrack::Via(via) => {
                let (top, bottom) = via.layer_pair();
                if track.layer_set(count, front, back).contains(layer) && (top == layer || bottom == layer) {
                    gone.push(via.uuid);
                }
            }
            BoardTrack::Track(segment) => {
                let set = segment.layer_set();
                if set.contains(layer) && !set.without(Lset::of(&[layer])).any() {
                    gone.push(segment.uuid);
                }
            }
        }
    }
    for zone in &board.zones {
        if zone.layers.contains(layer) {
            let rest = zone.layers.without(Lset::of(&[layer]));
            if rest.any() {
                reduced.push((zone.uuid, rest));
            } else {
                gone.push(zone.uuid);
            }
        }
    }
    for (id, rest) in reduced {
        commit.modify(DocId::Board, id, |item| {
            if let Item::Board(BoardItem::Zone(zone)) = item {
                zone.set_layer_set(rest);
            }
        })?;
    }
    for id in gone {
        commit.remove(DocId::Board, id)?;
    }
    Ok(())
}
