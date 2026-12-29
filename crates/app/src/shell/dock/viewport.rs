use super::{Frame, SPLIT_MIN_CANVAS_W, State, View, split};
use crate::shell::{frame, tools};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Offset {
    center: [f64; 2],
    zoom: f64,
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

fn target(s: &State, view: View) -> Option<[f64; 2]> {
    if view == View::Board && let Some(tip) = tools::route::head_end(s) {
        return Some([f64::from(tip.x), f64::from(tip.y)]);
    }
    let (lo, hi) = s.selection_bounds_in(view)?;
    Some([(f64::from(lo.x) + f64::from(hi.x)) * 0.5, (f64::from(lo.y) + f64::from(hi.y)) * 0.5])
}

fn fitted_board_shift(s: &State, before: [f32; 4], next: [f32; 4]) -> f64 {
    let canvas = &s.canvases[View::Board.canvas()];
    if !canvas.fitted || s.ui.pointer_window.is_some() || tools::any_active(s) || next[2] >= before[2] {
        return 0.0;
    }
    let Some(pcb) = &s.pcb else { return 0.0 };
    let (lo, hi) = pcb.zoom_to_fit_extent();
    let scale = canvas.points_per_nm * if canvas.scene.mirror { -1.0 } else { 1.0 };
    let x = |edge: i32| f64::from(before[0] + before[2] * 0.5) + (f64::from(edge) - canvas.center[0]) * scale;
    let (a, b) = (x(lo.x), x(hi.x));
    let (left, right) = (a.min(b), a.max(b));
    let edge = f64::from(next[0] + next[2]);
    if left < f64::from(before[0]) || right > f64::from(before[0] + before[2]) || right <= edge {
        return 0.0;
    }
    let spare = f64::from(next[2]) - (right - left);
    if spare >= 0.0 {
        edge - right - (spare * 0.5).min(12.0)
    } else {
        f64::from(next[0] + next[2] * 0.5) - (left + right) * 0.5
    }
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
        let shift = if view == View::Board && anchor.is_none() && previous.inspector == 0.0 && super::checks_open(s) {
            fitted_board_shift(s, before, next)
        } else {
            0.0
        };
        let canvas = &mut s.canvases[index];
        if canvas.viewport()[0] <= 0.0 {
            continue;
        }
        if canvas.pinned() {
            canvas.set_viewport([f64::from(next[2]), f64::from(next[3])]);
            continue;
        }
        let zoom = canvas.points_per_nm;
        let sign = [if canvas.scene.mirror { -1.0 } else { 1.0 }, 1.0];
        let previous = s.ui.dock_offsets[index].take().filter(|last| last.center == canvas.center && last.zoom == zoom);
        let mut center = canvas.center;
        let mut reveal = [shift, 0.0];
        for axis in 0..2 {
            let old_mid = f64::from(before[axis] + before[axis + 2] * 0.5);
            let new_mid = f64::from(next[axis] + next[axis + 2] * 0.5);
            let prior = previous.map_or(0.0, |last| last.reveal[axis]);
            if let Some(at) = anchor {
                let current = old_mid + (at[axis] - center[axis]) * zoom * sign[axis];
                let intended = current - prior;
                let min = f64::from(next[axis]);
                let bottom = if axis == 1 { f64::from(frame::ABOVE_PALETTE) } else { 0.0 };
                let max = min + f64::from(next[axis + 2]) - bottom;
                if current >= f64::from(before[axis]) && current <= f64::from(before[axis] + before[axis + 2]) && max > min {
                    let margin = 12.0_f64.min((max - min) * 0.5);
                    if intended < min || intended > max {
                        reveal[axis] = intended.clamp(min + margin, max - margin) - intended;
                    }
                }
            }
            center[axis] += (new_mid - old_mid + prior - reveal[axis]) * sign[axis] / zoom;
        }
        canvas.jump_to((center, zoom));
        canvas.set_viewport([f64::from(next[2]), f64::from(next[3])]);
        if reveal != [0.0; 2] {
            s.ui.dock_offsets[index] = Some(Offset { center, zoom, reveal });
        }
    }
}
