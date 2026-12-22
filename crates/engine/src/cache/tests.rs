use std::path::PathBuf;
use std::sync::Arc;

use rayon::prelude::*;

use super::ktri::{self, FillInput, Ring};
use super::writer::Writer;
use super::{kpic, Cache, CacheError, Key, Kind};
use crate::geom::shape_poly_set::{ShapePolySet, Tri, TriangulatedPolygon};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::pcb::connectivity::algo::cache_zone_triangulations_with;

static THE_PROCESS_WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone_on_the_process_writer() -> std::sync::MutexGuard<'static, ()> {
    THE_PROCESS_WRITER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> (Cache, Scratch) {
    let dir = crate::test_ref::scratch(&format!("cache-tests-{name}"));
    (Cache::at(&dir), Scratch(dir))
}

fn key_of(seed: u64) -> Key {
    Key::builder(Kind::ZoneTriangulation).number(seed).finish()
}

fn entry_file(cache: &Cache, key: &Key) -> PathBuf {
    let hex: String = key.0.iter().map(|byte| format!("{byte:02x}")).collect();
    cache.dir().join("ktri").join(&hex[..2]).join(format!("{hex}.ktri"))
}

fn square(side: i32, offset: i32) -> Vec<V2> {
    vec![V2 { x: offset, y: offset }, V2 { x: offset + side, y: offset }, V2 { x: offset + side, y: offset + side }, V2 { x: offset, y: offset + side }]
}

fn triangulated(rings: &[Vec<V2>]) -> Arc<ShapePolySet> {
    let mut poly = ShapePolySet::new();
    for ring in rings {
        let mut chain = ShapeLineChain::from_points(ring, true);
        chain.set_closed(true);
        poly.add_outline(&chain);
    }
    poly.cache_triangulation(true, false);
    assert!(poly.is_triangulation_up_to_date());
    Arc::new(poly)
}

fn digest(poly: &ShapePolySet) -> String {
    (0..poly.triangulated_poly_count()).map(|index| format!("{:?}", poly.triangulated_polygon(index as i32))).collect::<Vec<_>>().join("\n")
}

fn rings_of(fills: &[&[Vec<V2>]]) -> Vec<Vec<Ring>> {
    fills.iter().map(|rings| rings.iter().map(|ring| Ring::of(ring)).collect()).collect()
}

fn rings_of_two_fills() -> Vec<Vec<Ring>> {
    rings_of(&[&[square(1_000_000, 0), square(500_000, 3_000_000)], &[square(2_000_000, 10)]])
}

fn payload_of_two_fills() -> (Vec<u8>, Vec<Arc<ShapePolySet>>) {
    let fills = vec![triangulated(&[square(1_000_000, 0), square(500_000, 3_000_000)]), triangulated(&[square(2_000_000, 10)])];
    (ktri::encode(&fills.iter().cloned().map(Some).collect::<Vec<_>>()), fills)
}

#[test]
fn an_entry_that_was_put_is_got_back_and_an_absent_one_says_so() {
    let (cache, _scratch) = scratch("round");
    let key = key_of(1);
    assert_eq!(cache.get(Kind::ZoneTriangulation, &key).err(), Some(CacheError::Absent));
    assert!(cache.put(Kind::ZoneTriangulation, &key, b"payload bytes"));
    assert_eq!(cache.get(Kind::ZoneTriangulation, &key).expect("the entry is there").payload(), b"payload bytes");
}

#[test]
fn an_entry_cut_at_every_length_and_flipped_at_every_place_is_refused_without_a_panic() {
    let (cache, _scratch) = scratch("damage");
    let key = key_of(2);
    let payload: Vec<u8> = (0..300u32).map(|n| (n * 7) as u8).collect();
    cache.put(Kind::ZoneTriangulation, &key, &payload);
    let path = entry_file(&cache, &key);
    let original = std::fs::read(&path).expect("the entry is written");
    for length in 0..original.len() {
        std::fs::write(&path, &original[..length]).expect("the cut file is written");
        assert!(cache.get(Kind::ZoneTriangulation, &key).is_err(), "cut at {length}");
    }
    for place in 0..original.len() {
        let mut flipped = original.clone();
        flipped[place] ^= 0x01;
        std::fs::write(&path, &flipped).expect("the flipped file is written");
        assert!(matches!(cache.get(Kind::ZoneTriangulation, &key), Err(CacheError::Damaged(_))), "flip at {place}");
    }
    let mut longer = original.clone();
    longer.push(0);
    std::fs::write(&path, &longer).expect("the longer file is written");
    assert!(cache.get(Kind::ZoneTriangulation, &key).is_err());
}

