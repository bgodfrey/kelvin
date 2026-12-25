// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_edit_teardrops.cpp (TransferDataFromWindow, visitItem, processItem and setSpecifiedParams).

use std::collections::BTreeSet;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{PadShape, Teardrop};
use crate::pcb::track::BoardTrack;

use crate::core::pcb_edit::set_given;
use super::args::{ArgDef, ArgKind, Args};
use super::checks::rules_error_text;
use super::commands::{CommandDef, merge_filled};
use super::commit::Commit;
use super::design::DocId;
use super::pcb_property::layer_by_name;
use super::setup::{GlobalTargets, global_targets, pad_defaults, set_global_targets};
use super::{CommandError, bad};

pub(super) const EDIT_TEARDROPS: CommandDef = CommandDef {
    name: "board.edit_teardrops",
    effects: &[],
    title: "Set teardrops",
    description: "Adds, removes or changes teardrops on the vias and pads of the board in one step, as KiCad's Set Teardrops \
                  dialog does. The action is add (the default values of the shape of each item), specified (the values given, \
                  which turns a teardrop on unless existing_only is set), remove (the filtered items) or remove_all. The target \
                  options (vias, pth_pads, smd_pads, track_to_track, t_junctions) are stored in the board setup. The filters are the net, the \
                  net class, the copper layer of the item, round shapes only, existing teardrops only and the selection. \
                  Track-to-track and T-junction teardrops always follow the default values of the board setup. The teardrop zones are rebuilt \
                  at the end. Not ported: a board with legacy teardrop zones is refused, and the selection filter does not look at groups.",
    args: &[
        ArgDef::new("action", ArgKind::Text, "add turns on teardrops with the board setup values, specified applies the given values, remove turns off the filtered ones, remove_all ignores the filters. Omit for add.").values(&["add", "specified", "remove", "remove_all"]),
        ArgDef::new("vias", ArgKind::Bool, "Teardrops on vias. Omit to use the board setup value."),
        ArgDef::new("pth_pads", ArgKind::Bool, "Teardrops on through hole pads. Omit to use the board setup value."),
        ArgDef::new("smd_pads", ArgKind::Bool, "Teardrops on SMD and connector pads. Omit to use the board setup value."),
        ArgDef::new("track_to_track", ArgKind::Bool, "Teardrops between tracks of different widths; must be false for action specified. Omit to use the board setup value."),
        ArgDef::new("t_junctions", ArgKind::Bool, "Fillets in the inside corners of T-junctions of tracks; must be false for action specified. Omit to use the board setup value."),
        ArgDef::new("net", ArgKind::Text, "Filter: only items of this net name. Omit for every net."),
        ArgDef::new("netclass", ArgKind::Text, "Filter: only items whose net class has this name. Omit for every class."),
        ArgDef::new("layer", ArgKind::Text, "Filter: only items on this copper layer, such as F.Cu. Omit for every layer."),
        ArgDef::new("round_pads_only", ArgKind::Bool, "Filter: only round pads and vias. Omit to use the board setup value."),
        ArgDef::new("existing_only", ArgKind::Bool, "Filter: only items that have a teardrop.").default("false"),
        ArgDef::new("selected_only", ArgKind::Bool, "Filter: only the items of the selection, or the pads of its footprints.").default("false"),
        ArgDef::new("selection", ArgKind::Ids, "The ids used with selected_only (vias, pads, or footprints for their pads). Omit with selected_only true to match nothing."),
        ArgDef::new("prefer_zone_connection", ArgKind::Bool, "Prefer a zone connection over a teardrop. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("allow_two_tracks", ArgKind::Bool, "Let a teardrop span two track segments. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("width_to_size_filter_percent", ArgKind::Number, "Largest track width, in percent of the pad or via size. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("length_percent", ArgKind::Number, "Best teardrop length, in percent of the size. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("max_length", ArgKind::Integer, "The maximum teardrop length in nanometres. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("width_percent", ArgKind::Number, "Best teardrop width, in percent of the size. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("max_width", ArgKind::Integer, "The maximum teardrop width in nanometres. Used by action specified; omit to keep each teardrop value."),
        ArgDef::new("curved_edges", ArgKind::Bool, "Curved teardrop edges. Used by action specified; omit to keep each teardrop value."),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.editTeardrops"],
    run: edit_teardrops,
};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Add,
    Specified,
    Remove,
    RemoveAll,
}

struct Filters<'a> {
    net: Option<i32>,
    netclass: Option<&'a str>,
    layer: Option<PcbLayerId>,
    round_only: bool,
    existing: bool,
    selected: Option<BTreeSet<Kiid>>,
}

struct Specified {
    prefer_zone_connection: Option<bool>,
    allow_two_tracks: Option<bool>,
    filter_ratio: Option<f64>,
    length_ratio: Option<f64>,
    max_len: Option<i32>,
    width_ratio: Option<f64>,
    max_width: Option<i32>,
    curved_edges: Option<bool>,
}

fn length(args: &Args, name: &str) -> Result<Option<i32>, CommandError> {
    args.opt_int(name).map(|value| i32::try_from(value).map_err(|_| bad(name, "the length is too large"))).transpose()
}

fn is_round(pad: &Pad) -> bool {
    let shape = pad.shape(F_CU);
    let size = pad.size(F_CU);
    shape == PadShape::Circle || (shape == PadShape::Oval && size.x == size.y)
}

impl Specified {
    fn apply(&self, params: &mut Teardrop) {
        if let Some(value) = self.prefer_zone_connection {
            params.on_pads_in_zones = !value;
        }
        set_given(&mut params.allow_two_tracks, self.allow_two_tracks);
        set_given(&mut params.filter_ratio, self.filter_ratio);
        set_given(&mut params.best_length_ratio, self.length_ratio);
        set_given(&mut params.max_len, self.max_len);
        set_given(&mut params.best_width_ratio, self.width_ratio);
        set_given(&mut params.max_width, self.max_width);
        set_given(&mut params.curved_edges, self.curved_edges);
    }
}

struct Run<'a> {
    action: Action,
    filters: Filters<'a>,
    specified: Specified,
    net_settings: &'a NetSettings,
    board: &'a Board,
    round_defaults: Teardrop,
    rect_defaults: Teardrop,
}

impl Run<'_> {
    fn process(&self, params: &mut Teardrop, round: bool) {
        match self.action {
            Action::Remove | Action::RemoveAll => params.enabled = false,
            Action::Add => {
                *params = if round { self.round_defaults } else { self.rect_defaults };
                params.enabled = true;
            }
            Action::Specified => {
                self.specified.apply(params);
                if !self.filters.existing {
                    params.enabled = true;
                }
            }
        }
    }

    fn passes(&self, selected: bool, net: i32, layer: PcbLayerId, round: bool, enabled: bool) -> bool {
        let filters = &self.filters;
        if filters.selected.is_some() && !selected {
            return false;
        }
        if filters.net.is_some_and(|code| code != net) {
            return false;
        }
        if let Some(name) = filters.netclass
            && !self.net_settings.effective_net_class(self.board.net_name(net)).contains_netclass_with_name(name)
        {
            return false;
        }
        if filters.layer.is_some_and(|wanted| wanted != layer) {
            return false;
        }
        if filters.round_only && !round {
            return false;
        }
        !filters.existing || enabled
    }

    fn is_selected(&self, uuid: &Kiid, parent: Option<&Kiid>) -> bool {
        self.filters.selected.as_ref().is_some_and(|ids| ids.contains(uuid) || parent.is_some_and(|parent| ids.contains(parent)))
    }
}

