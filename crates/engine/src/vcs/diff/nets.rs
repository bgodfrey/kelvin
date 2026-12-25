use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::track::BoardTrack;

use super::board::{length, track_net, track_shape, Boards};
use super::identity::Paired;
use super::{joined, Change, ItemKind, Property, Status, RENAMED_FROM};

#[derive(Default)]
struct Use {
    pads: BTreeSet<(Kiid, String)>,
    labels: Vec<String>,
    tracks: usize,
    vias: usize,
    zones: usize,
    items: Vec<Kiid>,
    area: Option<Box2I>,
}

fn uses(board: &Board) -> BTreeMap<&str, Use> {
    let mut nets: BTreeMap<&str, Use> = BTreeMap::new();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            let name = board.net_name(pad.net);
            if name.is_empty() {
                continue;
            }
            let net = nets.entry(name).or_default();
            net.pads.insert((footprint.uuid, pad.number.clone()));
            net.labels.push(format!("{}.{}", footprint.reference(), pad.number));
            net.items.push(pad.uuid);
            net.area = joined(net.area, Some(pad_bbox(pad, board.design.max_error)));
        }
    }
    for track in &board.tracks {
        let (code, via) = match track {
            BoardTrack::Track(track) => (track.net, false),
            BoardTrack::Via(via) => (via.net, true),
        };
        let name = board.net_name(code);
        if name.is_empty() {
            continue;
        }
        let net = nets.entry(name).or_default();
        if via {
            net.vias += 1;
        } else {
            net.tracks += 1;
        }
        net.items.push(track.uuid());
    }
    for zone in &board.zones {
        let name = board.net_name(zone.net);
        if !name.is_empty() {
            let net = nets.entry(name).or_default();
            net.zones += 1;
            net.items.push(zone.uuid);
        }
    }
    nets
}

fn counted(count: usize, noun: &str) -> Option<String> {
    (count > 0).then(|| format!("{count} {noun}{}", if count == 1 { "" } else { "s" }))
}

fn inventory(net: &Use) -> String {
    [counted(net.pads.len(), "pad"), counted(net.tracks, "track"), counted(net.vias, "via"), counted(net.zones, "zone")].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn listed(labels: &[String]) -> String {
    const SHOWN: usize = 6;
    let mut labels = labels.to_vec();
    labels.sort();
    match labels.len() {
        0 => String::new(),
        n if n <= SHOWN => labels.join(", "),
        n => format!("{} and {} more", labels[..SHOWN].join(", "), n - SHOWN),
    }
}

fn record(status: Status, name: &str) -> Change {
    let mut change = Change::new(status, ItemKind::Net, name);
    change.net = name.to_string();
    change
}

fn surviving_pads<'a>(boards: &Boards<'a>, pairs: &Paired<&'a Footprint>) -> Vec<(&'a str, &'a str)> {
    let mut nets = Vec::new();
    for &(was, is) in pairs.both.iter().chain(&pairs.unchanged) {
        for pad in &is.pads {
            let old = was.pads.iter().find(|old| old.uuid == pad.uuid).or_else(|| {
                let mut alike = was.pads.iter().filter(|old| !pad.number.is_empty() && old.number == pad.number);
                alike.next().filter(|_| alike.next().is_none())
            });
            if let Some(old) = old {
                nets.push((boards.before.net_name(old.net), boards.after.net_name(pad.net)));
            }
        }
    }
    nets
}

pub(super) fn net_renames<'a>(boards: &Boards<'a>, pairs: &Paired<&'a Footprint>) -> BTreeMap<String, String> {
    let (before, after) = (uses(boards.before), uses(boards.after));
    let survivors = surviving_pads(boards, pairs);
    let mut leaving: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut arriving: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (old, new) in survivors {
        leaving.entry(old).or_default().insert(new);
        arriving.entry(new).or_default().insert(old);
    }
    leaving
        .into_iter()
        .filter_map(|(old, to)| {
            let mut to = to.into_iter();
            let new = to.next().filter(|_| to.next().is_none())?;
            let alone = arriving.get(new).is_some_and(|from| from.len() == 1);
            (old != new && !old.is_empty() && !new.is_empty() && alone && !after.contains_key(old) && !before.contains_key(new)).then(|| (old.to_string(), new.to_string()))
        })
        .collect()
}

