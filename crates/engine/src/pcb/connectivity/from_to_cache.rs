// Port of KiCad 10.0.8 pcbnew/connectivity/from_to_cache.cpp.

use crate::pcb::board::indices;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use crate::libeval::units::wild_compare_string;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;

use super::items::{CnList, ItemId};
use super::ConnectivityData;

type Endpoints = BTreeMap<ItemRef, [String; 2]>;

struct Search {
    from: String,
    to: String,
    paths: Vec<FtPath>,
}

pub struct FtPath {
    pub net: i32,
    pub from: ItemRef,
    pub to: Option<ItemRef>,
    pub from_name: String,
    pub to_name: String,
    pub from_wildcard: String,
    pub to_wildcard: String,
    pub is_unique: bool,
    pub path_items: BTreeSet<ItemRef>,
}

#[derive(Default)]
pub struct FromToCache {
    endpoints: Arc<Endpoints>,
    searches: Vec<Search>,
    nets_taken_as_routed: bool,
}

#[derive(PartialEq)]
enum PathStatus {
    Ok,
    MultiplePaths,
    NoPath,
}

fn unique_path_between_nodes(list: &CnList, u: ItemId, v: ItemId) -> (PathStatus, Vec<ItemId>) {
    let mut queue: VecDeque<Vec<ItemId>> = VecDeque::from([vec![u]]);
    let mut out_path = Vec::new();
    let mut path_found = false;
    while let Some(path) = queue.pop_front() {
        let last = *path.last().expect("a path starts with one node");
        if last == v {
            out_path = path.clone();
            if path_found {
                return (PathStatus::MultiplePaths, out_path);
            }
            path_found = true;
        }
        for &ci in list.items[last].connected_items() {
            let vertex_visited = path.contains(&ci) || queue.iter().any(|p| p.contains(&ci));
            if !vertex_visited {
                let mut new_path = path.clone();
                new_path.push(ci);
                queue.push_back(new_path);
            }
        }
    }
    (if path_found { PathStatus::Ok } else { PathStatus::NoPath }, out_path)
}

fn paths_between(endpoints: &Endpoints, nets_taken_as_routed: bool, board: &Board, connectivity: &ConnectivityData, from: &str, to: &str) -> Vec<FtPath> {
    let mut paths: Vec<FtPath> = endpoints
        .iter()
        .flat_map(|(&parent, names)| names.iter().filter(|name| wild_compare_string(from, name, false)).map(move |_| parent))
        .map(|parent| FtPath {
            net: board.item_net(parent),
            from: parent,
            to: None,
            from_name: String::new(),
            to_name: String::new(),
            from_wildcard: String::new(),
            to_wildcard: String::new(),
            is_unique: false,
            path_items: BTreeSet::new(),
        })
        .collect();
    let mut targets = BTreeMap::new();
    let mut planned = BTreeMap::<i32, Vec<ItemRef>>::new();
    for (&parent, names) in endpoints {
        let matches = names.iter().filter(|name| wild_compare_string(to, name, false)).count();
        if matches == 0 {
            continue;
        }
        targets.insert(parent, matches);
        if nets_taken_as_routed {
            let net = board.item_net(parent);
            if net > 0 {
                planned.entry(net).or_default().push(parent);
            }
        }
    }
    for path in &mut paths {
        let connected;
        let cluster = if nets_taken_as_routed {
            planned.get(&path.net).map(Vec::as_slice).unwrap_or_default()
        } else {
            connected = connectivity.connected_items_clean(board, path.from, false, true);
            connected.as_slice()
        };
        let mut count = 0;
        for &pitem in cluster {
            if pitem == path.from {
                continue;
            }
            let Some(&matches) = targets.get(&pitem) else { continue };
            count += matches;
            if count > 1 {
                path.to = None;
                break;
            }
            path.to = Some(pitem);
            path.from_name = endpoints[&path.from][0].clone();
            path.to_name = endpoints[&pitem][0].clone();
            path.from_wildcard = from.to_string();
            path.to_wildcard = to.to_string();
        }
    }
    let algo = &connectivity.algo;
    let mut found = Vec::new();
    for mut path in paths {
        let Some(to) = path.to else { continue };
        if nets_taken_as_routed {
            path.path_items.extend([path.from, to]);
            path.path_items.extend(indices(&board.tracks).filter(|&index| board.track(index).net() == path.net).map(ItemRef::Track));
            found.push(path);
            continue;
        }
        let (cn_from, cn_to) = (algo.item_entry(path.from)[0], algo.item_entry(to)[0]);
        let (result, upath) = unique_path_between_nodes(&algo.list, cn_from, cn_to);
        path.is_unique = result == PathStatus::Ok;
        if result == PathStatus::NoPath {
            continue;
        }
        path.path_items.extend(upath.iter().map(|&item| algo.list.items[item].parent));
        found.push(path);
    }
    found
}

