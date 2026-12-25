// Port of KiCad 10.0.8 pcbnew/tools/global_edit_tool.cpp (SwapLayers, swapBoardItem) and pcbnew/dialogs/dialog_swap_layers.cpp (TransferDataFromWindow).

use std::collections::{BTreeMap, HashSet};

use serde_json::json;

use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::track::{BoardTrack, ViaType};
use crate::kiid::Kiid;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, set_item_property};
use super::commit::Commit;
use super::pcb_edit::modify_zone;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::pcb_property::layer_by_name;
use super::CommandError;

pub(super) const SWAP_LAYERS: CommandDef = CommandDef {
    name: "board.swap_layers",
    effects: &[],
    title: "Swap layers",
    description: "Moves the items of copper layers to other copper layers, as KiCad's Swap Layers does: tracks, vias that are not \
                  through vias, zones and graphic items of the board, not the items of footprints and not the members of tuning \
                  patterns. map is an object from a source layer name to a destination layer name, for example \
                  {\"F.Cu\": \"B.Cu\", \"B.Cu\": \"F.Cu\"}; a layer that is not in the map stays. Both ends must be enabled copper layers.",
    args: &[ArgDef::new("map", ArgKind::Json, "An object from a copper layer name to the copper layer name that takes its items.").required()],
    kicad_actions: &["pcbnew.GlobalEdit.swapLayers"],
    run: swap_layers,
};

fn swap_layers(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let copper = Lset::all_cu_mask(board.copper_layer_count);
    let Some(object) = args.json("map").as_object() else {
        return Err(CommandError::argument("map", "the map is an object from layer names to layer names".to_string()));
    };
    let mut layer_map: BTreeMap<i32, PcbLayerId> = BTreeMap::new();
    for (from, to) in object {
        let layer_of = |name: &str| layer_by_name(board, name).filter(|&layer| copper.contains(layer)).ok_or_else(|| CommandError::argument("map", format!("{name:?} is not an enabled copper layer of the board")));
        let (source, destination) = (layer_of(from)?, layer_of(to.as_str().unwrap_or_default())?);
        layer_map.insert(i32::from(source.0), destination);
    }
    let mapped = |layer: PcbLayerId| layer_map.get(&i32::from(layer.0)).copied().unwrap_or(layer);
    let patterned: HashSet<Kiid> = board.generators.iter().flat_map(|generator| generator.members.iter().copied()).collect();
    let mut tracks: Vec<(Kiid, BoardTrack)> = Vec::new();
    for track in &board.tracks {
        let (id, swapped) = match track {
            BoardTrack::Via(via) => {
                if via.via_type == ViaType::Through {
                    continue;
                }
                let (top, bottom) = via.layer_pair();
                let mut swapped = via.clone();
                swapped.padstack.drill.start = mapped(top);
                swapped.padstack.drill.end = mapped(bottom);
                (via.uuid, BoardTrack::Via(swapped))
            }
            BoardTrack::Track(track) => {
                let mut swapped = track.clone();
                swapped.layer = mapped(track.layer);
                (track.uuid, BoardTrack::Track(swapped))
            }
        };
        if !patterned.contains(&id) && &swapped != track {
            tracks.push((id, swapped));
        }
    }
    let zones: Vec<(Kiid, Lset)> = board
        .zones
        .iter()
        .filter_map(|zone| {
            let layers = (0..crate::pcb::layer::PCB_LAYER_ID_COUNT).map(PcbLayerId).filter(|&layer| zone.layers.contains(layer)).fold(Lset::EMPTY, |set, layer| set.or(Lset::of(&[mapped(layer)])));
            (layers != zone.layers).then_some((zone.uuid, layers))
        })
        .collect();
    let drawings: Vec<(Kiid, String)> = board
        .drawings
        .iter()
        .filter_map(|drawing| {
            let layer = drawing.layer();
            (mapped(layer) != layer).then(|| (drawing.uuid(), mapped(layer).name()))
        })
        .collect();
    for (id, swapped) in tracks {
        commit.modify(DocId::Board, id, |slot| *slot = Item::Board(BoardItem::Track(swapped)))?;
    }
    for (id, layers) in zones {
        modify_zone(commit, id, |zone| {
            zone.set_layer_set(layers);
        })?;
    }
    for (id, name) in drawings {
        set_item_property(commit, id, None, "Layer", &json!(name))?;
    }
    Ok(())
}
