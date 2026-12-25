#[cfg(feature = "count-allocs")]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use serde_json::json;

use super::{BOARD, State, View};

#[cfg(feature = "count-allocs")]
const BIG: u64 = 128 * 1024;

#[cfg(feature = "count-allocs")]
struct Counting;

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    static THREAD: Cell<u64> = const { Cell::new(0) };
    static MINE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

#[cfg(feature = "count-allocs")]
fn note(size: u64) {
    ALLOCS.fetch_add(1, Relaxed);
    BYTES.fetch_add(size, Relaxed);
    MINE.with(|m| {
        let (a, b) = m.get();
        m.set((a + 1, b + size));
    });
    let every = EVERY.load(Relaxed);
    let pick = every > 0 && ALLOCS.load(Relaxed) % every == 0;
    if (pick || size >= BIG && SAMPLING.load(Relaxed)) && !INSIDE.with(|inside| inside.replace(true)) {
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let frames: Vec<&str> = trace.lines().filter(|line| !line.trim_start().starts_with("at ")).filter(|line| line.contains("kelvin_") || line.contains("rayon")).map(|line| line.split_once(": ").map_or(line, |(_, name)| name)).collect();
        let key = frames.iter().filter(|f| f.contains("kelvin_") && !f.contains("edit_counts_tests")).take(5).copied().collect::<Vec<_>>().join(" < ");
        if let Ok(mut sites) = SITES.lock() {
            let entry = sites.get_or_insert_with(HashMap::new).entry(key).or_default();
            entry.0 += 1;
            entry.1 += size;
        }
        INSIDE.with(|inside| inside.set(false));
    }
    if size >= BIG {
        let at = BIG_AT.fetch_add(1, Relaxed) % LOG;
        BIG_LOG[at].store(size << 8 | (thread_id() & 0xFF), Relaxed);
    }
}

#[cfg(feature = "count-allocs")]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as i64, Relaxed);
        note(layout.size() as u64);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as i64, Relaxed);
        note(layout.size() as u64);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as i64, Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LIVE.fetch_add(new_size as i64 - layout.size() as i64, Relaxed);
        note(new_size as u64);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[cfg(feature = "count-allocs")]
#[global_allocator]
static COUNTING: Counting = Counting;

fn jetson() -> State {
    let project = crate::test_ref::demo_for("pf-edit-counts", "jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro");
    let mut s = crate::shell::test_support::opened(project);
    s.set_view(View::Board);
    s.await_connected();
    s.waker = Some(Arc::new(|| {}));
    s.first_frame = true;
    s
}

enum Step {
    Apply(Call),
    Undo,
    Redo,
}

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.into(), args }
}

fn sent_away(s: &mut State, step: &Step) -> bool {
    s.defer_refresh = true;
    let sent = match step {
        Step::Apply(call) => s.send_call_away(call),
        Step::Undo => s.send_history_away(false),
        Step::Redo => s.send_history_away(true),
    };
    if !sent {
        s.defer_refresh = false;
        return false;
    }
    s.hand_shown_board_over();
    s.take_engine_back();
    s.finish_edit();
    true
}

fn run(s: &mut State, step: &Step) {
    if std::env::var_os("KELVIN_AWAY").is_some() && sent_away(s, step) {
        return;
    }
    match step {
        Step::Apply(call) => {
            if let Err(error) = s.engine_apply(call.clone()) {
                eprintln!("kcount refused {}: {error}", call.command);
            }
        }
        Step::Undo => drop(s.history_apply(false)),
        Step::Redo => drop(s.history_apply(true)),
    }
}

fn drawn(s: &mut State) -> (Vec<u64>, usize, usize) {
    let scene = &mut s.canvases[BOARD].scene;
    s.pcb.as_mut().unwrap().drawn_digest(scene)
}

fn settle(s: &mut State) {
    s.finish_board_rebuild();
    s.await_connected();
    s.finish_board_rebuild();
}

