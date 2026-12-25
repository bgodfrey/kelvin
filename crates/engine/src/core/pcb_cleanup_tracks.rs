// Port of KiCad 10.0.8 pcbnew/tracks_cleaner.cpp (CleanupBoard) with the filter and the options of pcbnew/dialogs/dialog_cleanup_tracks_and_vias.cpp. A merge of collinear segments changes the geometry of the first segment only after the whole pass, and the segment that stays is chosen by position in the board, not by memory address.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_oval_to_polygon};
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::item::Drawing;
use crate::pcb::item_hit::{pad_hit_point, shape_hit_point, zone_hit_point};
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::track::{BoardTrack, Track};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::pcb_property::layer_by_name;
use crate::pcb::track::via_layer_set;

use super::CommandError;

pub(super) const CLEANUP_TRACKS_AND_VIAS: CommandDef = CommandDef {
    name: "board.cleanup_tracks_and_vias",
    effects: &[],
    title: "Cleanup tracks and vias",
    description: "Cleans up the tracks and vias of the board as KiCad's Cleanup Tracks and Vias dialog does. remove_shorting removes \
                  tracks and vias that touch a pad or track of another net, and zero-length tracks; redundant_vias removes vias that \
                  duplicate another via or sit on a through hole pad; merge_collinear joins collinear segments that nothing else \
                  connects between and removes duplicate segments; dangling_tracks and dangling_vias remove tracks that are not \
                  connected at both ends and vias connected on less than two layers, until none is left; tracks_in_pads removes \
                  tracks that start and end in one pad and lie inside it. Locked items stay. The filters are the net, the net \
                  class, the layer and the selection. With dry_run nothing changes. The output holds the report: a row for each \
                  change with its message and the uuids of its items. Not ported: the group of an item does not count for the \
                  selection filter; the refill of the zones before and after belongs to zone.fill. Set at least one removal option to true. Example: {\"dangling_tracks\":true,\"dangling_vias\":true,\"dry_run\":true}.",
    args: &[
        ArgDef::new("remove_shorting", ArgKind::Bool, "Remove tracks and vias that short two nets.").default("false"),
        ArgDef::new("redundant_vias", ArgKind::Bool, "Remove duplicated vias and vias on through hole pads.").default("false"),
        ArgDef::new("merge_collinear", ArgKind::Bool, "Merge collinear segments and remove duplicated segments.").default("false"),
        ArgDef::new("dangling_tracks", ArgKind::Bool, "Remove tracks that are not connected at both ends.").default("false"),
        ArgDef::new("dangling_vias", ArgKind::Bool, "Remove vias that are connected on less than two layers.").default("false"),
        ArgDef::new("tracks_in_pads", ArgKind::Bool, "Remove tracks that lie fully inside a pad.").default("false"),
        ArgDef::new("net", ArgKind::Text, "Filter: only the items of this net name. Omit, or give empty text, for every net."),
        ArgDef::new("netclass", ArgKind::Text, "Filter: only the items whose net class has this name. Omit for every class."),
        ArgDef::new("layer", ArgKind::Text, "Filter: only the items on this copper layer, such as F.Cu. Omit for every layer."),
        ArgDef::new("selected_only", ArgKind::Bool, "Filter: only the items of the selection.").default("false"),
        ArgDef::new("selection", ArgKind::Ids, "The ids (groups include their members) used when selected_only is true. Omit with selected_only to match nothing."),
        ArgDef::new("refill_zones", ArgKind::Bool, "Fill all zones before and after the cleanup; ignored with dry_run.").default("false"),
        ArgDef::new("dry_run", ArgKind::Bool, "Report the changes and make none.").default("false"),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.cleanupTracksAndVias"],
    run: cleanup_tracks_and_vias,
};

struct Filter<'a> {
    selected: Option<HashSet<Kiid>>,
    net: Option<i32>,
    netclass: Option<(&'a NetSettings, &'a str)>,
    layer: Option<PcbLayerId>,
}

