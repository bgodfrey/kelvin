use std::collections::{BTreeMap, HashMap, HashSet};

use crate::core::pcb_item::{move_drawing, move_zone, position, BoardRef};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, point_bbox, track_bbox};
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::polyline::LineChain;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::zone::Zone;

use super::footprint::{footprint_changes, pair_footprints};
use super::identity::{anonymous_drawing, paired};
use super::nets::{net_changes, net_renames, setup_changes};
use super::{millimetres, Change, Diff, ItemKind, Motion, Property, Status, BOARD_IU_PER_MM};

pub(super) fn length(iu: i32) -> String {
    millimetres(f64::from(iu), BOARD_IU_PER_MM)
}

pub(super) fn point(p: V2) -> String {
    let mm = |v: i32| millimetres(f64::from(v), BOARD_IU_PER_MM).trim_end_matches(" mm").to_string();
    format!("({}, {}) mm", mm(p.x), mm(p.y))
}

pub fn layer_name(board: &Board, layer: PcbLayerId) -> String {
    match usize::try_from(layer.0).ok().and_then(|at| board.layers.get(at)) {
        Some(descr) if !descr.user_name.is_empty() => descr.user_name.clone(),
        _ => layer.name(),
    }
}

pub(super) fn layer_names(board: &Board, layers: Lset) -> String {
    let copper = layers.copper_only().count();
    if copper >= 2 && copper == Lset::all_cu_mask(board.copper_layer_count).count() {
        return "all copper layers".into();
    }
    layers.seq().iter().map(|&layer| layer_name(board, layer)).collect::<Vec<_>>().join(", ")
}

pub(super) struct Nets<'a> {
    before: &'a Board,
    codes: HashMap<&'a str, i32>,
    pub renames: BTreeMap<String, String>,
}

impl<'a> Nets<'a> {
    fn new(before: &'a Board, after: &'a Board) -> Nets<'a> {
        let codes = after.nets.iter().enumerate().map(|(code, name)| (name.as_str(), code as i32)).collect();
        Nets { before, codes, renames: BTreeMap::new() }
    }

    pub(super) fn renamed<'n>(&'n self, name: &'n str) -> &'n str {
        self.renames.get(name).map_or(name, String::as_str)
    }

    pub(super) fn in_after(&self, code: i32) -> i32 {
        self.codes.get(self.renamed(self.before.net_name(code))).copied().unwrap_or(-1000 - code)
    }

    pub(super) fn name_in_after(&self, code: i32) -> &str {
        self.renamed(self.before.net_name(code))
    }
}

pub(super) struct Boards<'a> {
    pub before: &'a Board,
    pub after: &'a Board,
    pub nets: Nets<'a>,
}

pub fn diff_boards(before: &Board, after: &Board) -> Diff {
    let mut boards = Boards { before, after, nets: Nets::new(before, after) };
    let footprints = pair_footprints(&boards);
    boards.nets.renames = net_renames(&boards, &footprints);
    let mut changes = footprint_changes(&boards, footprints);
    changes.extend(track_changes(&boards));
    changes.extend(zone_changes(&boards));
    changes.extend(teardrop_changes(&boards));
    changes.extend(drawing_changes(&boards));
    changes.extend(point_changes(&boards));
    changes.extend(net_changes(&boards));
    changes.extend(setup_changes(&boards));
    let mut diff = Diff::of(BOARD_IU_PER_MM, changes, Vec::new());
    name_clusters(&mut diff, before, after);
    diff
}

fn name_clusters(diff: &mut Diff, before: &Board, after: &Board) {
    let changes = &diff.changes;
    super::entries::disambiguate(&mut diff.entries, |entry| {
        let net = &changes[*entry.changes.first()?].net;
        if net.is_empty() {
            return None;
        }
        let centre = entry.area?.centre();
        [after, before]
            .into_iter()
            .flat_map(|board| {
                board.footprints.iter().flat_map(move |footprint| {
                    footprint.pads.iter().filter(move |pad| board.net_name(pad.net) == net && !pad.number.is_empty()).map(move |pad| {
                        let by = pad.pos - centre;
                        (i64::from(by.x).pow(2) + i64::from(by.y).pow(2), format!("{}.{}", footprint.reference(), pad.number))
                    })
                })
            })
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, label)| label)
    });
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct TrackShape {
    ends: [V2; 2],
    mid: Option<V2>,
    sizes: [i32; 2],
    layer: i32,
    net: String,
    via: bool,
}