#[test]
fn a_damaged_entry_is_overwritten_by_the_next_write() {
    let (cache, _scratch) = scratch("overwritten");
    let key = key_of(3);
    cache.put(Kind::ZoneTriangulation, &key, b"abc");
    let path = entry_file(&cache, &key);
    std::fs::write(&path, b"not an entry").expect("the file is damaged");
    assert!(cache.get(Kind::ZoneTriangulation, &key).is_err());
    assert!(cache.put(Kind::ZoneTriangulation, &key, b"abc"));
    assert_eq!(cache.get(Kind::ZoneTriangulation, &key).expect("the entry is written again").payload(), b"abc");
}

#[test]
fn a_file_with_a_valid_header_and_checksum_under_the_name_of_another_key_is_refused() {
    let (cache, _scratch) = scratch("name");
    let (first, second) = (key_of(4), key_of(5));
    let (payload, _) = payload_of_two_fills();
    cache.put(Kind::ZoneTriangulation, &first, &payload);
    let target = entry_file(&cache, &second);
    std::fs::create_dir_all(target.parent().expect("a folder")).expect("the folder is made");
    std::fs::copy(entry_file(&cache, &first), &target).expect("the file is copied");
    assert_eq!(cache.get(Kind::ZoneTriangulation, &second).err(), Some(CacheError::Damaged("key of another input")));
}

#[test]
fn the_triangles_of_a_fill_come_back_equal() {
    let (payload, fills) = payload_of_two_fills();
    let decoded = ktri::decode(&payload, &rings_of_two_fills()).expect("the payload decodes");
    for (decoded, fill) in decoded.into_iter().zip(&fills) {
        let mut poly = ShapePolySet::new();
        poly.install_triangulation(decoded.expect("the fill is stored"));
        assert_eq!(digest(&poly), digest(fill));
    }
}

#[test]
fn the_key_moves_with_every_vertex_zone_layer_and_ring_boundary() {
    let ring = square(1000, 0);
    let base = ktri::key(&[FillInput { zone: 0, layer: 0, rings: vec![(&ring, true)] }]);
    assert_eq!(base, ktri::key(&[FillInput { zone: 0, layer: 0, rings: vec![(&ring, true)] }]));
    for k in 0..ring.len() {
        for axis in 0..2 {
            let mut moved = ring.clone();
            if axis == 0 { moved[k].x += 1 } else { moved[k].y += 1 }
            assert_ne!(base, ktri::key(&[FillInput { zone: 0, layer: 0, rings: vec![(&moved, true)] }]), "vertex {k} axis {axis}");
        }
    }
    assert_ne!(base, ktri::key(&[FillInput { zone: 1, layer: 0, rings: vec![(&ring, true)] }]));
    assert_ne!(base, ktri::key(&[FillInput { zone: 0, layer: 1, rings: vec![(&ring, true)] }]));
    let (left, right) = ring.split_at(2);
    assert_ne!(base, ktri::key(&[FillInput { zone: 0, layer: 0, rings: vec![(left, true), (right, true)] }]));
    assert_ne!(base, ktri::key(&[FillInput { zone: 0, layer: 0, rings: vec![(&ring, false)] }]), "the closed flag");
    assert_ne!(base, Key::builder(Kind::ZoneTriangulation).finish());
}

#[test]
fn a_fill_that_was_never_triangulated_comes_back_as_not_stored() {
    let fills = vec![None, Some(triangulated(&[square(1000, 0)]))];
    let decoded = ktri::decode(&ktri::encode(&fills), &rings_of(&[&[], &[square(1000, 0)]])).expect("the payload decodes");
    assert!(decoded[0].is_none() && decoded[1].is_some());
}

