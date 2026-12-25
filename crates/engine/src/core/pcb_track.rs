// Port of KiCad 10.0.8 pcbnew/router/pns_tool_base.cpp (pickSingleItem at the point, on the routing layer),
// pcbnew/router/pns_kicad_iface.cpp (ImportSizes and inheritTrackWidth for the track width, without custom rules)
// and pcbnew/router/pns_line_placer.cpp (SplitAdjacentSegments at the start and at the end).

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::units::mm_to_iu;
use crate::project::Project;
use crate::pcb::net_settings::NetSettings;
use crate::settings::params::{ParamScaled, Spec};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_draw::{drawing_layer, point};
use super::pcb_item::BoardItem;
use crate::pcb::dimension_geom::squared_distance;

use super::CommandError;

const WIDTH_DOC: &str = "The track width in nanometres; without it, the width that KiCad's router takes.";

pub(super) const ADD_TRACK: CommandDef = CommandDef {
    name: "board.add_track",
    effects: &[],
    title: "Place a track segment",
    description: "Places one straight track on a copper layer, as KiCad's router places a segment that nothing \
                  shoves: the track takes the net of the via, pad or track at its start. Without a width, the width \
                  is the start track's width, or the width of the narrowest track at the start via or pad, when the \
                  project's automatic track width is on (the default); else the track width of the net class; \
                  never below the board's minimum track width. A start, or an end of the same net, inside a \
                  straight track splits that track there. No DRC check runs.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "A copper layer of the board, such as F.Cu.").required(),
        ArgDef::new("start", ArgKind::Point, "The start point, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The end point, [x, y] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
    ],
    kicad_actions: &["pcbnew.InteractiveRouter.SingleTrack"],
    run: |commit, args| place_track(commit, args, None),
};

pub(super) const ADD_TRACK_ARC: CommandDef = CommandDef {
    name: "board.add_track_arc",
    effects: &[],
    title: "Place a track arc",
    description: "Places one track arc through three points on a copper layer, with the net, width and split rules \
                  of board.add_track.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "A copper layer of the board, such as F.Cu.").required(),
        ArgDef::new("start", ArgKind::Point, "The start point, [x, y] in nanometres.").required(),
        ArgDef::new("mid", ArgKind::Point, "A point on the arc between start and end, [x, y] in nanometres.").required(),
        ArgDef::new("end", ArgKind::Point, "The end point, [x, y] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, WIDTH_DOC),
    ],
    kicad_actions: &[],
    run: add_track_arc,
};

const DEFAULT_TRACK_WIDTH: f64 = 0.2;
const DEFAULT_TRACKMINWIDTH: f64 = 0.2;

#[derive(Clone, Copy)]
enum Picked<'b> {
    Track(&'b Track),
    Via(&'b Via),
    Pad(&'b Pad),
}

impl Picked<'_> {
    fn net(self) -> i32 {
        match self {
            Picked::Track(track) => track.net,
            Picked::Via(via) => via.net,
            Picked::Pad(pad) => pad.net,
        }
    }
}

fn offer<'b>(slot: &mut Option<(i64, Picked<'b>)>, d: i64, item: Picked<'b>) {
    if slot.as_ref().is_none_or(|&(best, _)| d < best) {
        *slot = Some((d, item));
    }
}

fn pick_single_item(board: &Board, at: V2, layer: PcbLayerId, net: i32) -> Option<Picked<'_>> {
    let accepts = |item_net: i32| net <= 0 || item_net == net;
    let mut flashed = None;
    let mut linked = None;
    for item in &board.tracks {
        match item {
            BoardTrack::Track(track) if track.layer == layer && accepts(track.net) && track.hit_test(at, 0) => {
                let d = squared_distance(track.start, at).min(squared_distance(track.end, at));
                offer(&mut linked, d, Picked::Track(track));
            }
            BoardTrack::Via(via) if via.is_on_layer(layer, board) && accepts(via.net) && via.hit_test(at, 0) => {
                offer(&mut flashed, squared_distance(via.pos, at), Picked::Via(via));
            }
            _ => {}
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        if pad.attribute != PadAttrib::Npth
            && pad.is_on_layer(layer)
            && accepts(pad.net)
            && pad.hit_test(at, 0, board.design.max_error)
        {
            offer(&mut flashed, squared_distance(pad.shape_pos(layer), at), Picked::Pad(pad));
        }
    }
    flashed.or(linked).map(|(_, item)| item)
}