#[test]
#[ignore = "release: generator: cargo test -p kelvin-app --bin kelvin-app an_edited_jetson_scene_equals_a_scene_built_from_scratch -- --ignored: builds the jetson scene twice and compares it item for item after each edit"]
fn an_edited_jetson_scene_equals_a_scene_built_from_scratch() {
    let (mut edited, mut whole) = (jetson(), jetson());
    let (footprint, small, track, some_track, pad, other_net, via_at) = {
        let board = edited.engine.as_ref().unwrap().design().pcb();
        let footprint = board.footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid.to_string();
        let small = board.footprints.iter().find(|f| (8..=16).contains(&f.pads.len())).unwrap_or(&board.footprints[0]).uuid.to_string();
        let track = board.tracks[board.tracks.len() / 2].uuid().to_string();
        let some_track = board.tracks[board.tracks.len() / 3].uuid().to_string();
        let pad = board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.net > 0).unwrap();
        let other = board.nets.iter().enumerate().find(|&(code, name)| code as i32 != pad.net && code > 0 && !name.is_empty()).unwrap().1.clone();
        (footprint, small, track, some_track, pad.uuid.to_string(), other, pad.pos)
    };
    let steps: Vec<(&str, Step)> = vec![
        ("move-track", Step::Apply(call("item.move", json!({ "ids": [some_track], "dx": 254_000, "dy": 0 })))),
        ("move-small-footprint", Step::Apply(call("item.move", json!({ "ids": [small], "dx": 1_270_000, "dy": -635_000 })))),
        ("move-big-footprint", Step::Apply(call("item.move", json!({ "ids": [footprint], "dx": 1_270_000, "dy": -635_000 })))),
        ("undo", Step::Undo),
        ("delete-track", Step::Apply(call("item.delete", json!({ "ids": [track] })))),
        ("undo", Step::Undo),
        ("add-via", Step::Apply(call("board.add_via", json!({ "at": [via_at.x + 900_000, via_at.y + 900_000], "net": "GND", "allow_drc_violations": true })))),
        ("undo", Step::Undo),
        ("change-net", Step::Apply(call("item.set", json!({ "id": pad, "property": "Net", "value": other_net })))),
        ("undo", Step::Undo),
        ("redo", Step::Redo),
        ("rotate-small-footprint", Step::Apply(call("board_item.rotate", json!({ "ids": [small] })))),
    ];
    for (name, step) in &steps {
        run(&mut edited, step);
        settle(&mut edited);
        run(&mut whole, step);
        settle(&mut whole);
        whole.rebuild_board(super::BoardChange::Whole);
        settle(&mut whole);
        assert_eq!(drawn(&mut edited), drawn(&mut whole), "{name}: the edited scene draws what a scene built from scratch draws");
        eprintln!("kcount equal after {name}");
    }
}

fn lit(s: &mut State, code: i32) -> (usize, Vec<u64>, Option<(V2, V2)>) {
    let pcb = s.pcb.as_mut().unwrap();
    pcb.emphasize(&mut s.canvases[BOARD].scene, &HashSet::new(), &[code], true);
    let count = pcb.highlighted_count();
    let bounds = pcb.net_bounds(&s.canvases[BOARD].scene, code);
    let digest = drawn(s).0;
    s.pcb.as_mut().unwrap().emphasize(&mut s.canvases[BOARD].scene, &HashSet::new(), &[], true);
    (count, digest, bounds)
}