fn folded(boards: &Boards, old: &str, new: &str, pads: usize) -> String {
    let mut shapes: HashMap<_, usize> = HashMap::new();
    for track in boards.before.tracks.iter().filter(|track| boards.before.net_name(track_net(track)) == old) {
        *shapes.entry(track_shape(track, new)).or_default() += 1;
    }
    let (mut tracks, mut vias) = (0, 0);
    for track in boards.after.tracks.iter().filter(|track| boards.after.net_name(track_net(track)) == new) {
        if let Some(left) = shapes.get_mut(&track_shape(track, new)).filter(|left| **left > 0) {
            *left -= 1;
            match track {
                BoardTrack::Track(_) => tracks += 1,
                BoardTrack::Via(_) => vias += 1,
            }
        }
    }
    let zones = boards
        .after
        .zones
        .iter()
        .filter(|zone| !zone.is_teardrop_area() && boards.after.net_name(zone.net) == new)
        .filter(|zone| boards.before.zones.iter().any(|was| boards.before.net_name(was.net) == old && was.outline == zone.outline && was.layers == zone.layers))
        .count();
    [counted(pads, "pad"), counted(tracks, "track segment"), counted(vias, "via"), counted(zones, "zone")].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

pub(super) fn net_changes(boards: &Boards) -> Vec<Change> {
    let (before, after) = (uses(boards.before), uses(boards.after));
    let mut changes = Vec::new();
    for (old, new) in &boards.nets.renames {
        let (Some(was), Some(is)) = (before.get(old.as_str()), after.get(new.as_str())) else { continue };
        let pads = is.pads.len().min(was.pads.len());
        let mut change = record(Status::Changed, new);
        change.properties.push(Property::new(RENAMED_FROM, "", old.clone()));
        change.description = folded(boards, old, new, pads);
        change.before = was.items.clone();
        change.after = is.items.clone();
        change.before_area = was.area;
        change.after_area = is.area;
        changes.push(change);
    }
    let gone: Vec<(&str, &Use)> = before.iter().filter(|(name, _)| !after.contains_key(*name) && !boards.nets.renames.contains_key(**name)).map(|(&name, net)| (name, net)).collect();
    for (&name, net) in after.iter().filter(|(name, _)| !before.contains_key(*name) && !boards.nets.renames.values().any(|new| new.as_str() == **name)) {
        let mut change = record(Status::Added, name);
        change.description = inventory(net);
        if !net.labels.is_empty() {
            change.properties.push(Property::new("connects", "", listed(&net.labels)));
        }
        change.after = net.items.clone();
        change.after_area = net.area;
        changes.push(change);
    }
    for (name, net) in gone {
        let mut change = record(Status::Removed, name);
        change.description = inventory(net);
        if !net.labels.is_empty() {
            change.properties.push(Property::new("connected", "", listed(&net.labels)));
        }
        change.before = net.items.clone();
        change.before_area = net.area;
        changes.push(change);
    }
    changes
}

fn setting(name: impl Into<String>, before: impl Into<String>, after: impl Into<String>) -> Change {
    let name = name.into();
    let mut change = Change::new(Status::Changed, ItemKind::Setup, name.clone());
    change.properties.push(Property::new(name, before, after));
    change
}

pub(super) fn setup_changes(boards: &Boards) -> Vec<Change> {
    let (before, after) = (boards.before, boards.after);
    let mut changes = Vec::new();
    let mut compare = |name: &str, a: String, b: String| {
        if a != b {
            changes.push(setting(name, a, b));
        }
    };
    compare("copper layers", before.copper_layer_count.to_string(), after.copper_layer_count.to_string());
    compare("board thickness", length(before.design.board_thickness), length(after.design.board_thickness));
    compare("title", before.title_block.title.clone(), after.title_block.title.clone());
    compare("revision", before.title_block.revision.clone(), after.title_block.revision.clone());
    compare("date", before.title_block.date.clone(), after.title_block.date.clone());
    compare("company", before.title_block.company.clone(), after.title_block.company.clone());
    compare("solder mask expansion", length(before.design.solder_mask_expansion), length(after.design.solder_mask_expansion));
    compare("minimum mask web", length(before.design.solder_mask_min_width), length(after.design.solder_mask_min_width));
    compare("solder paste margin", length(before.design.solder_paste_margin), length(after.design.solder_paste_margin));
    let names = |board: &Board| board.enabled_layers.seq().map(|layer| super::board::layer_name(board, layer)).collect::<BTreeSet<_>>();
    let (a, b) = (names(before), names(after));
    if a != b {
        let join = |set: Vec<&String>| set.into_iter().cloned().collect::<Vec<_>>().join(", ");
        changes.push(setting("enabled layers", join(a.difference(&b).collect()), join(b.difference(&a).collect())));
    }
    if before.design.has_stackup != after.design.has_stackup || before.design.stackup != after.design.stackup {
        changes.push(setting("board stackup", "", ""));
    }
    if before.title_block.comments != after.title_block.comments {
        changes.push(setting("title block comments", "", ""));
    }
    changes
}
