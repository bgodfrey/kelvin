use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_DNP, Footprint};
use crate::pcb::layer::B_CU;
use crate::pcb::sort::str_num_cmp;

use super::super::Property;
use super::super::board::{Boards, Nets};
use super::super::footprint::{compare, pair_footprints};
use super::super::nets::net_renames;
use super::frame::{Frame, find, snap, turn_between};
use super::{Report, mm};

const UNRELATED_PERCENT: usize = 25;

fn side(footprint: &Footprint) -> &'static str {
    if footprint.layer == B_CU { "back" } else { "front" }
}

fn label(footprint: &Footprint) -> &str {
    let reference = footprint.reference();
    if reference.is_empty() { &footprint.fpid.item } else { reference }
}

fn described(footprint: &Footprint, at: crate::geom::V2) -> String {
    let dnp = if footprint.attributes & FP_DNP != 0 { " DNP" } else { "" };
    format!(
        "{} {} {} {} at {},{}{dnp}",
        label(footprint),
        footprint.value(),
        footprint.fpid.item,
        side(footprint),
        mm(f64::from(at.x)),
        mm(f64::from(at.y))
    )
}

pub(super) fn by_reference(a: &str, b: &str) -> std::cmp::Ordering {
    str_num_cmp(a, b).cmp(&0)
}

fn named_rows(mut rows: Vec<(String, String)>) -> Vec<(String, String)> {
    rows.sort_by(|a, b| by_reference(&a.0, &b.0));
    rows
}

pub(super) fn grouped(rows: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (name, words) in rows {
        let found = *at.entry(words.clone()).or_insert_with(|| {
            groups.push((words, Vec::new()));
            groups.len() - 1
        });
        groups[found].1.push(name);
    }
    groups
        .into_iter()
        .map(|(words, names)| {
            const SHOWN: usize = 24;
            let more = if names.len() > SHOWN { format!(" and {} more ({} parts)", names.len() - SHOWN, names.len()) } else { String::new() };
            (names[0].clone(), format!("{}{more}: {words}", names[..names.len().min(SHOWN)].join(" ")))
        })
        .collect()
}

fn pad_nets<'a>(footprint: &'a Footprint, name: impl Fn(i32) -> &'a str) -> BTreeSet<(&'a str, &'a str)> {
    footprint.pads.iter().map(|pad| (pad.number.as_str(), name(pad.net))).collect()
}

fn renamed_parts<'a>(boards: &Boards<'a>, frame: Frame, removed: &mut Vec<&'a Footprint>, added: &mut Vec<&'a Footprint>) -> Vec<(&'a Footprint, &'a Footprint)> {
    let mut renamed = Vec::new();
    added.retain(|is| {
        let same = |was: &&Footprint| {
            was.fpid.format() == is.fpid.format()
                && was.value() == is.value()
                && snap(frame.at(was.pos)) == snap(is.pos)
                && was.layer == is.layer
                && pad_nets(was, |code| boards.nets.name_in_after(code)) == pad_nets(is, |code| boards.after.net_name(code))
        };
        let Some(at) = removed.iter().position(same) else { return true };
        renamed.push((removed.remove(at), *is));
        false
    });
    renamed
}

fn dropped(property: &Property) -> bool {
    let name = property.name.as_str();
    if let Some(field) = name.strip_prefix("field ") {
        let field = field.trim_end_matches(" added").trim_end_matches(" removed");
        let blank = |text: &str| text.is_empty() || text == "~";
        return matches!(field, "Description" | "Datasheet") || (blank(&property.before) && blank(&property.after));
    }
    !matches!(
        name,
        "value" | "footprint" | "mounting type" | "marked do not populate" | "populated again" | "excluded from BOM" | "included in BOM" | "excluded from position files" | "included in position files" | "marked board only" | "no longer board only"
    )
}

fn pad_change(property: &Property) -> Option<(&str, &str)> {
    let rest = property.name.strip_prefix("pad ").filter(|_| property.name != "pad number");
    let (number, what) = match rest {
        Some(rest) => rest.split_once(' ')?,
        None => ("(unnumbered)", property.name.strip_prefix("unnumbered pad ")?),
    };
    let kept = ["net", "drill", "shape", "type", "moved inside the footprint by", "rotated inside the footprint", "added", "removed", "layers"];
    kept.iter().any(|&known| what == known || what.starts_with(&format!("{known} "))).then_some((number, what))
}

fn pad_words(what: &str, property: &Property) -> String {
    let what = if what == "moved inside the footprint by" { "moved in the footprint by" } else { what };
    match (property.before.as_str(), property.after.as_str()) {
        ("", "") => what.to_owned(),
        ("", after) => format!("{what} {after}"),
        (before, after) => format!("{what} {before} -> {after}"),
    }
}

struct PartChanges {
    part: Vec<String>,
    pads: Vec<String>,
}

