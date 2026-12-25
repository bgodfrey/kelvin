// Port of KiCad 10.0.8 pcbnew/router/pns_node.cpp (collision queries and lookups).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crate::geom::box2::Box2I;
use crate::geom::direction45::CornerMode;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::super::pns_item::{collide_simple, BoardItemRef, ItemId, ItemKey, ItemRef, ItemView, NetHandle, Probe, ViaClearances, VIA_T};
use super::super::pns_itemset::ItemSet;
use super::super::pns_joint::{HashTag, Joint};
use super::super::pns_layerset::PnsLayerRange;
use super::super::pns_line::Line;
use super::super::pns_segment::Segment;
use super::super::pns_utils::hull_intersection;
use super::super::pns_via::ViaHandle;
use super::{CollisionSearchContext, CollisionSearchOptions, NodeId, Obstacle, World};

pub(in crate::router) type SidesSeen = HashMap<(V2, V2), Vec<Obstacle>>;

fn probe_key(item: &ItemRef<'_>) -> ItemKey {
    item.id.map(ItemKey::Stored).unwrap_or(ItemKey::Head)
}

fn joints_across<'a>(joints: &'a BTreeMap<HashTag, Vec<Joint>>, area: &Box2I) -> impl Iterator<Item = &'a Joint> {
    let edge = |x: i32, y: i32, net: usize| HashTag { pos: V2::new(x, y), net: NetHandle(net) };
    joints.range(edge(area.left().min(area.right()), i32::MIN, 0)..=edge(area.right().max(area.left()), i32::MAX, usize::MAX)).flat_map(|(_, at)| at)
}

fn line_via_probe(line: &Line) -> Probe<'_> {
    let item = ItemRef { id: line.via_id, view: ItemView::Via(line.via()) };
    Probe { item, key: line.via_id.map(ItemKey::Stored).unwrap_or(ItemKey::HeadVia) }
}