impl FromToCache {
    fn build_endpoint_list(&mut self, board: &Board) {
        let mut endpoints = Endpoints::new();
        for (f, footprint) in (0..).zip(board.footprints.iter()) {
            for (p, pad) in (0..).zip(footprint.pads.iter()) {
                let parent = ItemRef::Pad { footprint: f, pad: p };
                endpoints.insert(parent, [format!("{}-{}", footprint.reference(), pad.number), footprint.reference().to_string()]);
            }
        }
        self.endpoints = Arc::new(endpoints);
    }

    fn known(&self, from: &str, to: &str) -> Option<&[FtPath]> {
        self.searches.iter().find(|s| s.from == from && s.to == to).map(|s| s.paths.as_slice())
    }

    fn keep(&mut self, endpoints: &Arc<Endpoints>, routed: bool, from: &str, to: &str, paths: Vec<FtPath>) {
        if Arc::ptr_eq(endpoints, &self.endpoints) && routed == self.nets_taken_as_routed && self.known(from, to).is_none() {
            self.searches.push(Search { from: from.to_owned(), to: to.to_owned(), paths });
        }
    }

    pub fn is_on_from_to_path(shared: &Mutex<Option<FromToCache>>, board: &Board, connectivity: &ConnectivityData, item: ItemRef, from: &str, to: &str) -> bool {
        let lock = || shared.lock().expect("the lock is not poisoned");
        let (endpoints, nets_taken_as_routed) = {
            let guard = lock();
            let Some(cache) = guard.as_ref() else { return false };
            if let Some(paths) = cache.known(from, to) {
                return paths.iter().any(|path| path.path_items.contains(&item));
            }
            (Arc::clone(&cache.endpoints), cache.nets_taken_as_routed)
        };
        // Forced by rayon: the cluster search runs on the pool, and a worker that waits there may take another job that asks for a path, so no lock is held here.
        let found = paths_between(&endpoints, nets_taken_as_routed, board, connectivity, from, to);
        let on = found.iter().any(|path| path.path_items.contains(&item));
        if let Some(cache) = lock().as_mut() {
            cache.keep(&endpoints, nets_taken_as_routed, from, to, found);
        }
        on
    }

    pub fn rebuild(&mut self, board: &Board) {
        self.build_endpoint_list(board);
        self.searches.clear();
    }

    pub fn take_nets_as_routed(&mut self) {
        if !self.nets_taken_as_routed {
            self.searches.clear();
            self.nets_taken_as_routed = true;
        }
    }

    pub fn query_from_to_path(&self, items: &BTreeSet<ItemRef>) -> Option<&FtPath> {
        self.searches.iter().flat_map(|s| &s.paths).find(|p| &p.path_items == items)
    }

