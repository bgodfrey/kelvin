// Port of KiCad 10.0.8 pcbnew/router/pns_node.h and pns_node.cpp.

mod assemble;
mod edit;
mod near;
mod query;

pub(in crate::router) use query::SidesSeen;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::geom::shape::Shape;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::libeval::drc_rule::MinOptMax;

use super::pns_index::Index;
use super::pns_item::{Item, ItemBase, ItemId, ItemKey, ItemRef, ItemView, NetHandle};
use super::pns_joint::{HashTag, Joint};
use super::pns_linked_item::UniqId;
use super::pns_router::RouterIface;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConstraintType {
    Clearance = 1,
    DiffPairGap = 2,
    Length = 3,
    Width = 4,
    ViaDiameter = 5,
    ViaHole = 6,
    HoleClearance = 7,
    EdgeClearance = 8,
    HoleToHole = 9,
    DiffPairSkew = 10,
    MaxUncoupled = 11,
    PhysicalClearance = 12,
    PhysicalHoleClearance = 13,
}

#[derive(Clone, Debug)]
pub struct Constraint {
    pub ty: ConstraintType,
    pub value: MinOptMax<i32>,
    pub allowed: bool,
    pub rule_name: String,
    pub from_name: String,
    pub to_name: String,
    pub is_time_domain: bool,
}

