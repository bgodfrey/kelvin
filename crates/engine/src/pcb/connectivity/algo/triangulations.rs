use std::collections::{HashMap, hash_map::Entry};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use crate::geom::mmh3_hash::Mmh3Hash;
use crate::geom::shape_poly_set::{ShapePolySet, Threads};
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::polyline::LineChain;
use crate::pcb::zone::{TeardropType, Zone};

use super::super::items::ZoneLayer;

pub(super) type ZoneLayers = Arc<OnceLock<(bool, Vec<Arc<ZoneLayer>>)>>;

type PendingTriangulation = Arc<OnceLock<Option<Arc<ShapePolySet>>>>;

struct Producer<'a> {
    state: &'a ZoneTriangulations,
    hash: u128,
    result: Option<Arc<ShapePolySet>>,
}

impl Drop for Producer<'_> {
    fn drop(&mut self) {
        let waiting = self.state.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&self.hash);
        if let Some(waiting) = waiting {
            let _ = waiting.set(self.result.take());
        }
    }
}

#[derive(Default)]
pub struct ZoneTriangulations {
    pub(super) entries: RwLock<HashMap<(usize, PcbLayerId), (Arc<ShapePolySet>, ZoneLayers)>>,
    fill_memo: RwLock<Weak<crate::geom::memo::Memo>>,
    pending: Mutex<HashMap<u128, PendingTriangulation>>,
}

pub(super) fn same_outlines(poly: &ShapePolySet, outlines: &[LineChain]) -> bool {
    poly.outline_count() as usize == outlines.len()
        && (0..).zip(outlines.iter()).all(|(index, outline)| {
            let points = &outline.points[..];
            let merges = if outline.closed { 2 } else { 1 };
            let kept = (0..merges).fold(points.len(), |kept, _| if kept > 1 && points[0] == points[kept - 1] { kept - 1 } else { kept });
            poly.coutline(index).cpoints() == &points[..kept]
        })
}

impl ZoneTriangulations {
    pub fn set_fill_memo(&self, memo: Weak<crate::geom::memo::Memo>) {
        *self.fill_memo.write().expect("no thread panics while it holds the fill memo link") = memo;
    }

    pub fn fill_memo(&self) -> Weak<crate::geom::memo::Memo> {
        self.fill_memo.read().expect("no thread panics while it holds the fill memo link").clone()
    }

    #[cfg(test)]
    pub(crate) fn pending_triangulation(&self, outlines: &[LineChain]) -> Option<PendingTriangulation> {
        self.pending.lock().unwrap().get(&outlines_hash(outlines)).cloned()
    }

    #[cfg(test)]
    pub(crate) fn zone_layer_bytes(&self) -> Vec<((usize, i32), usize)> {
        let entries = self.entries.read().expect("no thread panics while it holds the zone triangulations");
        entries.iter().map(|(&(zone, layer), (_, layers))| ((zone, layer.0), layers.get().map_or(0, |(_, built)| built.iter().map(|layer| layer.heap_bytes()).sum()))).collect()
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> Vec<((usize, i32), Arc<ShapePolySet>)> {
        let mut entries: Vec<_> = self.entries.read().expect("no thread panics while it holds the zone triangulations").iter().map(|(&(zone, layer), (poly, _))| ((zone, layer.0), poly.clone())).collect();
        entries.sort_by_key(|entry| entry.0);
        entries
    }
}

impl Clone for ZoneTriangulations {
    fn clone(&self) -> ZoneTriangulations {
        ZoneTriangulations {
            entries: RwLock::new(self.entries.read().expect("no thread panics while it holds the zone triangulations").clone()),
            fill_memo: RwLock::new(self.fill_memo()),
            pending: Mutex::new(HashMap::new()),
        }
    }
}

impl std::fmt::Debug for ZoneTriangulations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ZoneTriangulations")
    }
}

pub(crate) fn zone_fill_poly_set(board: &Board, zone: usize, layer: PcbLayerId) -> Arc<ShapePolySet> {
    zone_fill_entry(board, zone, layer, Threads::Caller).0
}

