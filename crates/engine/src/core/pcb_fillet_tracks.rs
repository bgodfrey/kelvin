// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (FilletTracks) as a command.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape::MIN_PRECISION_IU;
use crate::geom::shape_arc::ShapeArc;
use crate::kiid::Kiid;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::track::{BoardTrack, Track};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_item::BoardItem;
use super::CommandError;

pub(super) const FILLET_TRACKS: CommandDef = CommandDef {
    name: "board_item.fillet_tracks",
    effects: &[],
    title: "Fillet tracks",
    description: "Rounds corners between straight track segments, as KiCad's Fillet Tracks. Where two of the segments \
                  meet end to end on one layer and nothing else connects at that end, both are cut back and an arc of \
                  the radius, tangent to both, joins them; it takes the width, net, lock and solder mask of the first \
                  segment. A corner whose arc ends do not fall on the segments is skipped. Vias and arcs among the ids \
                  count toward the two tracks that KiCad asks for but do not change; other items are left out.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The tracks.").required(),
        ArgDef::new("radius", ArgKind::Integer, "The fillet radius in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.filletTracks"],
    run: fillet_tracks,
};

const BASE_CONNECTED_TYPES: [i32; 4] = [PCB_PAD_T, PCB_VIA_T, PCB_TRACE_T, PCB_ARC_T];

struct FilletOp {
    t1: usize,
    t2: usize,
    t1_start: bool,
    t2_start: bool,
}

fn is_point_on_ends(track: &Track, point: V2) -> bool {
    track.start == point || track.end == point
}

fn connected_items_at_anchor(data: &ConnectivityData, item: ItemRef, anchor: V2) -> Vec<ItemRef> {
    let list = &data.algo.list;
    let mut found = Vec::new();
    for &cn_item in data.algo.item_entry(item) {
        for &connected in list.items[cn_item].connected_items() {
            let connected = &list.items[connected];
            if connected.anchors().iter().any(|&id| list.anchors[id].pos == anchor)
                && connected.valid()
                && BASE_CONNECTED_TYPES.contains(&connected.kicad_type)
            {
                found.push(connected.parent);
            }
        }
    }
    found
}

fn straight_track(board: &Board, index: usize) -> Option<&Track> {
    match &board.tracks[index] {
        BoardTrack::Track(track) if track.mid.is_none() => Some(track),
        _ => None,
    }
}

fn fillet_operations(board: &Board, data: &ConnectivityData, selection: &[usize]) -> Vec<FilletOp> {
    let mut operations = Vec::new();
    let mut processed = HashSet::new();
    for &index in selection {
        let Some(track) = straight_track(board, index) else { continue };
        if track.start == track.end {
            continue;
        }
        for start_point in [true, false] {
            let anchor = if start_point { track.start } else { track.end };
            let items_on_anchor = connected_items_at_anchor(data, ItemRef::Track(index as u32), anchor);
            let Some(&ItemRef::Track(other)) = items_on_anchor.first() else { continue };
            let other = other as usize;
            let Some(other_track) = straight_track(board, other) else { continue };
            if !selection.contains(&other) || processed.contains(&other) {
                continue;
            }
            if items_on_anchor.len() == 1 {
                operations.push(FilletOp {
                    t1: index,
                    t2: other,
                    t1_start: start_point,
                    t2_start: is_point_on_ends(track, other_track.start),
                });
            }
        }
        processed.insert(index);
    }
    operations
}

