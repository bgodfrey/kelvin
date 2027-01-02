use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::track::BoardTrack;
use rune::{Drag, Key, KeyEvent, Mods, Phase, Runtime};
use serde_json::json;

use super::super::keymap::Action;
use super::super::layout_tests::rect_of;
use super::super::right_drag_tests::board as running_board;
use super::super::{BOARD, State, View, select_footprints};
use super::{Active, edit, route};

pub(super) fn board() -> State {
    let path = Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = crate::shell::test_support::opened(path);
    s.ui.view = View::Board;
    s
}

fn footprints(s: &State) -> Vec<Footprint> {
    s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| Footprint::clone(footprint)).collect()
}

fn named(s: &State, reference: &str) -> Footprint {
    footprints(s).into_iter().find(|footprint| footprint.reference() == reference).unwrap()
}

fn tracks(s: &State) -> Vec<(Kiid, V2, V2)> {
    s.engine.as_ref().unwrap().design().pcb().tracks.iter().filter_map(|t| if let BoardTrack::Track(t) = t { Some((t.uuid, t.start, t.end)) } else { None }).collect()
}

pub(super) fn long_track(s: &State) -> (Kiid, V2, V2) {
    let id = route::first_long_track(s).expect("the board has a long horizontal track");
    tracks(s).into_iter().find(|(uuid, ..)| *uuid == id).unwrap()
}

fn drawn(s: &State, handles: &[kelvin_render::Handle]) -> Vec<(V2, V2)> {
    handles.iter().filter_map(|&h| s.canvases[BOARD].scene.bounds(h)).collect()
}

fn revision(s: &State) -> Option<u64> {
    super::revision(s)
}

fn moving_u1(s: &mut State) -> (Vec<kelvin_render::Handle>, Vec<(V2, V2)>) {
    select_footprints(s, &["U1"]);
    let u1 = named(s, "U1");
    s.ui.pointer = Some(super::screen(s, u1.pos));
    let handles = super::editor(s).moving(s).handles;
    let before = drawn(s, &handles);
    super::start_move(s);
    let to = super::screen(s, u1.pos + V2::new(10_000_000, 0));
    edit::moved(s, to, Mods::default());
    assert_ne!(drawn(s, &handles), before, "the footprint follows the pointer");
    (handles, before)
}

fn window_point(rt: &mut Runtime<State>, at: V2) -> (f32, f32) {
    let rect = rect_of(rt, &format!("canvas{BOARD}"));
    rt.update(|s: &mut State, _| {
        s.canvases[BOARD].set_viewport([f64::from(rect[2]), f64::from(rect[3])]);
        s.canvases[BOARD].center = [f64::from(at.x), f64::from(at.y)];
    });
    rt.frame(1.0 / 60.0);
    let mut local = [0.0; 2];
    rt.update(|s: &mut State, _| local = super::screen(s, at));
    (rect[0] + local[0], rect[1] + local[1])
}

fn drag_by(rt: &mut Runtime<State>, from: (f32, f32), by: (f32, f32)) {
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    rt.frame(1.0 / 60.0);
    for step in 1..=4 {
        let share = step as f32 / 4.0;
        rt.pointer_move(from.0 + by.0 * share, from.1 + by.1 * share);
        rt.frame(1.0 / 60.0);
    }
}

fn escape(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

fn undo_reason(s: &State) -> Option<&'static str> {
    crate::shell::palette::reason_for_action(s, Action::Undo)
}