pub(super) fn track_shape(item: &BoardTrack, net: &str) -> TrackShape {
    match item {
        BoardTrack::Track(track) => {
            let mut ends = [track.start, track.end];
            ends.sort();
            TrackShape { ends, mid: track.mid, sizes: [track.width, 0], layer: track.layer.0, net: net.to_string(), via: false }
        }
        BoardTrack::Via(via) => TrackShape {
            ends: [via.pos, via.pos],
            mid: None,
            sizes: [via_width(via), via.padstack.drill.size.x],
            layer: via.padstack.drill.start.0 * 1000 + via.padstack.drill.end.0,
            net: net.to_string(),
            via: true,
        },
    }
}

pub(super) fn track_net(item: &BoardTrack) -> i32 {
    match item {
        BoardTrack::Track(track) => track.net,
        BoardTrack::Via(via) => via.net,
    }
}

fn via_width(via: &Via) -> i32 {
    via.width(via.padstack.drill.start)
}

fn track_kind(item: &BoardTrack) -> ItemKind {
    match item {
        BoardTrack::Track(track) if track.mid.is_some() => ItemKind::Arc,
        BoardTrack::Track(_) => ItemKind::Segment,
        BoardTrack::Via(_) => ItemKind::Via,
    }
}

fn track_record(board: &Board, status: Status, item: &BoardTrack) -> Change {
    let (net, layer, description) = match item {
        BoardTrack::Track(track) => (track.net, layer_name(board, track.layer), format!("{} wide, {} long", length(track.width), length(track_length(track)))),
        BoardTrack::Via(via) => {
            let layers = format!("{}\u{2013}{}", layer_name(board, via.padstack.drill.start), layer_name(board, via.padstack.drill.end));
            (via.net, layers, format!("{} pad, {} drill", length(via_width(via)), length(via.padstack.drill.size.x.max(0))))
        }
    };
    let net = board.net_name(net).to_string();
    let mut change = Change::new(status, track_kind(item), if net.is_empty() { "no net".to_string() } else { net.clone() });
    change.net = net;
    change.layer = layer;
    change.description = description;
    change
}

fn track_length(track: &Track) -> i32 {
    match track.mid {
        None => (track.end - track.start).euclidean_norm(),
        Some(mid) => {
            let arc = crate::pcb::polyline::ShapeArc::new(track.start, mid, track.end);
            (arc.radius * arc.central_angle().degrees().abs().to_radians()).round() as i32
        }
    }
}

fn place(change: &mut Change, board: &Board, item: &BoardTrack, side_after: bool) {
    let area = Some(track_bbox(board, item));
    if side_after {
        change.after = vec![item.uuid()];
        change.after_area = area;
    } else {
        change.before = vec![item.uuid()];
        change.before_area = area;
    }
}

fn track_changes(boards: &Boards) -> Vec<Change> {
    let pairs = paired(
        boards.before.tracks.iter().collect(),
        boards.after.tracks.iter().collect(),
        BoardTrack::uuid,
        |item: &BoardTrack| track_shape(item, boards.nets.name_in_after(track_net(item))),
        |item: &BoardTrack| track_shape(item, boards.after.net_name(track_net(item))),
        |_, _| true,
    );
    let mut changes = Vec::new();
    for (was, is) in pairs.both {
        let mut remapped = was.clone();
        match &mut remapped {
            BoardTrack::Track(track) => {
                track.net = boards.nets.in_after(track.net);
                track.uuid = is.uuid();
            }
            BoardTrack::Via(via) => {
                via.net = boards.nets.in_after(via.net);
                via.uuid = is.uuid();
            }
        }
        if remapped == *is {
            continue;
        }
        if matches!((was, is), (BoardTrack::Via(_), BoardTrack::Track(_)) | (BoardTrack::Track(_), BoardTrack::Via(_))) {
            let mut gone = track_record(boards.before, Status::Removed, was);
            place(&mut gone, boards.before, was, false);
            let mut new = track_record(boards.after, Status::Added, is);
            place(&mut new, boards.after, is, true);
            changes.extend([gone, new]);
            continue;
        }
        let mut change = track_record(boards.after, Status::Changed, is);
        place(&mut change, boards.before, was, false);
        place(&mut change, boards.after, is, true);
        let (properties, motion) = match (&remapped, is) {
            (BoardTrack::Track(old), BoardTrack::Track(new)) => track_properties(boards, was, old, new),
            (BoardTrack::Via(old), BoardTrack::Via(new)) => via_properties(boards, was, old, new),
            _ => (Vec::new(), None),
        };
        if properties.is_empty() && motion.is_none() {
            continue;
        }
        if motion.is_some() {
            change.status = Status::Moved;
        }
        change.motion = motion;
        change.properties = properties;
        changes.push(change);
    }
    for item in pairs.added {
        let mut change = track_record(boards.after, Status::Added, item);
        place(&mut change, boards.after, item, true);
        changes.push(change);
    }
    for item in pairs.removed {
        let mut change = track_record(boards.before, Status::Removed, item);
        place(&mut change, boards.before, item, false);
        changes.push(change);
    }
    changes
}

