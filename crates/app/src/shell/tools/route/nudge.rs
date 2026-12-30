use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::expr::item::ItemId;
use serde_json::json;

use crate::shell::{State, View, feedback::Kind, tools};

pub(in crate::shell) fn unavailable(s: &State) -> Option<&'static str> {
    if !matches!(s.ui.view, View::Board | View::Schematic) || s.engine.is_none() || s.shown_selection().is_empty() {
        return Some("Select a part to nudge.");
    }
    if s.agents.pending.is_some() || s.native.running() || s.tools.active.is_some() || !s.tools.select.at_rest() || s.tools.select.panning {
        return Some("Finish the current action first.");
    }
    if s.grid() <= 0 {
        return Some("Choose a grid interval first.");
    }
    None
}

pub(in crate::shell) fn run(s: &mut State, dx: i8, dy: i8, fine: bool) {
    if let Some(reason) = unavailable(s) {
        return s.say(Kind::Refusal { near: None }, "Can't nudge", reason);
    }
    if s.refused_while_autorouting() {
        return;
    }
    let editor = tools::editor(s);
    let moving = editor.moving(s);
    if moving.locked > 0 || moving.ids.is_empty() {
        let reason = if moving.locked > 0 { "Unlock the selected parts first." } else { "Select a movable part first." };
        return s.say(Kind::Refusal { near: None }, "Nothing moved", reason);
    }
    let nm = editor.nm_per_iu() as i64;
    let unit = nm * if fine { 10 } else { 1 };
    let step = ((s.grid() + unit / 2) / unit).max(1) as i32;
    let [dx, dy] = s.canvases[editor.canvas()].grid_direction(dx, dy);
    let delta = editor.mirror(s, V2::new(i32::from(dx) * step, i32::from(dy) * step));
    let ids: Vec<_> = moving.ids.iter().map(Kiid::to_string).collect();
    if s.ui.view == View::Board {
        let Some(engine) = s.engine.as_ref() else { return };
        let kinds: Vec<_> = moving.ids.iter().map(|id| engine.board_item(id)).collect();
        if kinds.iter().all(|id| matches!(id, Some(ItemId::Footprint(_)))) {
            let Some(ItemId::Footprint(i)) = kinds[0] else { return };
            let board = engine.design().pcb();
            let first = &board.footprints[i as usize];
            let at = first.pos;
            let layer = board.layer_name(first.layer);
            return drag(s, &moving.ids, &layer, at, delta);
        }
        if kinds.iter().any(|id| !matches!(id, Some(ItemId::Drawing(_) | ItemId::Field { .. } | ItemId::Point(_)))) {
            return s.say(Kind::Refusal { near: None }, "Nothing moved", "Select footprints together or use Drag to move copper.");
        }
    }
    let command = if s.ui.view == View::Schematic { "item.drag" } else { "item.move" };
    s.run_command(command, json!({ "ids": ids, "dx": i64::from(delta.x) * nm, "dy": i64::from(delta.y) * nm }));
}

fn drag(s: &mut State, ids: &[Kiid], layer: &str, from: V2, delta: V2) {
    let Some(engine) = s.engine.as_mut() else { return };
    let (Some(x), Some(y)) = (from.x.checked_add(delta.x), from.y.checked_add(delta.y)) else {
        return s.say(Kind::Refusal { near: None }, "Nothing moved", "The step is outside the board coordinate range.");
    };
    let items: Vec<_> = ids.iter().map(Kiid::to_string).collect();
    let start = json!({ "at": [from.x, from.y], "items": items, "layer": layer, "mode": s.tools.router_mode.name() });
    if let Err(error) = engine.route_step("route.drag", &start) {
        let reason = s.command_error_words("route.drag", &error);
        return s.say(Kind::Refusal { near: None }, "Nothing moved", reason);
    }
    let target = json!({ "at": [x,y] });
    let result = engine.route_step("route.move", &target).and_then(|preview| {
        let moved = engine.route_moved_parts();
        if preview.note.is_some() || moved.len() != ids.len() || !moved.iter().all(|(id, by)| ids.contains(id) && *by == delta) {
            return Ok(preview);
        }
        engine.route_step("route.drag_fix", &target)
    });
    if let Ok(step) = &result
        && let Some(applied) = &step.applied
    {
        s.refresh_after(&applied.diff);
        s.refill_after_route();
        return;
    }
    let cancelled = engine.route_step("route.cancel", &json!({}));
    let reason = match (result, cancelled) {
        (Err(error), _) | (_, Err(error)) => s.command_error_words("route.drag", &error),
        (Ok(step), _) => step.note.unwrap_or_else(|| "The tracks couldn't follow the full step. Use Drag to preview a different path.".to_owned()),
    };
    s.say(Kind::Refusal { near: None }, "Nothing moved", reason);
}