#[test]
fn fifty_thousand_random_damages_of_a_payload_are_refused_or_decode_to_valid_indices_without_a_panic() {
    let (payload, _) = payload_of_two_fills();
    let rings = rings_of_two_fills();
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let damages: Vec<(u64, u64, u64)> = (0..50_000).map(|_| (next(), next(), next())).collect();
    let refused = damages
        .par_iter()
        .map(|&(kind, place, value)| {
            let mut damaged = payload.clone();
            let place = place as usize % damaged.len();
            match kind % 4 {
                0 => damaged[place] = value as u8,
                1 => damaged.truncate(place),
                2 => {
                    let end = (place + 4).min(damaged.len());
                    damaged[place..end].copy_from_slice(&u32::MAX.to_le_bytes()[..end - place]);
                }
                _ => damaged.extend_from_slice(&value.to_le_bytes()),
            }
            match ktri::decode(&damaged, &rings) {
                Err(_) => 1usize,
                Ok(fills) => {
                    for polygons in fills.into_iter().flatten() {
                        for polygon in polygons {
                            assert!(polygon.triangles().all(|tri| [tri.a, tri.b, tri.c].iter().all(|&index| index >= 0 && (index as usize) < polygon.vertices().len())));
                        }
                    }
                    0
                }
            }
        })
        .sum::<usize>();
    assert!(refused > 10_000, "only {refused} of 50,000 damages were refused");
}

#[test]
fn a_checksummed_payload_with_a_triangle_outside_its_vertices_or_a_source_outside_the_fill_is_refused() {
    let mut polygon = TriangulatedPolygon::new(0);
    polygon.set_vertices(&square(10, 0));
    polygon.set_triangles(&[Tri { a: 0, b: 1, c: 4 }]);
    let mut poly = ShapePolySet::new();
    poly.install_triangulation(vec![polygon]);
    let payload = ktri::encode(&[Some(Arc::new(poly))]);
    let rings = rings_of(&[&[square(10, 0)]]);
    assert_eq!(ktri::decode(&payload, &rings).err(), Some(CacheError::Damaged("triangle outside its vertices")));
    let mut polygon = TriangulatedPolygon::new(3);
    polygon.set_vertices(&square(10, 0));
    polygon.set_triangles(&[Tri { a: 0, b: 1, c: 2 }]);
    let mut poly = ShapePolySet::new();
    poly.install_triangulation(vec![polygon]);
    let payload = ktri::encode(&[Some(Arc::new(poly))]);
    assert_eq!(ktri::decode(&payload, &rings).err(), Some(CacheError::Damaged("source outline outside the fill")));
}

#[test]
fn a_claimed_count_larger_than_the_file_allocates_nothing() {
    let mut payload = Vec::new();
    payload.extend_from_slice(&1u32.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());
    let mut block = Vec::new();
    block.extend_from_slice(&1u32.to_le_bytes());
    block.extend_from_slice(&0i32.to_le_bytes());
    block.extend_from_slice(&u32::MAX.to_le_bytes());
    block.extend_from_slice(&u32::MAX.to_le_bytes());
    payload.extend_from_slice(&(block.len() as u64).to_le_bytes());
    payload.extend_from_slice(&block);
    let rings = rings_of(&[&[square(10, 0)]]);
    assert!(ktri::decode(&payload, &rings).is_err());
    let mut huge = payload.clone();
    huge[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(ktri::decode(&huge, &rings).is_err());
}

#[test]
fn two_writers_of_the_same_key_leave_one_good_entry_and_no_temporary_file() {
    let (cache, _scratch) = scratch("race");
    let key = key_of(6);
    let (payload, _) = payload_of_two_fills();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..20 {
                    cache.put(Kind::ZoneTriangulation, &key, &payload);
                    assert!(cache.get(Kind::ZoneTriangulation, &key).is_ok_and(|entry| entry.payload() == &payload[..]));
                }
            });
        }
    });
    assert_eq!(cache.get(Kind::ZoneTriangulation, &key).expect("one entry stands").payload(), &payload[..]);
    let folder = entry_file(&cache, &key).parent().expect("a folder").to_path_buf();
    let names: Vec<String> = std::fs::read_dir(folder).expect("the folder is read").flatten().map(|file| file.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 1, "{names:?}");
}

