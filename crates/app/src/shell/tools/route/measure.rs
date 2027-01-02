use std::collections::{HashMap, HashSet};

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::item_polygons::pad_effective_polygon;
use kelvin_engine::geom::shape_arc::ShapeArc;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item_bbox::pad_bbox;
use kelvin_engine::pcb::track::{BoardTrack, Track};
use kelvin_engine::router::pns_kicad_iface::PreviewShape;
use kelvin_engine::libeval::units::{EdaUnits, PCB_IU_SCALE};
use kelvin_engine::properties::units::to_user_unit;

use super::*;
use crate::shell::chrome::{Cut, surface};
use crate::theme::{motion, space, step, text as ty};

struct Run {
    points: Vec<V2>,
    layer: i32,
    net: i32,
    id: Option<Kiid>,
}

fn length(points: &[V2]) -> f64 {
    points.windows(2).map(|w| (f64::from(w[1].x) - f64::from(w[0].x)).hypot(f64::from(w[1].y) - f64::from(w[0].y))).sum()
}

struct Path {
    runs: Vec<usize>,
    ends: Vec<(V2, i32, i32)>,
    simple: bool,
}

fn paths(runs: &[Run]) -> Vec<Path> {
    let mut at: HashMap<(V2, i32, i32), Vec<usize>> = HashMap::new();
    for (k, run) in runs.iter().enumerate() {
        for end in [run.points[0], run.points[run.points.len() - 1]] {
            at.entry((end, run.layer, run.net)).or_default().push(k);
        }
    }
    let mut seen = vec![false; runs.len()];
    let mut out = Vec::new();
    for first in 0..runs.len() {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let mut path = Path { runs: vec![first], ends: Vec::new(), simple: true };
        let mut next = 0;
        while let Some(&k) = path.runs.get(next) {
            next += 1;
            let run = &runs[k];
            for end in [run.points[0], run.points[run.points.len() - 1]] {
                let joined = &at[&(end, run.layer, run.net)];
                path.simple &= joined.len() <= 2;
                if joined.len() == 1 {
                    path.ends.push((end, run.layer, run.net));
                }
                for &other in joined {
                    if !std::mem::replace(&mut seen[other], true) {
                        path.runs.push(other);
                    }
                }
            }
        }
        out.push(path);
    }
    out
}

pub(super) fn points_of(track: &Track, max_error: i32) -> Vec<V2> {
    match track.mid {
        Some(mid) => ShapeArc::new(track.start, mid, track.end, track.width).convert_to_polyline(max_error, None).cpoints().to_vec(),
        None => vec![track.start, track.end],
    }
}

fn number(units: EdaUnits, nm: f64, signed: bool) -> String {
    let (unit, name, places) = match units {
        EdaUnits::Mils => (EdaUnits::Mils, "mil", 1),
        EdaUnits::Inch => (EdaUnits::Inch, "in", 3),
        _ => (EdaUnits::Mm, "mm", 2),
    };
    let scale = 10f64.powi(places);
    let mut value = (to_user_unit(&PCB_IU_SCALE, unit, nm) * scale).round() / scale;
    if value == 0.0 {
        value = 0.0;
    }
    let places = places as usize;
    if signed { format!("{value:+.places$} {name}") } else { format!("{value:.places$} {name}") }
}

struct Change {
    old: Vec<Run>,
    new: Vec<Run>,
}

impl Change {
    fn of(engine: &Engine, board: &Board, preview: &Preview) -> Change {
        let old = preview.hidden
            .iter()
            .filter_map(|id| {
                let ItemId::Track(index) = engine.board_item(id)? else { return None };
                let BoardTrack::Track(t) = board.tracks.get(index as usize)? else { return None };
                let points = points_of(t, board.design.max_error);
                (points.len() >= 2).then_some(Run { points, layer: i32::from(t.layer.0), net: t.net, id: Some(t.uuid) })
            })
            .collect();
        let new = preview.items
            .iter()
            .filter_map(|item| match &item.shape {
                PreviewShape::Chain { points, .. } if points.len() > 1 && !item.collision => Some(Run { points: points.clone(), layer: i32::from(item.layer.0), net: item.net, id: None }),
                _ => None,
            })
            .collect();
        Change { old, new }
    }
}

fn readout(change: &Change, dragged: &[Kiid], net_name: impl Fn(i32) -> String, units: EdaUnits) -> Option<String> {
    let (old, new) = (paths(&change.old), paths(&change.new));
    let total = |runs: &[Run], path: &Path| path.runs.iter().map(|&k| length(&runs[k].points)).sum::<f64>();
    let matches: Vec<Vec<usize>> = old.iter().map(|path| {
        new.iter().enumerate().filter_map(|(index, other)| other.ends.iter().any(|end| path.ends.contains(end)).then_some(index)).collect()
    }).collect();
    let changed: Vec<usize> = (0..old.len())
        .filter(|&k| {
            if !dragged.is_empty() {
                return old[k].runs.iter().any(|&r| change.old[r].id.is_some_and(|id| dragged.contains(&id)));
            }
            let [index] = matches[k][..] else { return true };
            let after = &new[index];
            (total(&change.new, after) - total(&change.old, &old[k])).abs() > 1.0
                || after.ends.len() != old[k].ends.len()
                || old[k].ends.iter().any(|end| !after.ends.contains(end))
        })
        .collect();
    match changed[..] {
        [] => None,
        [k] if old[k].simple && matches[k].len() == 1 && new[matches[k][0]].simple && matches.iter().flatten().filter(|&&index| index == matches[k][0]).count() == 1 => {
            let (before, after) = (total(&change.old, &old[k]), total(&change.new, &new[matches[k][0]]));
            let name = net_name(change.old[old[k].runs[0]].net);
            let name = if name.is_empty() { "Track".to_owned() } else { name };
            Some(format!("{name}  {}  {}", number(units, after, false), number(units, after - before, true)))
        }
        [k] if !old[k].simple => Some("Branched track".to_owned()),
        [_] => Some("Track geometry changed".to_owned()),
        _ => Some(format!("{} tracks change", changed.len())),
    }
}

