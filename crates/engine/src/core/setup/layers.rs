// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_layers.cpp (TransferDataToWindow, transferDataFromWindow,
// testLayerNames, getRemovedLayersWithItems).

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;
use crate::pcb::drc::describe::{item_description, item_map};
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::Pad;
use crate::pcb::track::{BoardTrack, ViaType};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::pcb_item::BoardItem;
use super::super::CommandError;
use super::enabled_layers::remove_all_items_on_layer;

const FRONT_TECH: [PcbLayerId; 6] = [F_CRTYD, F_FAB, F_ADHES, F_PASTE, F_SILKS, F_MASK];
const BACK_TECH: [PcbLayerId; 12] = [B_MASK, B_SILKS, B_PASTE, B_ADHES, B_FAB, B_CRTYD, EDGE_CUTS, MARGIN, ECO1_USER, ECO2_USER, CMTS_USER, DWGS_USER];
pub(super) const MANDATORY: [PcbLayerId; 6] = [F_CU, B_CU, F_CRTYD, B_CRTYD, EDGE_CUTS, MARGIN];
const COPPER_TYPES: [(LayerType, &str); 4] =
    [(LayerType::Signal, "signal"), (LayerType::Power, "power"), (LayerType::Mixed, "mixed"), (LayerType::Jumper, "jumper")];
const USER_TYPES: [(LayerType, &str); 3] = [(LayerType::Aux, "auxiliary"), (LayerType::Front, "front"), (LayerType::Back, "back")];

fn rows(board: &Board) -> Vec<PcbLayerId> {
    let mut layers = FRONT_TECH.to_vec();
    layers.extend(board.enabled_layers.cu_stack());
    layers.extend(BACK_TECH);
    layers.extend(board.enabled_layers.and(Lset::user_defined_layers()).seq());
    layers
}

fn type_names(layer: PcbLayerId) -> &'static [(LayerType, &'static str)] {
    if layer.is_copper() {
        &COPPER_TYPES
    } else if layer.0 >= USER_1.0 {
        &USER_TYPES
    } else {
        &[]
    }
}

fn shown_type(board: &Board, layer: PcbLayerId) -> Option<&'static str> {
    let names = type_names(layer);
    let current = board.layer_type(layer);
    names.first().map(|first| names.iter().find(|(ty, _)| *ty == current).unwrap_or(first).1)
}

pub fn read_layers(board: Option<&Board>) -> Value {
    let Some(board) = board else { return json!({ "layers": [] }) };
    let layers: Vec<Value> = rows(board)
        .into_iter()
        .map(|layer| {
            json!({
                "id": layer.name(),
                "name": board.layer_name(layer),
                "type": shown_type(board, layer),
                "enabled": board.is_layer_enabled(layer),
                "mandatory": layer.is_copper() || MANDATORY.contains(&layer),
            })
        })
        .collect();
    json!({ "layers": layers })
}

pub const LAYERS: CommandDef = CommandDef {
    name: "board_layers.set",
    effects: &[],
    title: "Set board layers",
    description: "Names, types, and enables the board's layers, as the Board Editor Layers page of Board Setup \
                  does. Each entry names a layer by its standard name (F.Cu, User.1, ...) with name, type, and \
                  enabled; an absent field keeps its value. Copper types are signal, power, mixed, or jumper; user \
                  layer types are auxiliary, front, or back. The copper layer count is set by the physical \
                  stackup. A layer that still holds board items is not removed unless delete_items is true. The \
                  setup query with page board_layers returns them.",
    args: &[
        ArgDef::new("layers", ArgKind::Json, "List of {\"id\": standard layer name (required), \"name\": display name, \"type\": layer type or null for layers without one, \"enabled\": true or false}; a read-back mandatory field is accepted unchanged. Omitted fields are kept. Example: [{\"id\":\"User.1\",\"name\":\"Assembly\",\"type\":\"front\",\"enabled\":true}].").required(),
        ArgDef::new("delete_items", ArgKind::Bool, "true deletes the board items on the layers that this call disables; false (default) refuses the call when such a layer holds items.").default("false"),
    ],
    kicad_actions: &[],
    run: layers_set,
};

const BAD_CHARS: &str = "*?\\/:\"<>|%";