#[test]
fn a_write_onto_an_entry_that_another_process_holds_open_fails_quietly_and_leaves_no_temporary_file() {
    let (cache, _scratch) = scratch("held");
    let key = key_of(7);
    cache.put(Kind::ZoneTriangulation, &key, b"first");
    let held = std::fs::File::open(entry_file(&cache, &key)).expect("the entry is held open");
    cache.put(Kind::ZoneTriangulation, &key, b"second, longer than the first");
    let folder = entry_file(&cache, &key).parent().expect("a folder").to_path_buf();
    assert_eq!(std::fs::read_dir(&folder).expect("the folder is read").count(), 1);
    drop(held);
    assert!(cache.get(Kind::ZoneTriangulation, &key).is_ok());
}

#[test]
fn the_sweep_removes_the_oldest_entries_down_to_four_fifths_of_the_bound_and_old_temporary_files() {
    let (cache, _scratch) = scratch("sweep");
    let payload = vec![7u8; 1000];
    let size = (super::HEADER_BYTES + payload.len() + super::TRAILER_BYTES) as u64;
    let keys: Vec<Key> = (10..20).map(key_of).collect();
    for (age, key) in keys.iter().enumerate() {
        cache.put(Kind::ZoneTriangulation, key, &payload);
        let file = std::fs::OpenOptions::new().write(true).open(entry_file(&cache, key)).expect("the entry opens");
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(1000 - age as u64 * 10)).expect("the time is set");
    }
    let folder = entry_file(&cache, &keys[0]).parent().expect("a folder").to_path_buf();
    let stray = folder.join("tmp-0000000000000001");
    std::fs::write(&stray, b"KLVNCCH1 half").expect("the stray file is written");
    let foreign = folder.join("tmp-0000000000000003");
    std::fs::write(&foreign, b"not written by the cache").expect("the foreign file is written");
    for path in [&stray, &foreign] {
        std::fs::OpenOptions::new().write(true).open(path).expect("opens").set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).expect("the time is set");
    }
    let fresh = folder.join("tmp-0000000000000002");
    std::fs::write(&fresh, b"KLVNCCH1 half").expect("the fresh file is written");
    cache.sweep(size * 10);
    assert!(keys.iter().all(|key| entry_file(&cache, key).exists()));
    assert!(!stray.exists() && fresh.exists() && foreign.exists());
    cache.sweep(size * 5);
    let kept: Vec<bool> = keys.iter().map(|key| entry_file(&cache, key).exists()).collect();
    assert_eq!(kept, [vec![false; 6], vec![true; 4]].concat());
}

fn corpus_boards() -> Vec<PathBuf> {
    fn walk(folder: &std::path::Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).expect("the corpus is read").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "kicad_pcb") {
                found.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    walk(&crate::test_ref::reference("kicad/demos"), &mut paths);
    walk(&crate::test_ref::reference("kicad/qa/data"), &mut paths);
    paths.sort();
    paths
}

fn board_digest(board: &crate::pcb::board::Board) -> Vec<String> {
    board.zone_triangulations.entries().into_iter().map(|(job, poly)| format!("{job:?} {:?} {}", (0..poly.outline_count()).map(|index| poly.coutline(index).cpoints()).collect::<Vec<_>>(), digest(&poly))).collect()
}

#[test]
#[ignore = "release: Warm cache open equals cold open on every corpus board with zones; corpus-wide cost"]
fn a_warm_open_installs_the_same_triangulations_as_a_cold_open_on_every_corpus_board_with_zones() {
    let _alone = alone_on_the_process_writer();
    let (cache, _scratch) = scratch("corpus");
    let (mut with_zones, mut hits) = (0, 0);
    for path in corpus_boards() {
        let text = String::from_utf8_lossy(&std::fs::read(&path).expect("the board is read")).into_owned();
        let Ok(cold) = crate::pcb::parse_board(&text) else { continue };
        let (_, stored_before) = ktri::loads_and_stores_on_this_thread();
        cache_zone_triangulations_with(&cold, Some(cache.clone()));
        let stored = ktri::loads_and_stores_on_this_thread().1 - stored_before;
        let cold_digest = board_digest(&cold);
        if cold_digest.is_empty() {
            continue;
        }
        with_zones += 1;
        super::finish_writes();
        let warm = crate::pcb::parse_board(&text).expect("the board parses again");
        let before = ktri::loads_and_stores_on_this_thread().0;
        cache_zone_triangulations_with(&warm, Some(cache.clone()));
        let loaded = ktri::loads_and_stores_on_this_thread().0 - before;
        assert!(loaded >= stored, "{}: a written entry was refused", path.display());
        hits += loaded;
        assert_eq!(cold_digest, board_digest(&warm), "{}", path.display());
    }
    println!("cache corpus: {with_zones} boards with zones, {hits} warm loads");
    assert!(with_zones >= 100 && hits >= 100, "{with_zones} boards with zones, {hits} warm loads");
}

