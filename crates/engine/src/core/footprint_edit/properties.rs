// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp (Validate and
// TransferDataFromWindow, without the fields grid, which footprint_item.* edits)
// and LAYER_UTILS::GetUsedFootprintLayers and GetOrphanedFootprintLayers (pcbnew/layer_utils.cpp).

use std::collections::BTreeSet;

use serde_json::Value as Json;

use crate::pcb::footprint::{Footprint, StackupMode};
use crate::pcb::footprint_editor::tech_and_user_layers;
use crate::pcb::layer::{
    B_ADHES, B_CRTYD, B_FAB, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CRTYD, F_FAB, F_MASK, F_PASTE, F_SILKS, Lset, MARGIN, PcbLayerId, RESCUE,
};

use crate::core::pcb_edit::set_given;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::pcb_zone_edit::{ZONE_OVERRIDES, zone_connection};
use super::super::pcb_footprint_models::parse_models;
use super::super::pcb_footprint_properties::{length, set_fabrication_flags, set_mounting};
use super::super::{CommandError, bad};
use super::library::{check_name, make_room};
use super::{footprint_document, modify_footprint};

const TYPES: &[&str] = &["through_hole", "smd", "unspecified"];

pub(in super::super) const SET_PROPERTIES: CommandDef = CommandDef {
    name: "footprint.set_properties",
    effects: &[],
    title: "Footprint properties",
    description: "Changes the properties of a library footprint that the footprint editor's Footprint Properties \
                  dialog holds besides its fields and name: description, keywords, type and attributes, overrides, \
                  private layers, custom layers, net tie and jumper pad groups, and 3D models. An argument that is \
                  left out keeps its value. Lengths are in nanometres; null clears an override. Example: {\"document\":\"Lib:Name\",\"clearance\":null,\"keywords\":\"resistor\"}.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required(),
        ArgDef::new("name", ArgKind::Text, "The new footprint name; a save writes the footprint under it. The value does not follow the name. Omit to keep the name."),
        ArgDef::new("overwrite", ArgKind::Bool, "With name: replace a footprint of that name in the library.").default("false"),
        ArgDef::new("description", ArgKind::Text, "The library description. Omit to keep the present value."),
        ArgDef::new("keywords", ArgKind::Text, "The keywords. Omit to keep the present value."),
        ArgDef::new("type", ArgKind::Text, "The component type. Omit to keep the present value.").values(TYPES),
        ArgDef::new("board_only", ArgKind::Bool, "Not in schematic. Omit to keep the present value."),
        ArgDef::new("exclude_from_position_files", ArgKind::Bool, "Exclude from position files. Omit to keep the present value."),
        ArgDef::new("exclude_from_bom", ArgKind::Bool, "Exclude from bill of materials. Omit to keep the present value."),
        ArgDef::new("dnp", ArgKind::Bool, "Do not populate. Omit to keep the present value."),
        ArgDef::new("allow_missing_courtyard", ArgKind::Bool, "Exempt from the courtyard requirement. Omit to keep the present value."),
        ArgDef::new("allow_solder_mask_bridges", ArgKind::Bool, "Allow bridged solder mask apertures between pads. Omit to keep the present value."),
        ArgDef::new("clearance", ArgKind::Json, "Pad clearance override as an integer in nanometres such as 200000, not negative; null clears the override. Omit to keep it. Shape: {\"clearance\":200000} or {\"clearance\":null}."),
        ArgDef::new("solder_mask_margin", ArgKind::Json, "Solder mask expansion override as an integer in nanometres such as 50000; null clears the override. Omit to keep it. Shape: {\"solder_mask_margin\":50000} or {\"solder_mask_margin\":null}."),
        ArgDef::new("solder_paste_margin", ArgKind::Json, "Solder paste clearance override as an integer in nanometres, usually negative such as -50000; null clears the override. Omit to keep it. Shape: {\"solder_paste_margin\":-50000} or {\"solder_paste_margin\":null}."),
        ArgDef::new("solder_paste_margin_ratio", ArgKind::Json, "Solder paste relative clearance override as a number in percent such as -10; null clears the override. Omit to keep it. Shape: {\"solder_paste_margin_ratio\":-10} or {\"solder_paste_margin_ratio\":null}."),
        ArgDef::new("zone_connection", ArgKind::Text, "The pad connection to zones. Omit to keep the present value.").values(ZONE_OVERRIDES),
        ArgDef::new("private_layers", ArgKind::Json, "The private layers as a list of layer names such as [\"Dwgs.User\"], replacing the present set (empty list removes all). Copper, adhesive, paste, silkscreen, mask, courtyard, fab, edge and margin layers are refused. Omit to keep them."),
        ArgDef::new(
            "custom_layers",
            ArgKind::Json,
            "null for the default stackup, or {\"copper_layers\":4,\"user_layers\":[\"User.1\"]} with copper_layers even from 2 to 32; a layer in use cannot be removed. Omit to keep the present setting.",
        ),
        ArgDef::new("net_tie_pad_groups", ArgKind::Json, "The net tie pad groups as a list of texts such as [\"1, 2\"], replacing the present list. Omit to keep it."),
        ArgDef::new("duplicate_pad_numbers_are_jumpers", ArgKind::Bool, "Pads with the same number are connected. Omit to keep the present value."),
        ArgDef::new("jumper_pad_groups", ArgKind::Json, "The jumper pad groups as a list of texts such as [\"1, 2\"]; every pad number must exist. Replaces the present list. Omit to keep it."),
        ArgDef::new(
            "models",
            ArgKind::Json,
            "The new list of 3D models, replacing all: [{\"filename\":\"${KICAD10_3DMODEL_DIR}/R_0603.step\",\"offset\":[0,0,0],\"rotation\":[0,0,0],\"scale\":[1,1,1],\"opacity\":1,\"show\":true}]. Only filename is required; offset is in millimetres, rotation in degrees, opacity 0 to 1. A filename loses its line breaks and tabs, and its backslashes become slashes. Omit to keep the models.",
        ),
    ],
    kicad_actions: &["pcbnew.ModuleEditor.footprintProperties"],
    run: set_properties,
};

