use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::pcb::layer_direction::TrackDirections;
use crate::core::pcb_route_auto::dfm::keepouts::Keepouts;
use crate::core::pcb_route_auto::planes::PlaneMap;
use crate::geom::V2;
use crate::pcb::layer::PcbLayerId;
use crate::router::pns_item::NetHandle;
use crate::router::router_tool::FieldProbe;

use super::{CELLS, Cell, Closed, DX, DY, Field, Request, START, Step, TILE, UNKNOWN};

const BUDGET: usize = 96 << 20;

struct Held<T>(Arc<T>);

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for Held<T> {}

impl<T> Hash for Held<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct Key {
    net: NetHandle,
    partner: Option<NetHandle>,
    ends: [V2; 2],
    source: Vec<PcbLayerId>,
    target: Vec<PcbLayerId>,
    layers: Vec<PcbLayerId>,
    sizes: [i32; 3],
    vias: bool,
    via_cost: i64,
    experiment: [u32; 2],
    directions: Option<TrackDirections>,
    plane: Option<(Held<PlaneMap>, Option<u32>, Option<(PcbLayerId, i32)>, bool)>,
    keepouts: Option<Held<Keepouts>>,
    strict: bool,
    closed: Vec<Closed>,
    effort: (u32, usize),
    reach: i32,
}

impl Key {
    pub(super) fn of(request: &Request<'_>, strict: bool, closed: &[Closed], effort: (u32, usize), reach: i32) -> Option<Key> {
        if request.guard.is_some() || request.bias.is_some() || request.retry_max.is_some() {
            return None;
        }
        Some(Key {
            net: request.net,
            partner: request.partner,
            ends: [request.from, request.to],
            source: request.source.clone(),
            target: request.target.clone(),
            layers: request.layers.clone(),
            sizes: [request.width, request.diameter, request.drill],
            vias: request.vias,
            via_cost: request.via_cost,
            experiment: [request.experiment.direction, request.experiment.turns],
            directions: request.directions.cloned(),
            plane: request.plane.as_ref().map(|plane| plane.identity()).map(|(map, cost, avoid, returns)| (Held(map), cost, avoid, returns)),
            keepouts: request.keepouts.map(|keepouts| Held(keepouts.clone())),
            strict,
            closed: closed.to_vec(),
            effort,
            reach,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Read {
    pub(super) layer: Option<u8>,
    pub(super) tx: i32,
    pub(super) ty: i32,
    hash: u64,
}

impl Read {
    pub(super) fn of(layer: Option<u8>, tx: i32, ty: i32, cells: &[i32]) -> Read {
        let mut hasher = DefaultHasher::new();
        cells.hash(&mut hasher);
        Read { layer, tx, ty, hash: hasher.finish() }
    }
}

pub(super) struct Asked {
    pub(super) tx: i32,
    pub(super) ty: i32,
    pub(super) asked: [u64; (TILE * TILE / 64) as usize],
    pub(super) allowed: [u64; (TILE * TILE / 64) as usize],
}

pub(super) struct Record {
    pub(super) reads: Vec<Read>,
    pub(super) asked: Vec<Asked>,
    pub(super) expanded: usize,
    pub(super) cut_by_window: bool,
    pub(super) path: Option<Vec<Step>>,
}

#[derive(Clone, Copy)]
pub(super) struct Seed {
    pub(super) slack: i32,
    pub(super) at: V2,
    pub(super) layer: Option<PcbLayerId>,
    pub(super) proven: bool,
    pub(super) probe: FieldProbe,
}

impl Record {
    fn size(&self) -> usize {
        self.reads.len() * std::mem::size_of::<Read>() + self.asked.len() * std::mem::size_of::<Asked>() + self.path.as_ref().map_or(0, |path| path.len() * std::mem::size_of::<Step>())
    }
}

#[derive(Default)]
pub(super) struct Memo {
    records: FxHashMap<Key, Record>,
    bytes: usize,
}

impl Memo {
    pub(super) fn holds(&self, key: &Key) -> bool {
        self.records.contains_key(key)
    }

    pub(super) fn take(&mut self, key: &Key) -> Option<Record> {
        let record = self.records.remove(key)?;
        self.bytes -= record.size();
        Some(record)
    }

    pub(super) fn keep(&mut self, key: Key, record: Record) {
        if self.bytes + record.size() > BUDGET {
            self.records.clear();
            self.bytes = 0;
        }
        self.bytes += record.size();
        if let Some(old) = self.records.insert(key, record) {
            self.bytes -= old.size();
        }
    }
}

impl Field<'_> {
    pub(super) fn asked(&self) -> Vec<Asked> {
        self.asked
            .iter()
            .map(|&(tx, ty, tile)| {
                let mut asked = Asked { tx, ty, asked: [0; (TILE * TILE / 64) as usize], allowed: [0; (TILE * TILE / 64) as usize] };
                for (slot, &answer) in self.allowed_tiles[tile].iter().enumerate() {
                    if answer != UNKNOWN {
                        asked.asked[slot / 64] |= 1 << (slot % 64);
                        asked.allowed[slot / 64] |= u64::from(answer) << (slot % 64);
                    }
                }
                asked
            })
            .collect()
    }

    pub(super) fn replays(&mut self, reads: &[Read], asked: &[Asked]) -> bool {
        let before = self.reads.len();
        for asked in asked {
            for slot in 0..CELLS {
                if asked.asked[slot / 64] >> (slot % 64) & 1 == 0 {
                    continue;
                }
                let (x, y) = (asked.tx * TILE + slot as i32 % TILE, asked.ty * TILE + slot as i32 / TILE);
                if self.via_allowed(x, y) != (asked.allowed[slot / 64] >> (slot % 64) & 1 == 1) {
                    return false;
                }
            }
        }
        reads.iter().enumerate().all(|(index, read)| {
            match read.layer {
                Some(layer) => drop(self.tile(layer, read.tx, read.ty)),
                None => drop(self.via_slack(read.tx * TILE, read.ty * TILE)),
            }
            self.reads.get(before + index) == Some(read)
        })
    }
}

pub(super) fn trace(field: &mut Field<'_>, mut layer: u8, goal: (i32, i32)) -> Vec<Step> {
    let (mut x, mut y) = goal;
    let mut path: Vec<Step> = Vec::new();
    loop {
        let (tile, slot) = field.at(layer, x, y);
        let Cell { from, slack, .. } = field.tiles[tile][slot];
        path.push(Step { layer, x, y, from, slack });
        if from == START {
            break;
        }
        if from >= 8 {
            layer = from - 8;
            continue;
        }
        x -= DX[from as usize];
        y -= DY[from as usize];
    }
    path.reverse();
    path
}
