use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::core::pcb_item::{BoardRef, position};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::EDGE_CUTS;
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::zone::Zone;

use super::super::board::{Boards, drawing_text, layer_name, layer_names, quoted, via_width, zone_name, zone_properties};
use super::super::nets::setup_changes;
use super::board::by_reference;
use super::frame::{Frame, geometry, outline, outline_size, snap};
use super::{Report, mm};

pub(super) struct Touched {
    pub drills: bool,
    pub gerbers: bool,
}

type Point = (i32, i32);

const MOST_NAMED: usize = 3;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Path {
    ends: [Point; 2],
    mid: Option<Point>,
}

#[derive(Clone)]
struct Run {
    path: Path,
    layer: String,
    width: i32,
    length: f64,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Hole {
    at: Point,
    size: i32,
    drill: i32,
    span: String,
}

#[derive(Default)]
struct Copper {
    runs: Vec<Run>,
    vias: Vec<Hole>,
}

impl Copper {
    fn length(&self) -> f64 {
        self.runs.iter().map(|run| run.length).sum()
    }
}

fn length_of(track: &Track) -> f64 {
    match track.mid {
        None => f64::from((track.end - track.start).euclidean_norm()),
        Some(mid) => {
            let arc = crate::pcb::polyline::ShapeArc::new(track.start, mid, track.end);
            arc.radius * arc.central_angle().degrees().abs().to_radians()
        }
    }
}

fn copper<'a>(board: &'a Board, frame: Frame, net: impl Fn(i32) -> &'a str) -> BTreeMap<String, Copper> {
    let mut nets: BTreeMap<String, Copper> = BTreeMap::new();
    let named = |code: i32| {
        let name = net(code);
        if name.is_empty() { "no net".to_owned() } else { name.to_owned() }
    };
    let at = |p: V2| snap(frame.at(p));
    for item in board.tracks.iter() {
        match item {
            BoardTrack::Track(track) => {
                let mut ends = [at(track.start), at(track.end)];
                ends.sort();
                let path = Path { ends, mid: track.mid.map(at) };
                nets.entry(named(track.net)).or_default().runs.push(Run { path, layer: layer_name(board, track.layer), width: track.width, length: length_of(track) });
            }
            BoardTrack::Via(via) => {
                let span = format!("{}-{}", layer_name(board, via.padstack.drill.start), layer_name(board, via.padstack.drill.end));
                nets.entry(named(via.net)).or_default().vias.push(Hole { at: at(via.pos), size: via_width(via), drill: via.padstack.drill.size.x, span });
            }
        }
    }
    nets
}

fn spot(p: Point) -> String {
    format!("{},{}", mm(f64::from(p.0) * 1000.0), mm(f64::from(p.1) * 1000.0))
}

fn take<T: Clone>(before: &[T], after: &[T], key: impl Fn(&T) -> String) -> (Vec<T>, Vec<T>) {
    let mut held: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, item) in before.iter().enumerate() {
        held.entry(key(item)).or_default().push(at);
    }
    let mut used = vec![false; before.len()];
    let mut added = Vec::new();
    for item in after {
        match held.get_mut(&key(item)).and_then(Vec::pop) {
            Some(at) => used[at] = true,
            None => added.push(item.clone()),
        }
    }
    let removed = before.iter().zip(&used).filter(|(_, used)| !**used).map(|(item, _)| item.clone()).collect();
    (removed, added)
}

fn run_key(run: &Run) -> String {
    format!("{:?}{:?}{}{}", run.path.ends, run.path.mid, run.layer, run.width)
}

fn extent(runs: &[&Run]) -> String {
    let points = || runs.iter().flat_map(|run| run.path.ends);
    let low = (points().map(|p| p.0).min().unwrap_or(0), points().map(|p| p.1).min().unwrap_or(0));
    let high = (points().map(|p| p.0).max().unwrap_or(0), points().map(|p| p.1).max().unwrap_or(0));
    format!("{}..{}", spot(low), spot(high))
}

fn layers(runs: &[&Run]) -> String {
    runs.iter().map(|run| run.layer.as_str()).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join("+")
}

