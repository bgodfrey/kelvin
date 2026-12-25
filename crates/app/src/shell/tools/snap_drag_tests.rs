use std::collections::{BTreeSet, HashSet};
use std::time::Instant;

use kelvin_engine::action::grid_helper::GridHelperGrids;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::point_types::PT_CENTER;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::layer::PcbLayerId;
use rune::{Mods, Tx};

use super::super::{Active, board, pointer_snapped, world};
use super::{Anchor, Magnetic, Snapper, item_anchors};
use crate::shell::{BOARD, State, View};

fn jetson_path() -> &'static str {
    crate::test_ref::demo("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro")
}

fn dragging(path: &str) -> State {
    let mut s = crate::shell::test_support::opened(path);
    s.canvases[BOARD].set_viewport([1440.0, 900.0]);
    s.set_view(View::Board);
    super::super::bench_drag_scene(&mut s);
    s
}

fn circle(k: usize, n: usize) -> [f32; 2] {
    let a = k as f32 / n as f32 * std::f32::consts::TAU;
    [720.0 + 150.0 * a.cos(), 450.0 + 150.0 * a.sin()]
}

fn pct(mut v: Vec<f64>, q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((q / 100.0) * (v.len() - 1) as f64).round() as usize]
}


fn parts(s: &State, lo: V2, hi: V2, split: &mut [(&str, Vec<f64>)]) {
    use kelvin_engine::pcb::expr::item::ItemId;
    use std::collections::BTreeSet;
    let host = super::board::host(s).unwrap();
    let (pcb, b) = (host.pcb, host.board);
    let scene = &s.canvases[host.canvas].scene;
    let t = Instant::now();
    let handles = scene.query(lo, hi);
    split[0].1.push(t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let mut items: Vec<ItemId> = handles.into_iter().filter_map(|h| pcb.item_of(h).and_then(super::board::engine_item)).collect();
    items.sort();
    items.dedup();
    split[1].1.push(t.elapsed().as_secs_f64() * 1e3);
    let footprints: BTreeSet<usize> = items.iter().filter_map(|i| i.parent_footprint()).collect();
    let mut out = Vec::new();
    let t = Instant::now();
    let n = footprints.len();
    let mut worst = (0.0, 0, 0);
    for f in footprints {
        let one = Instant::now();
        super::footprint_anchors(s, &host, f, &mut out);
        let ms = one.elapsed().as_secs_f64() * 1e3;
        if ms > worst.0 {
            worst = (ms, b.footprints[f].pads.len(), b.footprints[f].drawings.len());
        }
    }
    split[2].1.push(t.elapsed().as_secs_f64() * 1e3);
    if t.elapsed().as_secs_f64() > 1e-3 {
        eprintln!("footprints {n}, worst {:.3} ms with {} pads {} drawings, box {:?}", worst.0, worst.1, worst.2, (lo, hi));
    }
    let t = Instant::now();
    let magnetic = super::Magnetic::of(s);
    for &item in &items {
        super::item_anchors(b, item, magnetic, &mut out);
    }
    split[3].1.push(t.elapsed().as_secs_f64() * 1e3);
    split[4].1.push(out.len() as f64);
}

fn boards_path() -> [&'static str; 5] {
    [
        jetson_path(),
        crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"),
        crate::test_ref::demo("video/video.kicad_pro"),
        crate::test_ref::demo("complex_hierarchy/complex_hierarchy.kicad_pro"),
        crate::test_ref::demo("royalblue54L_feather/RoyalBlue54L-Feather.kicad_pro"),
    ]
}

fn start_board_anchors(s: &State, lo: V2, hi: V2, keep: &dyn Fn(Kiid) -> bool) -> Vec<Anchor> {
    let Some(host) = board::host(s) else { return Vec::new() };
    let (pcb, b) = (host.pcb, host.board);
    let scene = &s.canvases[host.canvas].scene;
    let top = |item: ItemId| host.top(item).uuid(b);
    let mut items: Vec<ItemId> = scene.query(lo, hi).into_iter().filter_map(|h| pcb.item_of(h).and_then(board::engine_item)).filter(|&i| keep(top(i))).collect();
    items.sort();
    items.dedup();
    if !s.snap_all_layers() {
        let active = PcbLayerId(i32::from(s.doc.active_layer.0));
        items.retain(|item| item.is_on_layer(b, active));
    }
    let footprints: BTreeSet<usize> = items.iter().filter_map(|i| i.parent_footprint()).collect();
    let mut out = Vec::new();
    for f in footprints {
        start_footprint_anchors(s, &host, f, &mut out);
    }
    let magnetic = Magnetic::of(s);
    for item in items {
        item_anchors(b, item, magnetic, &mut out);
    }
    for anchor in &mut out {
        anchor.pos = board::mirror(s, anchor.pos);
    }
    out
}

fn start_footprint_anchors(s: &State, host: &board::Host, f: usize, out: &mut Vec<Anchor>) {
    let fp = &host.board.footprints[f];
    out.extend(fp.points.iter().map(|p| Anchor { pos: p.pos, types: PT_CENTER }));
    out.push(Anchor { pos: fp.pos, types: PT_CENTER });
    let (pcb, scene) = (host.pcb, &s.canvases[host.canvas].scene);
    let parts = (0..fp.pads.len()).map(|p| kelvin_render::pcb::ItemId::FpPad(f, p)).chain((0..fp.drawings.len()).map(|d| kelvin_render::pcb::ItemId::FpDrawing(f, d)));
    if let Some((lo, hi)) = parts.filter_map(|part| crate::shell::sheets::box_of(scene, pcb.handles(part))).reduce(crate::shell::sheets::join) {
        let center = board::mirror(s, V2::new(lo.x + (hi.x - lo.x) / 2, lo.y + (hi.y - lo.y) / 2));
        let grid = s.grid() as f64;
        if f64::from(center.x - fp.pos.x).hypot(f64::from(center.y - fp.pos.y)) > grid * std::f64::consts::SQRT_2 {
            out.push(Anchor { pos: center, types: PT_CENTER });
        }
    }
}

fn moving_ids(s: &State) -> HashSet<Kiid> {
    match &s.tools.active {
        Some(Active::Move(m)) => m.ids.iter().copied().collect(),
        _ => HashSet::new(),
    }
}

fn without_boxes<T>(s: &mut State, run: impl FnOnce(&State) -> T) -> T {
    let Some(Active::Move(m)) = &mut s.tools.active else { return run(s) };
    let kept = m.boxes.take();
    let out = run(s);
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.boxes = kept;
    }
    out
}