fn fillet(track1: &Track, track2: &Track, radius: i32) -> Option<(ShapeArc, V2, V2)> {
    let track_on_start = is_point_on_ends(track1, track2.start);
    let track_on_end = is_point_on_ends(track1, track2.end);
    if (track_on_start && track_on_end) || !(track_on_start || track_on_end) || track1.layer != track2.layer {
        return None;
    }
    let t1_seg = Seg::new(track1.start, track1.end);
    let t2_seg = Seg::new(track2.start, track2.end);
    if t1_seg.approx_collinear(&t2_seg, 1) {
        return None;
    }
    let arc = ShapeArc::from_segments(&t1_seg, &t2_seg, radius, 0);
    let (mut t1_new_point, mut t2_new_point) = (V2::new(0, 0), V2::new(0, 0));
    let set_if_point_on_seg = |point_to_set: &mut V2, segment: &Seg, vec_to_test: V2| {
        let on_segment = (segment.nearest_point(vec_to_test) - vec_to_test).euclidean_norm() < MIN_PRECISION_IU;
        if on_segment {
            *point_to_set = vec_to_test;
        }
        on_segment
    };
    for end in [arc.p0(), arc.p1()] {
        if !set_if_point_on_seg(&mut t1_new_point, &t1_seg, end) && !set_if_point_on_seg(&mut t2_new_point, &t2_seg, end) {
            return None;
        }
    }
    Some((arc, t1_new_point, t2_new_point))
}

fn set_end(track: &mut Track, start: bool, point: V2) {
    if start {
        track.start = point;
    } else {
        track.end = point;
    }
}

fn fillet_tracks(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let indices: HashMap<Kiid, usize> = board.tracks.iter().enumerate().map(|(index, track)| (track.uuid(), index)).collect();
    let mut selection: Vec<usize> = Vec::new();
    for id in args.ids("ids") {
        if let Some(&index) = indices.get(id)
            && !selection.contains(&index)
        {
            selection.push(index);
        }
    }
    let ids: Vec<Kiid> = selection.iter().map(|&index| board.tracks[index].uuid()).collect();
    refuse_locked(commit, &ids)?;
    if selection.len() < 2 {
        return Err(CommandError::Refused("at least two straight track segments must be selected".to_string()));
    }
    let radius = i32::try_from(args.int("radius"))
        .ok()
        .filter(|&radius| radius != 0)
        .ok_or_else(|| CommandError::argument("radius", "The radius must not be 0 and must fit the board.".to_string()))?;
    let board = commit.design().pcb();
    let data = commit.design().open_connectivity()?;
    if data.algo.list.is_dirty() {
        return Err(CommandError::Refused("the board connectivity is not up to date".to_string()));
    }
    let operations = fillet_operations(board, data, &selection);
    let mut tracks: BTreeMap<usize, Track> = BTreeMap::new();
    let mut arcs = Vec::new();
    for operation in &operations {
        for index in [operation.t1, operation.t2] {
            tracks.entry(index).or_insert_with(|| straight_track(board, index).expect("a fillet joins straight tracks").clone());
        }
        let Some((arc, t1_new_point, t2_new_point)) = fillet(&tracks[&operation.t1], &tracks[&operation.t2], radius) else {
            continue;
        };
        let track1 = &tracks[&operation.t1];
        arcs.push(Track { start: arc.p0(), mid: Some(arc.arc_mid()), end: arc.p1(), uuid: Kiid::random(), ..track1.clone() });
        set_end(tracks.get_mut(&operation.t1).expect("the first track is staged"), operation.t1_start, t1_new_point);
        set_end(tracks.get_mut(&operation.t2).expect("the second track is staged"), operation.t2_start, t2_new_point);
    }
    if arcs.is_empty() {
        return Err(CommandError::Refused("The selected track segments cannot take a fillet of this radius.".to_string()));
    }
    let changed: Vec<Track> =
        tracks.into_iter().filter(|(index, track)| straight_track(board, *index) != Some(track)).map(|(_, track)| track).collect();
    for arc in arcs {
        commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Track(arc))))?;
    }
    for track in changed {
        commit.modify(DocId::Board, track.uuid, |item| {
            if let Item::Board(BoardItem::Track(BoardTrack::Track(staged))) = item {
                *staged = track;
            }
        })?;
    }
    Ok(())
}
