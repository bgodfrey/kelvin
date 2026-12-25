use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::kiid::Kiid;
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, Footprint};
use crate::pcb::pad::PadAttrib;
use crate::pcb::text::FieldId as BoardFieldId;
use crate::project::create::stub_schematic;
use crate::sch::eeschema_helpers::load_schematic_texts;

use super::args::Args;
use super::commit::Commit;
use super::design::DocId;
use super::queries::QueryDef;
use super::sync::link_board;
use super::{CommandError, Engine, ReadScope};

pub(super) const FOOTPRINT_PINS: QueryDef = QueryDef {
    name: "board.footprint_pins",
    effects: &[],
    scope: ReadScope::Any,
    title: "Footprints and their pads",
    description: "Lists every footprint of the board with its reference, value, library name, other fields, attributes and \
                  pads: what a schematic drawn from the board has to hold.",
    args: &[],
    run: footprint_pins,
};

fn footprint_pins(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let board = engine.design().open_board()?;
    let footprints = board.footprints.iter().map(|footprint| {
        let pads: Vec<Value> = footprint
            .pads
            .iter()
            .map(|pad| {
                json!({
                    "number": pad.number,
                    "net": board.net_name(pad.net),
                    "copper": pad.attribute != PadAttrib::Npth && pad.padstack.layer_set.seq().into_iter().any(|layer| layer.is_copper()),
                    "through": pad.attribute == PadAttrib::Pth,
                    "name": pad.pin_function,
                    "type": pad.pin_type,
                })
            })
            .collect();
        json!({
            "ref": footprint.reference(),
            "value": footprint.value(),
            "footprint": footprint.fpid.format(),
            "fields": other_fields(footprint),
            "dnp": footprint.attributes & FP_DNP != 0,
            "in_bom": footprint.attributes & FP_EXCLUDE_FROM_BOM == 0,
            "board_only": footprint.attributes & FP_BOARD_ONLY != 0,
            "x": footprint.pos.x,
            "y": footprint.pos.y,
            "pads": pads,
        })
    });
    Ok(Value::Array(footprints.collect()))
}

fn other_fields(footprint: &Footprint) -> Map<String, Value> {
    footprint
        .fields
        .iter()
        .filter(|field| !matches!(field.id, BoardFieldId::Reference | BoardFieldId::Value | BoardFieldId::Footprint))
        .map(|field| {
            (field.name(), Value::String(field.text.base.text.clone()))
        })
        .collect()
}

pub(super) fn link_symbols(commit: &mut Commit, _: &Args) -> Result<(), CommandError> {
    commit.design().open_board()?;
    commit.design().loaded_schematic()?;
    let (linked, renamed_nets) = link_board(commit)?;
    commit.output(json!({ "linked": linked, "renamed_nets": renamed_nets }));
    Ok(())
}

pub(super) fn create_schematic(commit: &mut Commit, _: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    if design.schematic.is_some() {
        return Err(CommandError::Refused("the design has a schematic already".into()));
    }
    design.open_board()?;
    let beside = commit.project().map_or_else(|| design.file(DocId::Board).to_path_buf(), |project| project.path.clone());
    let root = std::path::absolute(beside.with_extension("kicad_sch")).map_err(|error| CommandError::Refused(error.to_string()))?;
    if root.exists() {
        return Err(CommandError::Refused(format!("{} exists already; open the project that holds it", root.display())));
    }
    let sheets = BTreeMap::from([(root.clone(), stub_schematic(Kiid::random()).into_bytes())]);
    let loaded = load_schematic_texts(&root, None, sheets).map_err(|error| CommandError::Refused(error.to_string()))?;
    commit.new_schematic(loaded.schematic);
    commit.output(json!({ "document": commit.design().name(DocId::Screen(0)), "file": root.to_string_lossy() }));
    Ok(())
}
