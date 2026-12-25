// Port of Backplane_KiCad pcbnew/api/api_pcb_optimize_tracks.cpp (handleOptimizeTracks, PR 50) as a command of the core.

use std::collections::BTreeSet;

use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::describe::track_length;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::router_tool::{OptimizeEffort, OptimizeOptions};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_route::{command_tool, finish_command};
use super::CommandError;

pub(super) const OPTIMIZE_TRACKS: CommandDef = CommandDef {
    name: "board.optimize_tracks",
    effects: &[],
    title: "Optimize tracks",
    description: "Shortens and straightens routed copper with the router's optimizer, as Backplane's Optimize Selected Tracks does, \
                  with no editor: each line of tracks between pads, vias and junctions is merged, its obtuse and colinear corners \
                  are joined, and its pad entries and fanouts are cleaned up, when the result is shorter or has fewer corners and \
                  collides with nothing. Give items (the tracks) or nets, or neither for every track of the board. Lines of \
                  differential pairs and lines with arcs stay as they are, and so does a locked track: a line is cut at each locked track. One undo step. The output gives the lines \
                  seen, optimized and skipped, the tracks removed and added with their ids, and the length saved in nanometres. \
                  Zones are not refilled. Example: {\"nets\":[\"SCL\",\"SDA\"],\"effort\":\"medium\"}.",
    args: &[
        ArgDef::new("items", ArgKind::Ids, "The tracks whose lines to optimize. Not with nets."),
        ArgDef::new("nets", ArgKind::Texts, "Optimize the tracks of these net names. Not with items. Omit both for the whole board."),
        ArgDef::new("effort", ArgKind::Text, "low merges segments and colinear corners; medium adds obtuse corners, pad entries and fanouts; full repeats medium until nothing improves.")
            .default("\"medium\"")
            .values(&["low", "medium", "full"]),
        ArgDef::new("remove_loops", ArgKind::Bool, "Also remove other lines of the same net that join the same two joints as an optimized line, unless one holds a locked track.").default("false"),
    ],
    kicad_actions: &[],
    run: optimize_tracks,
};

fn targets(board: &Board, items: Option<&[Kiid]>, nets: Option<&[String]>) -> Result<Vec<Kiid>, CommandError> {
    let track_of = |uuid: Kiid| board.tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.uuid == uuid => Some(track),
        _ => None,
    });
    match (items, nets) {
        (Some(_), Some(_)) => Err(CommandError::bad_argument("nets", "give items or nets, not both")),
        (Some(items), None) => {
            if let Some(stray) = items.iter().find(|id| track_of(**id).is_none() && !board.tracks.iter().any(|t| matches!(t, BoardTrack::Via(via) if via.uuid == **id))) {
                return Err(CommandError::argument("items", format!("{stray} is not a track or via of the board")));
            }
            Ok(items.iter().copied().filter(|id| track_of(*id).is_some()).collect())
        }
        (None, nets) => {
            let codes = nets
                .map(|names| names.iter().map(|name| super::pcb_net_query::named_net(board, name).ok_or_else(|| super::pcb_net_query::missing_net(board, "nets", name))).collect::<Result<BTreeSet<_>, _>>())
                .transpose()?;
            Ok(board
                .tracks
                .iter()
                .filter_map(|track| match track {
                    BoardTrack::Track(track) if codes.as_ref().is_none_or(|codes| codes.contains(&track.net)) => Some(track.uuid),
                    _ => None,
                })
                .collect())
        }
    }
}

fn length_of(board: &Board, uuid: Kiid) -> f64 {
    board
        .tracks
        .iter()
        .find_map(|track| match track {
            BoardTrack::Track(track) if track.uuid == uuid => Some(track_length(track)),
            _ => None,
        })
        .unwrap_or(0.0)
}

fn optimize_tracks(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let tracks = targets(board, args.opt_ids("items"), args.opt_texts("nets"))?;
    let effort = match args.text("effort") {
        "low" => OptimizeEffort::Low,
        "full" => OptimizeEffort::Full,
        _ => OptimizeEffort::Medium,
    };
    let mut tool = command_tool(commit)?;
    let report = tool.optimize_tracks(&tracks, OptimizeOptions { effort, remove_loops: args.bool("remove_loops") });
    let changes = tool.take_changes();

    let board = commit.design().pcb();
    let (mut removed, mut added, mut before, mut after) = (Vec::new(), Vec::new(), 0.0, 0.0);
    for change in &changes {
        match change {
            BoardChange::Remove(uuid) => {
                before += length_of(board, *uuid);
                removed.push(*uuid);
            }
            BoardChange::Add { item: BoardTrack::Track(track), .. } => {
                after += track_length(track);
                added.push(track.uuid);
            }
            _ => {}
        }
    }
    finish_command(commit, tool, changes)?;
    commit.output(json!({
        "considered": report.considered,
        "optimized": report.optimized,
        "skipped": { "diff_pair": report.skipped_diff_pair, "arcs": report.skipped_arcs, "locked": report.skipped_locked },
        "loops_removed": report.loops_removed,
        "tracks_before": removed.len(),
        "tracks_after": added.len(),
        "length_saved": (before - after).round() as i64,
        "removed": removed,
        "added": added,
    }));
    Ok(())
}
