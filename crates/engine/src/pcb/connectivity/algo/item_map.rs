// Port of KiCad 10.0.8 pcbnew/connectivity/connectivity_algo.cpp and connectivity_algo.h.

use crate::pcb::board_connected_item::ItemRef;

use super::super::items::ItemId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holders {
    Footprints,
    Tracks,
    Zones,
    Shapes,
}

type Entry = Option<Vec<ItemId>>;

#[derive(Default)]
pub struct ItemMap {
    pads: Vec<Vec<Entry>>,
    tracks: Vec<Entry>,
    zones: Vec<Entry>,
    shapes: Vec<Entry>,
}

impl ItemMap {
    #[cfg(test)]
    pub(super) fn heap_bytes(&self) -> usize {
        let entries = |list: &[Entry]| list.iter().map(|entry| std::mem::size_of::<Entry>() + entry.as_ref().map_or(0, |items| items.capacity() * std::mem::size_of::<ItemId>())).sum::<usize>();
        self.pads.iter().map(|pads| std::mem::size_of::<Vec<Entry>>() + entries(pads)).sum::<usize>() + entries(&self.tracks) + entries(&self.zones) + entries(&self.shapes)
    }
}

fn grown<T: Default>(list: &mut Vec<T>, index: u32) -> &mut T {
    let index = index as usize;
    if list.len() <= index {
        list.resize_with(index + 1, T::default);
    }
    &mut list[index]
}

fn opened<T: Default>(list: &mut Vec<T>, at: usize) {
    if at < list.len() {
        list.insert(at, T::default());
    }
}

fn closed<T>(list: &mut Vec<T>, at: usize) {
    if at < list.len() {
        list.remove(at);
    }
}

fn rearranged<T: Default>(list: &mut Vec<T>, places: &[Option<u32>]) {
    let moved = std::mem::take(list);
    for (entry, place) in moved.into_iter().zip(places) {
        if let Some(place) = *place {
            *grown(list, place) = entry;
        }
    }
}

impl ItemMap {
    fn entry(&self, item: ItemRef) -> Option<&Entry> {
        match item {
            ItemRef::Pad { footprint, pad } => self.pads.get(footprint as usize)?.get(pad as usize),
            ItemRef::Track(index) => self.tracks.get(index as usize),
            ItemRef::Zone(index) => self.zones.get(index as usize),
            ItemRef::Shape(index) => self.shapes.get(index as usize),
        }
    }

    fn entry_mut(&mut self, item: ItemRef) -> &mut Entry {
        match item {
            ItemRef::Pad { footprint, pad } => grown(grown(&mut self.pads, footprint), pad),
            ItemRef::Track(index) => grown(&mut self.tracks, index),
            ItemRef::Zone(index) => grown(&mut self.zones, index),
            ItemRef::Shape(index) => grown(&mut self.shapes, index),
        }
    }

    pub fn get(&self, item: &ItemRef) -> Option<&Vec<ItemId>> {
        self.entry(*item)?.as_ref()
    }

    pub fn contains_key(&self, item: &ItemRef) -> bool {
        self.get(item).is_some()
    }

    pub fn insert(&mut self, item: ItemRef, ids: Vec<ItemId>) {
        *self.entry_mut(item) = Some(ids);
    }

    pub fn remove(&mut self, item: &ItemRef) -> Option<Vec<ItemId>> {
        self.contains_key(item).then(|| self.entry_mut(*item).take()).flatten()
    }

    pub(super) fn renumber(&mut self, items: &[Option<ItemId>]) {
        let entries = self.pads.iter_mut().flatten().chain(&mut self.tracks).chain(&mut self.zones).chain(&mut self.shapes);
        for ids in entries.flatten() {
            *ids = ids.iter().filter_map(|&id| items[id]).collect();
        }
    }

    pub fn push(&mut self, item: ItemRef, id: ItemId) {
        self.entry_mut(item).get_or_insert_with(Vec::new).push(id);
    }

    pub fn open(&mut self, holders: Holders, at: usize) {
        match holders {
            Holders::Footprints => opened(&mut self.pads, at),
            Holders::Tracks => opened(&mut self.tracks, at),
            Holders::Zones => opened(&mut self.zones, at),
            Holders::Shapes => opened(&mut self.shapes, at),
        }
    }

    pub fn close(&mut self, holders: Holders, at: usize) {
        match holders {
            Holders::Footprints => closed(&mut self.pads, at),
            Holders::Tracks => closed(&mut self.tracks, at),
            Holders::Zones => closed(&mut self.zones, at),
            Holders::Shapes => closed(&mut self.shapes, at),
        }
    }

    pub fn rearrange(&mut self, holders: Holders, places: &[Option<u32>]) {
        match holders {
            Holders::Footprints => rearranged(&mut self.pads, places),
            Holders::Tracks => rearranged(&mut self.tracks, places),
            Holders::Zones => rearranged(&mut self.zones, places),
            Holders::Shapes => rearranged(&mut self.shapes, places),
        }
    }
}
