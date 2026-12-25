// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_properties.cpp (Validate and TransferDataFromWindow, without the fields grid, the 3D models and the embedded files), for the footprints of the board.

use serde_json::{Value as Json, json};

use crate::kiid::Kiid;
use crate::pcb::layer::B_CU;
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, FP_SMD, FP_THROUGH_HOLE};

use crate::core::pcb_edit::set_given;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, set_item_property};
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_zone_edit::{ZONE_OVERRIDES, zone_connection};
use super::pcb_item::BoardItem;
use super::{CommandError, bad};

pub(super) const SET_FOOTPRINT_PROPERTIES: CommandDef = CommandDef {
    name: "board.set_footprint_properties",
    effects: &[],
    title: "Set footprint properties",
    description: "Sets the properties of the selected footprints of the board in one step, as KiCad's Footprint Properties dialog \
                  does: the position, the orientation, the board side, locked, the component type with the four fabrication \
                  attributes, the pad clearance, solder mask and solder paste overrides (null clears an override), the bridged \
                  solder mask apertures and the pad connection to zones. An argument that is absent leaves the value as it is. \
                  With a current variant on the board, dnp and the two exclusions are written to that variant and the base flags stay. The fields grid is `board.edit_footprint_fields`. Not ported here: the 3D models and the embedded files pages. Example: {\"selection\":[\"<footprint id>\"],\"x\":100000000,\"y\":80000000,\"clearance\":200000}.",
    args: &[
        ArgDef::new("selection", ArgKind::Ids, "Ids of the footprints to edit; other ids are ignored, and at least one footprint is required.").required(),
        ArgDef::new("x", ArgKind::Integer, "The new anchor X position in nanometres. Omit to leave unchanged."),
        ArgDef::new("y", ArgKind::Integer, "The new anchor Y position in nanometres. Omit to leave unchanged."),
        ArgDef::new("orientation", ArgKind::Number, "The new orientation in degrees, counterclockwise. Omit to leave unchanged."),
        ArgDef::new("side", ArgKind::Text, "The board side. Omit to leave unchanged.").values(&["front", "back"]),
        ArgDef::new("locked", ArgKind::Bool, "Lock or unlock. Omit to leave unchanged."),
        ArgDef::new("type", ArgKind::Text, "The component type. Omit to leave unchanged.").values(&["through_hole", "smd", "unspecified"]),
        ArgDef::new("board_only", ArgKind::Bool, "Not in schematic. Omit to leave unchanged."),
        ArgDef::new("exclude_from_position_files", ArgKind::Bool, "Leave out of position files. Omit to leave unchanged."),
        ArgDef::new("exclude_from_bom", ArgKind::Bool, "Leave out of the bill of materials. Omit to leave unchanged."),
        ArgDef::new("dnp", ArgKind::Bool, "Do not populate. Omit to leave unchanged."),
        ArgDef::new("clearance", ArgKind::Json, "Pad clearance override as an integer in nanometres such as 200000, not negative; null clears the override. Omit to leave unchanged. Shape: {\"clearance\":200000} or {\"clearance\":null}."),
        ArgDef::new("solder_mask_margin", ArgKind::Json, "Solder mask expansion override as an integer in nanometres such as 50000; null clears the override. Omit to leave unchanged. Shape: {\"solder_mask_margin\":50000} or {\"solder_mask_margin\":null}."),
        ArgDef::new("solder_paste_margin", ArgKind::Json, "Solder paste clearance override as an integer in nanometres, usually negative such as -50000; null clears the override. Omit to leave unchanged. Shape: {\"solder_paste_margin\":-50000} or {\"solder_paste_margin\":null}."),
        ArgDef::new("solder_paste_margin_ratio", ArgKind::Json, "Solder paste relative clearance override as a number in percent such as -10; null clears the override. Omit to leave unchanged. Shape: {\"solder_paste_margin_ratio\":-10} or {\"solder_paste_margin_ratio\":null}."),
        ArgDef::new("allow_solder_mask_bridges", ArgKind::Bool, "Allow bridged solder mask apertures between pads. Omit to leave unchanged."),
        ArgDef::new("zone_connection", ArgKind::Text, "How the pads connect to zones. Omit to leave unchanged.").values(ZONE_OVERRIDES),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.properties"],
    run: set_footprint_properties,
};

pub(super) fn length(json: &Json, name: &str) -> Result<Option<i32>, CommandError> {
    if json.is_null() {
        return Ok(None);
    }
    json.as_i64().and_then(|value| i32::try_from(value).ok()).map(Some).ok_or_else(|| bad(name, "expected null or an integer"))
}

fn set_flag(attributes: &mut i32, flag: i32, on: Option<bool>) {
    match on {
        Some(true) => *attributes |= flag,
        Some(false) => *attributes &= !flag,
        None => {}
    }
}

pub(super) fn set_mounting(attributes: &mut i32, args: &Args) {
    if let Some(kind) = args.opt_text("type") {
        *attributes &= !(FP_THROUGH_HOLE | FP_SMD);
        *attributes |= match kind {
            "through_hole" => FP_THROUGH_HOLE,
            "smd" => FP_SMD,
            _ => 0,
        };
    }
    set_flag(attributes, FP_BOARD_ONLY, args.opt_bool("board_only"));
}

pub(super) fn set_fabrication_flags(attributes: &mut i32, args: &Args) {
    set_flag(attributes, FP_EXCLUDE_FROM_POS_FILES, args.opt_bool("exclude_from_position_files"));
    set_flag(attributes, FP_EXCLUDE_FROM_BOM, args.opt_bool("exclude_from_bom"));
    set_flag(attributes, FP_DNP, args.opt_bool("dnp"));
}

fn set_footprint_properties(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let ids: Vec<Kiid> = args.opt_ids("selection").unwrap_or_default().iter().copied().filter(|id| board.footprints.iter().any(|footprint| footprint.uuid == *id)).collect();
    if ids.is_empty() {
        return Err(bad("selection", "no footprint is selected"));
    }
    let clearance = args.opt_json("clearance").map(|json| length(json, "clearance")).transpose()?;
    if clearance.flatten().is_some_and(|value| value < 0) {
        return Err(bad("clearance", "the clearance is not negative"));
    }
    let solder_mask_margin = args.opt_json("solder_mask_margin").map(|json| length(json, "solder_mask_margin")).transpose()?;
    let solder_paste_margin = args.opt_json("solder_paste_margin").map(|json| length(json, "solder_paste_margin")).transpose()?;
    let ratio = match args.opt_json("solder_paste_margin_ratio") {
        None => None,
        Some(Json::Null) => Some(None),
        Some(value) => Some(Some(super::pcb_pad_properties::fraction(value.as_f64().ok_or_else(|| bad("solder_paste_margin_ratio", "expected null or a number"))?))),
    };
    let variant = commit.design().pcb().current_variant.clone();
    for id in ids {
        commit.modify_changed(DocId::Board, id, |slot| {
            let Item::Board(BoardItem::Footprint(footprint)) = slot else { return };
            set_given(&mut footprint.clearance, clearance);
            set_given(&mut footprint.solder_mask_margin, solder_mask_margin);
            set_given(&mut footprint.solder_paste_margin, solder_paste_margin);
            set_given(&mut footprint.solder_paste_margin_ratio, ratio);
            if let Some(connection) = args.opt_text("zone_connection") {
                footprint.zone_connection = zone_connection(connection) as i32;
            }
            set_mounting(&mut footprint.attributes, args);
            if variant.is_empty() {
                set_fabrication_flags(&mut footprint.attributes, args);
            } else if let Some(held) = footprint.add_variant(&variant) {
                set_given(&mut held.excluded_from_pos_files, args.opt_bool("exclude_from_position_files"));
                set_given(&mut held.excluded_from_bom, args.opt_bool("exclude_from_bom"));
                set_given(&mut held.dnp, args.opt_bool("dnp"));
            }
            set_given(&mut footprint.allow_solder_mask_bridges, args.opt_bool("allow_solder_mask_bridges"));
            set_given(&mut footprint.locked, args.opt_bool("locked"));
        })?;
        let current = commit.design().pcb().footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| (footprint.pos, footprint.orient, footprint.layer)).ok_or(CommandError::UnknownItem(id))?;
        for (name, property, held) in [("x", "Position X", i64::from(current.0.x)), ("y", "Position Y", i64::from(current.0.y))] {
            if let Some(value) = args.opt_int(name).filter(|value| *value != held) {
                set_item_property(commit, id, None, property, &json!(value))?;
            }
        }
        if let Some(angle) = args.opt_number("orientation").filter(|angle| (angle - current.1.degrees()).rem_euclid(360.0).min(360.0 - (angle - current.1.degrees()).rem_euclid(360.0)) > 1e-9) {
            set_item_property(commit, id, None, "Orientation", &json!(angle))?;
        }
        if let Some(side) = args.opt_text("side").filter(|side| (*side == "back") != (current.2 == B_CU)) {
            set_item_property(commit, id, None, "Layer", &json!(if side == "back" { "B.Cu" } else { "F.Cu" }))?;
        }
    }
    Ok(())
}