fn cached(s: &State) -> bool {
    board::host(s).is_some_and(|host| super::part_boxes(s, &host).is_some())
}

fn positions(n: usize) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = (0..n).map(|k| circle(k, n)).collect();
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    for _ in 0..n {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.push([(seed % 1440) as f32, ((seed >> 20) % 900) as f32]);
    }
    out
}

#[test]
#[ignore = "release: generator: cargo test -p kelvin-app --bin kelvin-app the_snap_of_a_drag_with_the_part_boxes_equals_the_snap_of_the_start_commit_on_real_boards -- --ignored: opens five corpus projects, jetson among them"]
fn the_snap_of_a_drag_with_the_part_boxes_equals_the_snap_of_the_start_commit_on_real_boards() {
    let mut checked = 0;
    for path in boards_path() {
        for zoom in [1.0, 4.0] {
            let mut s = dragging(path);
            if !matches!(s.tools.active, Some(Active::Move(_))) {
                continue;
            }
            if zoom != 1.0 {
                let c = &mut s.canvases[BOARD];
                let (center, scale) = (c.center, c.points_per_nm * zoom);
                c.jump_to((center, scale));
            }
            let (mut frames, mut hits) = (0, 0);
            for point in positions(120) {
                s.ui.pointer = Some(point);
                super::super::moved(&mut s, point, &mut Tx::default());
                frames += 1;
                hits += usize::from(cached(&s));
                let moving = moving_ids(&s);
                let at = world(&s, point);
                for half in [(super::SNAP_SIZE * super::super::per_point(&s) / 2.0) as i32, (super::super::per_point(&s) * 200.0) as i32] {
                    for centre in [at, at + V2::new(half / 3, -half / 2)] {
                        let (lo, hi) = (V2::new(centre.x - half, centre.y - half), V2::new(centre.x + half, centre.y + half));
                        let all = super::board_anchors(&s, lo, hi, &|_| true);
                        assert_eq!(all, start_board_anchors(&s, lo, hi, &|_| true), "{path}: the anchors of every item at {point:?}");
                        let fixed = super::board_anchors(&s, lo, hi, &|id| !moving.contains(&id));
                        assert_eq!(fixed, start_board_anchors(&s, lo, hi, &|id| !moving.contains(&id)), "{path}: the anchors of the items that stay at {point:?}");
                    }
                }
                let cursor = pointer_snapped(&s);
                assert_eq!(cursor, without_boxes(&mut s, pointer_snapped), "{path}: the cursor snap at {point:?}");
                let snapper = match &s.tools.active {
                    Some(Active::Move(m)) => m.snapper.clone(),
                    _ => Snapper::default(),
                };
                let keep = |id: Kiid| !moving.contains(&id);
                let new = super::best_snap_at(&s, at, Mods::default(), &mut snapper.clone(), &keep, GridHelperGrids::Current, 1_000);
                let old = without_boxes(&mut s, |s| super::best_snap_at(s, at, Mods::default(), &mut snapper.clone(), &keep, GridHelperGrids::Current, 1_000));
                assert_eq!(new, old, "{path}: the move snap at {point:?}");
                checked += 1;
            }
            eprintln!("{path} zoom {zoom}: {frames} frames, part boxes in use on {hits}");
            assert!(hits * 2 > frames, "{path}: the part boxes are in use on most frames");
        }
    }
    assert!(checked > 0, "no corpus project was found");
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app the_parts_of_a_drag_frame_on_jetson -- --ignored: opens the jetson project; prints the parts of a drag frame"]
fn the_parts_of_a_drag_frame_on_jetson() {
    let mut s = dragging(jetson_path());
    let n = 240;
    let (mut moved, mut cursor, mut anchors, mut hover) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut split: Vec<(&str, Vec<f64>)> = ["query", "items", "footprints", "item anchors", "count"].map(|name| (name, Vec::new())).to_vec();
    for k in 0..n {
        let point = circle(k, n);
        s.ui.pointer = Some(point);
        let t = Instant::now();
        super::super::moved(&mut s, point, &mut Tx::default());
        moved.push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        let _ = pointer_snapped(&s);
        cursor.push(t.elapsed().as_secs_f64() * 1e3);
        let at = world(&s, point);
        let half = (super::SNAP_SIZE * super::super::per_point(&s) / 2.0) as i32;
        let t = Instant::now();
        let _ = super::board_anchors(&s, V2::new(at.x - half, at.y - half), V2::new(at.x + half, at.y + half), &|_| true);
        anchors.push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        let _ = super::construction::hover_batch(&s, at, &|_| true);
        hover.push(t.elapsed().as_secs_f64() * 1e3);
        parts(&s, V2::new(at.x - half, at.y - half), V2::new(at.x + half, at.y + half), &mut split);
    }
    for (name, v) in split {
        eprintln!("{name}: p50 {:.3} p95 {:.3} max {:.3} ms", pct(v.clone(), 50.0), pct(v.clone(), 95.0), pct(v, 100.0));
    }
    let _ = Mods::default();
    for (name, v) in [("moved", moved), ("cursor snap", cursor), ("anchors", anchors), ("hover", hover)] {
        eprintln!("{name}: p50 {:.3} p95 {:.3} max {:.3} ms", pct(v.clone(), 50.0), pct(v.clone(), 95.0), pct(v, 100.0));
    }
}
