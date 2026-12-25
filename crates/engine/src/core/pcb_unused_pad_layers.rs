// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_unused_pad_layers.cpp (updatePadsAndVias).

use std::collections::HashSet;

use crate::kiid::Kiid;
use crate::pcb::pad::PadAttrib;
use crate::pcb::padstack::UnconnectedLayerMode;
use crate::pcb::track::{BoardTrack, Via, ViaType};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_edit::modify_via;
use super::pcb_delete::modify_footprint;
use super::CommandError;

pub(super) const REMOVE_UNUSED_PAD_LAYERS: CommandDef = CommandDef {
    name: "board.remove_unused_pad_layers",
    effects: &[],
    title: "Remove unused pad and via layers",
    description: "Sets whether through-hole pads and the vias that cross inner layers keep the copper of the layers where nothing \
                  connects to them, as KiCad's Remove Unused Pads dialog does. With action remove the unconnected layers are \
                  removed, and external layers are kept when preserve_external is set; with action restore every layer is \
                  kept again. selection limits the change to these vias, pads and footprints.",
    args: &[
        ArgDef::new("action", ArgKind::Text, "Remove the unused layers, or restore all layers.").values(&["remove", "restore"]).default("\"remove\""),
        ArgDef::new("pads", ArgKind::Bool, "Change through-hole pads.").default("true"),
        ArgDef::new("vias", ArgKind::Bool, "Change vias.").default("true"),
        ArgDef::new("preserve_external", ArgKind::Bool, "With action remove, keep the copper of the external layers. Ignored with restore.").default("true"),
        ArgDef::new("selection", ArgKind::Ids, "Only these vias, pads and footprints (a footprint covers its pads). Omit for the whole board."),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.removeUnusedPads"],
    run: remove_unused_pad_layers,
};

fn via_has_potentially_unused_layers(via: &Via, copper_count: i32) -> bool {
    if via.via_type == ViaType::Through {
        return copper_count > 2;
    }
    let (mut start, mut end) = (via.padstack.drill.start, via.padstack.drill.end);
    if start.0 < 0 || end.0 < 0 {
        return copper_count > 2;
    }
    if start.0 > end.0 {
        std::mem::swap(&mut start, &mut end);
    }
    let end_index = if end == crate::pcb::layer::B_CU { crate::pcb::layer::F_CU.0 + copper_count - 1 } else { end.0 };
    end_index - start.0 > 1
}

fn remove_unused_pad_layers(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let copper_count = board.copper_layer_count;
    let remove = args.text("action") == "remove";
    let mode = match (remove, args.bool("preserve_external")) {
        (false, _) => UnconnectedLayerMode::KeepAll,
        (true, true) => UnconnectedLayerMode::RemoveExceptStartAndEnd,
        (true, false) => UnconnectedLayerMode::RemoveAll,
    };
    let chosen: Option<HashSet<Kiid>> = args.opt_ids("selection").map(|ids| ids.iter().copied().collect());
    let wanted = |ids: &[Kiid]| chosen.as_ref().is_none_or(|chosen| ids.iter().any(|id| chosen.contains(id)));
    let mut footprints: Vec<Kiid> = Vec::new();
    if args.bool("pads") {
        for footprint in &board.footprints {
            let pads_of_selection = footprint.pads.iter().any(|pad| chosen.as_ref().is_some_and(|chosen| chosen.contains(&pad.uuid)));
            if (wanted(&[footprint.uuid]) || pads_of_selection) && footprint.pads.iter().any(|pad| pad.attribute == PadAttrib::Pth) {
                footprints.push(footprint.uuid);
            }
        }
    }
    let mut vias: Vec<Kiid> = Vec::new();
    if args.bool("vias") {
        for track in &board.tracks {
            if let BoardTrack::Via(via) = track
                && wanted(&[via.uuid])
                && via_has_potentially_unused_layers(via, copper_count)
            {
                vias.push(via.uuid);
            }
        }
    }
    let whole = chosen.is_none();
    for id in footprints {
        let selected_pads: HashSet<Kiid> = chosen.iter().flat_map(|chosen| chosen.iter().copied()).collect();
        modify_footprint(commit, id, |footprint| {
            let footprint_chosen = whole || selected_pads.contains(&footprint.uuid);
            for pad in footprint.pads.iter_mut().filter(|pad| pad.attribute == PadAttrib::Pth && (footprint_chosen || selected_pads.contains(&pad.uuid))) {
                pad.padstack.unconnected_layer_mode = mode;
            }
        })?;
    }
    for id in vias {
        modify_via(commit, id, |via| {
            via.padstack.unconnected_layer_mode = mode;
        })?;
    }
    Ok(())
}
