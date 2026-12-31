use std::collections::{BTreeSet, HashMap};

use crate::geom::V2;
use crate::geom::shape::Shape as GeomShape;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;

use super::board::Board;
use super::drc::describe::track_length;
use super::item::Drawing;
use super::line_shape::{Corners, Ends, Leg, Line, Outline, Taper, curved, outline};
use super::pad_geom::PadEffectiveShape;
use super::setup::StackupItemType;
use super::track::{BoardTrack, Track};

pub const RADIUS_IN_WIDTHS: i32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum TraceError {
    NoTracks,
    Branches(V2),
    Loop,
    Widths(i32, i32),
    NoHeight,
    Plain,
    TaperTooLong { length: i32, trace: f64 },
    CutsOff(V2),
}

impl std::fmt::Display for TraceError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mm = |value: i32| f64::from(value) / 1e6;
        match self {
            TraceError::NoTracks => write!(out, "select one or more tracks"),
            TraceError::Branches(at) => write!(out, "the tracks branch at {}, {} mm: select the tracks of one path", mm(at.x), mm(at.y)),
            TraceError::Loop => write!(out, "the tracks form a closed loop, which has no ends"),
            TraceError::Widths(one, other) => write!(out, "the tracks have different widths ({} and {} mm): select tracks of one width", mm(*one), mm(*other)),
            TraceError::NoHeight => write!(out, "the board has no layer stack to take the dielectric height from: set the layer stack in Board Setup, or give the height"),
            TraceError::Plain => write!(out, "round ends, round corners and one width are what a track has already"),
            TraceError::TaperTooLong { length, trace } => write!(out, "the taper of {} mm is longer than the trace of {:.3} mm", mm(*length), trace / 1e6),
            TraceError::CutsOff(at) => write!(out, "this shape would come off the via, pad or copper that joins the trace at {}, {} mm: choose a smaller radius, cut or taper, or round ends", mm(at.x), mm(at.y)),
        }
    }
}

impl std::error::Error for TraceError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CornerChoice {
    Round,
    Square,
    Miter(f64),
    Adaptive { height: Option<i32> },
    Curve { radius: Option<i32> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub ids: Vec<Kiid>,
    pub whole: bool,
    pub ends: Ends,
    pub corners: CornerChoice,
    pub taper: Option<Taper>,
    pub from_other_end: bool,
}

pub enum Made {
    Copper(Outline),
    Tracks(Vec<Leg>),
}

pub struct Shaped {
    pub pattern: Track,
    pub tracks: Vec<Kiid>,
    pub length: f64,
    pub made: Made,
    pub limited: usize,
    pub cuts: Vec<f64>,
}

type Place = (i32, i32, i32);

fn ends_of(track: &Track) -> [V2; 2] {
    [track.start, track.end]
}

fn place(track: &Track, at: V2) -> Place {
    (track.layer.0 as i32, at.x, at.y)
}

fn meetings<'a>(tracks: impl Iterator<Item = (usize, &'a Track)>) -> HashMap<Place, Vec<usize>> {
    let mut found: HashMap<Place, Vec<usize>> = HashMap::new();
    for (index, track) in tracks {
        for at in ends_of(track) {
            found.entry(place(track, at)).or_default().push(index);
        }
    }
    found
}

fn track_at(board: &Board, index: usize) -> Option<&Track> {
    match &board.tracks[index] {
        BoardTrack::Track(track) => Some(track),
        BoardTrack::Via(_) => None,
    }
}

fn stops_at(board: &Board, track: &Track, at: V2) -> bool {
    let via = board.tracks.iter().any(|item| matches!(item, BoardTrack::Via(via) if via.is_on_layer(track.layer, board) && via.hit_test(at, 0)));
    via || board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.hit_test_on_layer(at, 0, track.layer, board.design.max_error))
}