impl World<'_> {
    fn visit_candidate(
        &self,
        ctx: &mut CollisionSearchContext<'_, '_>,
        head: Probe<'_>,
        search_node: NodeId,
        override_node: Option<NodeId>,
        id: ItemId,
        layer: i32,
        gap: i64,
        via_clearances: Option<&mut ViaClearances>,
    ) -> bool {
        let candidate = self.item(id);
        if !candidate.of_kind(ctx.options.kind_mask) {
            return true;
        }
        if head.item.id == Some(id) {
            return true;
        }
        if let Some(filter) = ctx.options.filter {
            if !filter(candidate) {
                return true;
            }
        }
        if override_node.is_some_and(|o| self.overrides(o, id)) {
            return true;
        }
        let this = Probe { item: candidate, key: ItemKey::Stored(id) };
        if !collide_simple(this, head, self, search_node, layer, gap, &mut Some(&mut *ctx), via_clearances) {
            return true;
        }
        !(ctx.options.limit_count > 0 && ctx.obstacles.len() as i32 >= ctx.options.limit_count)
    }

    fn query_colliding_probe(
        &self,
        node: NodeId,
        head: Probe<'_>,
        obstacles: &mut BTreeSet<Obstacle>,
        opts: &CollisionSearchOptions<'_>,
        mut via_clearances: Option<&mut ViaClearances>,
    ) -> i32 {
        if head.item.is_virtual() {
            return 0;
        }

        let data = self.node(node);
        let root = data.root;
        let mut ctx = CollisionSearchContext { obstacles, options: opts };

        data.index.query_item(&head.item, data.max_clearance, &mut |id, layer, gap| {
            self.visit_candidate(&mut ctx, head, node, None, id, layer, gap, via_clearances.as_deref_mut())
        });

        if data.parent.is_some()
            && ((ctx.obstacles.len() as i32) < opts.limit_count || opts.limit_count < 0)
        {
            let root_data = self.node(root);
            root_data.index.query_item(&head.item, data.max_clearance, &mut |id, layer, gap| {
                self.visit_candidate(&mut ctx, head, root, Some(node), id, layer, gap, None)
            });
        }

        ctx.obstacles.len() as i32
    }

    pub(super) fn query_colliding_here(&self, node: NodeId, item: ItemRef<'_>, obstacles: &mut BTreeSet<Obstacle>, opts: &CollisionSearchOptions<'_>) {
        let data = self.node(node);
        let head = Probe { item, key: probe_key(&item) };
        let mut ctx = CollisionSearchContext { obstacles, options: opts };
        data.index.query_item(&item, data.max_clearance, &mut |id, layer, gap| self.visit_candidate(&mut ctx, head, node, None, id, layer, gap, None));
    }

    pub(in crate::router) fn query_field_via(
        &self,
        via: &super::super::pns_via::Via,
        obstacles: &mut BTreeSet<Obstacle>,
        opts: &CollisionSearchOptions<'_>,
    ) {
        let head = Probe { item: ItemRef::from(via), key: ItemKey::Head };
        let mut cache = ViaClearances::default();
        self.query_colliding_probe(World::ROOT, head, obstacles, opts, Some(&mut cache));
    }

    pub fn query_colliding(
        &self,
        node: NodeId,
        item: ItemRef<'_>,
        obstacles: &mut BTreeSet<Obstacle>,
        opts: &CollisionSearchOptions<'_>,
    ) -> i32 {
        self.query_colliding_probe(node, Probe { item, key: probe_key(&item) }, obstacles, opts, None)
    }

    pub fn nearest_obstacle(
        &self,
        node: NodeId,
        line: &Line,
        opts: &CollisionSearchOptions<'_>,
        corner_mode: CornerMode,
        seen: &mut SidesSeen,
    ) -> Option<Obstacle> {
        let mut obstacle_set = BTreeSet::new();
        for i in 0..line.line.segment_count() {
            let side = line.line.csegment(i);
            let hits = seen.entry((side.a, side.b)).or_insert_with(|| {
                let s = Segment::from_line(self, line, side);
                let mut hits = BTreeSet::new();
                self.query_colliding_probe(node, Probe { item: ItemRef::from(&s), key: ItemKey::Head }, &mut hits, opts, None);
                hits.into_iter().collect()
            });
            obstacle_set.extend(hits.iter().copied());
        }
        if line.ends_with_via() {
            self.query_colliding_probe(node, line_via_probe(line), &mut obstacle_set, opts, None);
        }
        if obstacle_set.is_empty() {
            return None;
        }

        let obstacles: Vec<Obstacle> = obstacle_set.into_iter().collect();
        let layer = line.base.layers.start();
        let rule_resolver = self.get_rule_resolver().expect("NearestObstacle needs a rule resolver");
        let simplify_hull = corner_mode == CornerMode::Mitered90 || corner_mode == CornerMode::Rounded90;
        let has_via = line.ends_with_via();
        let line_ref = ItemRef::from(line);

        let make_hull = |cached_hull: Rc<ShapeLineChain>| {
            if simplify_hull {
                let bbox = cached_hull.bbox(0);
                let mut hull = ShapeLineChain::new();
                hull.append_xy(bbox.left(), bbox.top());
                hull.append_xy(bbox.right(), bbox.top());
                hull.append_xy(bbox.right(), bbox.bottom());
                hull.append_xy(bbox.left(), bbox.bottom());
                return Rc::new(hull);
            }
            cached_hull
        };

        let line_path = &line.line;
        let mut results = Vec::with_capacity(obstacles.len());
        for obstacle in &obstacles {
            let item = self.resolve(obstacle.item, line_ref);
            let clearance = self.get_clearance(item, line_ref, opts.use_clearance_epsilon) + line.width() / 2;
            let line_hull = make_hull(rule_resolver.hull_cache(item, clearance, 0, layer, self.iface()));

            let mut dist = i32::MAX;
            let mut ip_best = V2::ZERO;
            let mut ips = Vec::new();
            hull_intersection(&line_hull, line_path, &mut ips);
            for ip in ips.iter().filter(|ip| ip.valid) {
                let d = line_path.path_length(ip.p, ip.index_their);
                if d < dist {
                    dist = d;
                    ip_best = ip.p;
                }
            }

            if has_via {
                let via = line.via();
                let via_clearance = self.get_clearance(item, ItemRef::from(via), opts.use_clearance_epsilon)
                    + via.diameter(line.base.layers.start()) / 2;
                let via_hull = make_hull(rule_resolver.hull_cache(item, via_clearance, 0, layer, self.iface()));
                ips.clear();
                hull_intersection(&via_hull, line_path, &mut ips);
                for ip in ips.iter().filter(|ip| ip.valid) {
                    let d = line_path.path_length(ip.p, ip.index_their);
                    if d < dist {
                        dist = d;
                        ip_best = ip.p;
                    }
                }
            }
            results.push((dist, ip_best));
        }

        let mut nearest = Obstacle { dist_first: i32::MAX, ..Obstacle::default() };
        for (i, (dist, ip)) in results.iter().enumerate() {
            if *dist < nearest.dist_first {
                nearest = obstacles[i];
                nearest.dist_first = *dist;
                nearest.ip_first = *ip;
                if *dist == 0 {
                    break;
                }
            }
        }
        if nearest.dist_first == i32::MAX {
            nearest = obstacles[0];
        }
        Some(nearest)
    }

    pub fn check_colliding_set(&self, node: NodeId, set: &ItemSet, kind_mask: i32) -> Option<Obstacle> {
        for entry in &set.items {
            if let Some(obs) = self.check_colliding(node, entry.get(self), kind_mask) {
                return Some(obs);
            }
        }
        None
    }

    pub fn check_colliding(&self, node: NodeId, item: ItemRef<'_>, kind_mask: i32) -> Option<Obstacle> {
        let opts = CollisionSearchOptions { kind_mask, limit_count: 1, ..CollisionSearchOptions::default() };
        self.check_colliding_opts(node, item, &opts)
    }

    pub fn check_colliding_opts(&self, node: NodeId, item: ItemRef<'_>, opts: &CollisionSearchOptions<'_>) -> Option<Obstacle> {
        let mut obs = BTreeSet::new();
        if let Some(line) = item.as_line() {
            let mut n = 0;
            let l = &line.line;
            for i in 0..l.segment_count() {
                let s = Segment::from_line(self, line, l.csegment(i));
                n += self.query_colliding_probe(node, Probe { item: ItemRef::from(&s), key: ItemKey::Head }, &mut obs, opts, None);
                if n != 0 {
                    return obs.first().copied();
                }
            }
            if line.ends_with_via() {
                n += self.query_colliding_probe(node, line_via_probe(line), &mut obs, opts, None);
                if n != 0 {
                    return obs.first().copied();
                }
            }
        } else if self.query_colliding(node, item, &mut obs, opts) > 0 {
            return obs.first().copied();
        }
        None
    }

    pub(in crate::router) fn items_nearby(&self, node: NodeId, layer: i32, area: &Box2I, distance: i32) -> Vec<ItemId> {
        let data = self.node(node);
        let mut items = Vec::new();
        data.index.query_layer(layer, area, distance, &mut |id| items.push(id));
        if data.parent.is_some() {
            self.node(data.root).index.query_layer(layer, area, distance, &mut |id| {
                if !self.overrides(node, id) {
                    items.push(id);
                }
            });
        }
        items
    }

    pub fn hit_test(&self, node: NodeId, point: V2) -> ItemSet {
        let mut items = ItemSet::new();
        let s = ShapeCircle::new(point, 0);
        let shape = ShapeRef::Circle(&s);
        let data = self.node(node);

        let hit = |id: ItemId| {
            let cp = ShapeRef::Circle(&s);
            self.item(id).shape(-1).is_some_and(|sh| sh.collide(&cp, 0, None, None))
        };

        data.index.query_shape(&shape, data.max_clearance, &mut |id, _, _| {
            if hit(id) {
                items.add(id);
            }
            true
        });

        if data.parent.is_some() {
            let mut items_root = Vec::new();
            self.node(data.root).index.query_shape(&shape, data.max_clearance, &mut |id, _, _| {
                if hit(id) {
                    items_root.push(id);
                }
                true
            });
            for id in items_root {
                if !self.overrides(node, id) {
                    items.add(id);
                }
            }
        }
        items
    }

    pub fn query_joints(&self, node: NodeId, b: &Box2I, layer_mask: PnsLayerRange, kind_mask: i32) -> Vec<&Joint> {
        let data = self.node(node);
        let mut joints = Vec::new();
        for j in joints_across(&data.joints, b) {
            if !j.layers.overlaps(&layer_mask) {
                continue;
            }
            if b.contains(j.pos()) && j.link_count(self, kind_mask) != 0 {
                joints.push(j);
            }
        }
        if data.parent.is_none() {
            return joints;
        }
        for j in joints_across(&self.node(data.root).joints, b) {
            if j.layers.overlaps(&layer_mask) && b.contains(j.pos()) && j.link_count(self, kind_mask) != 0 {
                joints.push(j);
            }
        }
        joints
    }

    pub fn all_items_in_net(&self, node: NodeId, net: NetHandle, kind_mask: i32) -> BTreeSet<ItemId> {
        let data = self.node(node);
        let mut items = BTreeSet::new();
        if let Some(list) = data.index.get_items_for_net(net) {
            for id in list {
                let item = self.item(*id);
                if item.of_kind(kind_mask) && item.is_routable() {
                    items.insert(*id);
                }
            }
        }
        if data.parent.is_some() {
            if let Some(list) = self.node(data.root).index.get_items_for_net(net) {
                for id in list {
                    let item = self.item(*id);
                    if !self.overrides(node, *id) && item.of_kind(kind_mask) && item.is_routable() {
                        items.insert(*id);
                    }
                }
            }
        }
        items
    }

    pub fn clear_ranks(&mut self, node: NodeId, marker_mask: i32) {
        let items: Vec<ItemId> = self.node(node).index.iter().collect();
        for id in items {
            let base = self.base_mut(id);
            base.rank = -1;
            base.marker &= !marker_mask;
        }
    }

    pub fn digest(&self, node: NodeId) -> u64 {
        let mut lines: Vec<String> = self
            .node(node)
            .index
            .iter()
            .map(|id| {
                let item = self.item(id);
                let shape = item.shape(item.layers().start()).map(|shape| format!("{:?}", shape.bbox(0))).unwrap_or_default();
                format!("{}|{}|{:?}|{:?}|{shape}", item.kind(), item.net().0, item.layers(), item.parent().map(|parent| parent.uuid))
            })
            .collect();
        lines.sort();
        lines.iter().flat_map(|line| line.bytes().chain(std::iter::once(b'\n'))).fold(0xcbf29ce484222325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3))
    }

    pub fn find_item_by_parent(&self, node: NodeId, parent: &BoardItemRef) -> Option<ItemId> {
        let net = parent.net?;
        let list = self.node(node).index.get_items_for_net(net)?;
        list.iter().copied().find(|id| self.item(*id).parent().is_some_and(|p| p.uuid == parent.uuid))
    }

    pub fn find_items_by_uuid(&self, node: NodeId, uuid: crate::kiid::Kiid) -> Vec<ItemId> {
        self.node(node).index.iter().filter(|id| self.item(*id).parent().is_some_and(|p| p.uuid == uuid)).collect()
    }

    pub fn find_items_by_parent(&self, node: NodeId, parent: Option<&BoardItemRef>) -> Vec<ItemId> {
        self.node(node)
            .index
            .iter()
            .filter(|id| self.item(*id).parent().map(|p| p.uuid) == parent.map(|p| p.uuid))
            .collect()
    }

    pub fn find_via_by_handle(&self, node: NodeId, handle: &ViaHandle) -> Option<ItemId> {
        let jt = self.find_joint(node, handle.pos, handle.layers.start(), handle.net)?;
        jt.link_list().iter().copied().find(|id| {
            let item = self.item(*id);
            item.of_kind(VIA_T) && item.net() == handle.net && item.layers().overlaps(&handle.layers)
        })
    }
}
