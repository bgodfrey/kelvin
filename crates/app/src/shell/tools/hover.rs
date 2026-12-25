use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_render::pcb::ItemId as Painted;
use rune::{El, LineCap, Shape, canvas};

use super::{board, per_point, screen, world};
use kelvin_app::canvas::Touch;
use crate::shell::sheets::box_of;
use crate::shell::{SHEET, State, View};
use crate::theme::motion;

const HOVER_PIXELS: f64 = 2.0;
const PAD_POINTS: f32 = 3.0;
const HALO_EXTRA_POINTS: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
enum Key {
    Board(Painted),
    Sheet(Kiid),
}

#[derive(Clone, Debug, PartialEq)]
enum Probe {
    Board(Painted),
    Sheet(Kiid),
}

#[derive(Clone, Debug)]
pub struct Hovered {
    probe: Probe,
    key: Key,
    bounds: (V2, V2),
    segment: Option<(V2, V2, i32)>,
}

fn wanted(s: &State) -> bool {
    s.tools.active.is_none() && s.tools.select.at_rest() && !s.tools.select.panning && s.agents.pending.is_none() && matches!(s.ui.view, View::Board | View::Footprint | View::Schematic)
}

fn area((lo, hi): (V2, V2)) -> f64 {
    f64::from(hi.x - lo.x) * f64::from(hi.y - lo.y)
}

fn board_probe(s: &State, at: V2) -> Option<Painted> {
    let host = board::host(s)?;
    let pixel = per_point(s);
    let (item, ..) = board::under(s, at, HOVER_PIXELS * pixel)
        .into_iter()
        .filter_map(|(handle, distance, bounds)| Some((host.pcb.item_of(handle)?, bounds, distance)))
        .filter(|(item, ..)| !matches!(item, Painted::Zone(_) | Painted::FpZone(..) | Painted::BoardOutline))
        .min_by(|a, b| {
            let rank = |(_, bounds, distance): &(Painted, (V2, V2), f64)| ((distance / pixel) as i64, area(*bounds));
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
    Some(item)
}

fn board_target(s: &State, item: Painted) -> Option<Hovered> {
    let host = board::host(s)?;
    let scene = &s.canvases[host.canvas].scene;
    let owner = match item {
        Painted::FpPad(..) if host.free_pads => None,
        Painted::Footprint(f) | Painted::FpPad(f, _) | Painted::FpDrawing(f, _) | Painted::FpField(f, _) | Painted::FpZone(f, _) | Painted::FpPoint(f, _) if !host.footprint_editor => Some(f),
        _ => None,
    };
    let (key, bounds) = match owner {
        Some(f) => (Painted::Footprint(f), host.pcb.footprint_box(f, true)?),
        None => (item, box_of(scene, host.pcb.handles(item))?),
    };
    let segment = match (item, owner) {
        (Painted::Track(i), None) => match host.board.tracks.get(i) {
            Some(BoardTrack::Track(track)) if track.mid.is_none() => Some((track.start, track.end, track.width)),
            _ => None,
        },
        _ => None,
    };
    Some(Hovered { probe: Probe::Board(item), key: Key::Board(key), bounds, segment })
}

fn sheet_probe(s: &State, at: V2) -> Option<Kiid> {
    let sheets = s.sheets.as_ref()?;
    let scene = &s.canvases[SHEET].scene;
    let pixel = per_point(s);
    let (index, ..) = scene
        .hit_test(at, (HOVER_PIXELS * pixel).round() as i32)
        .into_iter()
        .filter_map(|(handle, distance)| Some((sheets.item_of(handle)?, scene.bounds(handle).map_or(f64::MAX, area), (distance / pixel) as i64)))
        .min_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)))?;
    let item = sheets.items.get(index)?;
    (!sheets.groups.is_group(item.uuid)).then_some(item.uuid)
}

fn sheet_target(s: &State, uuid: Kiid) -> Option<Hovered> {
    let sheets = s.sheets.as_ref()?;
    let scene = &s.canvases[SHEET].scene;
    let item = sheets.items.iter().find(|item| item.uuid == uuid)?;
    let bounds = box_of(scene, item.handles.iter().filter(|h| !sheets.is_background(**h)))?;
    Some(Hovered { probe: Probe::Sheet(uuid), key: Key::Sheet(uuid), bounds, segment: None })
}

fn set(s: &mut State, next: Option<Hovered>) -> bool {
    let same = match (&s.tools.select.hover, &next) {
        (Some(a), Some(b)) => a.key == b.key,
        (None, None) => true,
        _ => false,
    };
    if !same || next.is_some() {
        s.tools.select.hover = next;
    }
    !same
}

pub fn clear(s: &mut State) -> bool {
    set(s, None)
}

pub fn update(s: &mut State, point: [f32; 2]) -> bool {
    if !wanted(s) {
        return clear(s);
    }
    let at = world(s, point);
    let probe = match s.ui.view {
        View::Schematic => sheet_probe(s, at).map(Probe::Sheet),
        _ => board_probe(s, at).map(Probe::Board),
    };
    if probe.as_ref() == s.tools.select.hover.as_ref().map(|h| &h.probe) {
        return false;
    }
    let next = match probe {
        Some(Probe::Sheet(uuid)) => sheet_target(s, uuid),
        Some(Probe::Board(item)) => board_target(s, item),
        None => None,
    };
    if matches!(&next, Some(Hovered { key: Key::Board(Painted::Footprint(_)), .. })) {
        super::courtyard::warm(s);
    }
    set(s, next)
}

pub fn touched(s: &mut State, touch: Touch) -> bool {
    let cleared = clear(s);
    match touch {
        Touch::Zoom => cleared,
        Touch::PanStart | Touch::PanEnd => {
            s.tools.select.panning = touch == Touch::PanStart;
            true
        }
    }
}

pub fn overlay(s: &State) -> Option<El> {
    let hovered = s.tools.select.hover.as_ref()?;
    let c = &s.theme.c;
    let shape = match hovered.segment {
        Some((a, b, width)) => {
            let line = (f64::from(width) / per_point(s)) as f32 + HALO_EXTRA_POINTS;
            Shape::new().line(screen(s, a), screen(s, b), line, LineCap::Round, c.accent.alpha(0.42))
        }
        None => {
            let (lo, hi) = (screen(s, hovered.bounds.0), screen(s, hovered.bounds.1));
            let (x0, x1) = (lo[0].min(hi[0]) - PAD_POINTS, lo[0].max(hi[0]) + PAD_POINTS);
            let (y0, y1) = (lo[1].min(hi[1]) - PAD_POINTS, lo[1].max(hi[1]) + PAD_POINTS);
            Shape::new().stroke_with(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], true, 1.5, LineCap::Butt, c.accent.alpha(0.8))
        }
    };
    Some(canvas(shape).key("hover").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once()))
}