pub(in crate::shell::tools) struct Contact {
    track: Kiid,
    layer: i32,
    net: i32,
    end: V2,
    face: ShapePolySet,
}

pub(in crate::shell::tools) fn contacts(board: &Board, moving: &HashSet<Kiid>) -> Vec<Contact> {
    let max_error = board.design.max_error;
    let mut pads = HashMap::new();
    for footprint in board.footprints.iter().filter(|f| moving.contains(&f.uuid)) {
        for pad in footprint.pads.iter().filter(|pad| pad.net > 0) {
            pads.entry(pad.net).or_insert_with(Vec::new).push((pad, pad_bbox(pad, max_error)));
        }
    }
    let mut found = Vec::new();
    if pads.is_empty() {
        return found;
    }
    for item in &board.tracks {
        let BoardTrack::Track(track) = item else { continue };
        if moving.contains(&track.uuid) {
            continue;
        }
        let Some(on_net) = pads.get(&track.net) else { continue };
        for (pad, bounds) in on_net {
            if !pad.padstack.layer_set.contains(track.layer) {
                continue;
            }
            for end in [track.start, track.end].into_iter().filter(|&p| bounds.contains(p)) {
                let face = pad_effective_polygon(pad, track.layer, max_error, ErrorLoc::Inside);
                if face.contains(end, -1, 0, false) {
                    found.push(Contact { track: track.uuid, layer: i32::from(track.layer.0), net: track.net, end, face });
                }
            }
        }
    }
    found
}

fn stranded(board: &Board, r: &Route, change: &Change, offset: V2) -> usize {
    if offset == V2::ZERO || r.drag_footprints.is_empty() {
        return 0;
    }
    let contacts = r.contacts.get_or_init(|| contacts(board, &r.drag_footprints.iter().copied().collect()));
    let hidden: HashSet<Kiid> = change.old.iter().filter_map(|run| run.id).collect();
    let mut remaining: Vec<_> = change.new.iter().flat_map(|run| {
        [run.points[0], run.points[run.points.len() - 1]].map(|pt| (run.net, run.layer, pt))
    }).collect();
    contacts.iter().filter(|link| {
        let touches = |pt| link.face.contains(pt - offset, -1, 0, false);
        if !hidden.contains(&link.track) {
            return !touches(link.end);
        }
        let Some(at) = remaining.iter().position(|&(net, layer, pt)| net == link.net && layer == link.layer && touches(pt)) else { return true };
        remaining.swap_remove(at);
        false
    }).count()
}

pub(in crate::shell::tools) fn card(s: &State, r: &Route) -> Option<El> {
    let board = s.board()?;
    let engine = s.engine.as_ref()?;
    let (cursor, _) = r.cursor?;
    let change = Change::of(engine, board, &r.preview);
    let dragged: &[Kiid] = if r.drag_footprints.is_empty() { &r.drag_ids } else { &[] };
    let words = readout(&change, dragged, |net| board.net_name(net).to_owned(), super::super::measure::units(s));
    let left = stranded(board, r, &change, engine.route_part_offset().unwrap_or_default());
    let warning = match left {
        0 => None,
        1 => Some("1 end stays behind".to_owned()),
        n => Some(format!("{n} ends stay behind")),
    };
    let title = words.as_deref().or(warning.as_deref())?;
    let detail = warning.as_deref().filter(|_| words.is_some());
    let spoken = detail.map_or_else(|| title.to_owned(), |note| format!("{title}. {note}"));
    let viewport = super::super::canvas(s).viewport();
    let count = title.chars().count().max(detail.unwrap_or_default().chars().count());
    let width = (count as f32 * 7.0 + 22.0).min((viewport[0] as f32 - 16.0).max(1.0));
    let height = if detail.is_some() { 50.0 } else { 30.0 };
    let point = s.ui.pointer.unwrap_or_else(|| screen(s, cursor));
    let [x, y] = super::super::hint::place(s, point, [width, height], viewport);
    let c = &s.theme.c;
    Some(surface(c).key("drag-copper").role("status").label(spoken)
        .pin(Some(x.round()), Some(y.round()), None, None)
        .max_w(width).px(space::ROW_PAD).py(step::S1H)
        .transition(motion::at_once()).instant_changes()
        .child(rune::col()
            .child(Cut::Head.text(title).font(ty::LABEL_STRONG.features("'tnum' 1")).color(if words.is_some() { c.ink } else { c.warning }).max_lines(1))
            .children(detail.map(|note| rune::text(note).font(ty::LABEL).color(c.warning)))))
}
