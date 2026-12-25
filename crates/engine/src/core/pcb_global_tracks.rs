// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_edit_tracks_and_vias.cpp (visitItem, processItem and TransferDataFromWindow), with the width and via size taken as numbers in place of the board's preset lists.

use std::collections::HashSet;

use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::group::chosen_or_in_chosen;
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::padstack::UnconnectedLayerMode;
use crate::pcb::track::{BoardTrack, ViaType};
use crate::pcb::via_protection;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, set_item_property};
use super::commit::Commit;
use super::pcb_edit::modify_via;
use super::pcb_property::layer_by_name;
use super::CommandError;

const SCOPE: &str = "Include this kind of item in the edit; false leaves it unchanged.";

pub(super) const EDIT_TRACKS_AND_VIAS: CommandDef = CommandDef {
    name: "board.edit_tracks_and_vias",
    effects: &[],
    title: "Edit track and via properties",
    description: "Edits tracks and vias of the board in one step, as KiCad's Set Track and Via Properties dialog does. The scope \
                  arguments choose tracks and the types of via, the filter arguments narrow them (a net, a net class, a layer, a \
                  track width, a via diameter, a list of selected items). With action specified, track_width, layer (tracks), \
                  via_diameter, via_drill, annular_rings and protection (an IPC-4761 preset) are applied to the items that have \
                  them. With action netclass, each item takes the track width, or the via diameter and drill, of its net class. \
                  Not ported: the preset lists of the board setup (the values are numbers) and the custom rule values. Example: {\"filter_net\":\"GND\",\"through_vias\":false,\"micro_vias\":false,\"blind_vias\":false,\"buried_vias\":false,\"track_width\":400000}.",
    args: &[
        ArgDef::new("tracks", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("through_vias", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("micro_vias", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("blind_vias", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("buried_vias", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("filter_net", ArgKind::Text, "Only items of this net name. Omit, or give empty text, for every net."),
        ArgDef::new("filter_netclass", ArgKind::Text, "Only items whose effective net class is, or contains, this net class name. Omit, or give empty text, for every class."),
        ArgDef::new("filter_layer", ArgKind::Text, "Only items on this layer: a layer name of the board (a via has no single layer, so this leaves vias out). Omit for every layer."),
        ArgDef::new("filter_track_width", ArgKind::Length, "Only tracks of exactly this width in nanometres; vias are not affected by this filter. Omit for every width."),
        ArgDef::new("filter_via_diameter", ArgKind::Length, "Only vias of exactly this diameter in nanometres; tracks are not affected by this filter. Omit for every size."),
        ArgDef::new("selection", ArgKind::Ids, "Only these items and the items of these groups. Omit for every item."),
        ArgDef::new("action", ArgKind::Text, "specified applies the values given here; netclass gives each item the track width, or via diameter and drill, of its net class and ignores the value arguments.").values(&["specified", "netclass"]).default("\"specified\""),
        ArgDef::new("track_width", ArgKind::Length, "The new track width in nanometres. Omit to leave unchanged (action specified)."),
        ArgDef::new("via_diameter", ArgKind::Length, "The new via diameter in nanometres. Omit to leave unchanged (action specified)."),
        ArgDef::new("via_drill", ArgKind::Length, "The new via drill in nanometres. Omit to leave unchanged (action specified)."),
        ArgDef::new("annular_rings", ArgKind::Text, "Which layers of the vias keep a copper ring. Omit to leave unchanged (action specified).").values(&["keep_all", "remove_unused_except_start_and_end", "remove_all_unused", "start_and_end_only"]),
        ArgDef::new("layer", ArgKind::Text, "Move the tracks to this copper layer: a layer name of the board. Omit to leave unchanged (action specified)."),
        ArgDef::new("protection", ArgKind::Text, "The IPC-4761 via protection preset of the vias. Omit to leave unchanged (action specified).").values(&via_protection::KEYS),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.editTracksAndVias"],
    run: edit_tracks_and_vias,
};

struct Work {
    id: Kiid,
    is_via: bool,
    width: Option<i32>,
    diameter: Option<i32>,
    drill: Option<i32>,
}

fn edit_tracks_and_vias(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let layer_of = |name: &str, argument: &str| {
        layer_by_name(board, name).filter(|&layer| board.enabled_layers.contains(layer)).ok_or_else(|| CommandError::argument(argument, format!("{name:?} is not an enabled layer of the board")))
    };
    let filter_layer: Option<PcbLayerId> = args.opt_text("filter_layer").map(|name| layer_of(name, "filter_layer")).transpose()?;
    if let Some(name) = args.opt_text("layer")
        && !layer_of(name, "layer")?.is_copper()
    {
        return Err(CommandError::argument("layer", format!("{name:?} is not a copper layer")));
    }
    let filter_net = match args.opt_text("filter_net").filter(|name| !name.is_empty()) {
        Some(name) => Some((0..board.net_count() as i32).find(|&code| board.net_name(code) == name).ok_or_else(|| super::pcb_net_query::missing_net(board, "filter_net", name))?),
        None => None,
    };
    let chosen: Option<HashSet<Kiid>> = args.opt_ids("selection").map(|ids| ids.iter().copied().collect());
    let settings = commit.project().map(|project| NetSettings::load(Some(&project.file), &board.legacy));
    let class_of = |net: i32| settings.as_ref().map(|settings| settings.effective_net_class(board.net_name(net)));
    let netclass_filter = args.opt_text("filter_netclass").filter(|name| !name.is_empty());
    let by_class = args.text("action") == "netclass";
    let mut work: Vec<Work> = Vec::new();
    for track in &board.tracks {
        let (id, net, layer, size, via_type) = match track {
            BoardTrack::Track(track) => (track.uuid, track.net, Some(track.layer), track.width, None),
            BoardTrack::Via(via) => (via.uuid, via.net, None, via.padstack.copper_layer(F_CU).shape.size.x, Some(via.via_type)),
        };
        let is_via = via_type.is_some();
        let wanted_kind = match via_type {
            None => args.bool("tracks"),
            Some(ViaType::Through) => args.bool("through_vias"),
            Some(ViaType::Micro) => args.bool("micro_vias"),
            Some(ViaType::Blind) => args.bool("blind_vias"),
            Some(ViaType::Buried) => args.bool("buried_vias"),
        };
        if !wanted_kind
            || chosen.as_ref().is_some_and(|chosen| !chosen_or_in_chosen(board.groups.iter(), chosen, id))
            || filter_net.is_some_and(|code| code != net)
            || filter_layer.is_some_and(|wanted| layer != Some(wanted))
            || (!is_via && args.opt_length("filter_track_width").is_some_and(|width| size != width))
            || (is_via && args.opt_length("filter_via_diameter").is_some_and(|width| size != width))
        {
            continue;
        }
        let class = class_of(net);
        if let Some(pattern) = netclass_filter
            && !class.as_ref().is_some_and(|class| class.contains_netclass_with_name(pattern))
        {
            continue;
        }
        let micro = via_type == Some(ViaType::Micro);
        let (width, diameter, drill) = if by_class {
            match &class {
                Some(class) if !is_via => (Some(class.track_width.get()), None, None),
                Some(class) if micro => (None, Some(class.uvia_diameter.get()), Some(class.uvia_drill.get())),
                Some(class) => (None, Some(class.via_diameter.get()), Some(class.via_drill.get())),
                None => (None, None, None),
            }
        } else {
            (args.opt_length("track_width"), args.opt_length("via_diameter"), args.opt_length("via_drill"))
        };
        work.push(Work { id, is_via, width, diameter, drill });
    }
    let rings = args.opt_text("annular_rings").map(|mode| match mode {
        "keep_all" => UnconnectedLayerMode::KeepAll,
        "remove_unused_except_start_and_end" => UnconnectedLayerMode::RemoveExceptStartAndEnd,
        "remove_all_unused" => UnconnectedLayerMode::RemoveAll,
        _ => UnconnectedLayerMode::StartEndOnly,
    });
    for item in work {
        if item.is_via {
            if let Some(diameter) = item.diameter {
                set_item_property(commit, item.id, None, "Diameter", &json!(diameter))?;
            }
            if let Some(drill) = item.drill {
                set_item_property(commit, item.id, None, "Hole", &json!(drill))?;
            }
            if let (false, Some(mode)) = (by_class, rings) {
                modify_via(commit, item.id, |via| {
                    via.padstack.unconnected_layer_mode = mode;
                })?;
            }
            if let (false, Some(preset)) = (by_class, args.opt_text("protection")) {
                modify_via(commit, item.id, |via| {
                    via_protection::set_via_configuration(via, preset);
                })?;
            }
        } else {
            if let Some(width) = item.width {
                set_item_property(commit, item.id, None, "Width", &json!(width))?;
            }
            if let (false, Some(name)) = (by_class, args.opt_text("layer")) {
                set_item_property(commit, item.id, None, "Layer", &json!(name))?;
            }
        }
    }
    Ok(())
}