impl Filter<'_> {
    fn excludes(&self, board: &Board, track: &BoardTrack) -> bool {
        let (uuid, net, layer) = match track {
            BoardTrack::Track(track) => (track.uuid, track.net, track.layer),
            BoardTrack::Via(via) => (via.uuid, via.net, via.padstack.drill.start),
        };
        if self.selected.as_ref().is_some_and(|ids| !ids.contains(&uuid)) {
            return true;
        }
        if self.net.is_some_and(|code| code != net) {
            return true;
        }
        if let Some((settings, name)) = self.netclass
            && !settings.effective_net_class(board.net_name(net)).contains_netclass_with_name(name)
        {
            return true;
        }
        self.layer.is_some_and(|wanted| wanted != layer)
    }
}

struct Options {
    remove_shorting: bool,
    redundant_vias: bool,
    merge_collinear: bool,
    dangling_tracks: bool,
    dangling_vias: bool,
    tracks_in_pads: bool,
}

struct Cleaner<'a> {
    board: Board,
    data: ConnectivityData,
    filter: Filter<'a>,
    dry_run: bool,
    deleted: HashSet<Kiid>,
    removed: Vec<Kiid>,
    merged: HashMap<Kiid, (V2, V2)>,
    rows: Vec<Value>,
    connected: HashMap<usize, Vec<ItemRef>>,
}

fn ends(track: &BoardTrack) -> (V2, V2) {
    match track {
        BoardTrack::Track(track) => (track.start, track.end),
        BoardTrack::Via(via) => (via.pos, via.pos),
    }
}

fn end_pair(track: &Track) -> [(i32, i32); 2] {
    let mut pair = [(track.start.x, track.start.y), (track.end.x, track.end.y)];
    pair.sort_unstable();
    pair
}

fn is_point_on_ends(track: &BoardTrack, point: V2) -> bool {
    let (start, end) = ends(track);
    start == point || end == point
}

fn trace(track: &BoardTrack) -> Option<&Track> {
    match track {
        BoardTrack::Track(track) if track.mid.is_none() => Some(track),
        _ => None,
    }
}

fn is_locked(track: &BoardTrack) -> bool {
    match track {
        BoardTrack::Track(track) => track.locked,
        BoardTrack::Via(via) => via.locked,
    }
}