fn layers(json: &Json, name: &str) -> Result<Lset, CommandError> {
    let mut set = Lset::EMPTY;
    for layer in json.as_array().ok_or_else(|| bad(name, "expected a list of layer names"))? {
        let text = layer.as_str().ok_or_else(|| bad(name, "expected a list of layer names"))?;
        set.set(PcbLayerId::name_to_layer(text).ok_or_else(|| bad(name, &format!("{text:?} is not a layer")))?);
    }
    Ok(set)
}

fn forbidden_private_layers() -> Lset {
    Lset::all_cu().or(Lset::of(&[F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, F_CRTYD, B_CRTYD, F_FAB, B_FAB, EDGE_CUTS, MARGIN]))
}

fn texts(json: &Json, name: &str) -> Result<Vec<String>, CommandError> {
    json.as_array()
        .and_then(|list| list.iter().map(|text| text.as_str().map(str::to_string)).collect())
        .ok_or_else(|| bad(name, "expected a list of texts"))
}

pub(super) fn used_footprint_layers(footprint: &Footprint) -> Lset {
    let mut used = Lset::EMPTY;
    for field in &footprint.fields {
        used.set(field.text.layer);
    }
    for pad in &footprint.pads {
        let mut layers = pad.padstack.layer_set;
        let copper = layers.and(Lset::all_cu());
        if copper.count() > 1 && copper == Lset::all_cu_mask(copper.count() as i32) {
            for layer in copper.seq() {
                if !pad.padstack.copper_props.contains_key(&layer) {
                    layers.reset(layer);
                }
            }
        }
        used = used.or(layers);
    }
    for drawing in &footprint.drawings {
        used = used.or(drawing.layer_set());
    }
    for zone in &footprint.zones {
        used = used.or(zone.layers);
    }
    for point in &footprint.points {
        used.set(point.layer);
    }
    used
}

pub(super) fn orphaned_footprint_layers(footprint: &Footprint, custom: Lset) -> Lset {
    let mut used = used_footprint_layers(footprint).without(custom).without(tech_and_user_layers());
    used.reset(RESCUE);
    used
}

fn custom_layers(footprint: &mut Footprint, json: &Json) -> Result<(), CommandError> {
    if json.is_null() {
        footprint.stackup_mode = StackupMode::ExpandInnerLayers;
        return Ok(());
    }
    let count = json.get("copper_layers").and_then(Json::as_i64).ok_or_else(|| bad("custom_layers", "copper_layers is an integer"))?;
    if !(2..=32).contains(&count) || count % 2 != 0 {
        return Err(bad("custom_layers", "copper_layers is an even number from 2 to 32"));
    }
    let mut set = Lset::all_cu_mask(count as i32);
    if let Some(user) = json.get("user_layers") {
        let chosen = layers(user, "custom_layers")?;
        if let Some(layer) = chosen.without(Lset::user_defined_layers()).seq().first() {
            return Err(bad("custom_layers", &format!("{} is not a user layer", layer.name())));
        }
        set = set.or(chosen);
    }
    let orphans = orphaned_footprint_layers(footprint, set);
    if orphans.any() {
        let names: Vec<String> = orphans.seq().into_iter().map(|layer| layer.name()).collect();
        return Err(CommandError::Refused(format!(
            "You are trying to remove layers that are used by the footprint: {}.\nRemove the objects that use these layers first.",
            names.join(", ")
        )));
    }
    footprint.stackup_mode = StackupMode::CustomLayers;
    footprint.stackup_layers = set;
    Ok(())
}

