use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use super::super::pns_item::{ItemId, ItemKey};
use super::{CollisionSearchOptions, NodeId, World};

#[derive(Default)]
pub(super) struct Near {
    on_board: RefCell<HashMap<ItemId, Arc<[ItemId]>>>,
}

impl Near {
    pub(super) fn forget_at(&mut self, node: NodeId) {
        if node == World::ROOT {
            self.on_board.get_mut().clear();
        }
    }
}

impl World<'_> {
    pub fn touching(&self, node: NodeId, id: ItemId) -> Vec<ItemId> {
        let options = CollisionSearchOptions { different_nets_only: false, override_clearance: 0, ..CollisionSearchOptions::default() };
        let stored = |key: ItemKey| if let ItemKey::Stored(id) = key { Some(id) } else { None };
        if !self.is_root(node) && !self.belongs_to(id, World::ROOT) {
            let mut found = BTreeSet::new();
            self.query_colliding(node, self.item(id), &mut found, &options);
            return found.iter().filter_map(|obstacle| stored(obstacle.item)).collect();
        }
        let known = self.near.on_board.borrow().get(&id).cloned();
        let on_board = known.unwrap_or_else(|| {
            let mut found = BTreeSet::new();
            self.query_colliding(World::ROOT, self.item(id), &mut found, &options);
            let found: Arc<[ItemId]> = found.iter().filter_map(|obstacle| stored(obstacle.item)).collect();
            self.near.on_board.borrow_mut().insert(id, found.clone());
            found
        });
        if self.is_root(node) {
            return on_board.to_vec();
        }
        let mut found = BTreeSet::new();
        self.query_colliding_here(node, self.item(id), &mut found, &options);
        let mut near: Vec<ItemId> = on_board.iter().copied().filter(|other| !self.overrides(node, *other)).collect();
        near.extend(found.iter().filter_map(|obstacle| stored(obstacle.item)));
        near.sort_unstable();
        near.dedup();
        near
    }
}