#[test]
fn a_cache_folder_that_cannot_be_written_changes_nothing() {
    static WRITER: Writer = Writer::new();
    let (blocked, _scratch) = scratch("blocked");
    let file = blocked.dir().join("a file where the folder should be");
    std::fs::write(&file, b"x").expect("the blocking file is written");
    let cache = Cache::at(&file);
    let key = key_of(8);
    assert!(!cache.put(Kind::ZoneTriangulation, &key, b"payload"));
    cache.sweep(0);
    assert!(cache.get(Kind::ZoneTriangulation, &key).is_err());
    store_on(&WRITER, cache.clone(), key, one_fill());
    WRITER.finish();
    assert_eq!(std::fs::read(&file).expect("the blocking file is still there"), b"x");
}

fn appears(file: &std::path::Path) -> bool {
    (0..500).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        file.exists()
    })
}

fn store_on(writer: &'static Writer, cache: Cache, key: Key, fills: Vec<Option<Arc<ShapePolySet>>>) {
    writer.store(cache, Kind::ZoneTriangulation, key, move || ktri::encode(&fills));
}

fn one_fill() -> Vec<Option<Arc<ShapePolySet>>> {
    vec![Some(triangulated(&[square(1000, 0)]))]
}

#[test]
fn held_writes_wait_for_the_release_and_later_ones_need_no_other_call() {
    static WRITER: Writer = Writer::new();
    let (cache, _scratch) = scratch("held-writes");
    let (first, second) = (key_of(20), key_of(21));
    WRITER.hold();
    store_on(&WRITER, cache.clone(), first, one_fill());
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!entry_file(&cache, &first).exists());
    WRITER.release();
    assert!(appears(&entry_file(&cache, &first)));
    store_on(&WRITER, cache.clone(), second, one_fill());
    assert!(appears(&entry_file(&cache, &second)));
}

#[test]
fn a_writer_holds_at_most_two_entries_drops_the_rest_and_finishing_writes_what_it_holds() {
    static WRITER: Writer = Writer::new();
    let (cache, _scratch) = scratch("finish");
    WRITER.hold();
    let keys: Vec<Key> = (30..50).map(key_of).collect();
    let fills = one_fill();
    for &key in &keys {
        store_on(&WRITER, cache.clone(), key, fills.clone());
    }
    assert!(Arc::strong_count(fills[0].as_ref().expect("a fill")) <= 3);
    WRITER.finish();
    assert_eq!(Arc::strong_count(fills[0].as_ref().expect("a fill")), 1);
    let written = keys.iter().filter(|key| entry_file(&cache, key).exists()).count();
    assert!(entry_file(&cache, &keys[0]).exists() && written <= 2, "{written} written");
    store_on(&WRITER, cache.clone(), keys[19], fills);
    WRITER.finish();
    assert!(entry_file(&cache, &keys[19]).exists());
}

fn plant(path: &std::path::Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder is made");
    std::fs::write(path, bytes).expect("the file is written");
    let file = std::fs::OpenOptions::new().write(true).open(path).expect("the file opens");
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200)).expect("the time is set");
}

