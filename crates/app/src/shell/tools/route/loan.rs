use std::time::Instant;

use kelvin_engine::core::{CommandError, RouteStep};
use rune::{Drag, Mods};
use serde_json::{Value, json};

use super::super::super::keymap::Action;
use super::super::super::{BOARD, State};
use super::worker::{Job, Worker};
use super::{Active, Preview, V2, action, at, cancel, drag_fix_args, highlight, magnetic, primary, refresh_hud, refresh_shades, route, session_step, shown, snapped, step};
use crate::shell::feedback::Kind;

#[derive(Clone, Debug)]
pub(super) enum Waiting {
    Move(Value),
    Release(Drag, Mods),
    Prime([f32; 2], Mods),
    Action(Action),
    Cancel,
    Step(String, Value),
    Session(String, Value, String),
}

pub fn run_pending_move(s: &mut State) {
    if lent(s) {
        return;
    }
    if let Some(args) = route(s).and_then(|r| r.pending.take()) {
        step(s, "route.move", args);
    }
}

pub(super) fn lent(s: &State) -> bool {
    s.engine.as_ref().is_some_and(|engine| engine.route_lent())
}

fn hurry(s: &State) {
    if let Some(engine) = &s.engine {
        engine.hurry_route();
    }
}

pub(super) fn deferred(s: &mut State, a: Action) -> bool {
    forget_ended(s);
    let Some(r) = route(s) else { return false };
    let routing = r.routing || r.starting.is_some();
    let layer = matches!(a, Action::LayerNext | Action::LayerPrev | Action::LayerTop | Action::LayerBottom | Action::LayerToggle);
    let routes = (layer && routing)
        || (a == Action::Undo && !r.dragging)
        || matches!(
            a,
            Action::RouteAutoWidth
                | Action::RouteSingleTrack
                | Action::RouteDiffPair
                | Action::DragTrack45
                | Action::DragTrackFree
                | Action::BreakTrack
                | Action::RouteAutoroute
                | Action::RouteSelected
                | Action::RouteSelectedFromEnd
                | Action::RouteCancelItem
                | Action::RouteSettings
                | Action::RouteOrthogonalPadEntry
                | Action::RoutePairDimensions
                | Action::RoutePlaceVia
                | Action::RoutePlaceBlindVia
                | Action::RoutePlaceMicroVia
                | Action::RouteSwitchPosture
                | Action::RouteCornerNext
                | Action::RouteCorner45
                | Action::RouteCorner90
                | Action::RouteCornerArc45
                | Action::RouteCornerArc90
                | Action::RouteUndoSegment
                | Action::RouteAttemptFinish
                | Action::RouteContinueFromEnd
                | Action::RouteFinish
                | Action::RouteCustomSize
                | Action::RouteSelectLayerVia
                | Action::RouteSelectLayerBlindVia
                | Action::RouteSelectLayerMicroVia
                | Action::RouteLayerPair
                | Action::RouteLayerPairCycle
                | Action::RouteWidthNext
                | Action::RouteWidthPrev
                | Action::RouteViaSizeNext
                | Action::RouteViaSizePrev
                | Action::RouteModeShove
                | Action::RouteModeHug
                | Action::RouteModeWalkaround
                | Action::RouteModeHighlight
                | Action::RouteModeCycle
        );
    if !routes || !lent(s) {
        return false;
    }
    wait(s, Waiting::Action(a));
    true
}

pub(super) fn wait(s: &mut State, waiting: Waiting) {
    if !matches!(waiting, Waiting::Action(Action::RouteAttemptFinish)) {
        hurry(s);
    }
    let Some(r) = route(s) else { return };
    if let Some(at) = r.replay_at.as_mut() {
        r.waiting.insert(*at, waiting);
        *at += 1;
        return;
    }
    if matches!(waiting, Waiting::Cancel) {
        r.pending = None;
        while matches!(r.waiting.back(), Some(Waiting::Move(_))) {
            r.waiting.pop_back();
        }
    } else if let Some(args) = r.pending.take() {
        r.waiting.push_back(Waiting::Move(args));
    }
    r.waiting.push_back(waiting);
}

pub(super) fn cancel_lent(s: &mut State) {
    let Some(r) = route(s) else { return };
    if r.starting.is_some() && r.waiting.is_empty() && r.replay_at.is_none() {
        r.starting = None;
        r.dropping = true;
        r.pending = None;
    } else {
        wait(s, Waiting::Cancel);
    }
}