fn inherit_track_width(board: &Board, item: Picked, layer: PcbLayerId, start: V2) -> Option<i32> {
    let (p, net, layers) = match item {
        Picked::Track(track) => return (track.width > 0).then_some(track.width),
        Picked::Via(via) => (via.pos, via.net, via.board_layer_set(board)),
        Picked::Pad(pad) => (pad.pos, pad.net, pad.padstack.layer_set),
    };
    let linked: Vec<&Track> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(track) if track.net == net && (track.start == p || track.end == p) && layers.contains(track.layer) => {
                Some(track)
            }
            _ => None,
        })
        .collect();
    if linked.is_empty() {
        return None;
    }
    if start != V2::default() {
        let mut closest: Option<(i64, &Track)> = None;
        for track in linked.iter().filter(|track| track.layer == layer) {
            let other_end =
                if squared_distance(track.start, p) > squared_distance(track.end, p) { track.start } else { track.end };
            let dist = squared_distance(other_end, start);
            if closest.is_none_or(|(min_dist, _)| dist < min_dist) {
                closest = Some((dist, track));
            }
        }
        if let Some((_, track)) = closest.filter(|(_, track)| track.width > 0) {
            return Some(track.width);
        }
    }
    let widths = linked.iter().filter(|track| track.width > 0);
    let on_current = widths.clone().filter(|track| track.layer == layer).map(|track| track.width).min();
    on_current.or_else(|| widths.map(|track| track.width).min())
}

pub(super) fn net_class_track_width(board: &Board, project: Option<&Project>, net: Option<i32>) -> Result<i32, CommandError> {
    let Some(project) = project else { return Ok(mm_to_iu(DEFAULT_TRACK_WIDTH)) };
    let settings = NetSettings::load(Some(&project.file), &board.legacy);
    Ok(settings.effective_net_class(net.map_or("", |net| board.net_name(net))).track_width.get())
}

fn import_track_width(board: &Board, project: Option<&Project>, start_item: Option<Picked>, layer: PcbLayerId, start: V2)
    -> Result<i32, CommandError> {
    let param = ParamScaled::new("rules.min_track_width".to_string(), mm_to_iu(DEFAULT_TRACKMINWIDTH), 1e-6)
        .limits(0, mm_to_iu(25.0));
    let mut min_width = param.default_value();
    if let Some(settings) = project.and_then(|project| project.file.get("board.design_settings")) {
        param.load(&mut min_width, settings, true);
    }
    let auto_width = project.and_then(|project| project.local_settings.as_ref()).is_none_or(|local| local.board().auto_track_width);
    if auto_width && let Some(width) = start_item.and_then(|item| inherit_track_width(board, item, layer, start)) {
        return Ok(width);
    }
    Ok(min_width.max(net_class_track_width(board, project, start_item.map(Picked::net))?))
}

fn split_adjacent_segment(commit: &mut Commit, track: &Track, at: V2) -> Result<(), CommandError> {
    if track.mid.is_some() || at == track.start || at == track.end {
        return Ok(());
    }
    split_track(commit, track, at)
}

pub(super) fn split_track(commit: &mut Commit, track: &Track, at: V2) -> Result<(), CommandError> {
    commit.modify(DocId::Board, track.uuid, |item| {
        if let Item::Board(BoardItem::Track(BoardTrack::Track(track))) = item {
            track.end = at;
        }
    })?;
    let mut rest = track.clone();
    rest.uuid = Kiid::random();
    rest.start = at;
    commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Track(rest))))
}

fn place_track(commit: &mut Commit, args: &Args, mid: Option<V2>) -> Result<(), CommandError> {
    let layer = drawing_layer(commit, args)?;
    if !layer.is_copper() {
        return Err(CommandError::argument("layer", format!("{:?} is not a copper layer", args.text("layer"))));
    }
    let (start, end) = (point(args, "start")?, point(args, "end")?);
    if start == end {
        return Err(CommandError::argument("end", "the end is the start: the router places nothing".to_string()));
    }
    let board = commit.design().pcb();
    let start_item = pick_single_item(board, start, layer, 0);
    let net = start_item.map_or(0, Picked::net);
    let width = match args.opt_int("width") {
        Some(width) => i32::try_from(width)
            .ok()
            .filter(|&width| width > 0)
            .ok_or_else(|| CommandError::argument("width", format!("{width} is not a track width")))?,
        None => import_track_width(board, commit.project(), start_item, layer, start)?,
    };
    let picked_track = |item: Option<Picked>| match item {
        Some(Picked::Track(track)) => Some(track.clone()),
        _ => None,
    };
    let start_split = picked_track(start_item);
    let end_split = picked_track(pick_single_item(board, end, layer, net).filter(|item| item.net() == net));
    let track = Track {
        start,
        mid,
        end,
        width,
        layer,
        has_solder_mask: false,
        local_solder_mask_margin: None,
        net,
        locked: false,
        uuid: Kiid::random(),
    };
    commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Track(track))))?;
    if let Some(track) = &start_split {
        split_adjacent_segment(commit, track, start)?;
    }
    if let Some(track) = end_split
        && start_split.as_ref().is_none_or(|other| other.uuid != track.uuid)
    {
        split_adjacent_segment(commit, &track, end)?;
    }
    Ok(())
}

fn add_track_arc(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mid = point(args, "mid")?;
    let (start, end) = (point(args, "start")?, point(args, "end")?);
    if Seg::new(start, end).side(mid) == 0 {
        return Err(CommandError::argument("mid", "the three points lie on one line".to_string()));
    }
    place_track(commit, args, Some(mid))
}
