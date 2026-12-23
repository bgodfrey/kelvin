// Port of KiCad 10.0.8 pcbnew/drc/drc_interactive_courtyard_clearance.cpp (UpdateConflicts: the courtyards in conflict are
// shaded while footprints move) and of the LAYER_CONFLICTS_SHADOW part of pcbnew/pcb_painter.cpp, over the engine query
// pcb.courtyard_conflicts.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kelvin_engine::core::Conflict;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::settings::layer_ids::LAYER_CONFLICTS_SHADOW;
use rune::{El, LineCap, Shape, Tx, canvas};

use super::super::{BOARD, State, View};
use super::measure::{dimension_label, units};
use super::{editor, screen};

#[derive(Default)]
pub struct Build {
    wanted: Cell<bool>,
    landed: Arc<AtomicBool>,
}

fn conflicts_of(s: &State, ids: &[Kiid], offset: (i64, i64), highlight_moved: bool) -> Vec<Conflict> {
    if s.ui.view != View::Board || !s.ui.pcbnew.editing_show_courtyard_collisions {
        return Vec::new();
    }
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let Some((_, board)) = engine.design().board.as_ref() else { return Vec::new() };
    let footprints: Vec<Kiid> = ids.iter().filter(|id| board.footprints.iter().any(|footprint| footprint.uuid == **id)).copied().collect();
    if footprints.is_empty() {
        return Vec::new();
    }
    let (landed, waker) = (s.tools.courtyards.landed.clone(), s.waker.clone());
    let built = move || {
        landed.store(true, Ordering::Release);
        if let Some(waker) = waker {
            waker();
        }
    };
    let found = engine.courtyard_conflicts_without_waiting(&footprints, V2::new(offset.0 as i32, offset.1 as i32), highlight_moved, built);
    s.tools.courtyards.wanted.set(found.is_none());
    let Some(Ok(conflicts)) = found else { return Vec::new() };
    conflicts
}

pub fn shades(s: &State, ids: &[Kiid], offset: (i64, i64), highlight_moved: bool) -> Vec<Vec<V2>> {
    conflicts_of(s, ids, offset, highlight_moved).into_iter().flat_map(|conflict| conflict.outlines).collect()
}

fn outline_box(outlines: &[Vec<V2>]) -> Option<(V2, V2)> {
    let (mut lo, mut hi) = (V2::new(i32::MAX, i32::MAX), V2::new(i32::MIN, i32::MIN));
    for outline in outlines {
        for point in outline {
            lo.x = lo.x.min(point.x);
            lo.y = lo.y.min(point.y);
            hi.x = hi.x.max(point.x);
            hi.y = hi.y.max(point.y);
        }
    }
    (hi.x >= lo.x && hi.y >= lo.y).then_some((lo, hi))
}

fn push_out(moved: (V2, V2), other: (V2, V2)) -> Option<(i64, &'static str)> {
    let (mlo, mhi) = moved;
    let (olo, ohi) = other;
    let candidates = [
        (i64::from(ohi.x) - i64::from(mlo.x), "right"),
        (i64::from(mhi.x) - i64::from(olo.x), "left"),
        (i64::from(ohi.y) - i64::from(mlo.y), "down"),
        (i64::from(mhi.y) - i64::from(olo.y), "up"),
    ];
    candidates.into_iter().filter(|(distance, _)| *distance > 0).min_by_key(|(distance, _)| *distance)
}

fn label_of(s: &State, conflicts: &[Conflict], ids: &[Kiid]) -> Option<String> {
    let moved = conflicts.iter().find(|conflict| ids.contains(&conflict.item))?;
    let other_conflict = conflicts.iter().find(|conflict| !ids.contains(&conflict.item))?;
    let (distance, dir) = push_out(outline_box(&moved.outlines)?, outline_box(&other_conflict.outlines)?)?;
    let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
    let other = board.footprints.iter().find(|footprint| footprint.uuid == other_conflict.item)?;
    let reference = other.reference();
    let name = if reference.is_empty() { "another footprint".to_owned() } else { reference.to_owned() };
    let shown = dimension_label("", distance as f64 * editor(s).nm_per_iu(), units(s), true);
    Some(format!("Overlapping {name} courtyard by {shown} \u{2014} move {dir} to clear"))
}

pub fn shades_and_label(s: &State, ids: &[Kiid], offset: (i64, i64), highlight_moved: bool) -> (Vec<Vec<V2>>, Option<String>) {
    let conflicts = conflicts_of(s, ids, offset, highlight_moved);
    let label = label_of(s, &conflicts, ids);
    (conflicts.into_iter().flat_map(|conflict| conflict.outlines).collect(), label)
}