fn net_property(boards: &Boards, old: &BoardTrack, new_net: i32) -> Property {
    let old_net = match old {
        BoardTrack::Track(track) => track.net,
        BoardTrack::Via(via) => via.net,
    };
    Property::new("net", boards.before.net_name(old_net), boards.after.net_name(new_net))
}

fn translation(from: V2, to: V2) -> Motion {
    Motion { from, to, turn: 0.0, flipped: false }
}

fn track_properties(boards: &Boards, was: &BoardTrack, old: &Track, new: &Track) -> (Vec<Property>, Option<Motion>) {
    let mut properties = Vec::new();
    let delta = new.start - old.start;
    let translated = delta != V2::ZERO && new.end - old.end == delta && old.mid.map(|mid| mid + delta) == new.mid;
    let motion = translated.then(|| translation(old.start, new.start));
    if !translated {
        if old.start != new.start || old.end != new.end {
            properties.push(Property::new("length", length(track_length(old)), length(track_length(new))));
            properties.push(Property::new("endpoints", format!("{} to {}", point(old.start), point(old.end)), format!("{} to {}", point(new.start), point(new.end))));
        } else if old.mid != new.mid {
            properties.push(Property::new("arc reshaped", "", ""));
        }
    }
    if old.width != new.width {
        properties.push(Property::new("width", length(old.width), length(new.width)));
    }
    if old.layer != new.layer {
        properties.push(Property::new("layer", layer_name(boards.before, old.layer), layer_name(boards.after, new.layer)));
    }
    if old.net != new.net {
        properties.push(net_property(boards, was, new.net));
    }
    if old.locked != new.locked {
        properties.push(locked(new.locked));
    }
    if old.has_solder_mask != new.has_solder_mask || old.local_solder_mask_margin != new.local_solder_mask_margin {
        properties.push(Property::new("solder mask opening", "", ""));
    }
    (properties, motion)
}

fn via_properties(boards: &Boards, was: &BoardTrack, old: &Via, new: &Via) -> (Vec<Property>, Option<Motion>) {
    let mut properties = Vec::new();
    let motion = (old.pos != new.pos).then(|| translation(old.pos, new.pos));
    if via_width(old) != via_width(new) {
        properties.push(Property::new("size", length(via_width(old)), length(via_width(new))));
    }
    if old.padstack.drill.size != new.padstack.drill.size {
        properties.push(Property::new("drill", length(old.padstack.drill.size.x.max(0)), length(new.padstack.drill.size.x.max(0))));
    }
    if old.padstack.drill.start != new.padstack.drill.start || old.padstack.drill.end != new.padstack.drill.end {
        let span = |board: &Board, via: &Via| format!("{}\u{2013}{}", layer_name(board, via.padstack.drill.start), layer_name(board, via.padstack.drill.end));
        properties.push(Property::new("layers", span(boards.before, old), span(boards.after, new)));
    }
    if old.via_type != new.via_type {
        properties.push(Property::new("type", format!("{:?}", old.via_type).to_lowercase(), format!("{:?}", new.via_type).to_lowercase()));
    }
    if old.net != new.net {
        properties.push(net_property(boards, was, new.net));
    }
    if old.locked != new.locked {
        properties.push(locked(new.locked));
    }
    if properties.is_empty() && motion.is_none() {
        properties.push(Property::new("tenting, filling or padstack", "", ""));
    }
    (properties, motion)
}