fn ids_on_layer(board: &Board, layer: PcbLayerId) -> impl Iterator<Item = Kiid> + '_ {
    let (count, front, back) = (board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back);
    let track_on = move |track: &&BoardTrack| match track {
        BoardTrack::Via(via) if via.via_type == ViaType::Through => false,
        BoardTrack::Via(via) => {
            let (top, bottom) = via.layer_pair();
            top == layer || bottom == layer
        }
        _ => track.layer_set(count, front, back).contains(layer),
    };
    let drawings = board.drawings.iter().filter(move |drawing| drawing.layer_set().contains(layer)).map(Drawing::uuid);
    let zones = board.zones.iter().filter(move |zone| zone.layers.contains(layer)).map(|zone| zone.uuid);
    drawings.chain(board.tracks.iter().filter(track_on).map(BoardTrack::uuid)).chain(zones)
}

pub(super) fn has_items_on_layer(board: &Board, layer: PcbLayerId) -> bool {
    ids_on_layer(board, layer).next().is_some()
}

fn layers_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Array(given) = args.json("layers") else {
        return Err(CommandError::argument("layers", "the value is a list".to_string()));
    };
    let board = commit.design().pcb();
    if args.json("layers") == &read_layers(Some(board))["layers"] {
        return Ok(());
    }
    let mut enabled = board.enabled_layers;
    let mut names: Vec<(PcbLayerId, String)> = Vec::new();
    let mut types: Vec<(PcbLayerId, LayerType)> = Vec::new();
    for (index, entry) in given.iter().enumerate() {
        let arg = format!("layers[{index}]");
        super::refuse_unknown(entry, &["id", "enabled", "name", "type", "mandatory"], &arg)?;
        let id = entry["id"].as_str().ok_or_else(|| CommandError::argument(&format!("{arg}.id"), "give the standard layer name, such as F.Cu".to_owned()))?;
        let layer = PcbLayerId::name_to_layer(id).ok_or_else(|| CommandError::argument(&arg, format!("no layer is named {id:?}")))?;
        if entry.get("mandatory").is_some_and(|value| *value != (layer.is_copper() || MANDATORY.contains(&layer))) {
            return Err(CommandError::argument(&format!("{arg}.mandatory"), "this field is read-only".to_owned()));
        }
        if entry.get("name").is_some_and(|value| !value.is_string()) {
            return Err(CommandError::argument(&format!("{arg}.name"), "give a layer name as text".to_owned()));
        }
        if entry.get("type").is_some_and(|value| !value.is_string() && !(value.is_null() && type_names(layer).is_empty())) {
            return Err(CommandError::argument(&format!("{arg}.type"), "give the layer type as text".to_owned()));
        }
        if let Some(value) = entry.get("enabled") {
            let on = value.as_bool().ok_or_else(|| CommandError::argument(&format!("{arg}.enabled"), "use true or false".to_owned()))?;
            if on != enabled.contains(layer) && (layer.is_copper() || MANDATORY.contains(&layer)) {
                return Err(CommandError::argument(&arg, "Use the Physical Stackup page to change the number of copper layers.".to_string()));
            }
            if on {
                enabled.set(layer);
            } else {
                enabled.reset(layer);
            }
        }
        if let Some(name) = entry.get("name").and_then(Value::as_str) {
            names.push((layer, name.to_string()));
        }
        if let Some(name) = entry.get("type").and_then(Value::as_str) {
            let ty = type_names(layer).iter().find(|(_, shown)| *shown == name).map(|(ty, _)| *ty);
            types.push((layer, ty.ok_or_else(|| CommandError::argument(&arg, format!("{id} has no layer type {name:?}")))?));
        }
    }
    let name_of = |layer: PcbLayerId| names.iter().rev().find(|(l, _)| *l == layer).map_or_else(|| board.layer_name(layer), |(_, name)| name.clone());
    let mut seen: Vec<String> = Vec::new();
    for layer in enabled.seq() {
        let name = name_of(layer);
        let field = format!("layers.{}.name", layer.name());
        if name.is_empty() {
            return Err(CommandError::argument(&field, "Layer must have a name.".to_string()));
        }
        if name.contains(|c| BAD_CHARS.contains(c)) {
            return Err(CommandError::argument(&field, format!("{BAD_CHARS} are forbidden in layer names.")));
        }
        if name == "signal" {
            return Err(CommandError::argument(&field, "Layer name \"signal\" is reserved.".to_string()));
        }
        if seen.contains(&name) {
            return Err(CommandError::argument(&field, format!("Layer name '{name}' already in use.")));
        }
        seen.push(name);
    }
    let removed = removed_layers_with_items(board, enabled);
    let mut deleted: Vec<PcbLayerId> = Vec::new();
    if !removed.is_empty() && args.bool("delete_items") {
        deleted = board.enabled_layers.without(enabled).seq().into_iter().filter(|&layer| has_items_on_layer(board, layer)).collect();
    } else if !removed.is_empty() {
        return Err(items_on_removed(&removed));
    }
    let resolved: Vec<(PcbLayerId, String)> = enabled.seq().into_iter().map(|layer| (layer, name_of(layer))).collect();
    let layers_changed = enabled != board.enabled_layers;
    for layer in deleted {
        remove_all_items_on_layer(commit, layer)?;
    }
    commit.edit_board_settings(|settings| {
        if enabled != settings.enabled_layers {
            settings.enabled_layers = with_mandatory(enabled);
        }
        for (layer, name) in &resolved {
            let descr = &mut settings.layers[layer.0 as usize];
            let current = if descr.user_name.is_empty() { layer.standard_name() } else { descr.user_name.clone() };
            if &current != name && !name.is_empty() {
                descr.user_name = name.clone();
            }
        }
        for (layer, ty) in &types {
            if enabled.contains(*layer) {
                settings.layers[layer.0 as usize].layer_type = *ty;
            }
        }
        Ok(())
    })?;
    if layers_changed {
        through_hole_pads_on_inner_layers(commit)?;
    }
    Ok(())
}

