// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_zone_hatch_offsets.cpp (TransferDataToWindow,
// TransferDataFromWindow) and the grid table of pcbnew/zone_settings.cpp (LAYER_PROPERTIES_GRID_TABLE).

use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::*;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::refuse_unknown;
use super::super::CommandError;

fn rows(board: &Board) -> Vec<PcbLayerId> {
    board.enabled_layers.and(Lset::all_cu()).cu_stack()
}

pub fn read_hatch_offsets(board: Option<&Board>) -> Value {
    let Some(board) = board else { return json!({ "layers": [] }) };
    let layers: Vec<Value> = rows(board)
        .into_iter()
        .map(|layer| {
            let offset = board.design.zone_layer_properties.get(&layer).copied().flatten();
            json!({ "layer": layer.name(), "name": board.layer_name(layer), "offset": offset.map(|o| [o.x, o.y]) })
        })
        .collect();
    json!({ "layers": layers })
}

pub const HATCH_OFFSETS: CommandDef = CommandDef {
    name: "zone_hatch_offsets.set",
    effects: &[],
    title: "Set zone hatch offsets",
    description: "Sets the default offset of the hatched zone fill per copper layer, as the Zone Hatch Offsets \
                  page of Board Setup does. Each entry names an enabled copper layer (F.Cu, In1.Cu, ...) with \
                  offset [x, y] in nanometres, or null for no offset. Every enabled copper layer is written, as \
                  KiCad writes every row of the page. The setup query with page zone_hatch_offsets returns them. A \
                  layer that is not listed keeps its offset. An entry without offset clears it. KiCad 10.0.8 and Kelvin write these defaults but ignore them on reload. Use per-zone properties for persistent offsets.",
    args: &[ArgDef::new("layers", ArgKind::Json, "List of {\"layer\": enabled copper layer name, \"offset\": [x, y] integer nm or null}. An entry with null or no offset clears it; unlisted layers are kept. Example: [{\"layer\":\"F.Cu\",\"offset\":[100000,0]}].").required()],
    kicad_actions: &[],
    run: hatch_offsets_set,
};

fn hatch_offsets_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Array(given) = args.json("layers") else {
        return Err(CommandError::bad_argument("layers", "the value is a list"));
    };
    let board = commit.design().pcb();
    let shown = rows(board);
    let mut offsets: Vec<(PcbLayerId, Option<V2>)> = shown.iter().map(|&layer| (layer, board.design.zone_layer_properties.get(&layer).copied().flatten())).collect();
    for (index, entry) in given.iter().enumerate() {
        let arg = format!("layers[{index}]");
        refuse_unknown(entry, &["layer", "name", "offset"], &arg)?;
        let name = entry.get("layer").and_then(Value::as_str).unwrap_or_default();
        let layer = PcbLayerId::name_to_layer(name).ok_or_else(|| CommandError::argument(&arg, format!("no layer is named {name:?}")))?;
        let slot = offsets.iter_mut().find(|(l, _)| *l == layer).ok_or_else(|| CommandError::argument(&arg, format!("{name} is not an enabled copper layer")))?;
        slot.1 = match entry.get("offset") {
            None | Some(Value::Null) => None,
            Some(Value::Array(xy)) if xy.len() == 2 && xy.iter().all(Value::is_i64) => {
                let at = |i: usize| xy[i].as_i64().and_then(|v| i32::try_from(v).ok());
                Some(V2 { x: at(0).ok_or_else(|| CommandError::bad_argument(&arg, "x is out of range"))?, y: at(1).ok_or_else(|| CommandError::bad_argument(&arg, "y is out of range"))? })
            }
            Some(_) => return Err(CommandError::bad_argument(&arg, "offset is [x, y] in nanometres, or null")),
        };
    }
    let active: Vec<_> = offsets.iter().filter_map(|(layer, offset)| offset.map(|_| layer.name())).collect();
    if !active.is_empty() {
        commit.output(json!({
            "layers": active,
            "warning": "KiCad 10.0.8 and Kelvin write these hatch defaults but ignore them after reopening. Use per-zone hatch positions for lasting offsets."
        }));
    }
    commit.edit_board_settings(|settings| {
        for (layer, offset) in offsets {
            settings.design.zone_layer_properties.insert(layer, offset);
        }
        Ok(())
    })
}