#[test]
fn a_folder_with_other_content_is_not_used_and_nothing_in_it_is_touched() {
    let (home, _scratch) = scratch("not-a-cache");
    let hex = "a".repeat(64);
    let names = ["Documents/work/tmp-design-notes.txt".to_owned(), format!("ktri/ab/{hex}.ktri"), "ktri/ab/tmp-0000000000000001".to_owned()];
    for name in &names {
        plant(&home.dir().join(name), b"KLVNCCH1 precious");
    }
    let key = key_of(40);
    assert!(!home.put(Kind::ZoneTriangulation, &key, b"payload"));
    assert_eq!(home.get(Kind::ZoneTriangulation, &key).err(), Some(CacheError::Absent));
    home.sweep(0);
    for name in &names {
        assert!(home.dir().join(name).exists(), "{name} was removed");
    }
    assert_eq!(std::fs::read_dir(home.dir()).expect("the folder is read").count(), 2);
}

#[test]
fn the_sweep_removes_only_files_with_its_own_names_and_its_own_first_bytes() {
    let (cache, _scratch) = scratch("names");
    assert!(cache.put(Kind::ZoneTriangulation, &key_of(41), b"payload"));
    let hex = "a".repeat(64);
    let kept = [
        ("ktri/work/tmp-0000000000000001".to_owned(), true),
        ("ktri/ab/notes.txt".to_owned(), true),
        ("ktri/ab/tmp-design-notes.txt".to_owned(), true),
        (format!("ktri/ab/{hex}.kicad_pcb"), true),
        (format!("other/ab/{hex}.ktri"), true),
        (format!("ktri/ab/{hex}.ktri"), false),
        ("ktri/ab/tmp-0000000000000002".to_owned(), false),
    ];
    for (name, magic) in &kept {
        plant(&cache.dir().join(name), if *magic { b"KLVNCCH1 other" } else { b"someone else's file" });
    }
    cache.sweep(0);
    for (name, _) in &kept {
        assert!(cache.dir().join(name).exists(), "{name} was removed");
    }
}

#[cfg(unix)]
#[test]
fn neither_the_sweep_nor_a_write_nor_a_read_leaves_the_cache_through_a_link() {
    let (root, _scratch) = scratch("links");
    let outside = root.dir().join("outside");
    let key = key_of(50);
    let first = Cache::at(root.dir().join("first"));
    assert!(first.put(Kind::ZoneTriangulation, &key, b"payload"));
    let entry = entry_file(&first, &key);
    let bytes = std::fs::read(&entry).expect("the entry is read");
    let name = entry.file_name().expect("a name").to_owned();
    plant(&outside.join(&name), &bytes);
    plant(&outside.join("ab").join(&name), &bytes);
    let shard = entry.parent().expect("a folder").to_path_buf();
    std::fs::remove_dir_all(&shard).expect("the shard goes");
    std::os::unix::fs::symlink(&outside, &shard).expect("the shard link is made");
    first.sweep(0);
    assert_eq!(first.get(Kind::ZoneTriangulation, &key).err(), Some(CacheError::Absent));
    assert!(!first.put(Kind::ZoneTriangulation, &key, b"other"));
    std::fs::remove_dir_all(root.dir().join("first/ktri")).expect("the kind folder goes");
    std::os::unix::fs::symlink(&outside, root.dir().join("first/ktri")).expect("the kind link is made");
    first.sweep(0);
    for seed in 0..40 {
        assert!(!first.put(Kind::ZoneTriangulation, &key_of(seed), b"other"));
    }
    std::os::unix::fs::symlink(&outside, root.dir().join("second")).expect("the root link is made");
    assert!(!Cache::at(root.dir().join("second")).put(Kind::ZoneTriangulation, &key, b"other"));
    assert_eq!(std::fs::read(outside.join(&name)).expect("the file stands"), bytes);
    assert_eq!(std::fs::read(outside.join("ab").join(&name)).expect("the file stands"), bytes);
    assert_eq!(std::fs::read_dir(&outside).expect("the folder is read").count(), 2);
}

