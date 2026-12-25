#[cfg(feature = "count-allocs")]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use serde_json::json;

use super::{BOARD, State, View};

#[cfg(feature = "count-allocs")]
const BIG: u64 = 128 * 1024;
const LOG: usize = 512;

#[cfg(feature = "count-allocs")]
struct Counting;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static NEXT_THREAD: AtomicU64 = AtomicU64::new(2);
static BIG_AT: AtomicUsize = AtomicUsize::new(0);
static BIG_LOG: [AtomicU64; LOG] = [const { AtomicU64::new(0) }; LOG];

static SAMPLING: AtomicBool = AtomicBool::new(false);
static EVERY: AtomicU64 = AtomicU64::new(0);
static SITES: Mutex<Option<HashMap<String, (u64, u64)>>> = Mutex::new(None);

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    static THREAD: Cell<u64> = const { Cell::new(0) };
    static MINE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

fn thread_id() -> u64 {
    THREAD.with(|id| {
        if id.get() == 0 {
            id.set(NEXT_THREAD.fetch_add(1, Relaxed));
        }
        id.get()
    })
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

fn counting() {
    assert!(cfg!(feature = "count-allocs"), "run with --features count-allocs: without it the counting allocator is not installed");
}

#[derive(Clone, Copy, Default)]
struct Mark {
    all: (u64, u64),
    mine: (u64, u64),
    big: usize,
}

fn mark() -> Mark {
    Mark { all: (ALLOCS.load(Relaxed), BYTES.load(Relaxed)), mine: MINE.with(Cell::get), big: BIG_AT.load(Relaxed) }
}

struct Spent {
    ms: f64,
    ui: (u64, u64),
    other: (u64, u64),
    big: Vec<(f64, bool)>,
}

fn spent(from: Mark, started: Instant) -> Spent {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let to = mark();
    let ui = (to.mine.0 - from.mine.0, to.mine.1 - from.mine.1);
    let all = (to.all.0 - from.all.0, to.all.1 - from.all.1);
    let me = thread_id();
    let big = (from.big..to.big).map(|k| BIG_LOG[k % LOG].load(Relaxed)).map(|v| (((v >> 8) as f64) / 1048576.0, v & 0xFF == me)).collect();
    Spent { ms, ui, other: (all.0 - ui.0, all.1 - ui.1), big }
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1048576.0
}

fn big_summary(big: &[(f64, bool)]) -> String {
    let mut sizes: Vec<String> = big.iter().take(12).map(|&(mb, ui)| format!("{mb:.1}{}", if ui { "u" } else { "t" })).collect();
    if big.len() > 12 {
        sizes.push(format!("+{} more, {:.1} MB in all", big.len() - 12, big.iter().map(|b| b.0).sum::<f64>()));
    }
    format!("{} [{}]", big.len(), sizes.join(" "))
}

fn report(name: &str, what: &str, s: &Spent) {
    eprintln!(
        "kcount {name} {what}: {:.2} ms, ui {} allocs {:.2} MB, other threads {} allocs {:.2} MB, big {}",
        s.ms,
        s.ui.0,
        megabytes(s.ui.1),
        s.other.0,
        megabytes(s.other.1),
        big_summary(&s.big)
    );
}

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

fn sites(name: &str) {
    let mut table: Vec<(String, (u64, u64))> = SITES.lock().unwrap().take().unwrap_or_default().into_iter().collect();
    table.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
    for (site, (count, bytes)) in table.iter().take(16) {
        eprintln!("ksite {name}: {count} x, {:.1} MB: {site}", megabytes(*bytes));
    }
}

fn edit(s: &mut State, name: &str, step: &Step) {
    let sample = std::env::var_os("KELVIN_SITES").is_some() && (name.starts_with("move-track#1") || name.starts_with("move-big-footprint#1"));
    SAMPLING.store(false, Relaxed);
    if sample {
        EVERY.store(997, Relaxed);
    }
    let before = mark();
    let started = Instant::now();
    run(s, step);
    let applied = spent(before, started);
    report(name, "command and its carry on the frame", &applied);
    let before = mark();
    let started = Instant::now();
    let built = s.rebuilding.take().map(|(done, _)| done.recv().expect("the rebuild ends"));
    let waited = spent(before, started);
    EVERY.store(0, Relaxed);
    report(name, "rebuild thread (wait)", &waited);
    if sample {
        sites(name);
    }
    if let Some(built) = built {
        let before = mark();
        let started = Instant::now();
        s.install_board(built);
        report(name, "install on the frame", &spent(before, started));
    }
    s.finish_board_rebuild();
    let before = mark();
    let started = Instant::now();
    while s.connecting.is_some() {
        if s.take_connected() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
    report(name, "connectivity result (wait and apply)", &spent(before, started));
}

fn frames(name: &str, rounds: usize, mut frame: impl FnMut(usize)) {
    let sampled = std::env::var_os("KELVIN_SITES").is_some() && ["select-footprint", "layer-toggle", "highlight-net"].contains(&name);
    if sampled {
        EVERY.store(499, Relaxed);
    }
    let mut times = Vec::new();
    let before = mark();
    for k in 0..rounds {
        let started = Instant::now();
        frame(k);
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    EVERY.store(0, Relaxed);
    if sampled {
        sites(name);
    }
    let total = spent(before, Instant::now());
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    eprintln!(
        "kcount {name}: median {:.3} ms, min {:.3}, max {:.3}, per frame ui {:.1} allocs {:.3} MB, other threads {:.1} allocs {:.3} MB, big {}",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1],
        total.ui.0 as f64 / rounds as f64,
        megabytes(total.ui.1) / rounds as f64,
        total.other.0 as f64 / rounds as f64,
        megabytes(total.other.1) / rounds as f64,
        big_summary(&total.big)
    );
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app what_an_edit_and_a_frame_copy_on_jetson -- --ignored: counts what an edit and an interactive frame copy on the jetson board"]
fn what_an_edit_and_a_frame_copy_on_jetson() {
    counting();
    THREAD.with(|id| id.set(1));
    let mut s = jetson();
    let (footprint, small, track, some_track, pad, other_net, via_at, hover) = {
        let design = s.engine.as_ref().unwrap().design();
        let board = design.pcb();
        let footprint = board.footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid.to_string();
        let small = board.footprints.iter().find(|f| (8..=16).contains(&f.pads.len())).unwrap_or(&board.footprints[0]).uuid.to_string();
        let track = board.tracks[board.tracks.len() / 2].uuid().to_string();
        let some_track = board.tracks[board.tracks.len() / 3].uuid().to_string();
        let pad = board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.net > 0).unwrap();
        let other = board.nets.iter().enumerate().find(|&(code, name)| code as i32 != pad.net && code > 0 && !name.is_empty()).unwrap().1.clone();
        let via_at = board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.net > 0).map(|p| p.pos).unwrap();
        let hover: Vec<V2> = board.footprints.iter().step_by(11).flat_map(|f| f.pads.first().map(|p| p.pos)).collect();
        (footprint, small, track, some_track, pad.uuid.to_string(), other, via_at, hover)
    };
    let edits: Vec<(&str, Step)> = vec![
        ("move-track", Step::Apply(call("item.move", json!({ "ids": [some_track], "dx": 254_000, "dy": 0 })))),
        ("undo-move-track", Step::Undo),
        ("move-small-footprint", Step::Apply(call("item.move", json!({ "ids": [small], "dx": 1_270_000, "dy": -635_000 })))),
        ("undo-move-small-footprint", Step::Undo),
        ("move-big-footprint", Step::Apply(call("item.move", json!({ "ids": [footprint], "dx": 1_270_000, "dy": -635_000 })))),
        ("undo-move-big-footprint", Step::Undo),
        ("delete-track", Step::Apply(call("item.delete", json!({ "ids": [track] })))),
        ("undo-delete-track", Step::Undo),
        ("add-via", Step::Apply(call("board.add_via", json!({ "at": [via_at.x + 900_000, via_at.y + 900_000], "net": "GND", "allow_drc_violations": true })))),
        ("undo-add-via", Step::Undo),
        ("change-net", Step::Apply(call("item.set", json!({ "id": pad, "property": "Net", "value": other_net })))),
        ("undo-change-net", Step::Undo),
    ];
    for round in 0..2 {
        for (name, step) in &edits {
            edit(&mut s, &format!("{name}#{round}"), step);
        }
    }
    let ids: Vec<_> = s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|f| f.uuid).collect();
    frames("hover", 200, |k| {
        let scene = &s.canvases[BOARD].scene;
        std::hint::black_box(scene.first_hit(hover[k % hover.len()], 50_000, &|_| true));
    });
    frames("hit-test", 200, |k| {
        let scene = &s.canvases[BOARD].scene;
        std::hint::black_box(scene.hit_test(hover[k % hover.len()], 50_000));
    });
    frames("select-footprint", 12, |k| {
        s.set_selection(HashSet::from([ids[(k * 37) % ids.len()]]));
    });
    frames("deselect", 4, |_| {
        s.set_selection(HashSet::new());
    });
    let nets: Vec<i32> = (1..20).collect();
    frames("highlight-net", 12, |k| {
        let pcb = s.pcb.as_mut().unwrap();
        pcb.emphasize(&mut s.canvases[BOARD].scene, &HashSet::new(), &[nets[k % nets.len()]], true);
    });
    frames("clear-highlight", 4, |_| {
        let pcb = s.pcb.as_mut().unwrap();
        pcb.emphasize(&mut s.canvases[BOARD].scene, &HashSet::new(), &[], true);
    });
    s.waker = None;
    let id = s.doc.layers.iter().position(|l| l.visible && l.name.contains("F.Cu")).or_else(|| s.doc.layers.iter().position(|l| l.visible)).unwrap();
    frames("layer-toggle", 8, |k| {
        s.doc.layers[id].visible = k % 2 == 1;
        s.show_layers();
    });
    s.waker = Some(Arc::new(|| {}));
    let handles: Vec<_> = {
        let pcb = s.pcb.as_ref().unwrap();
        let board = pcb.board().clone();
        let f = (0..board.footprints.len()).max_by_key(|&f| board.footprints[f].pads.len()).unwrap();
        kelvin_render::pcb::footprint_items(&board, f).flat_map(|item| pcb.handles(item).to_vec()).collect()
    };
    frames("drag-big-footprint", 60, |k| {
        s.canvases[BOARD].scene.translate_all(&handles, V2::new(100_000 + (k as i32 % 3) * 1000, 50_000));
    });
    s.canvases[BOARD].scene.settle();
    frames("zoom", 20, |k| {
        let pcb = s.pcb.as_mut().unwrap();
        pcb.set_zoom(&mut s.canvases[BOARD].scene, 2e-5 * (1.0 + 0.01 * k as f64));
    });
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
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app what_the_shown_selection_costs_with_everything_selected_on_jetson -- --ignored: times the shown selection with everything on the jetson board selected"]
fn what_the_shown_selection_costs_with_everything_selected_on_jetson() {
    let mut s = jetson();
    s.run(super::Action::SelectAll);
    eprintln!("kcount selected: {} ids, {} shown", s.selected.len(), s.shown_selection().len());
    frames("shown-selection-after-a-write", 20, |_| {
        Arc::make_mut(&mut s.selected);
        std::hint::black_box(s.shown_selection());
    });
    frames("shown-selection-unchanged", 200, |_| {
        std::hint::black_box(s.shown_selection());
    });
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

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app what_the_jetson_scene_holds -- --ignored: counts the slots, the time and the resident bytes of the jetson scene"]
fn what_the_jetson_scene_holds() {
    counting();
    let s = jetson();
    let board = s.pcb.as_ref().unwrap().board().clone();
    for round in 0..2 {
        let (live, started) = (LIVE.load(Relaxed), Instant::now());
        let built = kelvin_render::pcb::BoardScene::build(&board, &kelvin_render::pcb::Inputs::default(), kelvin_render::pcb::ViewOptions::default(), 2e-5);
        let build_ms = started.elapsed().as_secs_f64() * 1000.0;
        let scene_mb = megabytes((LIVE.load(Relaxed) - live).max(0) as u64);
        let started = Instant::now();
        built.scene.build_hit_index();
        let index_ms = started.elapsed().as_secs_f64() * 1000.0;
        let with_index_mb = megabytes((LIVE.load(Relaxed) - live).max(0) as u64);
        eprintln!("kcount scene round {round}: slots {}, prims+tris {}, build {build_ms:.0} ms, resident {scene_mb:.1} MB, hit index {index_ms:.0} ms, resident with index {with_index_mb:.1} MB", built.scene.slot_count(), built.scene.primitive_count());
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

#[test]
#[ignore = "release: Stale lit selection after deferred refresh is a visible wrong-state bug"]
fn a_selection_dropped_before_the_deferred_refresh_leaves_nothing_lit() {
    let project = crate::test_ref::demo_for("pf-edit-lit", "pic_programmer/pic_programmer.kicad_pro");
    let mut s = crate::shell::test_support::opened(project);
    s.set_view(View::Board);
    s.await_connected();
    s.waker = Some(Arc::new(|| {}));
    s.first_frame = true;
    settle(&mut s);
    let board = s.pcb.as_ref().unwrap().board().clone();
    let footprint = (0..board.footprints.len()).max_by_key(|&f| board.footprints[f].pads.len()).unwrap();
    let tracks: Vec<usize> = (0..board.tracks.len()).filter(|&t| matches!(board.tracks[t], kelvin_engine::pcb::track::BoardTrack::Track(_))).collect();
    let (track, warm_up) = (tracks[0], board.tracks[tracks[tracks.len() - 1]].uuid());
    for dx in [127_000, -127_000] {
        s.engine_apply(call("item.move", json!({ "ids": [warm_up.to_string()], "dx": dx, "dy": 0 }))).unwrap();
        settle(&mut s);
    }
    let cases = [
        (board.footprints[footprint].uuid, kelvin_render::pcb::footprint_items(&board, footprint).collect::<Vec<_>>(), "board_item.rotate", json!({})),
        (board.tracks[track].uuid(), vec![kelvin_render::pcb::ItemId::Track(track)], "item.move", json!({ "dx": 254_000, "dy": 0 })),
    ];
    for (id, items, command, mut args) in cases {
        let lit = |s: &State| {
            let pcb = s.pcb.as_ref().unwrap();
            items.iter().flat_map(|&item| pcb.handles(item).to_vec()).filter(|&h| s.canvases[BOARD].scene.emphasis(h) != kelvin_render::Emphasis::Normal).count()
        };
        s.set_selection(HashSet::from([id]));
        assert!(lit(&s) > 0, "{command}: the selected item is lit");
        let caught_up = s.pcb.as_ref().unwrap().catch_ups();
        args["ids"] = json!([id.to_string()]);
        s.defer_refresh = true;
        assert!(s.send_call_away(&call(command, args)), "{command} goes to the engine thread");
        s.hand_shown_board_over();
        s.take_engine_back();
        s.set_selection(HashSet::new());
        s.finish_edit();
        settle(&mut s);
        assert!(s.pcb.as_ref().unwrap().catch_ups() > caught_up, "{command}: the rebuild took the in-place path");
        assert_eq!(lit(&s), 0, "{command}: nothing stays lit");
    }
}

#[test]
#[ignore = "release: generator: cargo test -p kelvin-app --bin kelvin-app the_frame_of_an_edit_shows_the_ratsnest_that_the_rebuild_will_show -- --ignored: the ratsnest of the frame that shows an edit, on the jetson board"]
fn the_frame_of_an_edit_shows_the_ratsnest_that_the_rebuild_will_show() {
    let mut s = jetson();
    let (small, track) = {
        let board = s.engine.as_ref().unwrap().design().pcb();
        let small = board.footprints.iter().find(|f| (8..=16).contains(&f.pads.len())).unwrap_or(&board.footprints[0]).uuid.to_string();
        let track = board.tracks[board.tracks.len() / 2].uuid().to_string();
        (small, track)
    };
    let steps: Vec<(&str, Step)> = vec![
        ("delete-track", Step::Apply(call("item.delete", json!({ "ids": [track] })))),
        ("undo-delete-track", Step::Undo),
        ("move-small-footprint", Step::Apply(call("item.move", json!({ "ids": [small], "dx": 2_540_000, "dy": -1_270_000 })))),
        ("move-small-footprint-again", Step::Apply(call("item.move", json!({ "ids": [small], "dx": 2_540_000, "dy": 0 })))),
        ("undo-move", Step::Undo),
    ];
    let boxes = |s: &State| s.pcb.as_ref().map(|pcb| pcb.ratsnest_boxes(&s.canvases[BOARD].scene));
    let mut bad = Vec::new();
    for (name, step) in &steps {
        let before = boxes(&s);
        let started = Instant::now();
        assert!(sent_away(&mut s, step), "{name} must go through the engine thread");
        let frame_ms = started.elapsed().as_secs_f64() * 1000.0;
        let in_the_frame = boxes(&s);
        settle(&mut s);
        let settled_ms = started.elapsed().as_secs_f64() * 1000.0;
        let after = boxes(&s);
        eprintln!("kcount ratsnest {name}: frame at {frame_ms:.0} ms, rebuild in at {settled_ms:.0} ms; lines before {:?}, in the frame {:?}, after {:?}; changed {}", before.as_ref().map(Vec::len), in_the_frame.as_ref().map(Vec::len), after.as_ref().map(Vec::len), before != after);
        if in_the_frame.is_some() && in_the_frame != after {
            bad.push(*name);
        }
    }
    assert!(bad.is_empty(), "the frame of the edit shows an old ratsnest after {bad:?}");
}