impl Default for Constraint {
    fn default() -> Constraint {
        Constraint {
            ty: ConstraintType::Clearance,
            value: MinOptMax::default(),
            allowed: false,
            rule_name: String::new(),
            from_name: String::new(),
            to_name: String::new(),
            is_time_domain: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Obstacle {
    pub head: ItemKey,
    pub item: ItemKey,
    pub ip_first: V2,
    pub clearance: i32,
    pub pos: V2,
    pub dist_first: i32,
    pub max_fanout_width: i32,
}

impl Default for Obstacle {
    fn default() -> Obstacle {
        Obstacle {
            head: ItemKey::Head,
            item: ItemKey::Head,
            ip_first: V2::ZERO,
            clearance: 0,
            pos: V2::ZERO,
            dist_first: 0,
            max_fanout_width: 0,
        }
    }
}

impl PartialEq for Obstacle {
    fn eq(&self, other: &Obstacle) -> bool {
        self.head == other.head && self.item == other.item
    }
}

impl Eq for Obstacle {}

impl Ord for Obstacle {
    fn cmp(&self, other: &Obstacle) -> Ordering {
        (self.head, self.item).cmp(&(other.head, other.item))
    }
}

impl PartialOrd for Obstacle {
    fn partial_cmp(&self, other: &Obstacle) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub type ItemFilter<'f> = &'f dyn Fn(ItemRef<'_>) -> bool;

#[derive(Clone, Copy)]
pub struct CollisionSearchOptions<'f> {
    pub different_nets_only: bool,
    pub override_clearance: i32,
    pub override_positive_only: bool,
    pub limit_count: i32,
    pub kind_mask: i32,
    pub use_clearance_epsilon: bool,
    pub rounding: i32,
    pub filter: Option<ItemFilter<'f>>,
    pub layer: i32,
}

impl Default for CollisionSearchOptions<'_> {
    fn default() -> Self {
        CollisionSearchOptions {
            different_nets_only: true,
            override_clearance: -1,
            override_positive_only: false,
            limit_count: -1,
            kind_mask: -1,
            use_clearance_epsilon: true,
            rounding: 0,
            filter: None,
            layer: -1,
        }
    }
}

pub struct CollisionSearchContext<'a, 'f> {
    pub obstacles: &'a mut BTreeSet<Obstacle>,
    pub options: &'a CollisionSearchOptions<'f>,
}

pub trait RuleResolver {
    fn clearance(&self, a: ItemRef<'_>, b: Option<ItemRef<'_>>, use_clearance_epsilon: bool) -> i32;

    fn has_user_defined_physical_constraint(&self) -> bool {
        false
    }

    fn dp_coupled_net(&self, net: NetHandle) -> NetHandle;

    fn dp_net_polarity(&self, net: NetHandle) -> i32;

    fn dp_net_pair(&self, item: ItemRef<'_>, net_p: &mut NetHandle, net_n: &mut NetHandle) -> bool;

    fn net_code(&self, net: NetHandle) -> i32;

    fn net_name(&self, net: NetHandle) -> String;

    fn is_in_net_tie(&self, a: ItemRef<'_>) -> bool;

    fn is_net_tie_exclusion(&self, item: ItemRef<'_>, collision_pos: V2, colliding_item: ItemRef<'_>) -> bool;

    fn is_drilled_hole(&self, item: ItemRef<'_>) -> bool;

    fn is_non_plated_slot(&self, item: ItemRef<'_>) -> bool;

    fn is_keepout(&self, obstacle: ItemRef<'_>, item: ItemRef<'_>, enforce: &mut bool) -> bool;

    fn query_constraint(
        &self,
        ty: ConstraintType,
        item_a: Option<ItemRef<'_>>,
        item_b: Option<ItemRef<'_>>,
        layer: i32,
        constraint: &mut Constraint,
    ) -> bool;

    fn clear_cache_for_items(&self, _items: &[ItemId]) {}

    fn clear_caches(&self) {}

    fn clear_temporary_caches(&self) {}

    fn clearance_epsilon(&self) -> i32 {
        0
    }

    fn clearance_ceiling(&self) -> Option<i32> {
        None
    }

    fn hull_cache(
        &self,
        item: ItemRef<'_>,
        clearance: i32,
        walkaround_thickness: i32,
        layer: i32,
        iface: Option<&dyn RouterIface>,
    ) -> Rc<ShapeLineChain> {
        Rc::new(item.hull(clearance, walkaround_thickness, layer, iface))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

enum SlotEntry {
    Item(Item),
    Hole(ItemId),
}

struct Slot {
    owner: Option<NodeId>,
    entry: SlotEntry,
}

struct NodeData {
    joints: BTreeMap<HashTag, Vec<Joint>>,
    parent: Option<NodeId>,
    root: NodeId,
    children: BTreeSet<NodeId>,
    overrides: BTreeSet<ItemId>,
    max_clearance: i32,
    index: Index,
    depth: i32,
    edge_exclusions: Vec<Shape>,
}

impl NodeData {
    fn new(root: NodeId) -> NodeData {
        NodeData {
            joints: BTreeMap::new(),
            parent: None,
            root,
            children: BTreeSet::new(),
            overrides: BTreeSet::new(),
            max_clearance: 800000,
            index: Index::default(),
            depth: 0,
            edge_exclusions: Vec::new(),
        }
    }
}

pub struct World<'r> {
    items: Vec<Option<Slot>>,
    nodes: Vec<Option<NodeData>>,
    garbage: BTreeSet<ItemId>,
    rule_resolver: Option<&'r dyn RuleResolver>,
    iface: Option<&'r dyn RouterIface>,
    next_uid: UniqId,
    near: near::Near,
}

fn slot_item(items: &[Option<Slot>], id: ItemId) -> Option<ItemRef<'_>> {
    match &items.get(id.0 as usize)?.as_ref()?.entry {
        SlotEntry::Item(item) => Some(item.as_stored(Some(id))),
        SlotEntry::Hole(parent) => slot_item(items, *parent)?.hole(),
    }
}

impl Default for World<'_> {
    fn default() -> Self {
        World::new()
    }
}

impl<'r> World<'r> {
    pub const ROOT: NodeId = NodeId(0);

    pub fn new() -> World<'r> {
        World {
            items: Vec::new(),
            nodes: vec![Some(NodeData::new(World::ROOT))],
            garbage: BTreeSet::new(),
            rule_resolver: None,
            iface: None,
            next_uid: 1,
            near: near::Near::default(),
        }
    }

    pub fn set_rule_resolver(&mut self, resolver: &'r dyn RuleResolver) {
        self.near.forget_at(World::ROOT);
        self.rule_resolver = Some(resolver);
    }

    pub fn get_rule_resolver(&self) -> Option<&'r dyn RuleResolver> {
        self.rule_resolver
    }

    pub fn set_iface(&mut self, iface: &'r dyn RouterIface) {
        self.iface = Some(iface);
    }

    pub fn iface(&self) -> Option<&'r dyn RouterIface> {
        self.iface
    }

    fn node(&self, node: NodeId) -> &NodeData {
        self.nodes[node.0 as usize].as_ref().expect("node was released")
    }

    fn node_mut(&mut self, node: NodeId) -> &mut NodeData {
        self.nodes[node.0 as usize].as_mut().expect("node was released")
    }

    pub fn node_exists(&self, node: NodeId) -> bool {
        self.nodes.get(node.0 as usize).is_some_and(|n| n.is_some())
    }

    pub fn item(&self, id: ItemId) -> ItemRef<'_> {
        self.try_item(id).expect("item was released")
    }

    pub fn try_item(&self, id: ItemId) -> Option<ItemRef<'_>> {
        slot_item(&self.items, id)
    }

    pub fn item_mut(&mut self, id: ItemId) -> &mut Item {
        match &mut self.items[id.0 as usize].as_mut().expect("item was released").entry {
            SlotEntry::Item(item) => item,
            SlotEntry::Hole(_) => panic!("item_mut on a hole; use base_mut"),
        }
    }

    pub fn base_mut(&mut self, id: ItemId) -> &mut ItemBase {
        let parent = match &self.items[id.0 as usize].as_ref().expect("item was released").entry {
            SlotEntry::Item(_) => return self.item_mut(id).base_mut(),
            SlotEntry::Hole(parent) => *parent,
        };
        match self.item_mut(parent) {
            Item::Via(v) => &mut v.hole.base,
            Item::Solid(s) => &mut s.hole.as_mut().expect("hole slot without a solid hole").base,
            _ => panic!("hole slot whose parent has no hole"),
        }
    }

    fn is_hole(&self, id: ItemId) -> bool {
        matches!(self.items[id.0 as usize].as_ref().map(|s| &s.entry), Some(SlotEntry::Hole(_)))
    }

    fn hole_of(&self, id: ItemId) -> Option<ItemId> {
        let hole = ItemId(id.0 + 1);
        match self.items.get(hole.0 as usize)?.as_ref()?.entry {
            SlotEntry::Hole(parent) if parent == id => Some(hole),
            _ => None,
        }
    }

    pub fn owner(&self, id: ItemId) -> Option<NodeId> {
        let slot = self.items[id.0 as usize].as_ref()?;
        match slot.entry {
            SlotEntry::Item(_) => slot.owner,
            SlotEntry::Hole(parent) => self.owner(parent),
        }
    }

    pub fn belongs_to(&self, id: ItemId, node: NodeId) -> bool {
        self.owner(id) == Some(node)
    }

    fn set_owner(&mut self, id: ItemId, owner: Option<NodeId>) {
        if let Some(slot) = self.items[id.0 as usize].as_mut() {
            slot.owner = owner;
        }
    }

    fn alloc(&mut self, mut item: Item) -> ItemId {
        let uid = match &mut item {
            Item::Segment(s) => Some(&mut s.uid),
            Item::Arc(a) => Some(&mut a.uid),
            Item::Via(v) => Some(&mut v.uid),
            Item::Solid(_) => None,
            Item::Line(_) => panic!("a LINE is never stored in a node"),
        };
        if let Some(uid) = uid.filter(|u| **u == 0) {
            *uid = self.next_uid;
            self.next_uid += 1;
        }
        let id = ItemId(self.items.len() as u32);
        let has_hole = item.as_ref().has_hole();
        self.items.push(Some(Slot { owner: None, entry: SlotEntry::Item(item) }));
        if has_hole {
            self.items.push(Some(Slot { owner: None, entry: SlotEntry::Hole(id) }));
        }
        id
    }

    fn free_item(&mut self, id: ItemId) {
        if let Some(hole) = self.hole_of(id) {
            self.items[hole.0 as usize] = None;
        }
        self.items[id.0 as usize] = None;
    }

    fn index_add(&mut self, node: NodeId, id: ItemId) {
        self.near.forget_at(node);
        let World { items, nodes, .. } = self;
        let item = slot_item(items, id).expect("item was released");
        nodes[node.0 as usize].as_mut().expect("node was released").index.add(item);
    }

    fn index_remove(&mut self, node: NodeId, id: ItemId) {
        self.near.forget_at(node);
        let World { items, nodes, .. } = self;
        let item = slot_item(items, id).expect("item was released");
        nodes[node.0 as usize].as_mut().expect("node was released").index.remove(item);
    }

    pub fn resolve<'a>(&'a self, key: ItemKey, head: ItemRef<'a>) -> ItemRef<'a> {
        let head_via = || {
            let line = head.as_line().expect("head via key on a non-line head");
            ItemRef { id: line.via_id, view: ItemView::Via(line.via()) }
        };
        match key {
            ItemKey::Stored(id) => self.item(id),
            ItemKey::Head => head,
            ItemKey::HeadHole => head.hole().expect("head hole key on a head without a hole"),
            ItemKey::HeadVia => head_via(),
            ItemKey::HeadViaHole => head_via().hole().expect("line via without a hole"),
        }
    }

    pub fn get_clearance(&self, a: ItemRef<'_>, b: ItemRef<'_>, use_clearance_epsilon: bool) -> i32 {
        let Some(resolver) = self.rule_resolver else { return 100000 };
        if a.is_virtual() || b.is_virtual() {
            return 0;
        }
        resolver.clearance(a, Some(b), use_clearance_epsilon)
    }

    pub fn max_clearance(&self, node: NodeId) -> i32 {
        self.node(node).max_clearance
    }

    pub fn set_max_clearance(&mut self, node: NodeId, clearance: i32) {
        self.near.forget_at(node);
        self.node_mut(node).max_clearance = clearance;
    }

    pub fn joint_count(&self, node: NodeId) -> i32 {
        self.node(node).joints.values().map(|v| v.len() as i32).sum()
    }

    pub fn depth(&self, node: NodeId) -> i32 {
        self.node(node).depth
    }

    pub fn is_root(&self, node: NodeId) -> bool {
        self.node(node).parent.is_none()
    }

    pub fn root(&self, node: NodeId) -> NodeId {
        self.node(node).root
    }

    pub fn has_children(&self, node: NodeId) -> bool {
        !self.node(node).children.is_empty()
    }

    pub fn get_parent(&self, node: NodeId) -> Option<NodeId> {
        self.node(node).parent
    }

    pub fn overrides(&self, node: NodeId, id: ItemId) -> bool {
        self.node(node).overrides.contains(&id)
    }

    pub fn index_items(&self, node: NodeId) -> impl Iterator<Item = ItemId> + '_ {
        self.node(node).index.iter()
    }

