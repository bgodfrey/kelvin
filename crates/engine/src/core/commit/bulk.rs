use std::collections::HashMap;

use crate::kiid::Kiid;

use super::super::design::{Design, DocId, List, Slot};
use super::super::CommandError;
use super::{Commit, Picker};

pub(super) const MANY: usize = 32;

#[derive(Default)]
pub(in crate::core) struct Latest {
    of: HashMap<(DocId, Kiid), usize>,
    read: usize,
}

impl Latest {
    pub(in crate::core) fn picker<'p>(&mut self, pickers: &'p [Picker], doc: DocId, id: Kiid) -> Option<&'p Picker> {
        for (at, picker) in pickers.iter().enumerate().skip(self.read) {
            if let Some(target) = picker.target() {
                self.of.insert(target, at);
            }
        }
        self.read = pickers.len();
        self.of.get(&(doc, id)).map(|&at| &pickers[at])
    }
}

struct Places(Vec<u32>);

impl Places {
    fn all(len: usize) -> Places {
        Places((0..=len as u32).map(|at| at & at.wrapping_neg()).collect())
    }

    fn give_up(&mut self, at: usize) {
        let mut node = at + 1;
        while node < self.0.len() {
            self.0[node] -= 1;
            node += node & node.wrapping_neg();
        }
    }

    fn held_before(&self, at: usize) -> usize {
        let (mut node, mut held) = (at, 0);
        while node > 0 {
            held += self.0[node] as usize;
            node &= node - 1;
        }
        held
    }

    fn take_nth(&mut self, nth: usize) -> usize {
        let (mut at, mut left) = (0, nth as u32);
        let mut step = self.0.len().next_power_of_two();
        while step > 0 {
            if at + step < self.0.len() && self.0[at + step] <= left {
                at += step;
                left -= self.0[at];
            }
            step /= 2;
        }
        self.give_up(at);
        at
    }
}

impl Design {
    fn next_slot(&self, id: Kiid, named: &mut HashMap<Kiid, usize>) -> Option<Slot> {
        let nth = named.entry(id).or_default();
        let slot = self.slots_of(DocId::Board, id).get(*nth).copied();
        *nth += 1;
        slot
    }
}

fn in_bulk(list: List) -> bool {
    matches!(list, List::Footprints | List::Drawings | List::Tracks | List::Zones)
}

impl Picker {
    fn board_slot(&self) -> Option<Slot> {
        match self {
            Picker::New { doc: DocId::Board, slot, .. } | Picker::Deleted { doc: DocId::Board, slot, .. } if in_bulk(slot.list) => Some(*slot),
            _ => None,
        }
    }

    pub(super) fn is_undone_with(&self, next: &Picker) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(next) && self.board_slot().zip(next.board_slot()).is_some_and(|(slot, next)| slot.list == next.list)
    }
}

pub(super) fn invert(design: &mut Design, run: Vec<Picker>) -> Vec<Picker> {
    let slots: Vec<Slot> = run.iter().map(|picker| picker.board_slot().expect("a run changes one list of the board")).collect();
    let list = slots[0].list;
    let len = design.end_slot(DocId::Board, list).index;
    let mut returned = Vec::with_capacity(run.len());
    let mut undone = Vec::with_capacity(run.len());
    for picker in run {
        if let Picker::Deleted { doc, slot, item } = picker {
            undone.push(Picker::New { doc, slot, id: item.uuid(), kind: item.kind() });
            returned.push(item);
        }
    }
    if returned.is_empty() {
        let mut left = Places::all(len);
        let places: Vec<usize> = slots.iter().map(|slot| left.take_nth(slot.index)).collect();
        let taken = design.take_many(list, &places);
        return slots.into_iter().zip(taken).map(|(slot, item)| Picker::Deleted { doc: DocId::Board, slot, item }).collect();
    }
    let mut left = Places::all(len + slots.len());
    let mut places: Vec<usize> = slots.iter().rev().map(|slot| left.take_nth(slot.index)).collect();
    places.reverse();
    design.insert_many(list, &places, returned);
    undone
}

impl Commit<'_> {
    pub(in crate::core) fn remove_present(&mut self, doc: DocId, ids: &[Kiid]) -> Result<(), CommandError> {
        self.remove_listed(doc, ids, false)
    }

    pub(in crate::core) fn remove_many(&mut self, doc: DocId, ids: &[Kiid]) -> Result<(), CommandError> {
        self.remove_listed(doc, ids, true)
    }

    fn remove_listed(&mut self, doc: DocId, ids: &[Kiid], all_exist: bool) -> Result<(), CommandError> {
        if doc != DocId::Board || ids.len() < MANY {
            for &id in ids {
                if all_exist || self.design.locate(doc, id).is_some() {
                    self.remove(doc, id)?;
                }
            }
            return Ok(());
        }
        let mut named = HashMap::new();
        let mut doomed: Vec<(Kiid, List)> = Vec::with_capacity(ids.len());
        for &id in ids {
            match self.design.next_slot(id, &mut named) {
                Some(slot) => doomed.push((id, slot.list)),
                None if all_exist => return Err(CommandError::UnknownItem(id)),
                None => {}
            }
        }
        for run in doomed.chunk_by(|a, b| a.1 == b.1) {
            let list = run[0].1;
            if run.len() < MANY || !in_bulk(list) {
                for &(id, _) in run {
                    self.remove(doc, id)?;
                }
                continue;
            }
            self.watch_board(doc);
            for &(id, _) in run {
                self.leave_group(doc, id)?;
            }
            let mut named = HashMap::new();
            let places: Vec<usize> = run.iter().map(|&(id, _)| self.design.next_slot(id, &mut named).expect("each doomed item is on the board").index).collect();
            let mut left = Places::all(self.design.end_slot(doc, list).index);
            let slots: Vec<Slot> = places
                .iter()
                .map(|&at| {
                    let index = left.held_before(at);
                    left.give_up(at);
                    Slot { list, index }
                })
                .collect();
            let taken = self.design.take_many(list, &places);
            self.pickers.extend(slots.into_iter().zip(taken).map(|(slot, item)| Picker::Deleted { doc, slot, item }));
        }
        Ok(())
    }
}