fn edit_teardrops(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Some((path, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    if board.legacy_teardrops {
        return Err(CommandError::Refused("the board holds legacy teardrop zones".to_string()));
    }
    let path = path.clone();
    let file = commit.project_file()?;
    let saved = global_targets(file);
    let targets = GlobalTargets {
        vias: args.opt_bool("vias").unwrap_or(saved.vias),
        pth_pads: args.opt_bool("pth_pads").unwrap_or(saved.pth_pads),
        smd_pads: args.opt_bool("smd_pads").unwrap_or(saved.smd_pads),
        track_to_track: args.opt_bool("track_to_track").unwrap_or(saved.track_to_track),
        round_shapes_only: args.opt_bool("round_pads_only").unwrap_or(saved.round_shapes_only),
        t_junction: args.opt_bool("t_junctions").unwrap_or(saved.t_junction),
    };
    let action = match args.opt_text("action").unwrap_or("add") {
        "add" => Action::Add,
        "specified" => Action::Specified,
        "remove" => Action::Remove,
        _ => Action::RemoveAll,
    };
    let existing = args.opt_bool("existing_only").unwrap_or(false);
    if action == Action::Specified && targets.track_to_track {
        return Err(bad("track_to_track", "track-to-track teardrops follow the board setup, so they take no specified values"));
    }
    if action == Action::Specified && args.opt_bool("t_junctions") == Some(true) {
        return Err(bad("t_junctions", "T-junction fillets follow the board setup, so they take no specified values"));
    }
    let net = match args.opt_text("net").filter(|name| !name.is_empty()) {
        None => None,
        Some(name) => Some(board.nets.iter().position(|net| net == name).map(|code| code as i32).ok_or_else(|| bad("net", "the board has no net of that name"))?),
    };
    let layer = match args.opt_text("layer").filter(|name| !name.is_empty()) {
        None => None,
        Some(name) => Some(layer_by_name(board, name).filter(|layer| layer.is_copper()).ok_or_else(|| bad("layer", "expected a copper layer of the board"))?),
    };
    let selected = args.opt_bool("selected_only").unwrap_or(false).then(|| args.opt_ids("selection").unwrap_or_default().iter().copied().collect());
    let filters = Filters { net, netclass: args.opt_text("netclass").filter(|name| !name.is_empty()), layer, round_only: targets.round_shapes_only, existing, selected };
    let specified = Specified {
        prefer_zone_connection: args.opt_bool("prefer_zone_connection"),
        allow_two_tracks: args.opt_bool("allow_two_tracks"),
        filter_ratio: args.opt_number("width_to_size_filter_percent").map(|percent| percent / 100.0),
        length_ratio: args.opt_number("length_percent").map(|percent| percent / 100.0),
        max_len: length(args, "max_length")?,
        width_ratio: args.opt_number("width_percent").map(|percent| percent / 100.0),
        max_width: length(args, "max_width")?,
        curved_edges: args.opt_bool("curved_edges"),
    };
    let net_settings = NetSettings::load(Some(file), &board.legacy);
    let run = Run {
        action,
        filters,
        specified,
        net_settings: &net_settings,
        board,
        round_defaults: pad_defaults(file, true),
        rect_defaults: pad_defaults(file, false),
    };
    let mut filled = crate::pcb::board::Board::clone(board);
    let remove_all = action == Action::RemoveAll;
    if targets.vias || remove_all {
        for (slot, original) in filled.tracks.iter_mut().zip(&board.tracks) {
            let (BoardTrack::Via(via), BoardTrack::Via(source)) = (slot, original) else { continue };
            if remove_all || run.passes(run.is_selected(&source.uuid, None), source.net, source.padstack.drill.start, true, source.teardrop.enabled) {
                run.process(&mut via.teardrop, true);
            }
        }
    }
    for (footprint, original) in filled.footprints.iter_mut().zip(&board.footprints) {
        for (pad, source) in footprint.pads.iter_mut().zip(&original.pads) {
            let kind_on = match source.attribute {
                PadAttrib::Pth => targets.pth_pads,
                PadAttrib::Smd | PadAttrib::Conn => targets.smd_pads,
                PadAttrib::Npth => false,
            };
            let round = is_round(source);
            let layer = source.padstack.layer_set.seq().first().copied().unwrap_or(F_CU);
            let selected = run.is_selected(&source.uuid, Some(&original.uuid));
            if remove_all || (kind_on && run.passes(selected, source.net, layer, round, source.teardrop.enabled)) {
                run.process(&mut pad.teardrop, round);
            }
        }
    }
    let track_enabled = match action {
        Action::Remove | Action::RemoveAll => Some(false),
        Action::Add => Some(true),
        Action::Specified => None,
    };
    let t_junction_enabled = (targets.t_junction || remove_all).then_some(track_enabled).flatten();
    let track_enabled = (targets.track_to_track || remove_all).then_some(track_enabled).flatten();
    commit.edit_project(|file| {
        set_global_targets(file, &targets, track_enabled, t_junction_enabled);
        Ok(())
    })?;
    let rules = commit.design().rules_source();
    let other_ids = super::pcb_teardrops::foreign_ids(commit.design().reader_ids(DocId::Board), commit.design().pcb());
    crate::pcb::zone_fill::update_board_teardrops(&mut filled, &path, commit.project_file()?, rules.text, &rules.name, &other_ids)
        .map_err(|error| CommandError::Refused(format!("the teardrops were not updated: {}", rules_error_text(error))))?;
    super::pcb_teardrops::free_teardrop_ids(&mut filled, other_ids);
    merge_filled(commit, &filled)
}
