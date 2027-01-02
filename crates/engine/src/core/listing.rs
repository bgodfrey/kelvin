use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::{Lset, PcbLayerId, parse_hex_bits};
use crate::project::Project;
use crate::sch::common::KiidPath;
use crate::sch::connectivity::netclass::NetClasses;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;

use super::design::DocId;
use super::{Args, CommandError, Engine};

pub fn symbol_path(sheet: &KiidPath, symbol: Kiid) -> String {
    let mut path: String = sheet.0.iter().skip(1).map(|step| format!("/{step}")).collect();
    path.push_str(&format!("/{symbol}"));
    path
}

pub fn nets(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Ok(json!({ "nets": [] })) };
    let mut pads = vec![0usize; board.nets.len()];
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        if let Some(count) = usize::try_from(pad.net).ok().and_then(|code| pads.get_mut(code)) {
            *count += 1;
        }
    }
    let classes = engine.project.as_ref().map(|project| NetClasses::new(&project.file.net_settings(), BTreeMap::new()));
    let nets: Vec<Value> = board
        .nets
        .iter()
        .enumerate()
        .filter(|(code, name)| *code > 0 && !name.is_empty())
        .map(|(code, name)| {
            let class = classes.as_ref().map_or_else(|| "Default".to_string(), |classes| classes.effective_name(name));
            json!({ "code": code, "name": name, "class": class, "pads": pads[code] })
        })
        .collect();
    Ok(json!({ "nets": nets }))
}

pub fn components(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let footprints: Vec<Value> = design
        .board
        .iter()
        .flat_map(|(_, board)| &board.footprints)
        .map(|footprint| {
            json!({
                "id": footprint.uuid,
                "reference": footprint.reference(),
                "value": footprint.value(),
                "footprint": footprint.fpid.format(),
                "layer": footprint.layer.name(),
                "x": footprint.pos.x,
                "y": footprint.pos.y,
                "path": footprint.path,
            })
        })
        .collect();
    let mut symbols = Vec::new();
    for sheet in design.schematic.iter().flat_map(|schematic| &schematic.hierarchy) {
        let document = design.name(DocId::Screen(sheet.screen));
        for item in &design.screen(DocId::Screen(sheet.screen)).items {
            let SchItem::Symbol(symbol) = item else { continue };
            let field = |id| symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str());
            let reference = symbol.instance(&sheet.path).map_or(field(FieldId::Reference), |instance| instance.reference.as_str());
            symbols.push(json!({
                "id": symbol.uuid,
                "document": document,
                "sheet": sheet.path.as_string(),
                "page": sheet.page_number,
                "reference": reference,
                "value": field(FieldId::Value),
                "lib_id": symbol.lib_id.format(),
                "x": i64::from(symbol.position.x) * 100,
                "y": i64::from(symbol.position.y) * 100,
                "path": symbol_path(&sheet.path, symbol.uuid),
            }));
        }
    }
    Ok(json!({ "footprints": footprints, "symbols": symbols }))
}

pub fn layers(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Ok(json!({ "layers": [] })) };
    Ok(board_layers(board, engine.project.as_ref()))
}

pub fn board_layers(board: &Board, project: Option<&Project>) -> Value {
    let local = project.and_then(|project| project.local_settings.as_ref()).map(|local| local.board());
    let visible = local
        .as_ref()
        .and_then(|local| parse_hex_bits(&local.visible_layers, 128))
        .map_or(board.enabled_layers, Lset);
    let power = board.power_layers();
    let layers: Vec<Value> = board
        .enabled_layers
        .seq()
        .map(|layer| {
            let descr = usize::try_from(layer.0).ok().and_then(|index| board.layers.get(index));
            json!({
                "id": layer.0,
                "name": layer.name(),
                "user_name": descr.map_or("", |descr| descr.user_name.as_str()),
                "copper": layer.is_copper(),
                "power": power.contains(&layer),
                "visible": visible.contains(layer),
            })
        })
        .collect();
    let active = local.as_ref().map_or(0, |local| local.active_layer);
    let active = if board.enabled_layers.contains(PcbLayerId(active as i32)) { active } else { 0 };
    json!({
        "layers": layers,
        "copper_layers": board.copper_layer_count,
        "active": active,
        "opacity": local.as_ref().map(|local| local.opacity).unwrap_or_default(),
        "high_contrast_mode": local.as_ref().map_or(0, |local| local.high_contrast_mode),
        "visible_items": local.as_ref().map(|local| local.visible_items.clone()).unwrap_or_default(),
    })
}

pub fn history(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let entry = |entry: &super::Entry, state: &str| json!({ "label": entry.label, "author": entry.author, "state": state });
    let mut entries: Vec<Value> = engine.undo.iter().map(|e| entry(e, "applied")).collect();
    entries.extend(engine.redo.iter().rev().map(|e| entry(e, "undone")));
    Ok(json!({ "revision": engine.revision, "applied": engine.undo.len(), "entries": entries }))
}