#[test]
fn esc_during_a_held_move_drag_puts_the_items_back() {
    let (mut rt, _) = running_board();
    let (mut at, mut handles, mut before, mut start) = (V2::ZERO, Vec::new(), Vec::new(), None);
    rt.update(|s: &mut State, _| {
        select_footprints(s, &["U1"]);
        at = named(s, "U1").pos;
        handles = super::editor(s).moving(s).handles;
        before = drawn(s, &handles);
        start = revision(s);
    });
    let from = window_point(&mut rt, at);
    drag_by(&mut rt, from, (60.0, 40.0));
    rt.update(|s: &mut State, _| {
        assert!(matches!(s.tools.active, Some(Active::Move(_))), "the drag started a move");
        assert_eq!(undo_reason(s), None, "Undo ends the move, also with an empty history");
    });
    escape(&mut rt);
    rt.pointer_up(from.0 + 60.0, from.1 + 40.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(from.0 + 60.0, from.1 + 40.0);
    rt.pointer_up(from.0 + 60.0, from.1 + 40.0);
    rt.frame(1.0 / 60.0);
    rt.update(|s: &mut State, _| {
        assert!(s.tools.active.is_none(), "Esc ends the move");
        assert_eq!(drawn(s, &handles), before, "the footprint is back where it was");
        assert_eq!(revision(s), start, "nothing was committed");
        assert_eq!(undo_reason(s), Some("Nothing to undo."));
    });
}

#[test]
fn esc_during_a_held_route_drag_restores_the_track() {
    let (mut rt, _) = running_board();
    let (mut middle, mut before) = (V2::ZERO, Vec::new());
    rt.update(|s: &mut State, _| {
        s.ui.pcbnew.editing_track_drag_action = 1;
        let (id, a, b) = long_track(s);
        middle = V2::new((a.x + b.x) / 2, a.y);
        s.set_selection(HashSet::from([id]));
        s.set_active_layer(crate::shell::model::LayerId::B_CU);
        before = tracks(s);
    });
    let from = window_point(&mut rt, middle);
    drag_by(&mut rt, from, (0.0, 40.0));
    rt.update(|s: &mut State, _| {
        assert!(matches!(&s.tools.active, Some(Active::Route(r)) if r.dragging()), "the drag started a router drag");
        assert_eq!(undo_reason(s), None, "Undo ends the drag, also with an empty history");
    });
    escape(&mut rt);
    rt.pointer_up(from.0, from.1 + 40.0);
    let deadline = Instant::now() + Duration::from_secs(60);
    while rt.state.engine.as_ref().is_some_and(|engine| engine.route_lent()) {
        assert!(Instant::now() < deadline, "the router thread answers");
        std::thread::sleep(Duration::from_millis(1));
        rt.frame(1.0 / 60.0);
    }
    rt.frame(1.0 / 60.0);
    rt.update(|s: &mut State, _| {
        assert!(s.tools.active.is_none(), "Esc ends the drag");
        assert_eq!(tracks(s), before, "the track is where it was");
        assert_eq!(s.doc.active_layer, crate::shell::model::LayerId::B_CU, "the active layer stays");
    });
}

#[test]
fn starting_measure_while_moving_restores_the_moved_items() {
    let mut s = board();
    let start = revision(&s);
    let (handles, before) = moving_u1(&mut s);
    super::start_measure(&mut s);
    assert!(matches!(s.tools.active, Some(Active::Measure(_))));
    assert_eq!(drawn(&s, &handles), before, "the footprint is back");
    assert_eq!(revision(&s), start);
}

#[test]
fn undo_while_routing_removes_the_last_segment_only() {
    let mut s = board();
    let (id, start, end) = long_track(&s);
    s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": [id.to_string()] }) }).unwrap();
    let before: HashSet<Kiid> = tracks(&s).into_iter().map(|(uuid, ..)| uuid).collect();
    s.ui.pointer = Some(super::screen(&s, start));
    s.run(Action::RouteSingleTrack);
    assert!(super::routing(&s), "a route starts at the free end");
    for quarter in [1, 2] {
        let point = super::screen(&s, V2::new(start.x + (end.x - start.x) / 4 * quarter, start.y));
        route::primary(&mut s, &Drag::at_point(Phase::Up, point[0], point[1], 0.0, 0.0, 1), Mods::default());
    }
    let depth = s.engine.as_ref().unwrap().undo_depth();
    s.run(Action::Undo);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth, "no older edit is undone");
    assert!(super::routing(&s), "the route goes on");
    super::cancel(&mut s);
    let reach = tracks(&s)
        .into_iter()
        .filter(|(uuid, ..)| !before.contains(uuid))
        .flat_map(|(_, a, b)| [a, b])
        .map(|p| f64::from(p.x - start.x) / f64::from(end.x - start.x))
        .fold(0.0, f64::max);
    assert!(reach > 0.15 && reach < 0.375, "only the first fixed segment stays: it reaches {reach} of the way");
}

#[test]
fn snap_to_grid_finishes_its_check_after_a_click_on_the_board() {
    let (mut rt, _) = running_board();
    let snap = Action::Command("kelvin.Board.snapToGrid");
    let mut from = V2::ZERO;
    rt.update(|s: &mut State, _| {
        from = named(s, "P101").pos;
        let track = long_track(s).0;
        for selected in [HashSet::new(), HashSet::from([track])] {
            s.set_selection(selected);
            assert_eq!(crate::shell::palette::reason_for_action(s, snap), Some("Select a footprint first."), "the action is off without a footprint");
        }
    });
    let point = window_point(&mut rt, from);
    rt.pointer_move(point.0, point.1);
    rt.pointer_down(point.0, point.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(point.0, point.1);
    rt.frame(1.0 / 60.0);
    rt.update(|s: &mut State, _| {
        let slot = super::super::grid_slot(View::Board);
        s.ui.grid[slot] = s.ui.grids[slot].iter().position(|&size| size == 1_000_000).unwrap();
        select_footprints(s, &["P101"]);
        assert_eq!(crate::shell::palette::reason_for_action(s, snap), None, "a footprint turns it on");
        s.run(snap);
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while !rt.elements().iter().any(|e| e.key.as_deref() == Some("snap-grid-apply")) {
        assert!(Instant::now() < deadline, "the panel shows the result of the check");
        std::thread::sleep(Duration::from_millis(1));
        rt.frame(1.0 / 60.0);
    }
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    rt.update(|s: &mut State, _| {
        let to = named(s, "P101").pos;
        assert_ne!(to, from, "the part moved");
        assert_eq!((to.x % 1_000_000, to.y % 1_000_000), (0, 0), "its origin is on the 1 mm grid");
    });
}