fn restyled(removed: &mut Vec<Run>, added: &mut Vec<Run>) -> BTreeMap<String, Vec<Run>> {
    let mut groups: BTreeMap<String, Vec<Run>> = BTreeMap::new();
    removed.retain(|was| {
        let found = added.iter().position(|is| is.path == was.path && (is.layer == was.layer || is.width == was.width));
        let Some(found) = found else { return true };
        let is = added.remove(found);
        let words = if was.layer == is.layer {
            format!("width {} -> {} mm", mm(f64::from(was.width)), mm(f64::from(is.width)))
        } else {
            format!("layer {} -> {}", was.layer, is.layer)
        };
        groups.entry(words).or_default().push(is);
        false
    });
    groups
}

fn spread(words: &str, runs: &[Run]) -> String {
    let runs: Vec<&Run> = runs.iter().collect();
    let long: f64 = runs.iter().map(|run| run.length).sum();
    format!("{words} over {} mm on {} at {}", mm(long), layers(&runs), extent(&runs))
}

fn via_words(removed: &[Hole], added: &[Hole]) -> Vec<String> {
    let mut removed = removed.to_vec();
    let mut added = added.to_vec();
    let mut words = Vec::new();
    removed.retain(|was| {
        let Some(found) = added.iter().position(|is| is.at == was.at) else { return true };
        let is = added.remove(found);
        words.push(format!(
            "via at {} {}/{} {} -> {}/{} {} (pad/drill mm)",
            spot(is.at),
            mm(f64::from(was.size)),
            mm(f64::from(was.drill)),
            was.span,
            mm(f64::from(is.size)),
            mm(f64::from(is.drill)),
            is.span
        ));
        false
    });
    words.truncate(3);
    for (word, holes) in [("added", added), ("removed", removed)] {
        if !holes.is_empty() {
            let at: Vec<String> = holes.iter().take(3).map(|hole| spot(hole.at)).collect();
            let more = if holes.len() > 3 { " \u{2026}" } else { "" };
            words.push(format!("{} via{} {word} at {}{more}", holes.len(), if holes.len() == 1 { "" } else { "s" }, at.join(" ")));
        }
    }
    words
}

fn copper_rows(before: &BTreeMap<String, Copper>, after: &BTreeMap<String, Copper>) -> (Vec<(String, String)>, usize) {
    let none = Copper::default();
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let mut nets = Vec::new();
    let mut everywhere: BTreeMap<String, Vec<(&String, Vec<Run>)>> = BTreeMap::new();
    let mut changed = 0;
    for &name in &names {
        let (was, is) = (before.get(name).unwrap_or(&none), after.get(name).unwrap_or(&none));
        let (mut removed, mut added) = take(&was.runs, &is.runs, run_key);
        let (gone, new) = take(&was.vias, &is.vias, |hole| format!("{:?}{}{}{}", hole.at, hole.size, hole.drill, hole.span));
        if removed.is_empty() && added.is_empty() && gone.is_empty() && new.is_empty() {
            continue;
        }
        changed += 1;
        let groups = restyled(&mut removed, &mut added);
        for (words, runs) in groups {
            everywhere.entry(words).or_default().push((name, runs));
        }
        let mut words = Vec::new();
        let totals = format!("length {} -> {} mm, vias {} -> {}", mm(was.length()), mm(is.length()), was.vias.len(), is.vias.len());
        if was.runs.is_empty() && was.vias.is_empty() {
            words.push(format!("newly routed: length {} mm, {} vias, on {}", mm(is.length()), is.vias.len(), layers(&is.runs.iter().collect::<Vec<_>>())));
        } else if is.runs.is_empty() && is.vias.is_empty() {
            words.push(format!("no copper any more (was {} mm, {} vias)", mm(was.length()), was.vias.len()));
        } else {
            if !removed.is_empty() || !added.is_empty() {
                let both: Vec<&Run> = removed.iter().chain(&added).collect();
                words.push(format!("rerouted: {} segments out, {} in, on {} within {}", removed.len(), added.len(), layers(&both), extent(&both)));
            }
            words.extend(via_words(&gone, &new));
            if (was.length() - is.length()).abs() > 1_000.0 || was.vias.len() != is.vias.len() {
                words.push(totals);
            }
        }
        nets.push((name, words));
    }
    let mut rows = Vec::new();
    for (words, on) in everywhere {
        if on.len() > MOST_NAMED {
            let long: f64 = on.iter().flat_map(|(_, runs)| runs).map(|run| run.length).sum();
            let mut listed: Vec<&str> = on.iter().map(|(name, _)| name.as_str()).collect();
            listed.sort_by(|a, b| by_reference(a, b));
            listed.truncate(MOST_NAMED * 2);
            let more = if on.len() > listed.len() { " \u{2026}" } else { "" };
            rows.push((String::new(), format!("{words} on {} nets, {} mm in all: {}{more}", on.len(), mm(long), listed.join(" "))));
        } else {
            for (name, runs) in on {
                match nets.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, parts)) => parts.insert(0, spread(&words, &runs)),
                    None => nets.push((name, vec![spread(&words, &runs)])),
                }
            }
        }
    }
    nets.retain(|(_, words)| !words.is_empty());
    nets.sort_by(|a, b| by_reference(a.0, b.0));
    rows.extend(nets.into_iter().map(|(name, words)| (name.clone(), format!("{name}: {}", words.join("; ")))));
    (rows, names.len() - changed)
}

