// Port of KiCad 10.0.8 pcbnew/router/pns_topology.h and pns_topology.cpp.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::pns_item::{ItemId, ItemRef, NetHandle, ANY_T, ARC_T, MK_HEAD, SEGMENT_T, VIA_T};
use super::pns_itemset::ItemSet;
use super::pns_joint::{HashTag, Joint};
use super::pns_layerset::PnsLayerRange;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_node::{NodeId, World};
use super::pns_router::RouterIface;

const FOLLOW_BRANCH_TIMEOUT_MS: u64 = 500;

pub type JointKey = (HashTag, i32, i32);

pub type JointSet = BTreeMap<JointKey, Joint>;

pub fn joint_key(joint: &Joint) -> JointKey {
    (joint.tag, joint.layers.start(), joint.layers.end())
}

#[derive(Clone, Debug, Default)]
pub struct Cluster {
    pub key: Option<ItemId>,
    pub items: Vec<ItemId>,
}

struct PathResult {
    items: ItemSet,
    end: Option<Joint>,
    length: i32,
}

pub struct Topology<'r> {
    pub node: NodeId,
    pub iface: Option<&'r dyn RouterIface>,
}

impl<'r> Topology<'r> {
    pub fn new(node: NodeId, iface: Option<&'r dyn RouterIface>) -> Topology<'r> {
        Topology { node, iface }
    }

    pub fn simplify_line(&self, world: &mut World<'_>, line: &Line) -> bool {
        if !line.is_linked() || line.segment_count() == 0 {
            return false;
        }
        let root = line.get_link(0);
        let mut l = world.assemble_line_ex(self.node, root, None, false, false, false);
        let mut simplified = l.line.clone();
        simplified.simplify(0);

        if simplified.point_count() != l.point_count() {
            world.remove_line(self.node, &mut l);
            let mut lnew = l.clone();
            lnew.set_shape(simplified);
            world.add_line(self.node, &mut lnew, false);
            return true;
        }
        false
    }

    pub fn connected_joints(&self, world: &World<'_>, start: &Joint) -> JointSet {
        let mut search_queue = VecDeque::new();
        let mut processed = JointSet::new();

        search_queue.push_back(start.clone());
        processed.insert(joint_key(start), start.clone());

        while let Some(current) = search_queue.pop_front() {
            for id in current.link_list() {
                let item = world.item(*id);
                if !item.of_kind(SEGMENT_T | ARC_T) {
                    continue;
                }
                let a = world.find_joint_for(self.node, item.anchor(0), &item).expect("segment end without a joint");
                let b = world.find_joint_for(self.node, item.anchor(1), &item).expect("segment end without a joint");
                let next = if a.tag == current.tag { b } else { a };
                let key = joint_key(next);
                if !processed.contains_key(&key) {
                    processed.insert(key, next.clone());
                    search_queue.push_back(next.clone());
                }
            }
        }
        processed
    }

    pub fn nearest_unconnected_anchor_point(&self, world: &mut World<'_>, track: &Line) -> Option<(V2, PnsLayerRange, ItemId)> {
        let mut track = track.clone();
        if track.point_count() == 0 {
            return None;
        }

        let tmp_node = world.branch(self.node);
        track.clear_links();
        world.add_line(tmp_node, &mut track, false);
        let result = self.anchor_in_branch(world, tmp_node, &track);
        world.delete_node(tmp_node);
        result
    }

    fn anchor_in_branch(&self, world: &World<'_>, tmp_node: NodeId, track: &Line) -> Option<(V2, PnsLayerRange, ItemId)> {
        let jt = world.find_joint_for(tmp_node, track.clast_point(), &ItemRef::from(track))?;
        let resolver = world.get_rule_resolver().expect("topology needs a rule resolver");
        if resolver.net_code(jt.net()) <= 0 {
            return None;
        }

        let mut connected = None;
        let link_count = jt.link_count(world, -1);
        if (!track.ends_with_via() && link_count >= 2) || (track.ends_with_via() && link_count >= 3) {
            connected = jt.link_list().iter().copied().find(|link| !world.belongs_to(*link, tmp_node));
        }

        if let Some(connected) = connected {
            return Some((jt.pos(), jt.layers, connected));
        }

        let topo = Topology::new(tmp_node, self.iface);
        let (it, anchor) = topo.nearest_unconnected_item(world, jt, ANY_T)?;
        let item = world.item(it);
        Some((item.anchor(anchor), item.layers(), it))
    }

    pub fn leading_rat_line(&self, world: &mut World<'_>, track: &Line, rat_line: &mut ShapeLineChain) -> bool {
        let Some((end, _layers, _item)) = self.nearest_unconnected_anchor_point(world, track) else {
            return false;
        };
        rat_line.clear();
        rat_line.append(track.clast_point(), false);
        rat_line.append(end, false);
        true
    }

    pub fn nearest_unconnected_item(&self, world: &World<'_>, start: &Joint, kind_mask: i32) -> Option<(ItemId, i32)> {
        let mut disconnected = world.all_items_in_net(self.node, start.net(), -1);
        let mut joined = Vec::new();

        for jt in self.connected_joints(world, start).values() {
            for link in jt.link_list() {
                disconnected.remove(link);
                joined.push(world.item(*link));
            }
        }

        if let Some(iface) = self.iface {
            iface.remove_board_connected(&joined, &mut disconnected);
        }

        let mut best_dist = i32::MAX;
        let mut best = None;
        for id in &disconnected {
            let item = world.item(*id);
            if !item.of_kind(kind_mask) {
                continue;
            }
            for i in 0..item.anchor_count() {
                let p = item.anchor(i);
                let d = (p - start.pos()).euclidean_norm();
                if d < best_dist {
                    best_dist = d;
                    best = Some((*id, i));
                }
            }
        }
        best
    }

    fn follow_branch(
        &self,
        world: &World<'_>,
        start_joint: &Joint,
        prev: ItemId,
        visited: &BTreeSet<ItemId>,
        follow_locked_segments: bool,
    ) -> PathResult {
        struct State {
            joint: Joint,
            prev: ItemId,
            path_items: ItemSet,
            path_length: i32,
            visited_joints: BTreeSet<Option<JointKey>>,
        }

        let mut best = PathResult { items: ItemSet::new(), end: Some(start_joint.clone()), length: 0 };
        let start_time = super::time_limit::Started::now();
        let mut state_stack = vec![State {
            joint: start_joint.clone(),
            prev,
            path_items: ItemSet::new(),
            path_length: 0,
            visited_joints: BTreeSet::from([Some(joint_key(start_joint))]),
        }];

        while let Some(current) = state_stack.pop() {
            if super::time_limit::elapsed_over(start_time, Duration::from_millis(FOLLOW_BRANCH_TIMEOUT_MS)) {
                break;
            }

            let joint = &current.joint;
            let via = joint
                .link_list()
                .iter()
                .copied()
                .find(|link| world.item(*link).of_kind(VIA_T) && !visited.contains(link));

            let mut found_branch = false;
            for link in joint.link_list().iter().copied() {
                if !world.item(link).of_kind(SEGMENT_T | ARC_T) {
                    continue;
                }
                if link == current.prev || visited.contains(&link) {
                    continue;
                }

                let mut l = world.assemble_line_ex(self.node, link, None, false, follow_locked_segments, true);
                if l.cpoint(0) != joint.pos() {
                    l.reverse();
                }
                let next_joint = world.find_joint_for(self.node, l.clast_point(), &ItemRef::from(&l)).cloned();
                let next_key = next_joint.as_ref().map(joint_key);

                if current.visited_joints.contains(&next_key) {
                    continue;
                }
                found_branch = true;

                let mut path_items = current.path_items.clone();
                if let Some(via) = via {
                    path_items.add(via);
                }
                path_items.add_line(&l);
                let mut visited_joints = current.visited_joints.clone();
                visited_joints.insert(next_key);

                state_stack.push(State {
                    joint: next_joint.expect("assembled line end without a joint"),
                    prev: *l.links.last().expect("assembled line without links"),
                    path_items,
                    path_length: (current.path_length as i64 + l.line.length()) as i32,
                    visited_joints,
                });
            }

            if !found_branch && current.path_length > best.length {
                best.length = current.path_length;
                best.end = Some(current.joint.clone());
                best.items = current.path_items.clone();
            }
        }
        best
    }

    fn follow_trivial_path(&self, world: &World<'_>, line: &Line, follow_locked_segments: bool) -> (ItemSet, Option<Joint>, Option<Joint>) {
        debug_assert!(line.is_linked());
        let mut path = ItemSet::new();
        path.add_line(line);

        let visited: BTreeSet<ItemId> = line.links.iter().copied().collect();
        let line_ref = ItemRef::from(line);
        let jt_a = world.find_joint_for(self.node, line.cpoint(0), &line_ref).expect("line start without a joint");
        let jt_b = world.find_joint_for(self.node, line.clast_point(), &line_ref).expect("line end without a joint");

        let left = self.follow_branch(world, jt_a, line.links[0], &visited, follow_locked_segments);
        let right = self.follow_branch(world, jt_b, *line.links.last().expect("linked line"), &visited, follow_locked_segments);

        for item in &left.items.items {
            path.items.insert(0, item.clone());
        }
        for item in &right.items.items {
            path.items.push(item.clone());
        }
        (path, left.end, right.end)
    }

    pub fn assemble_trivial_path(
        &self,
        world: &World<'_>,
        start: ItemId,
        terminal_joints: Option<&mut (Option<Joint>, Option<Joint>)>,
        follow_locked_segments: bool,
    ) -> ItemSet {
        let start_ref = world.item(start);
        let mut seg = None;

        if let Some(via) = start_ref.as_via() {
            let jt = world.find_joint_for(self.node, via.pos, &start_ref).expect("via without a joint");
            if !jt.is_non_fanout_via(world) {
                return ItemSet::new();
            }
            seg = jt.link_list().iter().copied().find(|item| world.item(*item).of_kind(SEGMENT_T | ARC_T));
        } else if start_ref.of_kind(SEGMENT_T | ARC_T) {
            seg = Some(start);
        }

        let Some(seg) = seg else { return ItemSet::new() };

        let l = world.assemble_line_ex(self.node, seg, None, false, follow_locked_segments, true);
        let (path, joint_a, joint_b) = self.follow_trivial_path(world, &l, follow_locked_segments);

        if let Some(terminal_joints) = terminal_joints {
            *terminal_joints = (joint_a, joint_b);
        }
        path
    }

    pub fn connected_items(&self, _start: ItemId, _kind_mask: i32) -> ItemSet {
        ItemSet::new()
    }

    pub fn assemble_cluster(
        &self,
        world: &World<'_>,
        start: ItemId,
        layer: i32,
        area_expansion_limit: f64,
        excluded_net: NetHandle,
    ) -> Cluster {
        let mut cluster = Cluster::default();
        let mut pending = VecDeque::new();

        pending.push_back(start);
        let mut cluster_bbox: Box2I =
            world.item(start).shape(layer).expect("cluster start has no shape on the layer").bbox(0);
        let initial_area = cluster_bbox.area();

        let mut processed = BTreeSet::new();

        while let Some(top) = pending.pop_front() {
            if !processed.contains(&top) {
                cluster.items.push(top);
            }
            processed.insert(top);

            let top_ref = world.item(top);
            for obs_id in world.touching(self.node, top) {
                let obs_item = world.item(obs_id);

                let track_on_track =
                    obs_item.net() != top_ref.net() && obs_item.of_kind(SEGMENT_T) && top_ref.of_kind(SEGMENT_T);
                if track_on_track {
                    continue;
                }
                if !excluded_net.is_null() && obs_item.net() == excluded_net {
                    continue;
                }

                if area_expansion_limit > 0.0 {
                    if obs_item.of_kind(SEGMENT_T | ARC_T) && obs_item.layers().overlaps_layer(layer) {
                        let line = world.assemble_line(self.node, obs_id);
                        cluster_bbox.merge(&line.line.bbox(0));
                    } else {
                        cluster_bbox.merge(&obs_item.shape(layer).expect("obstacle has no shape on the layer").bbox(0));
                    }

                    let current_area = cluster_bbox.area();
                    let area_ratio = current_area as f64 / (initial_area + 1) as f64;
                    if area_ratio > area_expansion_limit {
                        break;
                    }
                }

                if !processed.contains(&obs_id)
                    && obs_item.layers().overlaps_layer(layer)
                    && obs_item.base().marker & MK_HEAD == 0
                {
                    processed.insert(obs_id);
                    cluster.items.push(obs_id);
                    pending.push_back(obs_id);
                }
            }
        }
        cluster
    }
}