#[test]
#[ignore = "release: generator: cargo test -p kelvin-app --bin kelvin-app a_net_changed_in_place_keeps_the_net_tables_and_the_highlight_of_a_whole_build -- --ignored: builds the jetson scene twice: a net changed in place against a scene built whole"]
fn a_net_changed_in_place_keeps_the_net_tables_and_the_highlight_of_a_whole_build() {
    let (mut edited, mut whole) = (jetson(), jetson());
    let (far, pad, pad_net, via_net, via_code, other_net, other_code) = {
        let board = edited.engine.as_ref().unwrap().design().pcb();
        let far = board.footprints.iter().flat_map(|f| &f.pads).map(|p| p.pos).fold(V2::ZERO, |a, b| V2::new(a.x.max(b.x), a.y.max(b.y)));
        let pad = board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.net > 1).unwrap();
        let mut named = board.nets.iter().enumerate().map(|(code, name)| (code as i32, name.clone())).filter(|(code, name)| *code > 1 && *code != pad.net && !name.is_empty());
        let (via_code, via_net) = named.next().unwrap();
        let (other_code, other_net) = named.next().unwrap();
        (far, pad.uuid.to_string(), pad.net, via_net, via_code, other_net, other_code)
    };
    let add = Step::Apply(call("board.add_via", json!({ "at": [far.x + 20_000_000, far.y + 20_000_000], "allow_drc_violations": true })));
    for s in [&mut edited, &mut whole] {
        run(s, &add);
        settle(s);
    }
    let via_of = |s: &State| s.engine.as_ref().unwrap().design().pcb().tracks.iter().find_map(|track| match track {
        kelvin_engine::pcb::track::BoardTrack::Via(v) if v.pos.x == far.x + 20_000_000 && v.pos.y == far.y + 20_000_000 => Some((v.uuid.to_string(), v.net)),
        _ => None,
    }).expect("the added via");
    let net_of = |s: &State, id: &str| s.engine.as_ref().unwrap().design().pcb().tracks.iter().find_map(|track| match track {
        kelvin_engine::pcb::track::BoardTrack::Via(v) if v.uuid.to_string() == id => Some(v.net),
        _ => None,
    });
    let (via, added_with) = via_of(&edited);
    let (whole_via, _) = via_of(&whole);
    assert_eq!(added_with, 0, "a via away from every zone takes no net");
    let set = |id: &str, name: &str| Step::Apply(call("item.set", json!({ "id": id, "property": "Net", "value": name })));
    let steps: Vec<(&str, Step, Step, i32)> = vec![
        ("first-via-net", set(&via, &via_net), set(&whole_via, &via_net), via_code),
        ("via-net", set(&via, &other_net), set(&whole_via, &other_net), other_code),
        ("undo-via-net", Step::Undo, Step::Undo, via_code),
        ("redo-via-net", Step::Redo, Step::Redo, other_code),
        ("pad-net", set(&pad, &other_net), set(&pad, &other_net), other_code),
        ("undo-pad-net", Step::Undo, Step::Undo, other_code),
        ("redo-pad-net", Step::Redo, Step::Redo, other_code),
    ];
    let mut bad = Vec::new();
    for (name, step, same, via_now) in &steps {
        run(&mut edited, step);
        settle(&mut edited);
        assert_eq!(net_of(&edited, &via), Some(*via_now), "{name}: the net of the via");
        run(&mut whole, same);
        settle(&mut whole);
        whole.rebuild_board(super::BoardChange::Whole);
        settle(&mut whole);
        assert_eq!(drawn(&mut edited), drawn(&mut whole), "{name}: the edited scene draws what a scene built from scratch draws");
        let ratsnest = |s: &State| s.pcb.as_ref().unwrap().ratsnest_boxes(&s.canvases[BOARD].scene);
        if ratsnest(&edited) != ratsnest(&whole) {
            bad.push(format!("{name}: the ratsnest differs"));
        }
        for code in [via_code, pad_net, other_code] {
            let (a, b) = (lit(&mut edited, code), lit(&mut whole, code));
            if a != b {
                bad.push(format!("{name} net {code}: {} lit against {}, bounds equal {}", a.0, b.0, a.2 == b.2));
            }
        }
        eprintln!("kcount nets checked after {name}");
    }
    assert!(bad.is_empty(), "stale net tables: {bad:?}");
}