    pub fn index_size(&self, node: NodeId) -> i32 {
        self.node(node).index.size()
    }

    pub fn branch(&mut self, node: NodeId) -> NodeId {
        super::pns_counters::bump(super::pns_counters::Counter::NodeBranches);
        let id = NodeId(self.nodes.len() as u32);
        let is_root = self.is_root(node);
        let parent = self.node(node);
        let mut child = NodeData::new(if is_root { node } else { parent.root });
        child.depth = parent.depth + 1;
        child.parent = Some(node);
        child.max_clearance = parent.max_clearance;
        if !is_root {
            super::pns_counters::add(super::pns_counters::Counter::BranchItemsCopied, parent.index.size() as u64);
            for item in parent.index.iter() {
                child.index.add(self.item(item));
            }
            child.joints = parent.joints.clone();
            child.overrides = parent.overrides.clone();
        }
        self.nodes.push(Some(child));
        self.node_mut(node).children.insert(id);
        id
    }

    pub fn delete_node(&mut self, node: NodeId) {
        debug_assert!(self.node(node).children.is_empty());
        let data = self.nodes[node.0 as usize].take().expect("node released twice");
        let to_delete: Vec<ItemId> =
            data.index.iter().filter(|id| self.belongs_to(*id, node) && !self.is_hole(*id)).collect();
        if let Some(resolver) = self.rule_resolver {
            resolver.clear_cache_for_items(&to_delete);
        }
        for id in to_delete {
            self.free_item(id);
        }
        if let Some(parent) = data.parent {
            if let Some(p) = self.nodes[parent.0 as usize].as_mut() {
                p.children.remove(&node);
            }
        }
    }

