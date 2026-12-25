use kelvin_engine::router::pns_kicad_iface::Preview;
use serde_json::json;

use super::super::super::State;
use super::super::Active;
use super::loan::{lent, send};
use super::{route, shown, step};

pub(super) fn is_shown(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Route(r)) if r.routing && !r.dragging && !r.ghost.items.is_empty())
}

pub(super) fn seek(s: &mut State) {
    let wanted = |r: &mut super::Route| r.routing && !r.diff_pair && r.replay_at.is_none() && r.waiting.is_empty() && r.pending.is_none() && r.closing.is_none() && !r.sought && r.ghost.items.is_empty();
    if lent(s) || s.tour.is_some() || !route(s).is_some_and(wanted) {
        return;
    }
    let dragging = route(s).is_some_and(|r| r.dragging);
    let Some(waker) = s.waker.clone().filter(|_| !s.loads_wait) else {
        show_now(s, dragging);
        return;
    };
    let Some(engine) = s.engine.as_mut() else { return };
    let unfinished = engine.route_unfinished();
    if dragging && !unfinished {
        return;
    }
    let Some(loan) = engine.lend_route_tool() else { return };
    send(s, waker, (loan, vec![(if unfinished { "route.settle" } else { "route.ghost" }, json!({}))]));
    if let Some(r) = route(s) {
        (r.seeking, r.sought) = (!unfinished, dragging || !unfinished);
    }
}

pub(super) fn take(s: &mut State) {
    let lends = s.waker.is_some() && !s.loads_wait && route(s).is_some_and(|r| !r.looping);
    let loan = s.engine.as_mut().filter(|_| lends).and_then(|engine| engine.lend_route_tool());
    let (Some(loan), Some(waker)) = (loan, s.waker.clone()) else {
        step(s, "route.take_ghost", json!({}));
        return;
    };
    let now = s.ui.now;
    send(s, waker, (loan, vec![("route.take_ghost", json!({}))]));
    if let Some(r) = route(s) {
        (r.closing, r.sent_at) = (Some("route.take_ghost"), now);
    }
}

fn show_now(s: &mut State, dragging: bool) {
    let Some(engine) = s.engine.as_mut() else { return };
    if engine.route_unfinished() {
        let settled = engine.route_step("route.settle", &json!({}));
        let preview = engine.route_preview().unwrap_or_default();
        let generation = engine.route_generation();
        if let Some(r) = route(s) {
            r.generation = Some(generation);
        }
        shown(s, "route.move", settled, preview);
        super::bodies::follow(s);
    }
    if !dragging
        && let Some(engine) = s.engine.as_mut()
    {
        let found = engine.route_step("route.ghost", &json!({})).is_ok();
        let ghost = if found { engine.route_ghost() } else { Preview::default() };
        if let Some(r) = route(s) {
            r.ghost = ghost;
        }
    }
    if let Some(r) = route(s) {
        r.sought = true;
    }
}