pub(super) fn send_move(s: &mut State, args: Value) {
    if forget_ended(s) || route(s).is_none_or(|r| !r.routing && r.starting.is_none()) {
        return;
    }
    let now = s.ui.now;
    if lent(s) {
        hurry(s);
        let Some(r) = route(s) else { return };
        if r.replay_at.is_some() {
            wait(s, Waiting::Move(args));
        } else if let Some(Waiting::Move(last)) = r.waiting.back_mut() {
            *last = args;
        } else if r.waiting.is_empty() {
            r.pending = Some(args);
        } else {
            r.waiting.push_back(Waiting::Move(args));
        }
        return;
    }
    let Some(engine) = s.engine.as_mut() else { return };
    let (Some(loan), Some(waker)) = (engine.lend_route_tool(), s.waker.clone()) else {
        step(s, "route.move", args);
        return;
    };
    let generation = engine.route_generation();
    send(s, waker, (loan, vec![("route.move", args), ("route.ghost", json!({ "glance": true }))]));
    if let Some(r) = route(s) {
        r.sent_at = now;
        r.generation = Some(generation);
    }
}

pub(super) fn send(s: &mut State, waker: rune::Waker, job: Job) {
    let worker = s.tools.router.get_or_insert_with(|| Worker::spawn(waker.clone()));
    if let Err(job) = worker.send(job) {
        let worker = Worker::spawn(waker);
        let _ = worker.send(job);
        s.tools.router = Some(worker);
    }
}

pub fn give_back_now(s: &mut State) {
    while lent(s) {
        let Some(result) = s.engine.as_mut().and_then(|engine| engine.wait_route_back()) else { break };
        came_back(s, result);
    }
}

pub fn take_moved(s: &mut State) -> bool {
    let reset = forget_ended(s);
    let Some(engine) = s.engine.as_mut() else { return reset };
    let Some(result) = engine.take_route_back() else { return reset };
    came_back(s, result);
    true
}

pub(super) fn forget_ended(s: &mut State) -> bool {
    let Some(generation) = s.engine.as_ref().map(|engine| engine.route_generation()) else { return false };
    if lent(s) {
        return false;
    }
    let Some(r) = route(s) else { return false };
    if r.generation.is_none_or(|known| known == generation) {
        return false;
    }
    r.generation = None;
    let ended = r.routing || r.starting.is_some() || r.pending.is_some() || !r.waiting.is_empty();
    r.routing = false;
    r.starting = None;
    r.dropping = false;
    r.closing = None;
    r.pending = None;
    r.waiting.clear();
    (r.preview, r.ghost, r.seeking) = (Preview::default(), Preview::default(), false);
    r.bridge = None;
    super::put_back(s);
    if let Some(pcb) = s.pcb.as_mut() {
        pcb.hide(&mut s.canvases[BOARD].scene, &[]);
    }
    highlight(s, &[]);
    refresh_hud(s);
    ended
}

