// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_deletion.cpp (DoGlobalDeletions).

use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{EDGE_CUTS, Lset};
use crate::pcb::track::BoardTrack;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::DocId;
use super::pcb_draw::drawing_layer;
use super::pcb_property::is_locked;
use super::CommandError;

const KIND: &str = "Delete this kind of item, as the check box of the dialog.";
const FILTER: &str = "Delete the items of this kind that are in this state.";

pub(super) const DELETE_ITEMS: CommandDef = CommandDef {
    name: "board.delete_items",
    effects: &[],
    title: "Delete items",
    description: "Deletes items of the board by kind, state and layer, as KiCad's Delete Items dialog does. all deletes every zone, \
                  drawing, footprint and track on every layer. Otherwise each kind that is set is deleted, and the locked and \
                  unlocked filters narrow graphics, footprints, tracks and vias. Texts are deleted only when no graphic kind \
                  is set, as KiCad does. With layer set, only items that touch that layer go. With the tracks go the tuning \
                  patterns that have no member left on the board. The Markers choice of the dialog belongs to the \
                  application, because the board keeps no check results.",
    args: &[
        ArgDef::new("all", ArgKind::Bool, "Clear the board.").default("false"),
        ArgDef::new("zones", ArgKind::Bool, KIND).default("false"),
        ArgDef::new("text", ArgKind::Bool, KIND).default("false"),
        ArgDef::new("board_edges", ArgKind::Bool, KIND).default("false"),
        ArgDef::new("graphics", ArgKind::Bool, KIND).default("false"),
        ArgDef::new("footprints", ArgKind::Bool, KIND).default("false"),
        ArgDef::new("tracks", ArgKind::Bool, "Delete tracks and vias.").default("false"),
        ArgDef::new("teardrops", ArgKind::Bool, KIND).default("false"),
        ArgDef::new("locked_graphics", ArgKind::Bool, FILTER).default("false"),
        ArgDef::new("unlocked_graphics", ArgKind::Bool, FILTER).default("true"),
        ArgDef::new("locked_footprints", ArgKind::Bool, FILTER).default("false"),
        ArgDef::new("unlocked_footprints", ArgKind::Bool, FILTER).default("true"),
        ArgDef::new("locked_tracks", ArgKind::Bool, FILTER).default("false"),
        ArgDef::new("unlocked_tracks", ArgKind::Bool, FILTER).default("true"),
        ArgDef::new("locked_vias", ArgKind::Bool, FILTER).default("false"),
        ArgDef::new("unlocked_vias", ArgKind::Bool, FILTER).default("true"),
        ArgDef::new("layer", ArgKind::Text, "Only items on this layer: a layer name of the board. Without it, every layer."),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.globalDeletions"],
    run: delete_items,
};

fn delete_items(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let everything = Lset(u128::MAX);
    let delete_all = args.bool("all");
    let layers_filter = if args.opt_text("layer").is_some() { Lset::of(&[drawing_layer(commit, args)?]) } else { everything };
    let board = commit.design().pcb();
    let design = commit.design();
    let locked = |id: Kiid| is_locked(design, id);
    let hits = |layers: Lset, mask: Lset| layers.and(mask).any();
    let mut doomed: Vec<Kiid> = Vec::new();

    for zone in &board.zones {
        let wanted = if zone.is_teardrop_area() { args.bool("teardrops") } else { args.bool("zones") };
        if delete_all || (wanted && hits(zone.layers, layers_filter)) {
            doomed.push(zone.uuid);
        }
    }

    let (graphics, edges, texts) = (args.bool("graphics"), args.bool("board_edges"), args.bool("text"));
    let shapes = graphics || edges;
    if delete_all || shapes || texts {
        let mut drawing_layers = Lset::EMPTY;
        if graphics {
            drawing_layers = everything.without(Lset::all_cu()).without(Lset::of(&[EDGE_CUTS]));
        }
        if edges {
            drawing_layers.set(EDGE_CUTS);
        }
        let drawing_layers = drawing_layers.and(layers_filter);
        for drawing in &board.drawings {
            let id = drawing.uuid();
            if delete_all {
                doomed.push(id);
            } else if shapes {
                if let Drawing::Shape(_) = drawing {
                    let state_wanted = if locked(id)? { args.bool("locked_graphics") } else { args.bool("unlocked_graphics") };
                    if state_wanted && hits(drawing.layer_set(), drawing_layers) {
                        doomed.push(id);
                    }
                }
            } else if texts && matches!(drawing, Drawing::Text(_) | Drawing::TextBox(_)) && hits(drawing.layer_set(), layers_filter) {
                doomed.push(id);
            }
        }
    }

    if delete_all || args.bool("footprints") {
        for footprint in &board.footprints {
            let state_wanted = if footprint.locked { args.bool("locked_footprints") } else { args.bool("unlocked_footprints") };
            if delete_all || (state_wanted && hits(Lset::of(&[footprint.layer]), layers_filter)) {
                doomed.push(footprint.uuid);
            }
        }
    }

    if delete_all || args.bool("tracks") {
        for track in &board.tracks {
            let (id, layers, wanted) = match track {
                BoardTrack::Via(via) => (via.uuid, via.board_layer_set(board), if via.locked { args.bool("locked_vias") } else { args.bool("unlocked_vias") }),
                BoardTrack::Track(track) => (track.uuid, track.layer_set(), if track.locked { args.bool("locked_tracks") } else { args.bool("unlocked_tracks") }),
            };
            if delete_all || (wanted && hits(layers, layers_filter)) {
                doomed.push(id);
            }
        }
        for generator in &board.generators {
            if generator.members.iter().all(|member| design.locate(DocId::Board, *member).is_none()) {
                doomed.push(generator.uuid);
            }
        }
    }

    commit.remove_present(DocId::Board, &doomed)
}