fn part_changes(boards: &Boards, frame: Frame, was: &Footprint, is: &Footprint) -> PartChanges {
    let mut part = Vec::new();
    let properties = compare(boards, was, is, false).map(|change| change.properties).unwrap_or_default();
    for property in &properties {
        if !dropped(property) {
            part.push(property.sentence());
        }
    }
    if was.layer != is.layer {
        part.push(format!("side {} -> {}", side(was), side(is)));
    }
    let turn = turn_between(was.orient.degrees() + frame.turn, is.orient.degrees());
    if turn != 0.0 && was.layer == is.layer {
        part.push(format!("turned {turn} deg"));
    }
    let from = frame.at(was.pos);
    if snap(from) != snap(is.pos) {
        let by = is.pos - from;
        part.push(format!("moved dx {} dy {} mm", mm(f64::from(by.x)), mm(f64::from(by.y))));
    }
    let new_footprint = was.fpid.format() != is.fpid.format();
    let mut grouped: Vec<(String, Vec<&str>)> = Vec::new();
    for property in &properties {
        let Some((number, what)) = pad_change(property) else { continue };
        if new_footprint && (what.starts_with("moved inside") || what.starts_with("shape")) {
            continue;
        }
        let words = pad_words(what, property);
        match grouped.iter_mut().find(|(known, _)| *known == words) {
            Some((_, numbers)) => numbers.push(number),
            None => grouped.push((words, vec![number])),
        }
    }
    let reference = label(is);
    let pads = grouped
        .into_iter()
        .map(|(words, numbers)| match numbers.len() {
            1 => format!("{reference}.{} {words}", numbers[0]),
            n if n <= 6 => format!("{reference}.{{{}}} {words}", numbers.join(",")),
            n => format!("{reference} {n} pads {words}"),
        })
        .collect();
    PartChanges { part, pads }
}

type Pins = BTreeMap<String, BTreeSet<String>>;

fn pins<'a>(board: &'a Board, net: impl Fn(i32) -> &'a str, reference: impl Fn(&Footprint) -> String) -> Pins {
    let mut nets = Pins::new();
    for footprint in board.footprints.iter() {
        let reference = reference(footprint);
        for pad in &footprint.pads {
            let name = net(pad.net);
            if !name.is_empty() && !name.starts_with("unconnected-(") && !pad.number.is_empty() {
                nets.entry(name.to_owned()).or_default().insert(format!("{reference}.{}", pad.number));
            }
        }
    }
    nets
}

pub(super) fn pin_list(pins: &[&String]) -> String {
    const SHOWN: usize = 8;
    let mut pins: Vec<&str> = pins.iter().map(|pin| pin.as_str()).collect();
    pins.sort_by(|a, b| by_reference(a, b));
    match pins.len() {
        n if n <= SHOWN => pins.join(" "),
        n => format!("{} and {} more", pins[..SHOWN].join(" "), n - SHOWN),
    }
}

pub(super) fn net_rows(before: &Pins, after: &Pins, renames: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for (old, new) in renames {
        if before.contains_key(old) && after.contains_key(new) {
            rows.push((new.clone(), format!("renamed {old} -> {new}")));
        }
    }
    let old_name: HashMap<&str, &str> = renames.iter().map(|(old, new)| (new.as_str(), old.as_str())).collect();
    for (name, now) in after {
        let was = before.get(old_name.get(name.as_str()).copied().unwrap_or(name));
        let all: Vec<&String> = now.iter().collect();
        let Some(was) = was else {
            rows.push((name.clone(), format!("added {name}: {}", pin_list(&all))));
            continue;
        };
        let gained: Vec<&String> = now.difference(was).collect();
        let lost: Vec<&String> = was.difference(now).collect();
        if gained.is_empty() && lost.is_empty() {
            continue;
        }
        let mut words = Vec::new();
        if !gained.is_empty() {
            words.push(format!("gained {}", pin_list(&gained)));
        }
        if !lost.is_empty() {
            words.push(format!("lost {}", pin_list(&lost)));
        }
        rows.push((name.clone(), format!("{name}: {}", words.join("; "))));
    }
    for (name, was) in before {
        if !after.contains_key(name) && !renames.contains_key(name) {
            rows.push((name.clone(), format!("removed {name}: was {}", pin_list(&was.iter().collect::<Vec<_>>()))));
        }
    }
    rows
}

fn facts(board: &Board) -> String {
    let size = super::frame::outline_size(&super::frame::outline(board, Frame::SAME)).map_or_else(|| "no outline".to_owned(), |size| format!("outline {size}"));
    format!("{} parts, {} nets, {} tracks and vias, {} copper layers, {size}", board.footprints.len(), board.nets.iter().filter(|name| !name.is_empty()).count(), board.tracks.len(), board.copper_layer_count)
}