pub(super) fn locked(now: bool) -> Property {
    if now { Property::new("locked", "", "") } else { Property::new("unlocked", "", "") }
}

pub(super) fn chains_area(chains: &[LineChain]) -> Option<Box2I> {
    let mut area: Option<Box2I> = None;
    for &p in chains.iter().flat_map(|chain| &chain.points) {
        match &mut area {
            Some(area) => {
                area.merge_point(p);
            }
            None => area = Some(Box2I::by_corners(p, p)),
        }
    }
    area
}

fn fill_square_mm(zone: &Zone, layer: PcbLayerId) -> f64 {
    let Some(fill) = zone.fills.get(&layer) else { return 0.0 };
    fill.outlines
        .iter()
        .map(|chain| {
            let points = &chain.points;
            let doubled: f64 = (0..points.len())
                .map(|i| {
                    let (a, b) = (points[i], points[(i + 1) % points.len()]);
                    f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)
                })
                .sum();
            (doubled / 2.0).abs() / (BOARD_IU_PER_MM * BOARD_IU_PER_MM)
        })
        .sum()
}

fn zone_name(board: &Board, zone: &Zone) -> String {
    if !zone.name.is_empty() {
        zone.name.clone()
    } else if zone.is_rule_area {
        "rule area".into()
    } else if board.net_name(zone.net).is_empty() {
        "zone without a net".into()
    } else {
        board.net_name(zone.net).to_string()
    }
}

fn zone_record(board: &Board, status: Status, zone: &Zone) -> Change {
    let mut change = Change::new(status, ItemKind::Zone, zone_name(board, zone));
    change.net = board.net_name(zone.net).to_string();
    change.layer = layer_names(board, zone.layers);
    change.description = if zone.is_rule_area { "rule area".into() } else { format!("copper zone, priority {}", zone.priority) };
    change
}

fn same_zone_settings(old: &Zone, new: &Zone) -> bool {
    let strip = |zone: &Zone| {
        let mut zone = zone.clone();
        zone.fills.clear();
        zone.is_filled = false;
        zone
    };
    strip(old) == strip(new)
}

