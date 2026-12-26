use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item_bbox::track_bbox;
use crate::pcb::track::BoardTrack;
use crate::router::pns_item::NetHandle;
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::router_tool::FieldProbe;

use super::{CAP, CELLS};

const BUDGET: usize = 256 << 20;
const NEAR: i32 = 6_400_000;

fn shape_of(item: &BoardTrack, hasher: &mut DefaultHasher) {
    match item {
        BoardTrack::Track(track) => (0u8, track.net, track.layer.0, track.width, track.start, track.mid, track.end, track.locked, track.has_solder_mask, track.local_solder_mask_margin).hash(hasher),
        BoardTrack::Via(via) => {
            (1u8, via.net, via.pos, via.locked, via.is_free).hash(hasher);
            format!("{:?} {:?} {:?}", via.via_type, via.padstack, via.zone_layer_overrides).hash(hasher);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) net: NetHandle,
    pub(super) partner: Option<NetHandle>,
    pub(super) probe: FieldProbe,
    pub(super) corner: V2,
    pub(super) ends: Option<super::OwnEnds>,
}

pub(super) struct Kept {
    serial: u64,
    cells: Option<Box<[i32]>>,
    pub(super) obstacles: usize,
    pub(super) stamped: usize,
    area: Box2I,
}

impl Kept {
    pub(super) fn cells(&self) -> Box<[i32]> {
        self.cells.clone().unwrap_or_else(|| vec![CAP; CELLS].into_boxed_slice())
    }
}

#[derive(Default)]
pub(in crate::core) struct TileStore {
    tiles: FxHashMap<Key, Kept>,
    oldest: BTreeMap<u64, Key>,
    serial: u64,
    bytes: usize,
    near: FxHashMap<(i32, i32), FxHashSet<Key>>,
    seen: FxHashMap<Kiid, Option<Copper>>,
    moved: bool,
    laid: Vec<BoardChange>,
    pub(super) paths: super::Memo,
}

#[derive(Clone, Copy)]
struct Copper {
    shape: u64,
    area: Box2I,
}

fn copper(board: &Board, item: &BoardTrack) -> Copper {
    let mut hasher = DefaultHasher::new();
    shape_of(item, &mut hasher);
    Copper { shape: hasher.finish(), area: track_bbox(board, item) }
}

fn cells_under(area: &Box2I) -> impl Iterator<Item = (i32, i32)> {
    let (left, right) = (area.left().div_euclid(NEAR), area.right().div_euclid(NEAR));
    let (top, bottom) = (area.top().div_euclid(NEAR), area.bottom().div_euclid(NEAR));
    (left..=right).flat_map(move |x| (top..=bottom).map(move |y| (x, y)))
}

fn size(cells: &Option<Box<[i32]>>, area: &Box2I) -> usize {
    let indices = std::mem::size_of::<(u64, Key)>() + cells_under(area).count() * std::mem::size_of::<Key>();
    indices + std::mem::size_of::<(Key, Kept)>() + cells.as_ref().map_or(0, |cells| std::mem::size_of_val(&**cells))
}

impl TileStore {
    pub(in crate::core) fn sync(&mut self, board: &Board, laid: &[BoardChange], class_only: bool) {
        if !class_only && self.laid != laid {
            self.clear();
            self.laid = laid.to_vec();
        }
        let mut now: FxHashMap<Kiid, Option<&BoardTrack>> = FxHashMap::default();
        let mut moves = false;
        for change in laid {
            match change {
                BoardChange::Add { item, .. } | BoardChange::Modify(item) => {
                    now.insert(item.uuid(), Some(item));
                }
                BoardChange::Remove(uuid) => {
                    now.insert(*uuid, None);
                }
                BoardChange::MoveFootprint { .. } => moves = true,
            }
        }
        if moves || self.moved {
            self.moved = moves;
            self.clear();
        }
        let wanted: FxHashSet<Kiid> = now.keys().chain(self.seen.keys()).copied().collect();
        if wanted.is_empty() {
            return;
        }
        let base: FxHashMap<Kiid, Copper> = board.tracks.iter().filter(|track| wanted.contains(&track.uuid())).map(|track| (track.uuid(), copper(board, track))).collect();
        let mut seen = FxHashMap::default();
        for uuid in wanted {
            let before = self.seen.get(&uuid).copied().unwrap_or_else(|| base.get(&uuid).copied());
            let after = match now.get(&uuid) {
                Some(item) => item.map(|item| copper(board, item)),
                None => base.get(&uuid).copied(),
            };
            if before.map(|copper| copper.shape) != after.map(|copper| copper.shape) {
                for changed in [before, after].into_iter().flatten() {
                    self.invalidate(&changed.area);
                }
            }
            if now.contains_key(&uuid) {
                seen.insert(uuid, after);
            }
        }
        self.seen = seen;
    }

    fn clear(&mut self) {
        self.tiles.clear();
        self.oldest.clear();
        self.near.clear();
        self.bytes = 0;
    }

    fn remove(&mut self, key: &Key) {
        let Some(gone) = self.tiles.remove(key) else { return };
        self.bytes -= size(&gone.cells, &gone.area);
        self.oldest.remove(&gone.serial);
        for cell in cells_under(&gone.area) {
            let keys = self.near.get_mut(&cell).expect("each stored tile is indexed");
            keys.remove(key);
            if keys.is_empty() {
                self.near.remove(&cell);
            }
        }
    }

    fn invalidate(&mut self, area: &Box2I) {
        for cell in cells_under(area) {
            let Some(keys) = self.near.get(&cell) else { continue };
            let changed: Vec<_> = keys.iter().filter(|key| self.tiles[*key].area.intersects(area)).copied().collect();
            for key in changed {
                self.remove(&key);
            }
        }
    }

    pub(super) fn get(&self, key: &Key) -> Option<&Kept> {
        self.tiles.get(key)
    }

    pub(super) fn keep(&mut self, key: Key, area: Box2I, cells: &[i32], obstacles: usize, stamped: usize) {
        let cells = cells.iter().any(|&slack| slack != CAP).then(|| Box::from(cells));
        self.remove(&key);
        self.bytes += size(&cells, &area);
        self.serial += 1;
        self.tiles.insert(key, Kept { serial: self.serial, cells, obstacles, stamped, area });
        self.oldest.insert(self.serial, key);
        for cell in cells_under(&area) {
            self.near.entry(cell).or_default().insert(key);
        }
        while self.bytes > BUDGET {
            let key = *self.oldest.first_key_value().expect("a nonempty store has an oldest tile").1;
            self.remove(&key);
        }
    }
}