fn every_track(board: &Board) -> impl Iterator<Item = (usize, &Track)> {
    (0..board.tracks.len()).filter_map(|index| track_at(board, index).map(|track| (index, track))).filter(|(_, track)| track.start != track.end)
}

pub fn chosen_tracks(board: &Board, ids: &[Kiid], whole: bool) -> BTreeSet<usize> {
    let mut chosen: BTreeSet<usize> = every_track(board).filter(|(_, track)| ids.contains(&track.uuid)).map(|(index, _)| index).collect();
    if !whole {
        return chosen;
    }
    let meeting = meetings(every_track(board));
    let mut open: Vec<usize> = chosen.iter().copied().collect();
    while let Some(index) = open.pop() {
        let Some(track) = track_at(board, index) else { continue };
        for at in ends_of(track) {
            let [one, other] = meeting[&place(track, at)][..] else { continue };
            let next = if one == index { other } else { one };
            let fits = track_at(board, next).is_some_and(|next| next.net == track.net && next.width == track.width);
            if fits && !chosen.contains(&next) && !stops_at(board, track, at) {
                chosen.insert(next);
                open.push(next);
            }
        }
    }
    chosen
}

struct Trace {
    tracks: Vec<usize>,
    path: Vec<Leg>,
}

fn traces(board: &Board, chosen: &BTreeSet<usize>) -> Result<Vec<Trace>, TraceError> {
    let chosen_track = |index: usize| track_at(board, index).expect("only tracks are chosen");
    let every = meetings(every_track(board));
    let mut meeting = meetings(chosen.iter().map(|&index| (index, chosen_track(index))));
    meeting.retain(|at, tracks| tracks.len() > 1 && tracks.len() == every[at].len() && !stops_at(board, chosen_track(tracks[0]), V2::new(at.1, at.2)));
    if let Some((&(_, x, y), _)) = meeting.iter().filter(|(_, tracks)| tracks.len() > 2).min_by_key(|(at, _)| **at) {
        return Err(TraceError::Branches(V2::new(x, y)));
    }
    let next_at = |index: usize, at: V2| meeting.get(&place(chosen_track(index), at)).and_then(|tracks| tracks.iter().copied().find(|&next| next != index));
    let (mut left, mut found) = (chosen.clone(), Vec::new());
    while let Some(&some) = left.first() {
        let begins = |index: usize| ends_of(chosen_track(index)).into_iter().find(|&at| next_at(index, at).is_none()).map(|at| (index, at));
        let mut reached = BTreeSet::from([some]);
        let mut open = vec![some];
        while let Some(index) = open.pop() {
            for at in ends_of(chosen_track(index)) {
                open.extend(next_at(index, at).filter(|&next| reached.insert(next)));
            }
        }
        let (mut index, mut at) = reached.iter().find_map(|&index| begins(index)).ok_or(TraceError::Loop)?;
        let mut trace = Trace { tracks: Vec::new(), path: Vec::new() };
        loop {
            left.remove(&index);
            let track = chosen_track(index);
            let end = if track.start == at { track.end } else { track.start };
            trace.tracks.push(index);
            trace.path.push(Leg { start: at, mid: track.mid, end });
            match next_at(index, end) {
                Some(next) => (index, at) = (next, end),
                None => break,
            }
        }
        found.push(trace);
    }
    Ok(found)
}

pub fn dielectric_height(board: &Board, track: &Track) -> Option<i32> {
    if !board.design.has_stackup {
        return None;
    }
    let (mut height, mut before, mut after, mut passed) = (0, None, None, false);
    for item in &board.design.stackup.items {
        match item.item_type {
            StackupItemType::Copper if item.layer == track.layer => {
                passed = true;
                height = 0;
            }
            StackupItemType::Copper if passed => {
                after = Some(height);
                break;
            }
            StackupItemType::Copper => height = 0,
            StackupItemType::Dielectric => {
                height += item.sublayers.iter().map(|sublayer| sublayer.thickness).sum::<i32>();
                if !passed {
                    before = Some(height);
                }
            }
            _ => {}
        }
    }
    before.into_iter().chain(after).filter(|&height| passed && height > 0).min()
}