fn jumper_pad_groups(footprint: &Footprint, rows: &[String]) -> Result<Vec<BTreeSet<String>>, CommandError> {
    let available: BTreeSet<&str> = footprint.pads.iter().map(|pad| pad.number.as_str()).collect();
    rows.iter()
        .enumerate()
        .map(|(row, text)| {
            let mut group = BTreeSet::new();
            for token in text.split([',', ' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()) {
                if !available.contains(token) {
                    return Err(CommandError::Refused(format!(
                        "Pad '{token}' in jumper pad group {} does not exist in this footprint.",
                        row + 1
                    )));
                }
                group.insert(token.to_string());
            }
            Ok(group)
        })
        .collect()
}

fn set_properties(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    let mut target = commit.design().library_footprint(doc).target.clone();
    let renamed = args.opt_text("name").filter(|name| *name != target.name).map(str::to_string);
    if let Some(name) = &renamed {
        check_name(name)?;
        make_room(commit, &target.nickname, &target.dir, name, args.bool("overwrite"), Some(doc))?;
        target.name.clone_from(name);
    }
    modify_footprint(commit, doc, |footprint| {
        if let Some(name) = &renamed {
            footprint.fpid.item.clone_from(name);
        }
        if let Some(text) = args.opt_text("description") {
            footprint.lib_description = text.to_string();
        }
        if let Some(text) = args.opt_text("keywords") {
            footprint.keywords = text.to_string();
        }
        set_mounting(&mut footprint.attributes, args);
        set_fabrication_flags(&mut footprint.attributes, args);
        set_given(&mut footprint.allow_missing_courtyard, args.opt_bool("allow_missing_courtyard"));
        set_given(&mut footprint.allow_solder_mask_bridges, args.opt_bool("allow_solder_mask_bridges"));
        if let Some(json) = args.opt_json("clearance") {
            let clearance = length(json, "clearance")?;
            if clearance.is_some_and(|value| value < 0) {
                return Err(bad("clearance", "the clearance is not negative"));
            }
            footprint.clearance = clearance;
        }
        if let Some(json) = args.opt_json("solder_mask_margin") {
            footprint.solder_mask_margin = length(json, "solder_mask_margin")?;
        }
        if let Some(json) = args.opt_json("solder_paste_margin") {
            footprint.solder_paste_margin = length(json, "solder_paste_margin")?;
        }
        if let Some(json) = args.opt_json("solder_paste_margin_ratio") {
            footprint.solder_paste_margin_ratio = match json {
                Json::Null => None,
                value => Some(value.as_f64().ok_or_else(|| bad("solder_paste_margin_ratio", "expected null or a number"))? / 100.0),
            };
        }
        if let Some(connection) = args.opt_text("zone_connection") {
            footprint.zone_connection = zone_connection(connection) as i32;
        }
        if let Some(json) = args.opt_json("private_layers") {
            let chosen = layers(json, "private_layers")?;
            if let Some(layer) = chosen.and(forbidden_private_layers()).seq().first() {
                return Err(bad("private_layers", &format!("{} cannot be a private layer", layer.name())));
            }
            footprint.private_layers = chosen;
        }
        if let Some(json) = args.opt_json("custom_layers") {
            custom_layers(footprint, json)?;
        }
        if let Some(json) = args.opt_json("net_tie_pad_groups") {
            footprint.net_tie_pad_groups = texts(json, "net_tie_pad_groups")?.into_iter().filter(|group| !group.is_empty()).collect();
        }
        set_given(&mut footprint.duplicate_pad_numbers_are_jumpers, args.opt_bool("duplicate_pad_numbers_are_jumpers"));
        if let Some(json) = args.opt_json("jumper_pad_groups") {
            footprint.jumper_pad_groups = jumper_pad_groups(footprint, &texts(json, "jumper_pad_groups")?)?;
        }
        if let Some(json) = args.opt_json("models") {
            footprint.models = parse_models(json)?;
        }
        Ok(())
    })?;
    if renamed.is_some() {
        commit.set_library_target(doc, target);
    }
    Ok(())
}