fn zone_fill_entry(board: &Board, zone: usize, layer: PcbLayerId, threads: Threads) -> (Arc<ShapePolySet>, ZoneLayers) {
    let outlines = board.zones[zone].fills.get(&layer).map_or(&[][..], |fill| &fill.outlines[..]);
    let cache = &board.zone_triangulations.entries;
    let twin = {
        let entries = cache.read().expect("no thread panics while it holds the zone triangulations");
        if let Some(entry) = entries.get(&(zone, layer)).filter(|(poly, _)| same_outlines(poly, outlines)) {
            return entry.clone();
        }
        layer_twin(&entries, outlines)
    };
    let poly = twin.unwrap_or_else(|| {
        let mut poly = board.zones[zone].fill_poly_set(layer);
        if board.kicad11.is_none() || !poly.triangulate_11() {
            poly.cache_triangulation_memo(true, false, threads, board.zone_triangulations.fill_memo().upgrade().as_deref());
        }
        Arc::new(poly)
    });
    let entry = (poly, ZoneLayers::default());
    cache.write().expect("no thread panics while it holds the zone triangulations").insert((zone, layer), entry.clone());
    entry
}

pub(crate) fn zone_layer_items(board: &Board, zone: usize, layer: PcbLayerId) -> Vec<Arc<ZoneLayer>> {
    let teardrop = is_teardrop(&board.zones[zone]);
    let (fill, layers) = zone_fill_entry(board, zone, layer, Threads::Pool);
    let build = || (0..fill.outline_count()).map(|j| Arc::new(ZoneLayer::new(&fill, layer, j, teardrop))).collect::<Vec<_>>();
    let (built_for_teardrop, built) = layers.get_or_init(|| (teardrop, build()));
    if *built_for_teardrop == teardrop { built.clone() } else { build() }
}

fn outlines_hash(outlines: &[LineChain]) -> u128 {
    let mut hasher = Mmh3Hash::new(0x5A17F111);
    hasher.add(outlines.len() as i32);
    for outline in outlines {
        hasher.add(if outline.closed { 1 } else { 0 });
        for point in &outline.points {
            hasher.add(point.x);
            hasher.add(point.y);
        }
    }
    let digest = hasher.digest();
    u128::from(digest.value64[0]) | (u128::from(digest.value64[1]) << 64)
}

pub fn cache_zone_fill_triangulation(board: &Board, zone: usize, layer: PcbLayerId, outlines: Vec<LineChain>, compute: impl FnOnce(&mut ShapePolySet)) {
    let state = &board.zone_triangulations;
    let cache = &state.entries;
    {
        let entries = cache.read().expect("no thread panics while it holds the zone triangulations");
        if entries.get(&(zone, layer)).is_some_and(|(poly, _)| same_outlines(poly, &outlines)) {
            return;
        }
        if let Some(twin) = layer_twin(&entries, &outlines) {
            drop(entries);
            cache.write().expect("no thread panics while it holds the zone triangulations").insert((zone, layer), (twin, ZoneLayers::default()));
            return;
        }
    }
    let hash = outlines_hash(&outlines);
    let mut pending = state.pending.lock().expect("no thread panics while it holds the zone triangulations");
    let (twin, mut producer) = match pending.entry(hash) {
        Entry::Occupied(_) if rayon::current_thread_index().is_some() => {
            drop(pending);
            (None, None)
        }
        Entry::Occupied(entry) => {
            let waiting = entry.get().clone();
            drop(pending);
            let shared = waiting.wait().as_ref().expect("the shared triangulation failed");
            let twin = (shared.is_triangulation_up_to_date() && same_outlines(shared, &outlines)).then(|| shared.clone());
            (twin, None)
        }
        Entry::Vacant(entry) => {
            entry.insert(PendingTriangulation::default());
            drop(pending);
            let producer = Producer { state, hash, result: None };
            let entries = cache.read().expect("no thread panics while it holds the zone triangulations");
            (layer_twin(&entries, &outlines), Some(producer))
        }
    };
    let poly = twin.unwrap_or_else(|| {
        let mut poly = crate::pcb::board_connected_item::fill_outlines_poly_set(&outlines);
        compute(&mut poly);
        Arc::new(poly)
    });
    cache.write().expect("no thread panics while it holds the zone triangulations").insert((zone, layer), (poly.clone(), ZoneLayers::default()));
    if let Some(producer) = &mut producer {
        producer.result = Some(poly);
    }
}

fn layer_twin(entries: &HashMap<(usize, PcbLayerId), (Arc<ShapePolySet>, ZoneLayers)>, outlines: &[LineChain]) -> Option<Arc<ShapePolySet>> {
    entries.iter().find(|&(_, (poly, _))| poly.is_triangulation_up_to_date() && same_outlines(poly, outlines)).map(|(_, (poly, _))| poly.clone())
}

fn is_teardrop(zone: &Zone) -> bool {
    zone.teardrop_type != TeardropType::None
}