fn zone_properties(boards: &Boards, was: &Zone, old: &Zone, new: &Zone) -> Vec<Property> {
    let mut properties = Vec::new();
    let mut add = |name: &str, before: String, after: String| {
        if before != after {
            properties.push(Property::new(name, before, after));
        }
    };
    add("name", old.name.clone(), new.name.clone());
    add("net", boards.before.net_name(was.net).to_string(), boards.after.net_name(new.net).to_string());
    add("layers", layer_names(boards.before, old.layers), layer_names(boards.after, new.layers));
    add("priority", old.priority.to_string(), new.priority.to_string());
    add("clearance", length(old.clearance), length(new.clearance));
    add("minimum width", length(old.min_thickness), length(new.min_thickness));
    add("thermal gap", length(old.thermal_gap), length(new.thermal_gap));
    add("thermal spoke width", length(old.thermal_spoke_width), length(new.thermal_spoke_width));
    add("pad connection", format!("{:?}", old.pad_connection).to_lowercase(), format!("{:?}", new.pad_connection).to_lowercase());
    add("fill mode", format!("{:?}", old.fill_mode).to_lowercase(), format!("{:?}", new.fill_mode).to_lowercase());
    if old.outline != new.outline {
        properties.push(Property::new("outline reshaped", "", ""));
    }
    let keepout = |zone: &Zone| {
        let kept: Vec<&str> = [
            (zone.do_not_allow_tracks, "tracks"),
            (zone.do_not_allow_vias, "vias"),
            (zone.do_not_allow_pads, "pads"),
            (zone.do_not_allow_footprints, "footprints"),
            (zone.do_not_allow_zone_fills, "fills"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if kept.is_empty() { "nothing".to_string() } else { kept.join(", ") }
    };
    if old.is_rule_area || new.is_rule_area {
        let (a, b) = (keepout(old), keepout(new));
        if a != b {
            properties.push(Property::new("keeps out", a, b));
        }
    }
    if old.locked != new.locked {
        properties.push(locked(new.locked));
    }
    if properties.is_empty() {
        properties.push(Property::new("zone settings", "", ""));
    }
    properties
}

fn fill_property(old: &Zone, new: &Zone) -> Property {
    let layers: Vec<PcbLayerId> = new.layers.seq();
    let total = |zone: &Zone| layers.iter().map(|&layer| fill_square_mm(zone, layer)).sum::<f64>();
    let (before, after) = (total(old), total(new));
    match (new.is_filled, old.is_filled) {
        (false, true) => Property::new("fill removed", "", ""),
        (true, false) => Property::new("filled", "", ""),
        _ => {
            let (a, b) = (format!("{before:.1} mm\u{b2}"), format!("{after:.1} mm\u{b2}"));
            if a != b {
                Property::new("refilled, copper area", a, b)
            } else if (after - before).abs() >= 0.005 {
                Property::new("refilled, copper area", "", format!("{:+.2} mm\u{b2}", after - before))
            } else {
                Property::new("refilled", "", "")
            }
        }
    }
}

type TeardropShape = (String, Vec<PcbLayerId>, Vec<Vec<V2>>);

fn teardrop_shape(net: &str, zone: &Zone) -> TeardropShape {
    (net.to_string(), zone.layers.seq(), zone.outline.iter().map(|chain| chain.points.clone()).collect())
}

fn teardrop_record(status: Status) -> Change {
    Change::new(status, ItemKind::Teardrop, "Teardrops")
}

fn teardrop_changes(boards: &Boards) -> Vec<Change> {
    let mut old: HashMap<TeardropShape, Vec<Kiid>> = HashMap::new();
    for zone in boards.before.zones.iter().filter(|zone| zone.is_teardrop_area()) {
        old.entry(teardrop_shape(boards.nets.name_in_after(zone.net), zone)).or_default().push(zone.uuid);
    }
    let mut added = Vec::new();
    for zone in boards.after.zones.iter().filter(|zone| zone.is_teardrop_area()) {
        if old.get_mut(&teardrop_shape(boards.after.net_name(zone.net), zone)).and_then(Vec::pop).is_none() {
            added.push(zone.uuid);
        }
    }
    let gone: HashSet<Kiid> = old.into_values().flatten().collect();
    let removed: Vec<Kiid> = boards.before.zones.iter().map(|zone| zone.uuid).filter(|uuid| gone.contains(uuid)).collect();
    let mut changes = Vec::new();
    if !removed.is_empty() {
        let mut change = teardrop_record(Status::Removed);
        change.before = removed;
        changes.push(change);
    }
    if !added.is_empty() {
        let mut change = teardrop_record(Status::Added);
        change.after = added;
        changes.push(change);
    }
    changes
}

fn zone_changes(boards: &Boards) -> Vec<Change> {
    let plain = |zone: &&Zone| !zone.is_teardrop_area();
    let moved_over = |was: &Zone, uuid: Kiid| {
        let mut old = was.clone();
        old.net = boards.nets.in_after(old.net);
        old.uuid = uuid;
        old
    };
    let key = |net: &str, zone: &Zone| (net.to_string(), zone.layers.seq(), zone.outline.first().and_then(|chain| chain.points.first().copied()));
    let pairs = paired(
        boards.before.zones.iter().map(|zone| &**zone).filter(plain).collect(),
        boards.after.zones.iter().map(|zone| &**zone).filter(plain).collect(),
        |zone: &Zone| zone.uuid,
        |zone: &Zone| key(boards.nets.name_in_after(zone.net), zone),
        |zone: &Zone| key(boards.after.net_name(zone.net), zone),
        |was, is| same_zone_settings(&moved_over(was, is.uuid), is),
    );
    let mut changes = Vec::new();
    for (was, is) in pairs.both.into_iter().chain(pairs.unchanged) {
        let old = moved_over(was, is.uuid);
        if old == *is {
            continue;
        }
        let mut change = zone_record(boards.after, Status::Changed, is);
        change.before = vec![was.uuid];
        change.after = vec![is.uuid];
        change.before_area = chains_area(&was.outline);
        change.after_area = chains_area(&is.outline);
        if !same_zone_settings(&old, is) {
            let delta = match (old.outline.first().and_then(|c| c.points.first()), is.outline.first().and_then(|c| c.points.first())) {
                (Some(&a), Some(&b)) => b - a,
                _ => V2::ZERO,
            };
            let mut shifted = old.clone();
            move_zone(&mut shifted, delta);
            if delta != V2::ZERO && same_zone_settings(&shifted, is) {
                let from = change.before_area.map_or(V2::ZERO, |area| area.centre());
                change.status = Status::Moved;
                change.motion = Some(translation(from, from + delta));
            } else {
                change.properties = zone_properties(boards, was, &old, is);
            }
        }
        if old.fills != is.fills || old.is_filled != is.is_filled {
            change.properties.push(fill_property(was, is));
        }
        if change.properties.is_empty() && change.motion.is_none() {
            continue;
        }
        changes.push(change);
    }
    for zone in pairs.added {
        let mut change = zone_record(boards.after, Status::Added, zone);
        change.after = vec![zone.uuid];
        change.after_area = chains_area(&zone.outline);
        changes.push(change);
    }
    for zone in pairs.removed {
        let mut change = zone_record(boards.before, Status::Removed, zone);
        change.before = vec![zone.uuid];
        change.before_area = chains_area(&zone.outline);
        changes.push(change);
    }
    changes
}

fn drawing_kind(drawing: &Drawing) -> ItemKind {
    match drawing {
        Drawing::Shape(_) | Drawing::Target(_) => ItemKind::Graphic,
        Drawing::Text(_) | Drawing::TextBox(_) | Drawing::Table(_) | Drawing::Barcode(_) => ItemKind::Text,
        Drawing::Dimension(_) => ItemKind::Dimension,
        Drawing::ReferenceImage(_) => ItemKind::Image,
    }
}

fn drawing_text(drawing: &Drawing) -> Option<&str> {
    match drawing {
        Drawing::Text(text) => Some(&text.base.text),
        Drawing::TextBox(textbox) => Some(&textbox.text.text),
        Drawing::Dimension(dimension) => Some(&dimension.text.base.text),
        Drawing::Barcode(barcode) => Some(&barcode.text),
        _ => None,
    }
}

pub(super) fn quoted(text: &str) -> String {
    let flat = text.replace(['\n', '\r'], " ");
    match flat.char_indices().nth(32) {
        Some((end, _)) => format!("\u{201c}{}\u{2026}\u{201d}", &flat[..end]),
        None => format!("\u{201c}{flat}\u{201d}"),
    }
}

fn drawing_record(board: &Board, status: Status, drawing: &Drawing) -> Change {
    let layer = layer_name(board, drawing.layer());
    let noun = BoardRef::Drawing(drawing).kind().trim_start_matches("gr_").replace('_', " ");
    let noun = match noun.as_str() {
        "rect" => "rectangle".into(),
        "poly" => "polygon".into(),
        _ => noun,
    };
    let name = match drawing_text(drawing) {
        Some(text) if !text.is_empty() => quoted(text),
        _ if drawing.layer() == crate::pcb::layer::EDGE_CUTS => format!("board outline {noun}"),
        _ => format!("{layer} {noun}"),
    };
    let mut change = Change::new(status, drawing_kind(drawing), name);
    change.layer = layer;
    change.description = noun;
    change
}

fn drawing_area(board: &Board, drawing: &Drawing) -> Option<Box2I> {
    drawing_bbox(board, None, drawing)
}

fn drawing_properties(boards: &Boards, old: &Drawing, new: &Drawing) -> Vec<Property> {
    let mut properties = Vec::new();
    if old.layer() != new.layer() {
        properties.push(Property::new("layer", layer_name(boards.before, old.layer()), layer_name(boards.after, new.layer())));
    }
    if let (Some(a), Some(b)) = (drawing_text(old), drawing_text(new))
        && a != b
    {
        properties.push(Property::new("text", quoted(a), quoted(b)));
    }
    match (old, new) {
        (Drawing::Shape(a), Drawing::Shape(b)) => {
            if a.base.stroke.width != b.base.stroke.width {
                properties.push(Property::new("line width", length(a.base.stroke.width), length(b.base.stroke.width)));
            }
            if (a.base.start, a.base.end, a.base.arc_center, &a.base.poly) != (b.base.start, b.base.end, b.base.arc_center, &b.base.poly) {
                properties.push(Property::new("reshaped", "", ""));
            }
        }
        (Drawing::Text(a), Drawing::Text(b)) => {
            if a.base.size != b.base.size {
                properties.push(Property::new("size", length(a.base.size.y), length(b.base.size.y)));
            }
            if a.base.angle != b.base.angle {
                properties.push(Property::new("angle", super::degrees(a.base.angle.0), super::degrees(b.base.angle.0)));
            }
        }
        _ => {}
    }
    if properties.is_empty() {
        properties.push(Property::new("appearance", "", ""));
    }
    properties
}

fn drawing_changes(boards: &Boards) -> Vec<Change> {
    let old_form = |drawing: &Drawing| {
        let mut copy = anonymous_drawing(drawing);
        if let Drawing::Shape(shape) = &mut copy {
            shape.net = boards.nets.in_after(shape.net);
        }
        copy
    };
    let key = |drawing: &Drawing| (drawing.layer().0, drawing.kicad_type(), position(BoardRef::Drawing(drawing)));
    let pairs = paired(boards.before.drawings.iter().collect(), boards.after.drawings.iter().collect(), Drawing::uuid, key, key, |was, is| old_form(was) == anonymous_drawing(is));
    let mut changes = Vec::new();
    for (was, is) in pairs.both {
        let (old, new) = (old_form(was), anonymous_drawing(is));
        if old == new {
            continue;
        }
        let mut change = drawing_record(boards.after, Status::Changed, is);
        change.before = vec![was.uuid()];
        change.after = vec![is.uuid()];
        change.before_area = drawing_area(boards.before, was);
        change.after_area = drawing_area(boards.after, is);
        let delta = match (position(BoardRef::Drawing(&old)), position(BoardRef::Drawing(&new))) {
            (Some(a), Some(b)) => b - a,
            _ => V2::ZERO,
        };
        let mut shifted = old.clone();
        move_drawing(&mut shifted, delta);
        if delta != V2::ZERO && shifted == new {
            let from = change.before_area.map_or(V2::ZERO, |area| area.centre());
            change.status = Status::Moved;
            change.motion = Some(translation(from, from + delta));
        } else {
            change.properties = drawing_properties(boards, &old, &new);
        }
        changes.push(change);
    }
    for drawing in pairs.added {
        let mut change = drawing_record(boards.after, Status::Added, drawing);
        change.after = vec![drawing.uuid()];
        change.after_area = drawing_area(boards.after, drawing);
        changes.push(change);
    }
    for drawing in pairs.removed {
        let mut change = drawing_record(boards.before, Status::Removed, drawing);
        change.before = vec![drawing.uuid()];
        change.before_area = drawing_area(boards.before, drawing);
        changes.push(change);
    }
    changes
}

fn point_changes(boards: &Boards) -> Vec<Change> {
    let key = |point: &crate::pcb::point::Point| (point.pos, point.layer.0, point.size, point.locked);
    let pairs = paired(boards.before.points.iter().collect(), boards.after.points.iter().collect(), |point: &crate::pcb::point::Point| point.uuid, key, key, |_, _| true);
    let record = |board: &Board, status, item: &crate::pcb::point::Point| {
        let mut change = Change::new(status, ItemKind::Point, "snap point");
        change.layer = layer_name(board, item.layer);
        change
    };
    let mut changes = Vec::new();
    for (was, is) in pairs.both {
        if key(was) == key(is) {
            continue;
        }
        let mut change = record(boards.after, if was.pos == is.pos { Status::Changed } else { Status::Moved }, is);
        change.before = vec![was.uuid];
        change.after = vec![is.uuid];
        change.before_area = Some(point_bbox(was));
        change.after_area = Some(point_bbox(is));
        if was.pos != is.pos {
            change.motion = Some(translation(was.pos, is.pos));
        }
        changes.push(change);
    }
    for item in pairs.added {
        let mut change = record(boards.after, Status::Added, item);
        change.after = vec![item.uuid];
        change.after_area = Some(point_bbox(item));
        changes.push(change);
    }
    for item in pairs.removed {
        let mut change = record(boards.before, Status::Removed, item);
        change.before = vec![item.uuid];
        change.before_area = Some(point_bbox(item));
        changes.push(change);
    }
    changes
}