#[cfg(unix)]
#[test]
fn a_link_or_a_pipe_where_an_entry_should_be_is_refused_without_following_or_waiting() {
    let (cache, _scratch) = scratch("pipe");
    let (good, linked, piped) = (key_of(60), key_of(61), key_of(62));
    assert!(cache.put(Kind::ZoneTriangulation, &good, b"payload"));
    for key in [linked, piped] {
        std::fs::create_dir_all(entry_file(&cache, &key).parent().expect("a folder")).expect("the folder is made");
    }
    std::os::unix::fs::symlink(entry_file(&cache, &good), entry_file(&cache, &linked)).expect("the link is made");
    assert_eq!(cache.get(Kind::ZoneTriangulation, &linked).err(), Some(CacheError::Unreadable));
    assert!(std::process::Command::new("mkfifo").arg(entry_file(&cache, &piped)).status().expect("mkfifo runs").success());
    let (send, receive) = std::sync::mpsc::channel();
    let reader = cache.clone();
    std::thread::spawn(move || send.send(reader.get(Kind::ZoneTriangulation, &piped).err()));
    assert_eq!(receive.recv_timeout(std::time::Duration::from_secs(5)), Ok(Some(CacheError::Unreadable)));
}

#[test]
fn an_entry_over_the_largest_size_is_neither_written_nor_read() {
    let (cache, _scratch) = scratch("size");
    let key = key_of(63);
    assert!(!cache.put(Kind::ZoneTriangulation, &key, &vec![0u8; super::MAX_FILE_BYTES as usize]));
    assert!(!entry_file(&cache, &key).exists());
    assert!(cache.put(Kind::ZoneTriangulation, &key, b"payload"));
    let file = std::fs::OpenOptions::new().write(true).open(entry_file(&cache, &key)).expect("the entry opens");
    file.set_len(super::MAX_FILE_BYTES + 1).expect("the length is set");
    assert_eq!(cache.get(Kind::ZoneTriangulation, &key).err(), Some(CacheError::Damaged("larger than any entry")));
}

fn demo(name: &str) -> String {
    std::fs::read_to_string(crate::test_ref::reference(&format!("kicad/demos/{name}/{name}.kicad_pcb"))).expect("the demo is read")
}

fn unconnected(text: &str, cache: Option<Cache>) -> usize {
    let mut board = crate::pcb::parse_board(text).expect("the demo parses");
    cache_zone_triangulations_with(&board, cache);
    crate::pcb::connectivity::ConnectivityData::build(&mut board).unconnected_edges().len()
}

fn forged_entry_is_refused_and_overwritten(name: &str, forged: impl Fn() -> Vec<TriangulatedPolygon>, reason: &'static str) {
    let _alone = alone_on_the_process_writer();
    let (cache, _scratch) = scratch(name);
    let text = demo("pic_programmer");
    let honest = unconnected(&text, None);
    let board = crate::pcb::parse_board(&text).expect("the demo parses");
    cache_zone_triangulations_with(&board, Some(cache.clone()));
    super::finish_writes();
    let shard = std::fs::read_dir(cache.dir().join("ktri")).expect("an entry was written").flatten().next().expect("a shard").path();
    let entry = std::fs::read_dir(shard).expect("the shard is read").flatten().next().expect("an entry").path();
    let hex = entry.file_stem().expect("a name").to_str().expect("hex").to_owned();
    let key = Key(std::array::from_fn(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).expect("hex")));
    let honest_bytes = std::fs::read(&entry).expect("the entry is read");
    let rings: Vec<Vec<Ring>> = board.zone_triangulations.entries().iter().map(|&((zone, layer), _)| board.zones[zone].fills.get(&crate::pcb::layer::PcbLayerId(layer)).map_or(Vec::new(), |fill| fill.outlines.iter().map(|outline| Ring::of(&outline.points)).collect())).collect();
    let fills: Vec<Option<Arc<ShapePolySet>>> = rings
        .iter()
        .map(|rings| {
            let mut poly = ShapePolySet::new();
            poly.install_triangulation(if rings.is_empty() { Vec::new() } else { forged() });
            Some(Arc::new(poly))
        })
        .collect();
    assert!(cache.put(Kind::ZoneTriangulation, &key, &ktri::encode(&fills)));
    assert_eq!(ktri::load(&cache, &key, &rings).err(), Some(CacheError::Damaged(reason)));
    assert_eq!(unconnected(&text, Some(cache.clone())), honest);
    super::finish_writes();
    assert_eq!(std::fs::read(&entry).expect("the entry is read"), honest_bytes);
}