pub(super) fn start_lent(s: &mut State, steps: Vec<(&'static str, Value)>, cursor: V2) -> bool {
    if route(s).is_none_or(|r| r.dragging || r.looping) || s.loads_wait {
        return false;
    }
    let magnetic = magnetic(s);
    let (Some(engine), Some(waker)) = (s.engine.as_mut(), s.waker.clone()) else { return false };
    let Some(loan) = engine.lend_route_start() else { return false };
    let generation = engine.route_generation();
    let steps = std::iter::once(("route.set_magnetic", magnetic)).chain(steps).collect();
    send(s, waker, (loan, steps));
    if let Some(r) = route(s) {
        r.starting = Some((cursor, Instant::now()));
        r.generation = Some(generation);
    }
    true
}

pub(super) fn fix_lent(s: &mut State, point: [f32; 2], mods: Mods, clicks: u32) -> bool {
    forget_ended(s);
    if s.waker.is_none() || s.loads_wait || route(s).is_none_or(|r| !r.routing || r.looping) {
        return false;
    }
    let (Some(engine), Some(waker)) = (s.engine.as_mut(), s.waker.clone()) else { return false };
    let Some(loan) = engine.lend_route_tool() else { return false };
    let generation = engine.route_generation();
    let cursor = snapped(s, point, mods).expect("the route was checked above");
    let pointer = super::pointer_args(s, cursor, point, mods);
    let closing = if route(s).is_some_and(|r| r.dragging) {
        ("route.drag_fix", drag_fix_args(at(s, cursor), mods))
    } else if clicks >= 2 {
        ("route.finish", json!({}))
    } else {
        ("route.fix", pointer.clone())
    };
    let name = closing.0;
    let now = s.ui.now;
    send(s, waker, (loan, vec![("route.move", super::move_args(pointer, mods)), closing]));
    if let Some(r) = route(s) {
        r.pending = None;
        r.sent_at = now;
        r.generation = Some(generation);
        r.closing = Some(name);
    }
    true
}

pub fn keep_warm(s: &mut State) {
    let realtime = s.waker.is_some() && !s.loads_wait;
    let Some(engine) = s.engine.as_mut() else { return };
    match &mut s.tools.active {
        Some(Active::Route(r)) => {
            let revision = engine.revision();
            if realtime && !r.routing && r.starting.is_none() && !r.dragging && !r.looping && r.warmed != Some(revision) {
                engine.warm_route_tool();
                r.warmed = Some(revision);
            }
        }
        _ => engine.cool_route_tool(),
    }
}

fn came_back(s: &mut State, result: Result<RouteStep, CommandError>) {
    let Some(engine) = s.engine.as_mut() else { return };
    let preview = engine.route_preview().unwrap_or_default();
    let ghost = engine.route_ghost();
    let generation = engine.route_generation();
    let started = result.as_ref().is_ok_and(|step| step.routing);
    let now = s.ui.now;
    let timed = s.timed;
    if let Some(r) = route(s).filter(|_| result.is_ok()) {
        r.generation = Some(generation);
    }
    if route(s).is_none_or(|r| std::mem::take(&mut r.dropping)) {
        if let Ok(RouteStep { applied: Some(applied), .. }) = &result {
            s.refresh_after(&applied.diff);
        }
        if started {
            step(s, "route.cancel", json!({}));
        }
    } else if route(s).is_some_and(|r| std::mem::take(&mut r.seeking)) && result.is_ok() {
        if let Some(r) = route(s) {
            r.ghost = ghost;
        }
    } else if let Some((cursor, sent)) = route(s).and_then(|r| r.starting.take()) {
        if timed {
            eprintln!("kelvin: route start shown {:.1} ms after the input", sent.elapsed().as_secs_f64() * 1000.0);
        }
        if shown(s, "route.start", result, preview)
            && let Some(r) = route(s)
        {
            r.start = r.routing.then_some(cursor);
        }
    } else if let Some(r) = route(s).filter(|r| r.routing) {
        let name = r.closing.take().unwrap_or("route.move");
        if timed {
            eprintln!("kelvin: {} shown {:.1} ms after the pointer", name.replace('.', " "), (now - r.sent_at) * 1000.0);
        }
        shown(s, name, result, preview);
        if let Some(r) = route(s) {
            r.ghost = ghost;
        }
        if let Some((cursor, _)) = route(s).filter(|r| r.dragging).and_then(|r| r.cursor) {
            refresh_shades(s, cursor);
        }
    }
    forget_ended(s);
    super::bodies::follow(s);
    replay(s);
}

fn replay(s: &mut State) {
    while !lent(s) {
        let Some(next) = route(s).and_then(|r| r.waiting.pop_front()) else { break };
        if let Some(r) = route(s) {
            r.replay_at = Some(0);
        }
        match next {
            Waiting::Move(args) => send_move(s, args),
            Waiting::Release(d, mods) => primary(s, &d, mods),
            Waiting::Prime(point, mods) => super::prime(s, point, mods),
            Waiting::Action(a) => {
                if !action(s, a) && a == Action::Undo {
                    s.run(a);
                    if let Some(r) = route(s) {
                        r.generation = None;
                    }
                }
            }
            Waiting::Cancel => cancel(s),
            Waiting::Step(name, args) => {
                step(s, &name, args);
            }
            Waiting::Session(name, args, title) => {
                if let Err(error) = session_step(s, &name, args, &title) {
                    let words = s.command_error_words(&name, &error);
                    s.say(Kind::Refusal { near: None }, title, words);
                }
            }
        }
        if let Some(r) = route(s) {
            r.replay_at = None;
        }
    }
    if !lent(s)
        && let Some(args) = route(s).and_then(|r| r.pending.take())
    {
        send_move(s, args);
    }
    super::ghost::seek(s);
}
