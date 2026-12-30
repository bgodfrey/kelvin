use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;

use super::{BoardScene, Inputs, ItemId, ViewOptions};
use crate::scene::{Emphasis, Handle};

fn boards() -> Vec<(&'static str, Board, f64)> {
    let preview = kelvin_engine::pcb::parse_board(include_str!("../color_preview_board.kicad_pcb")).expect("the preview board parses");
    vec![("preview", preview.clone(), 2e-5), ("preview zoomed out", preview, 5e-6)]
}

fn build(board: &Board, zoom: f64, joined: bool) -> BoardScene {
    BoardScene::built_from(board, &Inputs::default(), ViewOptions::default(), zoom, joined)
}

fn mulberry(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

fn probes(scene: &BoardScene, board: &Board, count: usize) -> Vec<V2> {
    let mut seed = 12345u64;
    let mut out = Vec::new();
    let items: Vec<ItemId> = super::board_items(board);
    let mut with_box: Vec<(V2, V2)> = Vec::new();
    for &item in &items {
        for &h in scene.handles(item) {
            if let Some(b) = scene.scene.bounds(h) {
                with_box.push(b);
            }
        }
    }
    for _ in 0..count {
        let (lo, hi) = with_box[(mulberry(&mut seed) as usize) % with_box.len()];
        let rx = (mulberry(&mut seed) % 1000) as i64;
        let ry = (mulberry(&mut seed) % 1000) as i64;
        let x = lo.x as i64 + (hi.x as i64 - lo.x as i64) * rx / 1000;
        let y = lo.y as i64 + (hi.y as i64 - lo.y as i64) * ry / 1000;
        out.push(V2::new(x as i32, y as i32));
    }
    out
}

type Entry = (Option<ItemId>, u64, (V2, V2));

fn by_prim(scene: &BoardScene, at: V2, slop: i32) -> Vec<Entry> {
    scene.scene.hit_test_by_prim(at, slop).into_iter().map(|(h, d, b)| (scene.item_of(h), d.to_bits(), b)).collect()
}

fn per_item_min(scene: &BoardScene, at: V2, slop: i32) -> Vec<(Option<ItemId>, u64)> {
    let mut m: std::collections::BTreeMap<Option<ItemId>, f64> = Default::default();
    for (h, d) in scene.scene.hit_test(at, slop) {
        let e = m.entry(scene.item_of(h)).or_insert(f64::INFINITY);
        *e = e.min(d);
    }
    m.into_iter().map(|(k, v)| (k, v.to_bits())).collect()
}

fn items_in(scene: &BoardScene, lo: V2, hi: V2) -> Vec<Option<ItemId>> {
    let mut v: Vec<Option<ItemId>> = scene.scene.query(lo, hi).into_iter().map(|h| scene.item_of(h)).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
#[ignore = "release: Joined-run hits/queries equal one-slot-per-shape over 4000 probes x 4 slops on corpus boards"]
fn hits_and_queries_of_a_scene_with_joined_runs_equal_those_of_one_slot_for_each_shape() {
    for (name, board, zoom) in boards() {
        let (new, old) = (build(&board, zoom, true), build(&board, zoom, false));
        assert!(new.scene.slot_count() < old.scene.slot_count());
        let points = probes(&old, &board, 4000);
        let (mut diff_hits, mut diff_min, mut diff_first, mut diff_query, mut examples) = (0, 0, 0, 0, Vec::new());
        for &at in &points {
            for slop in [0, 3_000, 30_000, 150_000] {
                let (a, b) = (by_prim(&new, at, slop), by_prim(&old, at, slop));
                if a != b {
                    diff_hits += 1;
                    if examples.len() < 5 {
                        examples.push(format!("by_prim {at:?} slop {slop}: new {a:?} old {b:?}"));
                    }
                }
                if per_item_min(&new, at, slop) != per_item_min(&old, at, slop) {
                    diff_min += 1;
                }
                let first = |s: &BoardScene| s.scene.first_hit(at, slop, &|_| true).and_then(|h| s.item_of(h));
                if first(&new) != first(&old) {
                    diff_first += 1;
                }
                let (lo, hi) = (V2::new(at.x - slop.max(1000), at.y - slop.max(1000)), V2::new(at.x + slop.max(1000), at.y + slop.max(1000)));
                if items_in(&new, lo, hi) != items_in(&old, lo, hi) {
                    diff_query += 1;
                    if examples.len() < 10 {
                        let (a, b) = (items_in(&new, lo, hi), items_in(&old, lo, hi));
                        let extra: Vec<_> = a.iter().filter(|i| !b.contains(i)).collect();
                        let missing: Vec<_> = b.iter().filter(|i| !a.contains(i)).collect();
                        examples.push(format!("query {lo:?}..{hi:?}: only new {extra:?}, only old {missing:?}"));
                    }
                }
            }
        }
        assert_eq!((diff_hits, diff_min, diff_first), (0, 0, 0), "{name}: hover and pick answers differ: {examples:?}");
        assert_eq!(diff_query, 0, "{name}: Scene::query answers differ: {examples:?}");
    }
}

#[test]
#[ignore = "release: Hits/queries after a drag equal one-slot scene over 1500 probes; corpus boards and drag"]
fn hits_and_queries_after_a_drag_equal_those_of_one_slot_for_each_shape() {
    for (name, board, zoom) in boards() {
        let (mut new, mut old) = (build(&board, zoom, true), build(&board, zoom, false));
        let items: Vec<ItemId> = super::board_items(&board).into_iter().filter(|&i| old.handles(i).len() > 1).step_by(7).take(40).collect();
        let hs = |s: &BoardScene| -> Vec<Handle> { items.iter().flat_map(|&i| s.handles(i).to_vec()).collect() };
        let by = V2::new(150_000, -90_000);
        let (hn, ho) = (hs(&new), hs(&old));
        new.scene.translate_all(&hn, by);
        old.scene.translate_all(&ho, by);
        let points = probes(&old, &board, 1500);
        let mut diffs = 0;
        for &at in &points {
            for slop in [0, 30_000] {
                if by_prim(&new, at, slop) != by_prim(&old, at, slop) {
                    diffs += 1;
                }
                let (lo, hi) = (V2::new(at.x - 5000, at.y - 5000), V2::new(at.x + 5000, at.y + 5000));
                if items_in(&new, lo, hi) != items_in(&old, lo, hi) {
                    diffs += 1;
                }
            }
        }
        assert_eq!(diffs, 0, "{name}");
    }
}

fn kux_all_lit_out(scene: &BoardScene) -> (usize, bool) {
    (scene.scene.emphasis_words().iter().filter(|&&word| word != 0).count(), scene.scene.layers.iter().all(|layer| layer.highlighted.is_empty()))
}

#[test]
#[ignore = "release: Bulk highlight of joined slots draws single-slot pixels on a corpus board; 900x600 GPU render"]
fn kux_a_bulk_highlight_of_joined_slots_draws_the_pixels_of_one_slot_for_each_shape() {
    let (_, board, zoom) = boards().remove(0);
    let (mut joined, mut single) = (build(&board, zoom, true), build(&board, zoom, false));
    let items: Vec<ItemId> = super::board_items(&board);
    let picked: Vec<ItemId> = items.iter().copied().step_by(3).collect();
    let shared = picked.iter().filter(|&&i| joined.handles(i).len() < single.handles(i).len()).count();
    assert!(shared > 0, "no picked item has a slot of several primitives");
    let boxes = items.iter().flat_map(|&i| single.handles(i).to_vec()).filter_map(|h| single.scene.bounds(h));
    let (lo, hi) = boxes.reduce(|a, b| (V2::new(a.0.x.min(b.0.x), a.0.y.min(b.0.y)), V2::new(a.1.x.max(b.1.x), a.1.y.max(b.1.y)))).unwrap();
    let size = (900, 600);
    let camera = crate::camera::Camera { center: [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], pixels_per_nm: (900.0 / f64::from(hi.x - lo.x)).min(600.0 / f64::from(hi.y - lo.y)), rotation_deg: 0.0 };
    let draw = |scene: &BoardScene| crate::headless::render_rgba(&scene.scene, &camera, size);
    let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
    let plain = draw(&joined);
    assert_eq!(differ(&plain, &draw(&single)), 0, "joined and single slots draw the same board");
    let bulk: Vec<(ItemId, Emphasis)> = picked.iter().copied().cycle().take(super::MANY_ITEMS + picked.len()).map(|item| (item, Emphasis::Highlight)).collect();
    joined.set_emphasis_all(&bulk);
    picked.iter().for_each(|&item| single.set_emphasis(item, Emphasis::Highlight));
    joined.scene.dim_normal = true;
    single.scene.dim_normal = true;
    let lit = draw(&joined);
    let changed = differ(&lit, &plain);
    let wrong = differ(&lit, &draw(&single));
    eprintln!("KUX joined slots: {shared} picked items share slots; the highlight changes {changed} pixels; {wrong} differ from single slots");
    assert!(changed > 100);
    assert_eq!(wrong, 0);
    for &item in &items {
        let expected = picked.contains(&item);
        assert!(joined.handles(item).iter().all(|&h| (joined.scene.emphasis(h) == Emphasis::Highlight) == expected), "{item:?}: a neighbour in the same word changed");
    }
    joined.scene.clear_emphasis();
    assert_eq!(kux_all_lit_out(&joined), (0, true));
    assert_eq!(differ(&draw(&joined), &plain), 0, "cleared, the board is drawn as before");
}