fn zone_at(board: &Board, frame: Frame, zone: &Zone) -> (String, Vec<Point>) {
    (layer_names(board, zone.layers), zone.outline.iter().flat_map(|chain| chain.points.iter().map(|&p| snap(frame.at(p)))).collect())
}

fn zone_rows(boards: &Boards, frame: Frame) -> (Vec<(String, String)>, usize) {
    let plain = |zone: &&Zone| !zone.is_teardrop_area();
    let mut old: Vec<(&Zone, (String, Vec<Point>))> = boards.before.zones.iter().map(|zone| &**zone).filter(plain).map(|zone| (zone, zone_at(boards.before, frame, zone))).collect();
    let mut rows = Vec::new();
    let mut refilled = 0;
    let mut left = Vec::new();
    let title = |board: &Board, zone: &Zone| format!("zone {} on {}", zone_name(board, zone), layer_names(board, zone.layers));
    for is in boards.after.zones.iter().map(|zone| &**zone).filter(plain) {
        let net = boards.after.net_name(is.net);
        let here = zone_at(boards.after, Frame::SAME, is);
        let same_net = |was: &Zone| boards.nets.name_in_after(was.net) == net;
        let found = old
            .iter()
            .position(|(was, at)| *at == here && same_net(was))
            .or_else(|| old.iter().position(|(was, _)| was.uuid == is.uuid))
            .or_else(|| old.iter().position(|(was, at)| at.0 == here.0 && same_net(was)));
        let Some(found) = found else {
            left.push(is);
            continue;
        };
        let (was, at) = old.remove(found);
        let mut moved = was.clone();
        moved.net = boards.nets.in_after(was.net);
        moved.uuid = is.uuid;
        moved.fills.clone_from(&is.fills);
        moved.is_filled = is.is_filled;
        if at.1 == here.1 {
            moved.outline.clone_from(&is.outline);
        }
        if moved == *is {
            refilled += usize::from(frame == Frame::SAME && was.fills != is.fills);
        } else {
            let words: Vec<String> = zone_properties(boards, was, &moved, is).iter().map(crate::vcs::diff::Property::sentence).collect();
            rows.push((String::new(), format!("{}: {}", title(boards.after, is), words.join("; "))));
        }
    }
    rows.extend(left.into_iter().map(|is| (String::new(), format!("added {}, priority {}", title(boards.after, is), is.priority))));
    rows.extend(old.into_iter().map(|(was, _)| (String::new(), format!("removed {}", title(boards.before, was)))));
    (rows, refilled)
}

type Mark = (String, String, Point);

fn texts(board: &Board, frame: Frame) -> Vec<Mark> {
    board
        .drawings
        .iter()
        .filter(|drawing| !matches!(drawing, Drawing::Dimension(_)))
        .filter_map(|drawing| {
            let text = drawing_text(drawing)?;
            let at = position(BoardRef::Drawing(drawing)).map_or((0, 0), |p| snap(frame.at(p)));
            Some((quoted(text), layer_name(board, drawing.layer()), at))
        })
        .collect()
}