    fn release_children(&mut self, node: NodeId) {
        let kids: Vec<NodeId> = self.node(node).children.iter().copied().collect();
        for kid in kids {
            self.release_children(kid);
            self.delete_node(kid);
        }
    }

    fn release_garbage(&mut self, node: NodeId) {
        if !self.is_root(node) {
            return;
        }
        let to_delete: Vec<ItemId> = self
            .garbage
            .iter()
            .copied()
            .filter(|id| self.items[id.0 as usize].is_some() && !self.belongs_to(*id, node))
            .collect();
        if let Some(resolver) = self.rule_resolver {
            resolver.clear_cache_for_items(&to_delete);
        }
        for id in to_delete {
            self.free_item(id);
        }
        self.garbage.clear();
    }

    pub fn commit(&mut self, node: NodeId, other: NodeId) {
        if self.is_root(other) {
            return;
        }
        let overrides: Vec<ItemId> = self.node(other).overrides.iter().copied().collect();
        for id in overrides {
            self.remove(node, id);
        }
        let items: Vec<ItemId> = self.node(other).index.iter().collect();
        for id in items {
            let base = self.base_mut(id);
            base.rank = -1;
            base.unmark(-1);
            self.add_existing(node, id);
        }
        self.release_children(node);
        self.release_garbage(node);
    }

    pub fn kill_children(&mut self, node: NodeId) {
        self.release_children(node);
    }

    pub fn get_updated_items(&self, node: NodeId) -> (Vec<ItemId>, Vec<ItemId>) {
        if self.is_root(node) {
            return (Vec::new(), Vec::new());
        }
        let data = self.node(node);
        (data.overrides.iter().copied().collect(), data.index.iter().collect())
    }
}