impl Cleaner<'_> {
    fn report(&mut self, message: &str, items: &[Kiid]) {
        self.rows.push(json!({ "severity": "action", "message": message, "items": items }));
    }

    fn rebuild(&mut self) {
        self.data = ConnectivityData::build(&mut self.board);
        self.connected.clear();
    }

    fn uuid(&self, index: usize) -> Kiid {
        self.board.tracks[index].uuid()
    }

    fn skipped(&self, index: usize) -> bool {
        is_locked(&self.board.tracks[index]) || self.filter.excludes(&self.board, &self.board.tracks[index])
    }

    fn remove_items(&mut self, ids: &[Kiid]) {
        if self.dry_run || ids.is_empty() {
            return;
        }
        let doomed: HashSet<Kiid> = ids.iter().copied().collect();
        self.board.tracks.retain(|track| !doomed.contains(&track.uuid()));
        for id in ids {
            if !self.removed.contains(id) {
                self.removed.push(*id);
            }
        }
        self.rebuild();
    }

    fn connected_items(&mut self, index: usize) -> Vec<ItemRef> {
        if !self.connected.contains_key(&index) {
            let items = self.data.connected_items_clean(&self.board, ItemRef::Track(index as u32), false, false);
            self.connected.insert(index, items);
        }
        self.connected[&index].clone()
    }

    fn clean_board(&mut self, options: &Options) {
        let remove_null = options.merge_collinear || options.remove_shorting;
        self.cleanup(options.redundant_vias, remove_null, options.merge_collinear, options.merge_collinear);
        if !options.merge_collinear {
            self.cleanup(false, false, true, false);
        }
        if options.remove_shorting {
            self.remove_shorting_track_segments();
        }
        if options.tracks_in_pads {
            self.delete_tracks_in_pads();
        }
        let mut has_deleted = false;
        if options.dangling_tracks || options.dangling_vias {
            has_deleted = self.delete_dangling_tracks(options.dangling_tracks, options.dangling_vias);
        }
        if has_deleted && options.merge_collinear {
            self.cleanup(false, false, false, true);
        }
    }

    fn remove_shorting_track_segments(&mut self) {
        let mut doomed = Vec::new();
        for index in 0..self.board.tracks.len() {
            if self.skipped(index) {
                continue;
            }
            let track = &self.board.tracks[index];
            let net = match track {
                BoardTrack::Track(track) => track.net,
                BoardTrack::Via(via) => via.net,
            };
            let message = match track {
                BoardTrack::Via(_) => "Remove via shorting two nets",
                BoardTrack::Track(_) => "Remove track shorting two nets",
            };
            let item = ItemRef::Track(index as u32);
            let id = track.uuid();
            let shorts = self.data.connected_pads(item).iter().filter(|pad| self.board.item_net(**pad) != net).count()
                + self.data.connected_tracks(item).iter().filter(|other| self.board.item_net(**other) != net).count();
            for _ in 0..shorts {
                self.report(message, &[id]);
                doomed.push(id);
            }
        }
        self.remove_items(&doomed);
    }

    fn delete_tracks_in_pads(&mut self) {
        let mut doomed = Vec::new();
        let max_error = self.board.design.max_error;
        for index in 0..self.board.tracks.len() {
            if self.skipped(index) {
                continue;
            }
            let BoardTrack::Track(track) = &self.board.tracks[index] else { continue };
            for pad_ref in self.data.connected_pads(ItemRef::Track(index as u32)) {
                let ItemRef::Pad { footprint, pad } = pad_ref else { continue };
                let pad = self.board.pad(footprint, pad);
                if !pad_hit_point(pad, track.start, 0, max_error) || !pad_hit_point(pad, track.end, 0, max_error) {
                    continue;
                }
                let mut poly = ShapePolySet::new();
                match track.mid {
                    Some(mid) => transform_arc_to_polygon(&mut poly, track.start, mid, track.end, track.width, max_error, ErrorLoc::Inside),
                    None => transform_oval_to_polygon(&mut poly, track.start, track.end, track.width, max_error, ErrorLoc::Inside, 0),
                }
                poly.boolean_subtract(&pad_effective_polygon(pad, track.layer, max_error, ErrorLoc::Inside));
                if poly.is_empty() {
                    let id = track.uuid;
                    self.rows.push(json!({ "severity": "action", "message": "Remove track inside pad", "items": [id.to_string()] }));
                    doomed.push(id);
                    self.deleted.insert(id);
                }
            }
        }
        self.remove_items(&doomed);
    }

    fn delete_dangling_tracks(&mut self, tracks: bool, vias: bool) -> bool {
        let mut modified = false;
        loop {
            self.rebuild();
            let snapshot: Vec<Kiid> = self.board.tracks.iter().map(BoardTrack::uuid).collect();
            let mut first: HashMap<Kiid, usize> = HashMap::new();
            for (index, id) in snapshot.iter().enumerate() {
                first.entry(*id).or_insert(index);
            }
            let mut erased = false;
            let mut doomed = Vec::new();
            for id in snapshot {
                let index = first[&id];
                if self.deleted.contains(&id) || self.skipped(index) {
                    continue;
                }
                let is_via = matches!(self.board.tracks[index], BoardTrack::Via(_));
                if (!vias && is_via) || (!tracks && !is_via) {
                    continue;
                }
                let dangling = {
                    let deleted = |item: ItemRef| self.deleted.contains(&self.board.item_uuid(item));
                    self.data.test_track_endpoint_dangling_without(&self.board, ItemRef::Track(index as u32), false, &deleted).is_some()
                };
                if dangling {
                    let message = if is_via { "Remove via connected on less than 2 layers" } else { "Remove track not connected at both ends" };
                    self.report(message, &[id]);
                    self.deleted.insert(id);
                    erased = true;
                    if !self.dry_run {
                        doomed.push(id);
                        modified = true;
                    }
                }
            }
            self.remove_items(&doomed);
            if !erased {
                return modified;
            }
        }
    }

    fn cleanup(&mut self, duplicate_vias: bool, null_segments: bool, duplicate_segments: bool, merge: bool) {
        self.deleted.clear();
        let mut processed: HashSet<Kiid> = HashSet::new();
        let mut doomed: Vec<Kiid> = Vec::new();
        let mut vias_at: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut traces_between: HashMap<[(i32, i32); 2], Vec<usize>> = HashMap::new();
        for (index, track) in self.board.tracks.iter().enumerate() {
            match track {
                BoardTrack::Via(via) if duplicate_vias => vias_at.entry((via.pos.x, via.pos.y)).or_default().push(index),
                BoardTrack::Track(track) if duplicate_segments && track.mid.is_none() => traces_between.entry(end_pair(track)).or_default().push(index),
                _ => {}
            }
        }
        for index in 0..self.board.tracks.len() {
            let id = self.uuid(index);
            if self.deleted.contains(&id) || self.skipped(index) {
                continue;
            }
            if duplicate_vias && let BoardTrack::Via(via) = self.board.tracks[index].clone() {
                let layer_set = via_layer_set(&self.board, &via);
                let duplicates = vias_at[&(via.pos.x, via.pos.y)]
                    .iter()
                    .filter_map(|&other| match &self.board.tracks[other] {
                        BoardTrack::Via(other_via) if other != index => Some(other_via),
                        _ => None,
                    })
                    .filter(|other| !processed.contains(&other.uuid) && !self.deleted.contains(&other.uuid))
                    .filter(|other| {
                        other.padstack.drill.start == via.padstack.drill.start
                            && other.pos == via.pos
                            && other.via_type == via.via_type
                            && via_layer_set(&self.board, other) == layer_set
                    })
                    .count();
                for _ in 0..duplicates {
                    self.report("Remove redundant via", &[id]);
                    self.deleted.insert(id);
                    doomed.push(id);
                }
                let all_copper = Lset::all_cu_mask(self.board.copper_layer_count);
                let through_pad = self.data.connected_pads(ItemRef::Track(index as u32)).into_iter().find_map(|pad_ref| {
                    let ItemRef::Pad { footprint, pad } = pad_ref else { return None };
                    let pad = self.board.pad(footprint, pad);
                    (pad.padstack.layer_set.and(all_copper) == all_copper).then_some(pad.uuid)
                });
                if let Some(pad) = through_pad {
                    self.report("Remove redundant via", &[id, pad]);
                    self.deleted.insert(id);
                    doomed.push(id);
                }
                processed.insert(id);
            }
            let BoardTrack::Track(track) = &self.board.tracks[index] else { continue };
            let (is_null, is_straight, width, layer, pair) = (track.start == track.end, track.mid.is_none(), track.width, track.layer, end_pair(track));
            if null_segments && is_null {
                self.report("Remove zero-length track", &[id]);
                self.deleted.insert(id);
                doomed.push(id);
            }
            if duplicate_segments && is_straight && !is_null {
                let board_track = &self.board.tracks[index];
                let duplicates = traces_between[&pair]
                    .iter()
                    .filter_map(|&other| trace(&self.board.tracks[other]).filter(|_| other != index))
                    .filter(|other| other.start != other.end && !processed.contains(&other.uuid) && !self.deleted.contains(&other.uuid))
                    .filter(|other| {
                        is_point_on_ends(board_track, other.start) && is_point_on_ends(board_track, other.end) && other.width == width && other.layer == layer
                    })
                    .count();
                for _ in 0..duplicates {
                    self.report("Remove duplicate track", &[id]);
                    self.deleted.insert(id);
                    doomed.push(id);
                }
                processed.insert(id);
            }
        }
        self.remove_items(&doomed);
        if merge {
            self.merge_segments();
        }
        self.deleted.clear();
    }

    fn merge_segments(&mut self) {
        loop {
            self.rebuild();
            let pairs = self.merge_pairs();
            let found = !pairs.is_empty();
            let mut updates: Vec<(Kiid, V2, V2)> = Vec::new();
            let mut absorbed: Vec<Kiid> = Vec::new();
            for (first, second) in pairs {
                let (first_id, second_id) = (self.uuid(first), self.uuid(second));
                if self.deleted.contains(&first_id) || self.deleted.contains(&second_id) {
                    continue;
                }
                let Some((start, end)) = self.test_merge_collinear_segments(first, second) else { continue };
                self.report("Merge co-linear tracks", &[first_id, second_id]);
                self.deleted.insert(second_id);
                if !self.dry_run {
                    updates.push((first_id, start, end));
                    absorbed.push(second_id);
                    self.merged.insert(first_id, (start, end));
                }
            }
            if !self.dry_run {
                for (id, start, end) in updates {
                    if let Some(BoardTrack::Track(track)) = self.board.tracks.iter_mut().find(|track| track.uuid() == id) {
                        track.start = start;
                        track.end = end;
                    }
                }
                self.remove_items(&absorbed);
            }
            if !found {
                return;
            }
        }
    }

    fn merge_pairs(&mut self) -> Vec<(usize, usize)> {
        let mut pairs = Vec::new();
        for index in 0..self.board.tracks.len() {
            let Some(segment) = trace(&self.board.tracks[index]) else { continue };
            if self.deleted.contains(&segment.uuid) || self.filter.excludes(&self.board, &self.board.tracks[index]) {
                continue;
            }
            let (start, end, width) = (segment.start, segment.end, segment.width);
            let list = &self.data.algo.list;
            let mut same_width = Vec::new();
            let mut different_width = false;
            'entries: for &entry in self.data.algo.item_entry(ItemRef::Track(index as u32)) {
                for &connected in list.items[entry].connected_items() {
                    let connected = &list.items[connected];
                    let ItemRef::Track(candidate) = connected.parent else { continue };
                    let candidate = candidate as usize;
                    if !connected.valid() || candidate == index {
                        continue;
                    }
                    let Some(other) = trace(&self.board.tracks[candidate]) else { continue };
                    if self.deleted.contains(&other.uuid) || self.filter.excludes(&self.board, &self.board.tracks[candidate]) {
                        continue;
                    }
                    if other.width == width {
                        same_width.push(candidate);
                    } else {
                        different_width = true;
                        break 'entries;
                    }
                }
            }
            if different_width {
                continue;
            }
            for candidate in same_width {
                if candidate < index {
                    continue;
                }
                let other = trace(&self.board.tracks[candidate]).expect("a candidate is a straight track");
                if Seg::new(start, end).approx_collinear(&Seg::new(other.start, other.end), 1) && self.test_merge_collinear_segments(index, candidate).is_some() {
                    pairs.push((index, candidate));
                    break;
                }
            }
        }
        pairs
    }

    fn test_merge_collinear_segments(&mut self, first: usize, second: usize) -> Option<(V2, V2)> {
        let (seg1, seg2) = (trace(&self.board.tracks[first])?.clone(), trace(&self.board.tracks[second])?.clone());
        if seg1.locked || seg2.locked {
            return None;
        }
        let points = [seg1.start, seg1.end, seg2.start, seg2.end];
        let mut flags = 0u32;
        let max_error = self.board.design.max_error;
        for (index, base, seg) in [(first, 0, &seg1), (second, 2, &seg2)] {
            for item in self.connected_items(index) {
                if flags.count_ones() > 2 {
                    break;
                }
                if let ItemRef::Track(other) = item {
                    let other = other as usize;
                    if self.deleted.contains(&self.uuid(other)) || other == first || other == second {
                        continue;
                    }
                    if is_point_on_ends(&self.board.tracks[other], seg.start) {
                        flags |= 1 << base;
                    }
                    if is_point_on_ends(&self.board.tracks[other], seg.end) {
                        flags |= 1 << (base + 1);
                    }
                    continue;
                }
                let accuracy = (seg.width + 1) / 2;
                let hit = |point: V2| match item {
                    ItemRef::Pad { footprint, pad } => pad_hit_point(self.board.pad(footprint, pad), point, accuracy, max_error),
                    ItemRef::Zone(zone) => zone_hit_point(self.board.zone(zone), point, accuracy),
                    ItemRef::Shape(shape) => matches!(self.board.drawing(shape), Drawing::Shape(shape) if shape_hit_point(&shape.base, point, accuracy, max_error)),
                    ItemRef::Track(_) => false,
                };
                if flags & (1 << base) == 0 && hit(seg.start) {
                    flags |= 1 << base;
                }
                if flags & (1 << (base + 1)) == 0 && hit(seg.end) {
                    flags |= 1 << (base + 1);
                }
            }
        }
        if flags.count_ones() > 2 {
            return None;
        }
        let xs = points.map(|point| point.x);
        let ys = points.map(|point| point.y);
        let (min_x, max_x) = (xs.into_iter().min().expect("four points"), xs.into_iter().max().expect("four points"));
        let (min_y, max_y) = (ys.into_iter().min().expect("four points"), ys.into_iter().max().expect("four points"));
        let (start, end) = if (seg1.start.x > seg1.end.x) == (seg1.start.y > seg1.end.y) {
            (V2::new(min_x, min_y), V2::new(max_x, max_y))
        } else {
            (V2::new(min_x, max_y), V2::new(max_x, min_y))
        };
        for (bit, point) in points.iter().enumerate() {
            if flags & (1 << bit) != 0 && *point != start && *point != end {
                return None;
            }
        }
        Some((start, end))
    }
}

