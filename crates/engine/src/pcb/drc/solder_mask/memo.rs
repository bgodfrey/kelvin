use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::geom::box2::Box2I;
use crate::kiid::Kiid;

use super::super::super::layer::PcbLayerId;

#[derive(Debug, Default, Clone)]
pub struct Record {
    pub(super) quiet: bool,
    pub(super) candidates: Vec<(Kiid, PcbLayerId)>,
    pub(super) hit_zones: Vec<Kiid>,
}

#[derive(Debug, Default)]
pub struct MaskMemo {
    pub(super) largest: i32,
    pub(super) records: HashMap<Kiid, Arc<Record>>,
}

pub struct MaskCarry {
    pub memo: Arc<MaskMemo>,
    pub changed: Arc<HashSet<Kiid>>,
    pub dirty: Arc<Vec<Box2I>>,
}

impl MaskMemo {
    #[cfg(test)]
    pub(in super::super) fn heap_bytes(&self) -> usize {
        self.records.len() * std::mem::size_of::<(Kiid, Arc<Record>, Record)>()
            + self.records.values().map(|record| record.candidates.capacity() * std::mem::size_of::<(Kiid, PcbLayerId)>() + record.hit_zones.capacity() * std::mem::size_of::<Kiid>()).sum::<usize>()
    }
}
