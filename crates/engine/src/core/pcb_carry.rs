use std::collections::HashMap;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::item::Drawing;
use crate::pcb::shared::Shared;
use crate::pcb::track::BoardTrack;

use super::design::{List, Slot};
use super::pcb_commit::{changed, changing, inserted, removing};

struct Plan {
    list: List,
    old_len: usize,
    kept: usize,
    removed: Vec<usize>,
    inserted: Vec<usize>,
    changed: Vec<(usize, usize)>,
}

fn plan<T>(list: List, old: &[T], new: &[T], unique: bool, uuid: impl Fn(&T) -> Kiid, same: impl Fn(&T, &T) -> bool) -> Option<Plan> {
    let mut plan = Plan { list, old_len: old.len(), kept: old.len(), removed: Vec::new(), inserted: Vec::new(), changed: Vec::new() };
    if std::ptr::eq(old, new) {
        return Some(plan);
    }
    if unique && old.len() == new.len() && old.iter().zip(new).all(|(was, now)| uuid(was) == uuid(now)) {
        plan.changed = old.iter().zip(new).enumerate().filter(|(_, (was, now))| !same(was, now)).map(|(index, _)| (index, index)).collect();
        return Some(plan);
    }
    let old_at: HashMap<Kiid, usize> = old.iter().enumerate().map(|(index, item)| (uuid(item), index)).collect();
    let new_at: HashMap<Kiid, usize> = new.iter().enumerate().map(|(index, item)| (uuid(item), index)).collect();
    if old_at.len() != old.len() || new_at.len() != new.len() {
        return None;
    }
    plan.kept = 0;
    let mut last = None;
    for (index, item) in old.iter().enumerate() {
        match new_at.get(&uuid(item)) {
            None => plan.removed.push(index),
            Some(&at) => {
                if last.is_some_and(|last| at <= last) {
                    return None;
                }
                last = Some(at);
                plan.kept += 1;
                if !same(item, &new[at]) {
                    plan.changed.push((index, at));
                }
            }
        }
    }
    plan.inserted = new.iter().enumerate().filter(|(_, item)| !old_at.contains_key(&uuid(item))).map(|(index, _)| index).collect();
    Some(plan)
}

pub fn carry_connectivity(data: ConnectivityData, old: &Board, new: &Board) -> Option<ConnectivityData> {
    carry(data, old, new, false)
}

pub fn carry_connectivity_of_unique_items(data: ConnectivityData, old: &Board, new: &Board) -> Option<ConnectivityData> {
    carry(data, old, new, true)
}

fn carry(mut data: ConnectivityData, old: &Board, new: &Board, unique: bool) -> Option<ConnectivityData> {
    let plans = [
        plan(List::Footprints, &old.footprints, &new.footprints, unique, |footprint| footprint.uuid, |a, b| std::ptr::eq(&**a, &**b) || **a == **b)?,
        plan(List::Tracks, &old.tracks, &new.tracks, unique, BoardTrack::uuid, |a, b| a == b)?,
        plan(List::Zones, &old.zones, &new.zones, unique, |zone| zone.uuid, |a, b| Shared::ptr_eq(a, b) || a == b)?,
        plan(List::Drawings, &old.drawings, &new.drawings, unique, Drawing::uuid, |a, b| a == b)?,
    ];
    for plan in &plans {
        for &(at, _) in &plan.changed {
            changing(&mut data, old, Slot { list: plan.list, index: at });
        }
    }
    for plan in &plans {
        for (done, &at) in plan.removed.iter().rev().enumerate() {
            removing(&mut data, old, Slot { list: plan.list, index: at }, plan.old_len - done);
        }
    }
    for plan in &plans {
        for (done, &at) in plan.inserted.iter().enumerate() {
            inserted(&mut data, new, Slot { list: plan.list, index: at }, plan.kept + done + 1);
        }
    }
    for plan in &plans {
        for &(_, at) in &plan.changed {
            changed(&mut data, new, Slot { list: plan.list, index: at });
        }
    }
    data.algo.take_nets_from(new);
    data.renumber_in_build_order(new).then_some(data)
}
