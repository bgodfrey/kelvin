use kelvin_engine::action::grid_helper::GridHelperGrids;

use super::{Active, Mods, State, V2, Value, at, grid, json, route, world};

pub(super) fn snapped(s: &mut State, point: [f32; 2], mods: Mods) -> Option<V2> {
    let mut snapper = route(s).map(|r| r.snapper.clone()).unwrap_or_default();
    let kind = if route(s).is_some_and(|r| r.placing_via) { GridHelperGrids::Vias } else { GridHelperGrids::Wires };
    let (cursor, anchor) = grid::best_snap_on(s, world(s, point), mods, &mut snapper, &|_| true, kind);
    let r = route(s)?;
    r.snapper = snapper;
    r.cursor = Some((cursor, anchor));
    r.moved = r.dragging;
    Some(cursor)
}

pub(super) fn pointer_args(s: &State, cursor: V2, point: [f32; 2], mods: Mods) -> Value {
    let mut args = json!({ "at": at(s, cursor) });
    if s.tour.is_none() && matches!(&s.tools.active, Some(Active::Route(r)) if !r.dragging) {
        if mods.shift {
            args["snap"] = json!(false);
        } else {
            args["mouse"] = at(s, world(s, point));
        }
    }
    args
}

pub(super) fn move_args(mut args: Value, mods: Mods) -> Value {
    args["push_parts"] = json!(mods.alt);
    args
}

pub(super) fn drag_fix_args(at: Value, mods: Mods) -> Value {
    json!({ "at": at, "commit_anyway": mods.cmd })
}