fn text_rows(before: Vec<Mark>, after: Vec<Mark>) -> Vec<(String, String)> {
    let (mut removed, mut added) = take(&before, &after, |mark| format!("{mark:?}"));
    let mut rows = Vec::new();
    removed.retain(|was| {
        let found = added.iter().position(|is| (is.0 == was.0 && is.1 == was.1) || (is.1 == was.1 && is.2 == was.2));
        let Some(found) = found else { return true };
        let is = added.remove(found);
        rows.push(if is.0 == was.0 {
            format!("{} on {} moved {} -> {}", is.0, is.1, spot(was.2), spot(is.2))
        } else {
            format!("text {} -> {} on {} at {}", was.0, is.0, is.1, spot(is.2))
        });
        false
    });
    rows.extend(added.into_iter().map(|is| format!("added {} on {} at {}", is.0, is.1, spot(is.2))));
    rows.extend(removed.into_iter().map(|was| format!("removed {} on {} at {}", was.0, was.1, spot(was.2))));
    rows.into_iter().map(|row| (String::new(), row)).collect()
}

fn graphics(board: &Board, frame: Frame) -> Vec<String> {
    board
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if drawing.layer() != EDGE_CUTS => Some(format!("{}{:?}", layer_name(board, drawing.layer()), geometry(shape, frame))),
            _ => None,
        })
        .collect()
}

fn drills(board: &Board) -> BTreeMap<String, usize> {
    let mut drills: BTreeMap<String, usize> = BTreeMap::new();
    let mut add = |x: i32, y: i32| {
        if x > 0 {
            let size = if y > 0 && x != y { format!("{}x{} slot", mm(f64::from(x)), mm(f64::from(y))) } else { mm(f64::from(x)) };
            *drills.entry(size).or_default() += 1;
        }
    };
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        let drill = &pad.padstack.drill;
        add(drill.size.x, if drill.shape == crate::pcb::padstack::DrillShape::Oblong { drill.size.y } else { 0 });
    }
    for item in board.tracks.iter() {
        if let BoardTrack::Via(via) = item {
            add(via.padstack.drill.size.x, 0);
        }
    }
    drills
}

fn pad_places(board: &Board, frame: Frame) -> BTreeSet<(Point, i32)> {
    board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.padstack.drill.size.x > 0).map(|pad| (snap(frame.at(pad.pos)), pad.padstack.drill.size.x)).collect()
}

pub(super) fn sections(boards: &Boards, frame: Frame, report: &mut Report) -> Touched {
    let before = copper(boards.before, frame, |code| boards.nets.name_in_after(code));
    let after = copper(boards.after, Frame::SAME, |code| boards.after.net_name(code));
    let (rows, same) = copper_rows(&before, &after);
    let mut gerbers = !rows.is_empty();
    report.rows("copper", 14, rows);
    let (zones, refilled) = zone_rows(boards, frame);
    gerbers |= !zones.is_empty();
    report.rows("zones", 6, zones);
    let (old, new) = (outline(boards.before, frame), outline(boards.after, Frame::SAME));
    if old != new {
        let size = |shapes| outline_size(shapes).unwrap_or_else(|| "none".into());
        let (a, b) = (size(&old), size(&new));
        let words = if a == b { format!("changed, its size is still {a}") } else { format!("size {a} -> {b}") };
        report.lines("outline", 2, vec![words]);
        gerbers = true;
    }
    let (a, b) = (drills(boards.before), drills(boards.after));
    let sizes: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let counts: Vec<String> = sizes
        .into_iter()
        .filter(|size| a.get(*size) != b.get(*size))
        .map(|size| format!("{size} mm: {} -> {}", a.get(size).unwrap_or(&0), b.get(size).unwrap_or(&0)))
        .collect();
    let hole_places = |nets: &BTreeMap<String, Copper>| nets.values().flat_map(|net| net.vias.iter().map(|via| (via.at, via.drill))).collect::<BTreeSet<_>>();
    let moved = pad_places(boards.before, frame) != pad_places(boards.after, Frame::SAME) || hole_places(&before) != hole_places(&after);
    let drilled = moved || !counts.is_empty();
    report.lines("drill_counts", 8, counts);
    let texts = text_rows(texts(boards.before, frame), texts(boards.after, Frame::SAME));
    gerbers |= !texts.is_empty();
    report.rows("texts", 6, texts);
    let (removed, added) = take(&graphics(boards.before, frame), &graphics(boards.after, Frame::SAME), String::clone);
    if !removed.is_empty() || !added.is_empty() {
        report.lines("graphics", 2, vec![format!("{} board drawings removed, {} added (not the outline)", removed.len(), added.len())]);
        gerbers = true;
    }
    if refilled > 0 {
        report.tail("refilled", format!("{refilled} zone fills differ, with the same settings and outline"));
    }
    if same > 0 {
        report.tail("copper_unchanged", format!("{same} nets"));
    }
    Touched { drills: drilled, gerbers }
}