pub fn brief_boards(before: &Board, after: &Board, project: [Option<&Value>; 2]) -> Value {
    let mut boards = Boards { before, after, nets: Nets::new(before, after) };
    let pairs = pair_footprints(&boards);
    let paired: Vec<(&Footprint, &Footprint)> = pairs.both.iter().chain(&pairs.unchanged).copied().collect();
    let most = before.footprints.len().max(after.footprints.len());
    let alike = paired.iter().filter(|(was, is)| was.uuid == is.uuid || (was.fpid.format() == is.fpid.format() && was.value() == is.value())).count();
    if most >= 4 && alike * 100 < most * UNRELATED_PERCENT {
        let mut report = Report::default();
        report.head("unrelated", format!("these look like two different boards: only {alike} of {most} parts correspond, so changes are not listed one by one"));
        report.head("before", facts(before));
        report.head("after", facts(after));
        report.head("rows", "kelvin.diff(a, b, {detail: true}) lists them anyway");
        return report.finish();
    }
    boards.nets.renames = net_renames(&boards, &pairs);
    let found = find(before, after, &paired);
    let frame = found.frame;
    let mut removed = pairs.removed.clone();
    let mut added = pairs.added.clone();
    let mut renamed = renamed_parts(&boards, frame, &mut removed, &mut added);
    renamed.extend(paired.iter().filter(|(was, is)| was.reference() != is.reference()).copied());

    let (mut changed, mut pads, mut untouched) = (Vec::new(), Vec::new(), 0usize);
    let mut library = 0usize;
    for &(was, is) in &paired {
        let changes = part_changes(&boards, frame, was, is);
        if changes.part.is_empty() && changes.pads.is_empty() {
            untouched += 1;
            if frame == Frame::SAME && was.reference() == is.reference() && compare(&boards, was, is, false).is_some() {
                library += 1;
            }
            continue;
        }
        let name = label(is).to_owned();
        if !changes.part.is_empty() {
            changed.push((name.clone(), changes.part.join("; ")));
        }
        pads.extend(changes.pads.into_iter().map(|row| (name.clone(), row)));
    }

    let new_reference: HashMap<&str, &str> = renamed.iter().map(|(was, is)| (was.reference(), is.reference())).collect();
    let old_pins = pins(before, |code| boards.nets.name_in_after(code), |footprint| new_reference.get(footprint.reference()).map_or_else(|| label(footprint).to_owned(), |name| (*name).to_owned()));
    let new_pins = pins(after, |code| after.net_name(code), |footprint| label(footprint).to_owned());
    let original_pins: Pins = old_pins.iter().map(|(name, pins)| (boards.nets.renames.iter().find(|(_, new)| *new == name).map_or(name.clone(), |(old, _)| old.clone()), pins.clone())).collect();
    let nets = net_rows(&original_pins, &new_pins, &boards.nets.renames);

    let mut report = Report::default();
    if let Some(note) = found.note {
        report.head("frame", note);
    }
    report.rows("parts_added", 20, named_rows(added.iter().map(|is| (label(is).to_owned(), described(is, is.pos))).collect()));
    report.rows("parts_removed", 20, named_rows(removed.iter().map(|was| (label(was).to_owned(), described(was, frame.at(was.pos)))).collect()));
    report.rows(
        "parts_renamed",
        12,
        named_rows(renamed.iter().map(|(was, is)| (label(is).to_owned(), format!("{} -> {} ({} {})", label(was), label(is), is.value(), is.fpid.item))).collect()),
    );
    let pad_count = pads.len();
    report.rows("parts_changed", 30, grouped(named_rows(changed)));
    report.rows("pads", 14, named_rows(pads));
    report.rows("nets", 18, nets);
    let copper = super::copper::sections(&boards, frame, &mut report);
    super::copper::setup(&boards, project, &mut report);
    if report.is_empty() {
        report.head("summary", "no changes to parts, nets, copper, outline, texts, stackup or rules");
    }
    let mut affects = Vec::new();
    if !added.is_empty() || !removed.is_empty() || !renamed.is_empty() || paired.iter().any(|(was, is)| was.value() != is.value() || was.fpid.format() != is.fpid.format() || (was.attributes ^ is.attributes) & FP_DNP != 0) {
        affects.push("BOM");
    }
    if !added.is_empty() || !removed.is_empty() || paired.iter().any(|(was, is)| was.layer != is.layer || snap(frame.at(was.pos)) != snap(is.pos) || turn_between(was.orient.degrees() + frame.turn, is.orient.degrees()) != 0.0) {
        affects.push("placement file");
    }
    if copper.drills {
        affects.push("drill files");
    }
    if copper.gerbers || pad_count > 0 || !added.is_empty() || !removed.is_empty() {
        affects.push("Gerbers");
    }
    if !affects.is_empty() {
        report.tail("regenerate", affects.join(", "));
    }
    let same_nets = new_pins.iter().filter(|(name, pins)| old_pins.get(*name) == Some(pins)).count();
    let mut same = format!("{untouched} parts and the pins of {same_nets} nets are unchanged");
    if library > 0 {
        same = format!("{same}; {library} of those parts differ only in library data (3D model, footprint texts or graphics)");
    }
    report.tail("unchanged", same);
    report.finish()
}
