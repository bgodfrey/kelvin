use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;

fn opened(name: &str) -> (State, V2, V2) {
    let project = crate::test_ref::demo_for(&format!("route-worker-{name}"), "pic_programmer/pic_programmer.kicad_pro");
    let mut s = crate::shell::test_support::opened(project);
    s.ui.view = crate::shell::View::Board;
    unrouted_pad(&mut s);
    let edge = s.engine.as_ref().unwrap().design().connectivity().unwrap().unconnected_edges().into_iter().next().unwrap();
    start(&mut s, false);
    (s, edge.source_pos, edge.target_pos)
}

fn routing(name: &str) -> (State, V2, V2) {
    let (mut s, from, to) = opened(name);
    let point = super::screen(&s, from);
    prime(&mut s, point, Mods::default());
    assert!(route(&mut s).is_some_and(|r| r.routing), "a route starts on the pad");
    (s, from, to)
}

fn two_pads() -> (State, V2, V2) {
    let pads: String = [10, 30]
        .into_iter()
        .map(|x| format!(r#" (footprint "P" (layer "F.Cu") (uuid "eeeeeeee-0001-4000-8000-0000000000{x}") (at {x} 10) (property "Reference" "TP{x}" (at 0 -2 0) (layer "F.Fab") (uuid "eeeeeeee-0002-4000-8000-0000000000{x}") (effects (font (size 1 1) (thickness 0.15)))) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "eeeeeeee-0003-4000-8000-0000000000{x}")))"#))
        .collect();
    let text = format!(r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) (setup (pad_to_mask_clearance 0)) (net 0 "") (net 1 "N1"){pads} (gr_rect (start 0 0) (end 40 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "eeeeeeee-0005-4000-8000-000000000001")))"#);
    let folder = crate::test_ref::scratch("route-worker-two-pads");
    std::fs::write(folder.join("b.kicad_pcb"), text).unwrap();
    std::fs::write(folder.join("b.kicad_pro"), "{}").unwrap();
    let mut s = crate::shell::test_support::opened(folder.join("b.kicad_pro"));
    s.ui.view = crate::shell::View::Board;
    let edge = s.engine.as_ref().unwrap().design().connectivity().unwrap().unconnected_edges().into_iter().next().unwrap();
    start(&mut s, false);
    let point = super::screen(&s, edge.source_pos);
    prime(&mut s, point, Mods::default());
    assert!(route(&mut s).is_some_and(|r| r.routing), "a route starts on the pad");
    (s, edge.source_pos, edge.target_pos)
}

fn woken(s: &mut State) -> Arc<AtomicUsize> {
    let woken = Arc::new(AtomicUsize::new(0));
    let counted = woken.clone();
    s.waker = Some(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    woken
}

fn move_to(s: &mut State, at: V2) {
    let point = super::screen(s, at);
    moved(s, point, Mods::default());
}

fn press_at(s: &mut State, at: V2) {
    let point = super::screen(s, at);
    prime(s, point, Mods::default());
}

fn settled(s: &mut State) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while s.engine.as_ref().unwrap().route_lent() || route(s).is_some_and(|r| r.pending.is_some()) {
        if !take_moved(s) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(Instant::now() < deadline, "the router thread answers");
    }
}

fn geometry(s: &State) -> Vec<String> {
    let mut shapes: Vec<String> = s
        .engine
        .as_ref()
        .unwrap()
        .design()
        .pcb()
        .tracks
        .iter()
        .map(|track| match track {
            BoardTrack::Track(t) => format!("track {:?} {:?} {:?} {} {:?} {}", t.start, t.mid, t.end, t.width, t.layer, t.net),
            BoardTrack::Via(v) => format!("via {:?} {}", v.pos, v.net),
        })
        .collect();
    shapes.sort();
    shapes
}

fn segments(s: &State) -> usize {
    s.engine.as_ref().unwrap().design().pcb().tracks.len()
}

#[test]
fn pointer_moves_on_the_router_thread_coalesce_to_the_latest_and_show_what_the_ui_thread_shows() {
    let ((mut lent, from, to), (mut direct, ..)) = (routing("lent"), routing("direct"));
    let woken = woken(&mut lent);
    let along = |k: i32| V2::new(from.x + (to.x - from.x) * k / 3, from.y + (to.y - from.y) * k / 3);
    let points: Vec<[f32; 2]> = (1..=3).map(|k| super::screen(&lent, along(k))).collect();

    for &p in &points {
        moved(&mut lent, p, Mods::default());
    }
    assert!(lent.engine.as_ref().unwrap().route_lent(), "the first move runs on the router thread");
    assert!(route(&mut lent).unwrap().pending.is_some(), "the later moves wait as one, the latest");
    settled(&mut lent);
    assert!(woken.load(Ordering::SeqCst) >= 2, "each answer wakes the window");
    moved(&mut direct, points[0], Mods::default());
    moved(&mut direct, points[2], Mods::default());
    assert!(!route(&mut direct).unwrap().preview.items.is_empty());
    assert_eq!(route(&mut lent).unwrap().preview, route(&mut direct).unwrap().preview, "the shown head is the one of the first and the latest move");

    moved(&mut lent, points[1], Mods::default());
    moved(&mut lent, points[0], Mods::default());
    assert!(route(&mut lent).unwrap().pending.is_some());
    cancel(&mut lent);
    assert!(lent.engine.as_ref().unwrap().route_lent(), "escape does not wait for the running move");
    assert!(route(&mut lent).unwrap().pending.is_none(), "it drops the waiting move");
    settled(&mut lent);
    moved(&mut direct, points[1], Mods::default());
    cancel(&mut direct);
    assert!(route(&mut lent).is_none_or(|r| !r.routing && r.pending.is_none() && r.waiting.is_empty()), "the route ends once the move is back");
    assert!(!take_moved(&mut lent), "no late answer shows after escape");
    assert_eq!(segments(&lent), segments(&direct));
}

#[test]
fn a_panic_on_the_router_thread_ends_the_route_with_a_message_and_routing_goes_on() {
    let (mut s, from, to) = routing("panic");
    woken(&mut s);
    let waker = s.waker.clone().unwrap();
    s.tools.router = Some(Worker::spawn_with(waker, |loan, name, args| {
        assert!(name != "route.move", "an injected router fault");
        loan.run(name, args);
    }));
    let middle = V2::new((from.x + to.x) / 2, (from.y + to.y) / 2);
    move_to(&mut s, middle);
    settled(&mut s);
    assert!(s.ui.toasts.iter().any(|t| t.title == "Not routed" && t.detail.contains("injected router fault")), "the user sees why the route ended");
    let r = route(&mut s).expect("the tool stays");
    assert!(!r.routing && r.preview.items.is_empty() && r.pending.is_none(), "the route ended");

    s.tools.router = None;
    press_at(&mut s, from);
    settled(&mut s);
    move_to(&mut s, middle);
    settled(&mut s);
    let r = route(&mut s).unwrap();
    assert!(r.routing && !r.preview.items.is_empty(), "the next route works without reopening the board");
}

#[test]
fn undo_during_a_route_ends_the_route_and_the_next_move_neither_routes_nor_sends_an_old_point() {
    let (mut s, from, to) = routing("undo");
    woken(&mut s);
    let along = |k: i32| super::screen(&s, V2::new(from.x + (to.x - from.x) * k / 3, from.y + (to.y - from.y) * k / 3));
    let (one, two) = (along(1), along(2));
    moved(&mut s, one, Mods::default());
    moved(&mut s, two, Mods::default());
    assert!(route(&mut s).unwrap().pending.is_some());
    s.engine.as_mut().unwrap().undo();
    assert!(!s.engine.as_ref().unwrap().route_lent(), "undo took the tool back");
    take_moved(&mut s);
    let r = route(&mut s).unwrap();
    assert!(!r.routing && r.pending.is_none() && r.waiting.is_empty() && r.preview.items.is_empty(), "the route ended");
    moved(&mut s, one, Mods::default());
    assert!(s.engine.as_ref().unwrap().route_preview().is_none_or(|p| p.items.is_empty()), "a move after undo does not route again");
}

fn click_at(s: &mut State, at: V2, clicks: u32) {
    let [x, y] = super::screen(s, at);
    primary(s, &Drag::at_point(Phase::Up, x, y, 0.0, 0.0, clicks), Mods::default());
}

fn seeded_run(name: &str, mode: Mode, offset: i32, on_pad: bool, lent_path: bool) -> (Vec<String>, bool, Vec<Preview>, usize) {
    let (mut s, from, to) = opened(name);
    s.tools.router_mode = mode;
    s.loads_wait = false;
    let point = super::screen(&s, from);
    prime(&mut s, point, Mods::default());
    assert!(route(&mut s).is_some_and(|r| r.routing), "{name}: a route starts on the pad");
    if lent_path {
        woken(&mut s);
    }
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let len = f64::from(dx).hypot(f64::from(dy)).max(1.0);
    let (nx, ny) = ((-f64::from(dy) / len * f64::from(offset)) as i32, (f64::from(dx) / len * f64::from(offset)) as i32);
    let third = V2::new(from.x + dx / 3 + nx, from.y + dy / 3 + ny);
    let two = V2::new(from.x + 2 * dx / 3 + nx, from.y + 2 * dy / 3 + ny);
    let mut previews = Vec::new();
    let mut lent_jobs = 0;
    for at in [third, two] {
        move_to(&mut s, at);
        settled(&mut s);
        click_at(&mut s, at, 1);
        lent_jobs += usize::from(s.engine.as_ref().unwrap().route_lent());
        settled(&mut s);
        previews.push(route(&mut s).map(|r| r.preview.clone()).unwrap_or_default());
    }
    move_to(&mut s, to);
    settled(&mut s);
    click_at(&mut s, to, if on_pad { 1 } else { 2 });
    lent_jobs += usize::from(s.engine.as_ref().unwrap().route_lent());
    settled(&mut s);
    if route(&mut s).is_some_and(|r| r.routing) {
        click_at(&mut s, to, 2);
        settled(&mut s);
    }
    let routing = route(&mut s).is_some_and(|r| r.routing);
    (geometry(&s), routing, previews, lent_jobs)
}

#[test]
#[ignore = "release: 125 s: release run; seeded clicks: lent and direct paths give same previews and committed tracks"]
fn seeded_clicks_fix_and_finish_the_same_on_the_router_thread_and_the_ui_thread() {
    for (m, mode) in [Mode::Walkaround, Mode::Shove, Mode::MarkObstacles].into_iter().enumerate() {
        for offset in [-2_000_000, -600_000, 0, 600_000, 2_000_000] {
            for on_pad in [true, false] {
                let tag = format!("{m}-{offset}-{on_pad}");
                let lent = seeded_run(&format!("{tag}-l"), mode, offset, on_pad, true);
                let direct = seeded_run(&format!("{tag}-d"), mode, offset, on_pad, false);
                assert!(lent.3 > 0, "{tag}: the lent path ran a job on the router thread");
                assert_eq!(direct.3, 0, "{tag}: the direct path ran no job");
                assert_eq!(lent.2, direct.2, "{tag}: the previews after each fix");
                assert_eq!(lent.1, direct.1, "{tag}: still routing");
                assert_eq!(lent.0, direct.0, "{tag}: the committed tracks and vias");
            }
        }
    }
}

#[test]
fn escape_and_undo_while_a_click_is_away_end_as_on_the_ui_thread() {
    let mut ends = Vec::new();
    for lent_path in [true, false] {
        for undo in [false, true] {
            let (mut s, from, to) = two_pads();
            s.loads_wait = false;
            if lent_path {
                woken(&mut s);
            }
            let middle = V2::new((from.x + to.x) / 2, (from.y + to.y) / 2);
            move_to(&mut s, middle);
            settled(&mut s);
            click_at(&mut s, middle, 1);
            if undo {
                click_at(&mut s, to, 2);
                let _ = s.engine.as_mut().unwrap().undo();
            } else {
                cancel(&mut s);
            }
            settled(&mut s);
            let _ = take_moved(&mut s);
            let state = (geometry(&s), route(&mut s).is_some_and(|r| r.routing || !r.waiting.is_empty() || r.pending.is_some()));
            ends.push(((lent_path, undo), state));
            super::super::end_active(&mut s);
            s.set_active_layer(LayerId::F_CU);
            start(&mut s, false);
            s.run(Action::RoutePlaceVia);
            assert_eq!(s.doc.active_layer, LayerId::B_CU, "the via key before the first click switches the layer");
            press_at(&mut s, from);
            settled(&mut s);
            assert!(route(&mut s).is_some_and(|r| r.routing && r.placing_via), "lent={lent_path} undo={undo}: the route starts on the pad with a via");
            super::super::end_active(&mut s);
            start(&mut s, false);
            s.run(Action::RoutePlaceVia);
            for layer in [LayerId::EDGE_CUTS, LayerId::B_CU] {
                s.set_active_layer(layer);
                press_at(&mut s, from);
                settled(&mut s);
            }
            assert!(route(&mut s).is_some_and(|r| r.routing && !r.placing_via), "a click refused off copper uses the via key up");
        }
    }
    let lent: Vec<_> = ends.iter().filter(|(k, _)| k.0).map(|(k, v)| (k.1, v.clone())).collect();
    let direct: Vec<_> = ends.iter().filter(|(k, _)| !k.0).map(|(k, v)| (k.1, v.clone())).collect();
    for ((undo, l), (_, d)) in lent.iter().zip(&direct) {
        assert!(!l.1 && !d.1, "undo={undo}: nothing routes or waits after");
        assert_eq!(l.0, d.0, "undo={undo}: the same tracks");
    }

    for lent_path in [true, false] {
        let (mut s, from, to) = two_pads();
        s.loads_wait = false;
        if lent_path {
            woken(&mut s);
        }
        click_at(&mut s, to, 1);
        assert_eq!(s.engine.as_ref().unwrap().route_lent(), lent_path);
        if !lent_path {
            assert!(segments(&s) > 0 && !route(&mut s).unwrap().routing, "the click on the other pad ends the track");
        }
        s.run(Action::Undo);
        settled(&mut s);
        assert_eq!(segments(&s), 0, "lent={lent_path}: Undo right after the last click removes the track");
        assert!(s.engine.as_ref().unwrap().can_redo(), "lent={lent_path}: the track was laid and undone");
        assert!(route(&mut s).is_some_and(|r| !r.routing && r.waiting.is_empty()), "lent={lent_path}: the tool stays on, ready for the next track");

        for at in [from, to] {
            click_at(&mut s, at, 1);
        }
        s.run(Action::Undo);
        for at in [from, to] {
            click_at(&mut s, at, 1);
        }
        settled(&mut s);
        assert!(segments(&s) > 0, "lent={lent_path}: the clicks after Undo lay the next track");
        assert_eq!(s.engine.as_ref().unwrap().undo_depth(), 1, "lent={lent_path}: and only that one");
    }
}

#[test]
fn a_tab_switch_while_the_router_works_gives_the_route_back_first() {
    let (mut s, _, to) = routing("tab-switch");
    let _woken = woken(&mut s);
    move_to(&mut s, to);
    assert!(s.engine.as_ref().unwrap().route_lent(), "the move runs on the router thread");
    crate::shell::workspace::park_and_add(&mut s);
    let parked = s.workspace.parked().next().unwrap();
    assert!(!parked.engine.as_ref().unwrap().route_lent(), "the parked tab holds its route tool");
    assert!(crate::shell::workspace::activate(&mut s, 0));
    assert!(!s.engine.as_ref().unwrap().route_lent());
    assert!(route(&mut s).is_none_or(|r| !r.routing), "the switch ended the route");
}