fn stack(board: &Board) -> BTreeMap<String, String> {
    let mut layers = BTreeMap::new();
    if !board.design.has_stackup {
        return layers;
    }
    for item in &board.design.stackup.items {
        let name = if item.layer.0 >= 0 { layer_name(board, item.layer) } else { format!("dielectric {}", item.dielectric_layer_id) };
        let words: Vec<String> = item
            .sublayers
            .iter()
            .map(|sub| {
                let mut words = vec![format!("{} mm", mm(f64::from(sub.thickness)))];
                if !sub.material.is_empty() {
                    words.push(sub.material.clone());
                }
                if item.item_type == crate::pcb::setup::StackupItemType::Dielectric {
                    words.push(format!("er {} tan {}", sub.epsilon_r, sub.loss_tangent));
                }
                words.join(" ")
            })
            .collect();
        layers.insert(name, format!("{} {}", item.type_name, words.join(" + ")).trim().to_owned());
    }
    layers.insert("finish".into(), board.design.stackup.finish_type.clone());
    layers
}

fn flatten(prefix: &str, value: &Value, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(map) => map.iter().for_each(|(key, value)| flatten(&format!("{prefix} {key}"), value, out)),
        Value::Array(items) => {
            for (at, item) in items.iter().enumerate() {
                let key = item.get("name").or_else(|| item.get("pattern")).and_then(Value::as_str).map_or_else(|| at.to_string(), str::to_owned);
                flatten(&format!("{prefix} {key}"), item, out);
            }
        }
        Value::Null => {}
        other => {
            out.insert(prefix.trim().to_owned(), other.as_str().map_or_else(|| other.to_string(), str::to_owned));
        }
    }
}

fn rules(project: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (name, path) in [("rule", "/board/design_settings/rules"), ("class", "/net_settings/classes"), ("class pattern", "/net_settings/netclass_patterns"), ("class of net", "/net_settings/netclass_assignments"), ("severity", "/board/design_settings/rule_severities")] {
        if let Some(value) = project.pointer(path) {
            flatten(name, value, &mut out);
        }
    }
    out.retain(|key, _| !key.ends_with("_color") && !key.ends_with(" name"));
    out
}

fn differing(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<String> {
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let word = |value: Option<&String>| value.map_or("none", String::as_str).to_owned();
    keys.into_iter().filter(|key| before.get(*key) != after.get(*key)).map(|key| format!("{key}: {} -> {}", word(before.get(key)), word(after.get(key)))).collect()
}

pub(super) fn setup(boards: &Boards, project: [Option<&Value>; 2], report: &mut Report) {
    let mut lines: Vec<String> = setup_changes(boards)
        .iter()
        .flat_map(|change| &change.properties)
        .filter(|property| property.name != "board stackup" && property.name != "title block comments")
        .map(crate::vcs::diff::Property::sentence)
        .collect();
    lines.extend(differing(&stack(boards.before), &stack(boards.after)).into_iter().map(|line| format!("stackup {line}")));
    report.lines("board_setup", 10, lines);
    if let [Some(before), Some(after)] = project {
        report.lines("rules", 10, differing(&rules(before), &rules(after)));
    }
}