fn with_group_members(board: &crate::pcb::board::Board, selection: Vec<Kiid>) -> HashSet<Kiid> {
    let mut selected: HashSet<Kiid> = HashSet::new();
    let mut pending = selection;
    while let Some(id) = pending.pop() {
        if selected.insert(id)
            && let Some(group) = board.groups.iter().find(|group| group.uuid == id)
        {
            pending.extend(group.members.iter().copied());
        }
    }
    selected
}

fn cleanup_tracks_and_vias(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    commit.design().loaded_board()?;
    let dry_run = args.bool("dry_run");
    let refill = args.bool("refill_zones") && !dry_run;
    if refill {
        super::commands::zone_fill(commit, args)?;
        commit.take_output();
    }
    let board = commit.design().loaded_board()?;
    let options = Options {
        remove_shorting: args.bool("remove_shorting"),
        redundant_vias: args.bool("redundant_vias"),
        merge_collinear: args.bool("merge_collinear"),
        dangling_tracks: args.bool("dangling_tracks"),
        dangling_vias: args.bool("dangling_vias"),
        tracks_in_pads: args.bool("tracks_in_pads"),
    };
    let net = match args.opt_text("net").filter(|name| !name.is_empty()) {
        None => None,
        Some(name) => Some(
            board
                .nets
                .iter()
                .position(|net| net == name)
                .map(|code| code as i32)
                .ok_or_else(|| CommandError::bad_argument("net", "the board has no net of that name"))?,
        ),
    };
    let layer = match args.opt_text("layer").filter(|name| !name.is_empty()) {
        None => None,
        Some(name) => Some(
            layer_by_name(board, name)
                .filter(|layer| layer.is_copper())
                .ok_or_else(|| CommandError::bad_argument("layer", "expected a copper layer of the board"))?,
        ),
    };
    let netclass = args.opt_text("netclass").filter(|name| !name.is_empty());
    let net_settings = match netclass {
        Some(_) => Some(NetSettings::load(Some(commit.project_file()?), &board.legacy)),
        None => None,
    };
    let selected = args.bool("selected_only").then(|| with_group_members(board, args.opt_ids("selection").unwrap_or_default().to_vec()));
    let filter = Filter { selected, net, netclass: net_settings.as_ref().zip(netclass), layer };
    let mut work = crate::pcb::board::Board::clone(board);
    let data = ConnectivityData::build(&mut work);
    let mut cleaner = Cleaner { board: work, data, filter, dry_run, deleted: HashSet::new(), removed: Vec::new(), merged: HashMap::new(), rows: Vec::new(), connected: HashMap::new() };
    cleaner.clean_board(&options);
    let (removed, merged, rows) = (cleaner.removed, cleaner.merged, cleaner.rows);
    if !dry_run {
        let mut merged: Vec<(Kiid, (V2, V2))> = merged.into_iter().filter(|(id, _)| !removed.contains(id)).collect();
        merged.sort_by_key(|(id, _)| id.to_string());
        for (id, (start, end)) in merged {
            commit.modify_changed(DocId::Board, id, |slot| {
                if let Item::Board(BoardItem::Track(BoardTrack::Track(track))) = slot {
                    track.start = start;
                    track.end = end;
                }
            })?;
        }
        for id in removed {
            commit.remove(DocId::Board, id)?;
        }
    }
    let zones = if refill {
        super::commands::zone_fill(commit, args)?;
        commit.take_output()
    } else {
        None
    };
    commit.output(match zones {
        Some(zones) => json!({ "report": rows, "zones": zones }),
        None => json!({ "report": rows }),
    });
    Ok(())
}