    pub(crate) fn paths_mut(&mut self, net: i32) -> impl Iterator<Item = &mut FtPath> {
        self.searches.iter_mut().flat_map(|search| &mut search.paths).filter(move |path| path.net == net)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::connectivity::build_connectivity;

    const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0")
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal))
	(setup)
	(net 0 "")
	(footprint "R" (layer "F.Cu") (at 110 110) (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1))))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "N1")))
	(footprint "R" (layer "F.Cu") (at 130 110) (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1))))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "N1")))
	(footprint "R" (layer "F.Cu") (at 120 120) (property "Reference" "R3" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1))))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "N1")))
	(segment (start 110 110) (end 130 110) (width 0.25) (layer "F.Cu") (net "N1") (uuid "00000000-0000-0000-0000-000000000001"))
	(segment (start 130 110) (end 120 120) (width 0.25) (layer "F.Cu") (net "N1") (uuid "00000000-0000-0000-0000-000000000002"))
)"#;

    #[test]
    fn a_planned_path_excludes_the_source_and_counts_both_matches_of_a_wildcard() {
        let mut board = crate::pcb::parse_board(BOARD).unwrap();
        board.tracks.clear();
        let mut cache = FromToCache::default();
        cache.rebuild(&board);
        cache.take_nets_as_routed();
        let shared = Mutex::new(Some(cache));
        let connectivity = ConnectivityData::default();
        let on = |footprint, to| FromToCache::is_on_from_to_path(&shared, &board, &connectivity, ItemRef::Pad { footprint, pad: 0 }, "R1-1", to);
        assert_eq!([on(0, "R2"), on(1, "R2"), on(2, "R2")], [true, true, false]);
        assert!(!on(0, "R1-1"));
        assert!(!on(0, "R2*"));
        assert!(!on(0, "R*-1"));
    }

    #[test]
    fn disconnected_pads_reuse_a_miss_until_reconnected_or_taken_as_routed() {
        let mut board = crate::pcb::parse_board(BOARD).unwrap();
        let segment = board.tracks.pop().unwrap();
        let shared = Mutex::new(Some(FromToCache::default()));
        let pad = ItemRef::Pad { footprint: 0, pad: 0 };
        let query = |board: &Board, connectivity: &ConnectivityData| FromToCache::is_on_from_to_path(&shared, board, connectivity, pad, "R1", "R3-1");
        let connectivity = build_connectivity(&mut board);
        shared.lock().unwrap().as_mut().unwrap().rebuild(&board);
        assert!(!query(&board, &connectivity));
        let old = {
            let mut guard = shared.lock().unwrap();
            let cache = guard.as_mut().unwrap();
            assert_eq!(cache.known("R1", "R3-1").map(|paths| paths.len()), Some(0));
            cache.take_nets_as_routed();
            Arc::clone(&cache.endpoints)
        };
        assert!(query(&board, &connectivity));
        board.tracks.push(segment);
        let connectivity = build_connectivity(&mut board);
        let mut fresh = FromToCache::default();
        fresh.rebuild(&board);
        fresh.keep(&old, false, "R1", "R3-1", Vec::new());
        *shared.lock().unwrap() = Some(fresh);
        assert!(query(&board, &connectivity));
        board.tracks.pop().unwrap();
        let connectivity = build_connectivity(&mut board);
        shared.lock().unwrap().as_mut().unwrap().rebuild(&board);
        assert!(!query(&board, &connectivity));
    }

    #[test]
    fn a_rebuild_beside_a_query_does_not_change_the_answer() {
        let mut board = crate::pcb::parse_board(BOARD).expect("the test board parses");
        let connectivity = build_connectivity(&mut board);
        let fresh = || {
            let mut cache = FromToCache::default();
            cache.rebuild(&board);
            cache
        };
        let shared = Mutex::new(Some(fresh()));
        let done = std::sync::atomic::AtomicBool::new(false);
        let wrong = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    *shared.lock().unwrap() = Some(fresh());
                }
            });
            let wrong = (0..20_000).filter(|_| !FromToCache::is_on_from_to_path(&shared, &board, &connectivity, ItemRef::Track(0), "R1-1", "R3-1")).count();
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            wrong
        });
        assert_eq!(wrong, 0, "of 20000 questions about an item on the path, {wrong} answered no");
    }
}
