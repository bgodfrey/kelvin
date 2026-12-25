// Port of KiCad 10.0.8 pcbnew/router/pns_index.h and pns_index.cpp.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_index::ShapeIndex;
use crate::geom::shape_rect::ShapeRect;

use super::pns_item::{ItemId, ItemRef, NetHandle, INVALID_T};

#[derive(Default)]
pub struct Index {
    sub_indices: Vec<ShapeIndex<ItemId>>,
    net_map: BTreeMap<NetHandle, Vec<ItemId>>,
    all_items: BTreeSet<ItemId>,
}

fn layer_bbox(item: &ItemRef<'_>, layer: i32) -> Box2I {
    item.shape(layer).expect("indexed item has no shape on its layer").bbox(0)
}

fn stored_id(item: &ItemRef<'_>) -> ItemId {
    item.id.expect("the index holds only stored items")
}

impl Index {
    pub fn add(&mut self, item: ItemRef<'_>) {
        let id = stored_id(&item);
        let range = item.layers();
        debug_assert!(range.start() != -1 && range.end() != -1);

        while self.sub_indices.len() <= range.end() as usize {
            self.sub_indices.push(ShapeIndex::default());
        }
        for i in range.start()..=range.end() {
            self.sub_indices[i as usize].add(id, &layer_bbox(&item, i));
        }
        self.all_items.insert(id);

        let net = item.net();
        if !net.is_null() {
            self.net_map.entry(net).or_default().push(id);
        }
    }

    pub fn remove(&mut self, item: ItemRef<'_>) {
        let id = stored_id(&item);
        let range = item.layers();
        debug_assert!(range.start() != -1 && range.end() != -1);

        if self.sub_indices.len() <= range.end() as usize {
            return;
        }
        for i in range.start()..=range.end() {
            self.sub_indices[i as usize].remove(id, &layer_bbox(&item, i));
        }
        self.all_items.remove(&id);

        let net = item.net();
        if !net.is_null() {
            if let Some(list) = self.net_map.get_mut(&net) {
                list.retain(|other| *other != id);
            }
        }
    }

    pub fn replace(&mut self, old_item: ItemRef<'_>, new_item: ItemRef<'_>) {
        self.remove(old_item);
        self.add(new_item);
    }

    fn query_single(
        &self,
        index: i32,
        shape: &ShapeRef<'_>,
        min_distance: i32,
        visitor: &mut impl FnMut(ItemId, i32, i64) -> bool,
    ) -> i32 {
        if index < 0 || index as usize >= self.sub_indices.len() {
            return 0;
        }
        self.sub_indices[index as usize].query(shape, min_distance, |id, gap| visitor(id, index, gap))
    }

    pub fn query_item(&self, item: &ItemRef<'_>, min_distance: i32, visitor: &mut impl FnMut(ItemId, i32, i64) -> bool) -> i32 {
        if item.kind() == INVALID_T {
            return 0;
        }
        let layers = item.layers();
        let mut total = 0;
        for i in layers.start()..=layers.end() {
            if let Some(shape) = item.shape(i) {
                total += self.query_single(i, &shape, min_distance, visitor);
            }
        }
        total
    }

    pub fn query_shape(&self, shape: &ShapeRef<'_>, min_distance: i32, visitor: &mut impl FnMut(ItemId, i32, i64) -> bool) -> i32 {
        let mut total = 0;
        for i in 0..self.sub_indices.len() {
            total += self.query_single(i as i32, shape, min_distance, visitor);
        }
        total
    }

    pub fn query_layer(&self, layer: i32, area: &Box2I, distance: i32, visitor: &mut impl FnMut(ItemId)) {
        if let Some(index) = usize::try_from(layer).ok().and_then(|layer| self.sub_indices.get(layer)) {
            let rect = ShapeRect::from_pos_size(area.origin(), area.width() as i32, area.height() as i32);
            index.query(&ShapeRef::Rect(&rect), distance, |id, _| {
                visitor(id);
                true
            });
        }
    }

    pub fn get_items_for_net(&self, net: NetHandle) -> Option<&Vec<ItemId>> {
        self.net_map.get(&net)
    }

    pub fn contains(&self, item: ItemId) -> bool {
        self.all_items.contains(&item)
    }

    pub fn size(&self) -> i32 {
        self.all_items.len() as i32
    }

    pub fn iter(&self) -> impl Iterator<Item = ItemId> + '_ {
        self.all_items.iter().copied()
    }
}
