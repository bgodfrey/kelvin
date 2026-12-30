use super::{Frame, SPLIT_MIN_CANVAS_W, State, View, split};
use crate::shell::{frame, tools};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Offset {
    origin: [f64; 2],
    midpoint: [f64; 2],
    center: [f64; 2],
    zoom: f64,
    angle: f64,
    mirror: bool,
    anchor: Option<Target>,
    reveal: [f64; 2],
}

fn pane(s: &State, free: [f32; 4], view: View) -> Option<[f32; 4]> {
    if split::stored_both(s) && free[2] >= SPLIT_MIN_CANVAS_W {
        let halves = split::halves(free, s.split.share);
        Some(halves[usize::from(view == s.split.right)])
    } else {
        (view == s.ui.view).then_some(free)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    center: [f64; 2],
    radius: [f64; 2],
}

fn target(s: &State, view: View) -> Option<Target> {
    if view == View::Board && let Some(tip) = tools::route::head_end(s) {
        return Some(Target { center: [f64::from(tip.x), f64::from(tip.y)], radius: [0.0; 2] });
    }
    let canvas = &s.canvases[view.canvas()];
    let (lo, hi) = s.selection_bounds_in(view).or_else(|| {
        if !canvas.fitted || s.ui.pointer_window.is_some() || tools::any_active(s) {
            return None;
        }
        match view {
            View::Board => s.pcb.as_ref().map(|pcb| pcb.zoom_to_fit_extent()),
            View::Schematic => s.view_extent(view),
            _ => None,
        }
    })?;
    let span = canvas.turn().span([f64::from(hi.x) - f64::from(lo.x), f64::from(hi.y) - f64::from(lo.y)]);
    Some(Target {
        center: [(f64::from(lo.x) + f64::from(hi.x)) * 0.5, (f64::from(lo.y) + f64::from(hi.y)) * 0.5],
        radius: span.map(|size| size * canvas.points_per_nm * 0.5),
    })
}

pub(crate) fn keeping_still(s: &mut State, change: impl FnOnce(&mut State)) {
    let previous = Frame::of(s, s.ui.window_size);
    change(s);
    preserve(s, previous);
}

pub(super) fn follow_the_host(s: &mut State) {
    if crate::embed::on() && !split::active(s) && matches!(s.ui.view, View::Board | View::Schematic) {
        let shown = s.canvases[s.ui.view.canvas()].viewport().map(|side| side as f32);
        let [_, _, width, height] = Frame::of(s, s.ui.window_size).free();
        if shown[0] > 0.0 && shown != [width, height] {
            s.ui.window_size = [s.ui.window_size[0] + shown[0] - width, s.ui.window_size[1] + shown[1] - height];
        }
    }
}

pub(super) fn preserve(s: &mut State, previous: Frame) {
    let old = previous.free();
    let new = Frame::of(s, s.ui.window_size).free();
    if old == new {
        return;
    }
    if split::stored_both(s) && (old[2] >= SPLIT_MIN_CANVAS_W) != split::showing_both(s) {
        for (view, [_, _, width, height]) in split::rects(s, new) {
            if view != View::Board3d {
                s.ui.dock_offsets[view.canvas()] = None;
                let canvas = &mut s.canvases[view.canvas()];
                if canvas.viewport()[0] > 0.0 {
                    canvas.jump_to((canvas.center, canvas.points_per_nm));
                }
                canvas.set_viewport([f64::from(width), f64::from(height)]);
            }
        }
        return;
    }
    for (view, next) in split::rects(s, new) {
        if view == View::Board3d {
            continue;
        }
        let Some(before) = pane(s, old, view) else { continue };
        if before == next || next[2] <= 0.0 || next[3] <= 0.0 {
            continue;
        }
        let index = view.canvas();
        let anchor = target(s, view);
        let canvas = &mut s.canvases[index];
        if canvas.viewport()[0] <= 0.0 {
            continue;
        }
        if canvas.pinned() {
            canvas.set_viewport([f64::from(next[2]), f64::from(next[3])]);
            continue;
        }
        let zoom = canvas.points_per_nm;
        let mirror = canvas.scene.mirror;
        let angle = canvas.rotation_deg;
        let previous = s.ui.dock_offsets[index].take().filter(|last| {
            last.center == canvas.center && last.zoom == zoom && last.angle == angle && last.mirror == mirror && last.anchor == anchor
        });
        let origin = previous.map_or(canvas.center, |last| last.origin);
        let midpoint = previous.map_or_else(|| [0, 1].map(|axis| f64::from(before[axis] + before[axis + 2] * 0.5)), |last| last.midpoint);
        let mut reveal = [0.0; 2];
        let target = anchor.map(|at| (canvas.screen_at(at.center), at.radius));
        let mut moved = [0.0; 2];
        for axis in 0..2 {
            let new_mid = f64::from(next[axis] + next[axis + 2] * 0.5);
            let prior = previous.map_or(0.0, |last| last.reveal[axis]);
            if let Some((point, radius)) = target {
                let current = f64::from(before[axis]) + point[axis];
                let intended = current - prior;
                let min = f64::from(next[axis]);
                let bottom = if axis == 1 { f64::from(frame::ABOVE_PALETTE) } else { 0.0 };
                let max = min + f64::from(next[axis + 2]) - bottom;
                if current >= f64::from(before[axis]) && current <= f64::from(before[axis] + before[axis + 2]) && max > min {
                    let extent = radius[axis];
                    let left = intended - extent < min && (prior != 0.0 || min > f64::from(before[axis]));
                    let right = intended + extent > max && (prior != 0.0 || max + bottom < f64::from(before[axis] + before[axis + 2]));
                    if left || right {
                        let margin = extent + 12.0;
                        let visible = if min + margin <= max - margin { intended.clamp(min + margin, max - margin) } else { (min + max) * 0.5 };
                        reveal[axis] = visible - intended;
                    }
                }
            }
            moved[axis] = new_mid - midpoint[axis] - reveal[axis];
        }
        let [across, down] = canvas.offset_to_world(moved);
        let center = [origin[0] + across, origin[1] + down];
        canvas.jump_to((center, zoom));
        canvas.set_viewport([f64::from(next[2]), f64::from(next[3])]);
        if center != origin || reveal != [0.0; 2] {
            s.ui.dock_offsets[index] = Some(Offset { origin, midpoint, center, zoom, angle, mirror, anchor, reveal });
        }
    }
}