pub fn warm(s: &State) {
    if s.ui.view == View::Board && s.ui.pcbnew.editing_show_courtyard_collisions
        && let Some(engine) = s.engine.as_ref()
    {
        engine.warm_courtyards();
    }
}

pub fn take_courtyards(s: &mut State) -> bool {
    if !s.tools.courtyards.landed.swap(false, Ordering::AcqRel) || !s.tools.courtyards.wanted.get() {
        return false;
    }
    super::edit::refresh_shades(s);
    super::route::reshade(s);
    true
}

fn hatch_runs(mut shape: Shape, outlines: &[Vec<[f32; 2]>], lo: [f32; 2], hi: [f32; 2], color: rune::Color) -> Shape {
    let mut y = lo[1] + 4.0;
    while y < hi[1] {
        let mut events: Vec<(f32, i32)> = Vec::new();
        for pts in outlines {
            let mut crossings: Vec<f32> = Vec::new();
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a[1] > y) != (b[1] > y) {
                    crossings.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
            }
            crossings.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in crossings.chunks_exact(2) {
                events.push((pair[0].clamp(lo[0], hi[0]), 1));
                events.push((pair[1].clamp(lo[0], hi[0]), -1));
            }
        }
        events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let (mut coverage, mut start) = (0i32, None::<f32>);
        for (x, delta) in events {
            let before = coverage;
            coverage += delta;
            if before < 2 && coverage >= 2 {
                start = Some(x);
            } else if before >= 2 && coverage < 2 && let Some(a) = start.take() {
                shape = shape.line([a, y], [x, y], 1.0, LineCap::Round, color);
            }
        }
        if let Some(a) = start {
            shape = shape.line([a, y], [hi[0], y], 1.0, LineCap::Round, color);
        }
        y += 8.0;
    }
    shape
}

pub fn overlay(s: &State, shades: &[Vec<V2>]) -> Vec<El> {
    let Some(color) = s.element_color(LAYER_CONFLICTS_SHADOW).filter(|_| !shades.is_empty()) else { return Vec::new() };
    let fill = rune::Color { a: 0.1, ..color };
    let ink = rune::Color { a: 0.95, ..color };
    let mut shape = Shape::new();
    let mut outlines: Vec<Vec<[f32; 2]>> = Vec::new();
    for outline in shades {
        if outline.len() < 3 {
            continue;
        }
        let pts: Vec<[f32; 2]> = outline.iter().map(|&point| screen(s, editor(s).mirror(s, point))).collect();
        shape = shape.fill(pts.clone(), fill);
        shape = super::draw_marks::dashed(shape, &pts, true, 1.5, ink);
        outlines.push(pts);
    }
    if outlines.len() >= 2 {
        let viewport = s.canvases[BOARD].viewport();
        let (mut lo, mut hi) = ([f32::MAX, f32::MAX], [f32::MIN, f32::MIN]);
        for pts in &outlines {
            for p in pts {
                lo[0] = lo[0].min(p[0]);
                lo[1] = lo[1].min(p[1]);
                hi[0] = hi[0].max(p[0]);
                hi[1] = hi[1].max(p[1]);
            }
        }
        let lo = [lo[0].max(0.0), lo[1].max(0.0)];
        let hi = [hi[0].min(viewport[0] as f32), hi[1].min(viewport[1] as f32)];
        if hi[0] > lo[0] && hi[1] > lo[1] {
            shape = hatch_runs(shape, &outlines, lo, hi, ink);
        }
    }
    vec![canvas(shape).key("courtyard-conflicts").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))]
}

pub fn conflicting_pair(s: &State) -> Option<(Kiid, V2, V2)> {
    let engine = s.engine.as_ref()?;
    let footprints = &engine.design().pcb().footprints;
    let conflicts = |moving: Kiid, offset: V2| engine.courtyard_conflicts(&[moving], offset, false).is_ok_and(|found| !found.is_empty());
    let candidates: Vec<_> = footprints.iter().take(12).collect();
    candidates.iter().find_map(|a| candidates.iter().find(|b| a.uuid != b.uuid && conflicts(a.uuid, b.pos - a.pos)).map(|b| (a.uuid, a.pos, b.pos)))
}

pub fn scene(s: &mut State) {
    s.ui.view = View::Board;
    let Some((moving, from, onto)) = conflicting_pair(s) else { return };
    s.set_selection(std::iter::once(moving).collect());
    let reach = f64::from((onto.x - from.x).abs().max((onto.y - from.y).abs()).max(6_000_000));
    s.canvases[BOARD].jump_to(([f64::from(from.x + onto.x) / 2.0, f64::from(from.y + onto.y) / 2.0], 300.0 / reach));
    s.ui.pointer = Some(screen(s, from));
    super::start_move(s);
    let target = screen(s, onto);
    super::moved(s, target, &mut Tx::default());
}