pub struct RemovedItem {
    pub id: Kiid,
    pub description: String,
}

pub fn items_on_removed_layers(board: &Board, layers: &Value, units: EdaUnits) -> Vec<RemovedItem> {
    let mut enabled = board.enabled_layers;
    for entry in layers.as_array().into_iter().flatten() {
        let layer = entry.get("id").and_then(Value::as_str).and_then(PcbLayerId::name_to_layer);
        if let (Some(layer), Some(on)) = (layer, entry.get("enabled").and_then(Value::as_bool)) {
            if on {
                enabled.set(layer);
            } else {
                enabled.reset(layer);
            }
        }
    }
    let map = item_map(board);
    let mut found = Vec::new();
    for layer in board.enabled_layers.without(enabled).seq() {
        for id in ids_on_layer(board, layer) {
            if let Some(&item) = map.get(&id) {
                found.push(RemovedItem { id, description: item_description(board, item, units) });
            }
        }
    }
    found
}

pub(super) fn with_mandatory(mut enabled: Lset) -> Lset {
    for layer in MANDATORY {
        enabled.set(layer);
    }
    enabled
}

pub(super) fn items_on_removed(layers: &[String]) -> CommandError {
    CommandError::Refused(format!(
        "Items have been found on removed layers: {}. Kelvin does not delete them; remove the items first.",
        layers.join(", ")
    ))
}

pub(super) fn removed_layers_with_items(board: &Board, enabled: Lset) -> Vec<String> {
    board.enabled_layers.without(enabled).seq().into_iter().filter(|&layer| has_items_on_layer(board, layer)).map(|layer| board.layer_name(layer)).collect()
}

pub(super) fn through_hole_pads_on_inner_layers(commit: &mut Commit) -> Result<(), CommandError> {
    let inner = Lset::internal_cu();
    let short = |pad: &Pad| {
        pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0 && pad.is_on_copper_layer() && pad.padstack.layer_set.or(inner) != pad.padstack.layer_set
    };
    let footprints: Vec<Kiid> = commit.design().pcb().footprints.iter().filter(|fp| fp.pads.iter().any(short)).map(|fp| fp.uuid).collect();
    for id in footprints {
        commit.modify(DocId::Board, id, |item| {
            if let Item::Board(BoardItem::Footprint(fp)) = item {
                for pad in fp.pads.iter_mut().filter(|pad| short(pad)) {
                    pad.padstack.layer_set = pad.padstack.layer_set.or(inner);
                }
            }
        })?;
    }
    Ok(())
}