fn path_length(legs: &[Leg], pattern: &Track) -> f64 {
    let track = |leg: &Leg| Track { start: leg.start, mid: leg.mid, end: leg.end, ..pattern.clone() };
    legs.iter().map(|leg| track_length(&track(leg))).sum()
}

fn joined(board: &Board, trace: &Trace, pattern: &Track) -> Vec<(V2, GeomShape)> {
    let (layer, max_error) = (pattern.layer, board.design.max_error);
    let mut copper = Vec::new();
    for (index, item) in board.tracks.iter().enumerate() {
        match item {
            BoardTrack::Via(via) if via.net == pattern.net && via.is_on_layer(layer, board) => {
                copper.push((via.pos, GeomShape::Circle(via.effective_shape(layer, !via.conditionally_flashed(layer), board))));
            }
            BoardTrack::Track(track) if track.net == pattern.net && track.layer == layer && !trace.tracks.contains(&index) => {
                copper.push((track.start, track.effective_shape(layer, board)));
            }
            _ => {}
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == pattern.net && pad.is_on_layer(layer)) {
        let mut shapes = pad.build_effective_shapes(max_error);
        let shape = match pad.effective_shape(&shapes, layer, !pad.conditionally_flashed(layer), board) {
            PadEffectiveShape::Null => continue,
            PadEffectiveShape::Hole(hole) => GeomShape::Segment(hole),
            PadEffectiveShape::Circle(circle) => GeomShape::Circle(circle),
            PadEffectiveShape::Layer(shown) => GeomShape::Compound(shapes.layers.remove(&shown).expect("a pad has a shape for each of its layers")),
        };
        copper.push((pad.shape_pos(layer), shape));
    }
    for drawing in board.drawings.iter() {
        if let Drawing::Shape(shape) = drawing
            && shape.net == pattern.net
            && shape.layer == layer
        {
            copper.push((shape.base.bounding_box(max_error).center(), GeomShape::Compound(shape.effective_shape(max_error))));
        }
    }
    copper
}

fn cut_off(board: &Board, trace: &Trace, shaped: &Shaped) -> Option<V2> {
    let copper = |legs: &[Leg]| legs.iter().map(|leg| Track { start: leg.start, mid: leg.mid, end: leg.end, ..shaped.pattern.clone() }.effective_shape(shaped.pattern.layer, board)).collect::<Vec<_>>();
    let before = copper(&trace.path);
    let after = match &shaped.made {
        Made::Tracks(legs) => copper(legs),
        Made::Copper(made) => without_holes(&made.copper).into_iter().map(|piece| GeomShape::PolySet(Box::new(piece))).collect(),
    };
    let touches = |copper: &[GeomShape], other: &GeomShape| copper.iter().any(|part| part.as_ref().collide(&other.as_ref(), 0, None, None));
    joined(board, trace, &shaped.pattern).into_iter().find(|(_, other)| touches(&before, other) && !touches(&after, other)).map(|(at, _)| at)
}

pub fn without_holes(copper: &ShapePolySet) -> Vec<ShapePolySet> {
    let mut left: Vec<ShapePolySet> = copper.cpolygons().iter().map(ShapePolySet::from_polygon).collect();
    let mut pieces = Vec::new();
    while let Some(piece) = left.pop() {
        let Some(hole) = piece.cpolygons()[0].get(1) else {
            pieces.push(piece);
            continue;
        };
        let (all, cut) = (piece.bbox(0), hole.bbox(0).center().x);
        for (from, to) in [(all.x(), cut), (cut, all.right())] {
            let mut side = ShapePolySet::new();
            side.new_outline();
            for (x, y) in [(from, all.y()), (to, all.y()), (to, all.bottom()), (from, all.bottom())] {
                side.append(V2::new(x, y), -1, -1);
            }
            side.boolean_intersection(&piece);
            left.extend(side.cpolygons().iter().map(ShapePolySet::from_polygon));
        }
    }
    pieces
}

fn turned(path: &[Leg]) -> Vec<Leg> {
    path.iter().rev().map(|leg| Leg { start: leg.end, mid: leg.mid, end: leg.start }).collect()
}

fn shaped(board: &Board, trace: &Trace, request: &Request) -> Result<Shaped, TraceError> {
    let tracks = || trace.tracks.iter().filter_map(|&index| track_at(board, index));
    let pattern = tracks().next().expect("a trace has a track").clone();
    if let Some(other) = tracks().find(|track| track.width != pattern.width) {
        return Err(TraceError::Widths(pattern.width, other.width));
    }
    let corners = match request.corners {
        CornerChoice::Round => Corners::Round,
        CornerChoice::Square => Corners::Square,
        CornerChoice::Miter(percent) => Corners::Miter(percent),
        CornerChoice::Adaptive { height } => Corners::Adaptive(f64::from(height.or_else(|| dielectric_height(board, &pattern)).ok_or(TraceError::NoHeight)?)),
        CornerChoice::Curve { radius } => Corners::Curve(radius.unwrap_or_else(|| pattern.width.saturating_mul(RADIUS_IN_WIDTHS))),
    };
    let path = if request.from_other_end { turned(&trace.path) } else { trace.path.clone() };
    let length = if let Corners::Curve(radius) = corners { path_length(&curved(&path, radius).0, &pattern) } else { path_length(&path, &pattern) };
    let taper = request.taper.filter(|taper| taper.width != pattern.width);
    if let Some(taper) = taper.filter(|taper| f64::from(taper.length) > length) {
        return Err(TraceError::TaperTooLong { length: taper.length, trace: length });
    }
    let ids = tracks().map(|track| track.uuid).collect();
    let limited = |corners: &[super::line_shape::Corner]| corners.iter().filter(|corner| corner.limited).count();
    if request.ends == Ends::Round && taper.is_none() {
        match corners {
            Corners::Round => return Err(TraceError::Plain),
            Corners::Curve(radius) => {
                let (legs, corners) = curved(&path, radius);
                return Ok(Shaped { pattern, tracks: ids, length, made: Made::Tracks(legs), limited: limited(&corners), cuts: Vec::new() });
            }
            _ => {}
        }
    }
    let made = outline(&Line { path, width: pattern.width, taper, ends: request.ends, corners }, board.design.max_error);
    let cuts = made.corners.iter().map(|corner| corner.cut_percent).filter(|&cut| cut > 0.0).collect();
    Ok(Shaped { pattern, tracks: ids, length, limited: limited(&made.corners), cuts, made: Made::Copper(made) })
}

pub fn plan(board: &Board, request: &Request) -> Result<Vec<Shaped>, TraceError> {
    let chosen = chosen_tracks(board, &request.ids, request.whole);
    if chosen.is_empty() {
        return Err(TraceError::NoTracks);
    }
    traces(board, &chosen)?.iter().map(|trace| {
        let shaped = shaped(board, trace, request)?;
        cut_off(board, trace, &shaped).map_or(Ok(shaped), |at| Err(TraceError::CutsOff(at)))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEND: &[[i32; 4]] = &[[100, 100, 110, 100], [110, 100, 110, 110]];

    fn curve(tracks: &[[i32; 4]], more: &str, change: impl FnOnce(&mut Request)) -> Result<Vec<Shaped>, TraceError> {
        let track = |(index, [x, y, to_x, to_y]): (usize, &[i32; 4])| format!("(segment (start {x} {y}) (end {to_x} {to_y}) (width 0.5) (layer \"F.Cu\") (net 1) (uuid \"aaaaaaaa-0000-4000-8000-00000000000{index}\"))");
        let chosen: String = tracks.iter().enumerate().map(track).collect();
        let layers = "(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))";
        let board = crate::pcb::parse_board(&format!("(kicad_pcb (version 20241229) (generator \"test\") {layers} (net 0 \"\") (net 1 \"A\") {chosen} {more})")).expect("the board loads");
        let ids = board.tracks.iter().filter_map(|item| if let BoardTrack::Track(track) = item { Some(track.uuid) } else { None }).take(tracks.len()).collect();
        let mut request = Request { ids, whole: false, ends: Ends::Round, corners: CornerChoice::Curve { radius: Some(5_000_000) }, taper: None, from_other_end: false };
        change(&mut request);
        plan(&board, &request)
    }

    #[test]
    fn a_shaped_trace_keeps_its_connections_its_empty_areas_and_its_taper_length() {
        let via = |x: i32, y: f64| format!("(via (at {x} {y}) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 1))");
        let segment = |points: &str| format!("(segment {points} (width 0.5) (layer \"F.Cu\") (net 1))");
        let arcs = |made: &[Shaped]| made.iter().map(|shaped| if let Made::Tracks(legs) = &shaped.made { legs.iter().filter(|leg| leg.mid.is_some()).count() } else { 0 }).sum::<usize>();
        for (joined, parts, bends) in [(String::new(), 1, 1), (via(103, 100.0), 1, 1), (via(110, 100.0), 2, 0), (segment("(start 110 100) (end 120 100)"), 2, 0)] {
            let made = curve(BEND, &joined, |_| {}).unwrap();
            assert_eq!((made.len(), arcs(&made)), (parts, bends), "{joined}");
        }
        let pad = "(footprint \"P\" (layer \"F.Cu\") (at 107 99.6) (pad \"1\" smd rect (at 0 0) (size 1 0.5) (layers \"F.Cu\") (net 1 \"A\")))";
        let copper = "(gr_poly (pts (xy 106 99) (xy 108 99) (xy 108 99.8) (xy 106 99.8)) (stroke (width 0) (type solid)) (fill yes) (layer \"F.Cu\") (net 1))";
        for (joined, x, y) in [(via(108, 100.0), 108_000_000, 100_000_000), (via(108, 99.5), 108_000_000, 99_500_000), (pad.to_string(), 107_000_000, 99_600_000), (copper.to_string(), 107_000_000, 99_400_000)] {
            assert_eq!(curve(BEND, &joined, |_| {}).err(), Some(TraceError::CutsOff(V2::new(x, y))), "{joined}");
        }
        let beside = segment("(start 99.6 90) (end 99.6 110)");
        let ended = |ends: Ends| curve(BEND, &beside, |request| (request.ends, request.corners) = (ends, CornerChoice::Square)).err();
        assert_eq!((ended(Ends::Round), ended(Ends::Truncate)), (None, Some(TraceError::CutsOff(V2::new(99_600_000, 90_000_000)))));

        let crossing = curve(&[[100, 100, 110, 100], [110, 100, 110, 110], [110, 110, 105, 110], [105, 110, 105, 98]], "", |request| (request.ends, request.corners) = (Ends::Square, CornerChoice::Square)).unwrap();
        let Made::Copper(made) = &crossing[0].made else { panic!("a square end needs a polygon") };
        let pieces = without_holes(&made.copper);
        assert!(made.copper.has_holes() && pieces.iter().all(|piece| !piece.has_holes()));
        assert_eq!((pieces.iter().map(ShapePolySet::area).sum::<f64>() / 1e10).round(), 1850.0);
        let tapered = |length: i32| curve(BEND, "", |request| request.taper = Some(Taper { width: 200_000, length }));
        assert!(matches!(tapered(19_000_000), Err(TraceError::TaperTooLong { trace, .. }) if (trace - 17_853_982.0).abs() < 2.0));
        assert!(tapered(17_800_000).is_ok());
    }
}
