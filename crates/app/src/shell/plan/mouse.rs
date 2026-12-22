// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_tool.cpp (EditPlan, dragItems,
// collectPoints): the mouse in the plan view.

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::plan::Hit;
use rune::{Drag, Mods, Phase};

use super::{Draft, Grab, actions, draw, edit, go_to_layer, look, plan, questions, view, view_mut};
use crate::shell::tools::board::mirror;
use crate::shell::tools::select::DRAG_SLOP;
use crate::shell::{BOARD, State};

pub(super) fn board_at(s: &State, point: [f32; 2]) -> V2 {
    let [x, y] = s.canvases[BOARD].world_at(point.map(f64::from));
    mirror(s, V2::new(x.round() as i32, y.round() as i32))
}

fn hit(s: &State, at: V2) -> Option<Hit> {
    plan(s)?.hit(at, &look::layer_name(s), &view(s)?.selected, 1.0 / s.canvases[BOARD].points_per_nm)
}

fn panel_at(s: &State, [x, y]: [f32; 2]) -> Option<String> {
    let look = look::look(s)?;
    let on = |panel: &draw::Panel| x >= panel.at[0] && x <= panel.at[0] + panel.size[0] && y >= panel.at[1] && y <= panel.at[1] + panel.size[1];
    draw::panels(s, &look).into_iter().find(on).map(|panel| panel.layer)
}

fn click(s: &mut State, point: [f32; 2], shift: bool) {
    if let Some(layer) = panel_at(s, point) {
        go_to_layer(s, &layer);
        return;
    }
    let at = board_at(s, point);
    let mut id = hit(s, at).map(|hit| hit.id);
    if id.is_none() && let (Some(plan), Some(view)) = (plan(s), view(s)) {
        let other = plan.hit_other_layer(at, &look::layer_name(s), &view.selected, 1.0 / s.canvases[BOARD].points_per_nm);
        id = other.filter(|(_, layer)| go_to_layer(s, layer)).map(|(id, _)| id);
    }
    let Some(view) = view_mut(s) else { return };
    if !shift {
        view.selected.clear();
    }
    if let Some(id) = id && !(shift && view.selected.remove(&id)) {
        view.selected.insert(id);
    }
}

fn add_corner(s: &mut State, point: [f32; 2]) {
    let at = board_at(s, point);
    let Some((id, before)) = hit(s, at).zip(plan(s)).and_then(|(hit, plan)| Some((hit.id.clone(), plan.new_corner_at(&hit.id, at)?))) else { return };
    edit(s, "Add Corridor Vertex", "reshape", vec![id.clone()], |plan| plan.add_corner(&id, before, at));
    if let Some(view) = view_mut(s) {
        view.selected = [id].into();
    }
}

fn grab(s: &mut State, d: &Drag, shift: bool) {
    let from = board_at(s, [d.start_x, d.start_y]);
    let (Some(hit), Some(plan)) = (hit(s, from), plan(s)) else { return };
    let Some(view) = view_mut(s) else { return };
    if !view.selected.contains(&hit.id) {
        if !shift {
            view.selected.clear();
        }
        view.selected.insert(hit.id.clone());
    }
    view.grab = Some(Grab { hit, from, by: V2::ZERO, preview: (*plan).clone() });
}

fn pull(s: &mut State, point: [f32; 2]) {
    let at = board_at(s, point);
    let Some(plan) = plan(s) else { return };
    let Some(view) = view_mut(s) else { return };
    let Some(grab) = view.grab.as_mut() else { return };
    grab.by = at - grab.from;
    grab.preview = (*plan).clone();
    match grab.hit.corner {
        Some(corner) => grab.preview.shift_corner(&grab.hit.id, corner, grab.by),
        None => grab.preview.shift_items(&view.selected, grab.by),
    }
}

fn drop(s: &mut State) {
    let Some(view) = view_mut(s) else { return };
    let selected = view.selected.clone();
    let Some(Grab { hit, by, .. }) = view.grab.take().filter(|grab| grab.by != V2::ZERO) else { return };
    let items = selected.iter().cloned().collect();
    match hit.corner {
        Some(corner) => edit(s, "Reshape Plan Item", "reshape", items, |plan| plan.move_corner(&hit.id, corner, by)),
        None => edit(s, "Move Plan Items", "move", items, |plan| plan.move_items(&selected, by)),
    }
}

fn drawn(s: &mut State, point: [f32; 2], last: bool) {
    let at = board_at(s, point);
    let Some(draft) = view_mut(s).and_then(|view| view.draft.as_mut()) else { return };
    if draft.points.last() != Some(&at) {
        draft.points.push(at);
    }
    if last {
        finish(s);
    }
}

pub fn end_drawing(s: &mut State) -> bool {
    let drawing = view(s).is_some_and(|view| view.draft.is_some());
    finish(s);
    drawing
}

fn finish(s: &mut State) {
    let Some(Draft { plane, points, .. }) = view_mut(s).and_then(|view| view.draft.take()) else { return };
    if points.len() >= if plane { 3 } else { 2 } {
        if plane { questions::plane_net(s, points) } else { questions::corridor_group(s, points) }
    }
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    let point = [d.x, d.y];
    let far = d.dx.hypot(d.dy) > DRAG_SLOP;
    let drawing = view(s).is_some_and(|view| view.draft.is_some());
    let held = view(s).is_some_and(|view| view.grab.is_some());
    match d.phase {
        Phase::Move if !drawing && far => {
            if !held {
                grab(s, d, mods.shift);
            }
            pull(s, point);
        }
        Phase::Up if d.cancelled() => {
            if let Some(view) = view_mut(s) {
                view.grab = None;
            }
        }
        Phase::Up if held => drop(s),
        Phase::Up if drawing => drawn(s, point, d.clicks >= 2),
        Phase::Up if !far && d.clicks == 2 => add_corner(s, point),
        Phase::Up if !far => click(s, point, mods.shift),
        _ => {}
    }
}

pub fn moved(s: &mut State, point: [f32; 2]) -> bool {
    let at = board_at(s, point);
    let hovered = hit(s, at).map(|hit| hit.id);
    let Some(view) = view_mut(s) else { return false };
    if let Some(draft) = view.draft.as_mut() {
        draft.to = Some(at);
        return true;
    }
    let changed = view.hovered != hovered;
    view.hovered = hovered;
    changed
}

pub fn secondary(s: &mut State, local: [f32; 2], window: [f32; 2]) {
    if view(s).is_some_and(|view| view.draft.is_some()) {
        return finish(s);
    }
    let hit = hit(s, board_at(s, local));
    if let (Some(hit), Some(view)) = (hit, view_mut(s)) && !view.selected.contains(&hit.id) {
        view.selected = [hit.id].into();
    }
    actions::menu(s, window);
}

pub fn cancel(s: &mut State) {
    let Some(view) = view_mut(s) else { return };
    if view.grab.take().is_some() || view.draft.take().is_some() {
        return;
    }
    if view.selected.is_empty() {
        s.tools.active = None;
    } else {
        view.selected.clear();
    }
}

pub fn status(s: &State) -> String {
    let drawing = view(s).and_then(|view| view.draft.as_ref());
    match drawing {
        Some(draft) if draft.plane => "Draw Plane Region \u{b7} click the corners, double click ends \u{b7} Esc cancels",
        Some(_) => "Draw Corridor \u{b7} click its path, double click ends \u{b7} Esc cancels",
        None => "Routing Plan View \u{b7} A accepts, R rejects, L locks, N adds a note, right click for more \u{b7} Esc ends",
    }
    .to_owned()
}