#[test]
fn forged_cache_entry_cases() {
    let cases: [(&str, fn()); 2] = [("a_forged_entry_without_triangles_is_refused_recomputed_and_overwritten", || {
                forged_entry_is_refused_and_overwritten("forged-empty", Vec::new, "no triangles for an outline with an area");
                        }),
        ("a_forged_entry_with_extreme_coordinates_is_refused_without_a_panic", || {
                let forged = || {
                    let vertices = vec![V2 { x: i32::MIN, y: i32::MIN }, V2 { x: i32::MAX, y: i32::MIN }, V2 { x: i32::MAX, y: i32::MAX }];
                    vec![TriangulatedPolygon::from_parts(0, vec![Tri { a: 0, b: 1, c: 2 }], vertices)]
                };
                forged_entry_is_refused_and_overwritten("forged-extreme", forged, "vertex outside its outline");
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}


#[test]
fn a_sliver_thinner_than_a_nanometre_may_have_no_triangles_and_a_wider_outline_may_not() {
    let sliver = vec![V2 { x: 112_600_530, y: 159_759_734 }, V2 { x: 112_597_177, y: 159_759_883 }, V2 { x: 112_597_144, y: 159_759_884 }];
    let strip = vec![V2 { x: 0, y: 0 }, V2 { x: 1_000_000, y: 0 }, V2 { x: 1_000_000, y: 3 }, V2 { x: 0, y: 3 }];
    let mut poly = ShapePolySet::new();
    poly.install_triangulation(vec![TriangulatedPolygon::new(0)]);
    let payload = ktri::encode(&[Some(Arc::new(poly))]);
    assert!(ktri::decode(&payload, &rings_of(&[&[sliver]])).is_ok());
    assert_eq!(ktri::decode(&payload, &rings_of(&[&[strip]])).err(), Some(CacheError::Damaged("no triangles for an outline with an area")));
}

#[test]
fn a_picture_comes_back_for_its_own_inputs_only() {
    let _alone = alone_on_the_process_writer();
    let (cache, _scratch) = scratch("picture");
    let inputs: [(&str, &[u8]); 3] = [("board", b"(kicad_pcb)"), ("prl", b"{}"), ("looks", b"dark")];
    let key = kpic::key(&inputs);
    let picture = || kpic::Picture { size: [3, 2], points: [2, 1], adapter: u64::MAX - 7, rgba: (0..24).collect() };
    kpic::store(cache.clone(), key, picture());
    super::finish_writes();
    assert_eq!(kpic::load(&cache, &key), Ok(picture()));
    for changed in 0..inputs.len() {
        let mut other = inputs;
        other[changed].1 = b"(kicad_pcb )";
        assert_eq!(kpic::load(&cache, &kpic::key(&other)).err(), Some(CacheError::Absent), "input {changed}");
    }
    assert_ne!(key, kpic::key(&inputs[..2]));
}

#[test]
fn a_picture_whose_size_does_not_fit_its_pixels_is_refused() {
    let (cache, _scratch) = scratch("picture-size");
    let key = kpic::key(&[("board", b"x")]);
    for (width, height, bytes) in [(2u32, 2u32, 15usize), (0, 4, 0), (u32::MAX, u32::MAX, 4), (20_000, 1, 80_000)] {
        let mut payload = [width.to_le_bytes(), height.to_le_bytes(), 1u32.to_le_bytes(), 1u32.to_le_bytes()].concat();
        payload.resize(24 + bytes, 0);
        assert!(cache.put(Kind::FirstPicture, &key, &payload));
        assert_eq!(kpic::load(&cache, &key).err(), Some(CacheError::Damaged("picture size")), "{width} by {height}");
    }
}

#[test]
fn kelvins_own_folder_is_taken_back_when_its_marker_is_gone_and_a_named_folder_is_not() {
    let (named, _scratch) = scratch("marker");
    let key = key_of(70);
    assert!(named.put(Kind::ZoneTriangulation, &key, b"payload"));
    std::fs::remove_file(named.dir().join(super::MARKER)).expect("the marker goes");
    assert!(!named.put(Kind::ZoneTriangulation, &key, b"payload"));
    let own = Cache::own(named.dir().to_path_buf());
    std::fs::write(own.dir().join(".DS_Store"), b"x").expect("the stray file is written");
    assert!(own.put(Kind::ZoneTriangulation, &key, b"payload"));
    assert!(named.get(Kind::ZoneTriangulation, &key).is_ok());
}

