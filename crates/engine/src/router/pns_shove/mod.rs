// Port of KiCad 10.0.8 pcbnew/router/pns_shove.h and pns_shove.cpp.

mod collide;

use std::collections::BTreeMap;

use crate::geom::box2::Box2I;
use crate::geom::direction45::CornerMode;
use crate::geom::V2;

use super::pns_algo_base::AlgoCtx;
use super::pns_item::{Item, ItemId, ItemRef, ANY_T, LINKED_ITEM_MASK_T, MK_HEAD, MK_VIOLATION, VIA_T};
use super::pns_itemset::ItemSet;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_linked_item::UniqId;
use super::pns_node::{NodeId, World};
use super::pns_optimizer::{Optimizer, LIMIT_CORNER_COUNT, MERGE_OBTUSE, MERGE_SEGMENTS, ORTHO_PAD_EXITS, RESTRICT_AREA, SMART_PADS};
use super::pns_routing_settings::PnsOptimizationEffort;
use super::pns_utils::{changed_area, changed_area_lines};
use super::pns_via::ViaHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShoveStatus {
    Ok = 0,
    Null,
    Incomplete,
    HeadModified,
    TryWalk,
}

pub const SHP_DEFAULT: i32 = 0;
pub const SHP_SHOVE: i32 = 0x1;
pub const SHP_WALK_FORWARD: i32 = 0x2;
pub const SHP_WALK_BACK: i32 = 0x4;
pub const SHP_IGNORE: i32 = 0x8;
pub const SHP_DONT_OPTIMIZE: i32 = 0x10;
pub const SHP_DONT_LOCK_ENDPOINTS: i32 = 0x20;
pub const SHP_REVERSED: i32 = 0x40;

#[derive(Clone, Debug, Default)]
struct RootLineEntry {
    root_line: Option<Line>,
    old_via: Option<ItemId>,
    new_via: Option<ItemId>,
    new_line: Option<Line>,
    policy: i32,
    is_head: bool,
}

#[derive(Clone, Debug)]
struct HeadLineEntry {
    geometry_modified: bool,
    prev_via: Option<ViaHandle>,
    the_via: Option<ViaHandle>,
    dragged_via: Option<ItemId>,
    via_new_pos: V2,
    orig_head: Option<Line>,
    new_head: Option<Line>,
    policy: i32,
}

impl HeadLineEntry {
    fn from_line(orig: &Line, policy: i32) -> HeadLineEntry {
        let mut orig_head = orig.clone();
        orig_head.clear_links();
        HeadLineEntry {
            geometry_modified: false,
            prev_via: None,
            the_via: None,
            dragged_via: None,
            via_new_pos: V2::ZERO,
            orig_head: Some(orig_head),
            new_head: None,
            policy,
        }
    }

    fn from_via(via: ViaHandle, policy: i32) -> HeadLineEntry {
        HeadLineEntry {
            geometry_modified: false,
            prev_via: None,
            the_via: Some(via),
            dragged_via: None,
            via_new_pos: V2::ZERO,
            orig_head: None,
            new_head: None,
            policy,
        }
    }
}

#[derive(Clone, Debug)]
struct SpringbackTag {
    dragged_vias: Vec<ViaHandle>,
    node: NodeId,
    affected_area: Option<Box2I>,
    locked: bool,
}

pub struct Shove {
    node_stack: Vec<SpringbackTag>,
    line_stack: Vec<Line>,
    optimizer_queue: Vec<Line>,
    head_lines: Vec<HeadLineEntry>,
    root_entries: Vec<RootLineEntry>,
    root_line_history: BTreeMap<UniqId, usize>,
    root: NodeId,
    current_node: NodeId,
    springback_do_not_touch_node: Option<NodeId>,
    iter: i32,
    heads_modified: bool,
    force_clearance: i32,
    opt_flag_disable_mask: i32,
    default_policy: i32,
    affected_area: Option<Box2I>,
}

fn merge_area(area: &mut Option<Box2I>, other: Box2I) {
    match area {
        Some(a) => {
            a.merge(&other);
        }
        None => *area = Some(other),
    }
}

impl Shove {
    pub fn new(world: NodeId) -> Shove {
        Shove {
            node_stack: Vec::new(),
            line_stack: Vec::new(),
            optimizer_queue: Vec::new(),
            head_lines: Vec::new(),
            root_entries: Vec::new(),
            root_line_history: BTreeMap::new(),
            root: world,
            current_node: world,
            springback_do_not_touch_node: None,
            iter: 0,
            heads_modified: false,
            force_clearance: -1,
            opt_flag_disable_mask: 0,
            default_policy: SHP_SHOVE,
            affected_area: None,
        }
    }

    pub fn force_clearance(&mut self, enabled: bool, clearance: i32) {
        self.force_clearance = if enabled { clearance } else { -1 };
    }

    pub fn current_node(&self) -> NodeId {
        self.current_node
    }

    fn new_root_entry(&mut self, root_line: Option<Line>) -> usize {
        self.root_entries.push(RootLineEntry { root_line, ..RootLineEntry::default() });
        self.root_entries.len() - 1
    }

    fn replace_items(&mut self, world: &mut World<'_>, old: ItemId, new: Item) -> ItemId {
        if let Some(changed) = changed_area(world.item(old), new.as_ref()) {
            merge_area(&mut self.affected_area, changed);
        }

        let re = world.item(old).of_kind(VIA_T).then(|| self.touch_root_line_item(world.item(old).uid()));
        let new_id = world.replace(self.current_node, old, new);
        if let Some(re) = re {
            self.root_entries[re].new_via = Some(new_id);
            self.root_line_history.insert(world.item(new_id).uid(), re);
        }
        new_id
    }

    fn replace_line(
        &mut self,
        world: &mut World<'_>,
        old: &mut Line,
        new: &mut Line,
        include_in_changed_area: bool,
        allow_redundant_segments: bool,
    ) -> usize {
        if include_in_changed_area {
            if let Some(changed) = changed_area_lines(old, new) {
                merge_area(&mut self.affected_area, changed);
            }
        }

        if old.ends_with_via() {
            if let Some(via_link) = old.links.iter().copied().find(|l| world.item(*l).of_kind(VIA_T)) {
                old.unlink(via_link);
            }
        }

        let found = old.links.iter().find_map(|l| self.root_line_history.get(&world.item(*l).uid()).copied());
        let root_entry = match found {
            Some(e) => e,
            None => {
                let e = self.new_root_entry(Some(old.clone()));
                for l in &old.links {
                    self.root_line_history.insert(world.item(*l).uid(), e);
                }
                e
            }
        };

        world.replace_line(self.current_node, old, new, allow_redundant_segments);

        for l in &new.links {
            self.root_line_history.insert(world.item(*l).uid(), root_entry);
        }
        self.root_entries[root_entry].new_line = Some(new.clone());
        root_entry
    }

    fn get_clearance(&self, world: &World<'_>, a: ItemRef<'_>, b: ItemRef<'_>) -> i32 {
        if self.force_clearance >= 0 {
            return self.force_clearance;
        }
        let mut clearance = world.get_clearance(a, b, false);
        if a.has_hole() {
            let hole = a.hole().expect("item with a hole");
            clearance = clearance.max(world.get_clearance(hole, b, false));
        }
        if b.has_hole() {
            let hole = b.hole().expect("item with a hole");
            clearance = clearance.max(world.get_clearance(a, hole, false));
        }
        clearance
    }

    fn assemble_line(&mut self, world: &mut World<'_>, seg: ItemId, index: Option<&mut i32>, pre_cleanup: bool) -> Line {
        let mut cur = world.assemble_line_ex(self.current_node, seg, index, true, false, true);
        if pre_cleanup {
            let mut cleaned = Line::default();
            if self.pre_shove_cleanup(world, &mut cur, &mut cleaned) {
                return cleaned;
            }
        }
        cur
    }

    fn pre_shove_cleanup(&mut self, world: &mut World<'_>, old: &mut Line, new: &mut Line) -> bool {
        let mut orig = old.line.clone();
        let vc_prev = orig.point_count();
        orig.simplify2(true);
        let vc_post = orig.point_count();

        *new = old.clone();

        if vc_prev != vc_post {
            new.clear_links();
            new.set_shape(orig);
            self.replace_line(world, old, new, true, true);
            return true;
        }
        false
    }

    fn prune_root_lines(&mut self, world: &World<'_>, removed_node: NodeId) {
        let (_removed, added) = world.get_updated_items(removed_node);
        for item in added {
            let item = world.item(item);
            if item.of_kind(LINKED_ITEM_MASK_T) {
                self.root_line_history.remove(&item.uid());
            }
        }
    }

    fn reduce_springback(&mut self, world: &mut World<'_>, head_set: &ItemSet) -> NodeId {
        while self.node_stack.len() > 1 {
            let tag = self.node_stack.last().expect("springback stack is not empty");
            let (node, locked) = (tag.node, tag.locked);
            if Some(node) == self.springback_do_not_touch_node {
                break;
            }
            let obs = world.check_colliding_set(node, head_set, ANY_T);
            if obs.is_none() && !locked {
                self.prune_root_lines(world, node);
                world.delete_node(node);
                self.node_stack.pop();
            } else {
                break;
            }
        }

        let Some(sp_tag) = self.node_stack.last() else { return self.root };

        for (i, dragged) in sp_tag.dragged_vias.iter().enumerate() {
            if dragged.valid {
                if let Some(head) = self.head_lines.get_mut(i) {
                    head.prev_via = Some(*dragged);
                    head.the_via = Some(*dragged);
                    head.geometry_modified = true;
                }
            }
        }
        sp_tag.node
    }

    fn push_springback(&mut self, node: NodeId, affected_area: Option<Box2I>) -> bool {
        let prev_area = self.node_stack.last().and_then(|t| t.affected_area);
        let mut dragged_vias = vec![ViaHandle::default(); self.head_lines.len()];
        for (n, head) in self.head_lines.iter().enumerate() {
            if let Some(via) = head.the_via {
                dragged_vias[n] = via;
            }
        }

        let affected_area = match affected_area {
            Some(area) => match prev_area {
                Some(mut prev) => {
                    prev.merge(&area);
                    Some(prev)
                }
                None => Some(area),
            },
            None => prev_area,
        };

        self.node_stack.push(SpringbackTag { dragged_vias, node, affected_area, locked: false });
        true
    }

    fn total_affected_area(&self) -> Option<Box2I> {
        let mut area = self.node_stack.last().and_then(|t| t.affected_area);
        match (&mut area, self.affected_area) {
            (Some(a), Some(b)) => {
                a.merge(&b);
            }
            (None, b) => area = b,
            _ => {}
        }
        area
    }

    fn find_root_line(&self, world: &World<'_>, line: &Line) -> Option<usize> {
        line.links.iter().find_map(|l| self.root_line_history.get(&world.item(*l).uid()).copied())
    }

    fn find_root_line_item(&self, uid: UniqId) -> Option<usize> {
        self.root_line_history.get(&uid).copied()
    }

    fn touch_root_line(&mut self, world: &World<'_>, line: &Line) -> usize {
        if let Some(e) = self.find_root_line(world, line) {
            return e;
        }
        let root_entry = self.new_root_entry(Some(line.clone()));
        for l in &line.links {
            self.root_line_history.insert(world.item(*l).uid(), root_entry);
        }
        root_entry
    }

    fn touch_root_line_item(&mut self, uid: UniqId) -> usize {
        if let Some(e) = self.find_root_line_item(uid) {
            return e;
        }
        let root_entry = self.new_root_entry(None);
        self.root_line_history.insert(uid, root_entry);
        root_entry
    }

    fn run_optimizer(&mut self, ctx: &mut AlgoCtx<'_, '_>, node: NodeId) {
        let settings = ctx.settings;
        let corner_mode = settings.get_corner_mode();
        let mut optimizer = Optimizer::new(node, corner_mode);
        let mut area = self.total_affected_area();
        let max_width = self.optimizer_queue.iter().map(|l| l.width()).fold(0, i32::max);

        if let Some(a) = &mut area {
            a.inflate_by(max_width);
            *a = a.intersect(&ctx.visible_view_area);
        }

        let (mut opt_flags, n_passes) = match settings.get_optimizer_effort() {
            PnsOptimizationEffort::Low => (MERGE_OBTUSE, 1),
            PnsOptimizationEffort::Medium | PnsOptimizationEffort::Full => (MERGE_SEGMENTS, 2),
        };

        opt_flags |= LIMIT_CORNER_COUNT;

        if let Some(a) = area {
            opt_flags |= RESTRICT_AREA;
            optimizer.set_restrict_area(a);
        }

        if settings.smart_pads && (corner_mode == CornerMode::Mitered45 || corner_mode == CornerMode::Rounded45) {
            opt_flags |= SMART_PADS;

            if settings.orthogonal_pad_entry {
                opt_flags |= ORTHO_PAD_EXITS;
            }
        }

        optimizer.set_effort_level(opt_flags & !self.opt_flag_disable_mask);

        for _pass in 0..n_passes {
            self.optimizer_queue.reverse();

            for i in 0..self.optimizer_queue.len() {
                let mut line_to_opt = self.optimizer_queue[i].clone();
                let mut root_line = None;
                if let Some(e) = self.find_root_line(ctx.world, &line_to_opt) {
                    let entry = &self.root_entries[e];
                    if entry.policy & SHP_DONT_OPTIMIZE != 0 || entry.is_head {
                        continue;
                    }
                    root_line = entry.root_line.clone();
                }

                let mut optimized = Line::default();
                if optimizer.optimize(ctx.world, &line_to_opt, Some(&mut optimized), root_line.as_ref()) {
                    self.replace_line(ctx.world, &mut line_to_opt, &mut optimized, false, true);
                    self.optimizer_queue[i] = optimized;
                }
            }
        }
    }

    pub fn add_locked_springback_node(&mut self, node: NodeId) -> bool {
        self.node_stack.push(SpringbackTag { dragged_vias: Vec::new(), node, affected_area: None, locked: true });
        true
    }

    pub fn is_unlocked_tag(&self, node: NodeId) -> bool {
        self.node_stack.iter().any(|t| t.node == node && !t.locked)
    }

    pub fn settled_node(&self) -> NodeId {
        self.node_stack.iter().rev().find(|t| t.locked).map(|t| t.node).unwrap_or(self.root)
    }

    pub fn release(&mut self, world: &mut World<'_>) {
        let settled = self.settled_node();
        while let Some(tag) = self.node_stack.last() {
            if tag.locked {
                break;
            }
            let node = tag.node;
            self.prune_root_lines(world, node);
            world.delete_node(node);
            self.node_stack.pop();
        }
        self.current_node = settled;
    }

    pub fn rewind_springback_to(&mut self, world: &mut World<'_>, node: NodeId) -> bool {
        let Some(start) = self.node_stack.iter().position(|t| t.node == node) else { return false };
        world.kill_children(node);
        self.node_stack.truncate(start);
        self.current_node = self.node_stack.last().map(|t| t.node).unwrap_or(self.root);
        true
    }

    pub fn rewind_to_last_locked_node(&mut self) -> bool {
        if self.node_stack.is_empty() {
            return false;
        }
        while !self.node_stack.last().expect("springback stack is not empty").locked && self.node_stack.len() > 1 {
            self.node_stack.pop();
        }
        let top = self.node_stack.last().expect("springback stack is not empty");
        self.current_node = top.node;
        top.locked
    }

    pub fn unlock_springback_node(&mut self, node: NodeId) {
        if let Some(tag) = self.node_stack.iter_mut().find(|t| t.node == node) {
            tag.locked = false;
        }
    }

    pub fn disable_post_shove_optimizations(&mut self, mask: i32) {
        self.opt_flag_disable_mask = mask;
    }

    pub fn set_springback_do_not_touch_node(&mut self, node: Option<NodeId>) {
        self.springback_do_not_touch_node = node;
    }

    pub fn set_default_shove_policy(&mut self, policy: i32) {
        self.default_policy = policy;
    }

    pub fn set_shove_policy_line(&mut self, world: &World<'_>, line: &Line, policy: i32) {
        let rl = self.touch_root_line(world, line);
        self.root_entries[rl].policy = policy;
    }

    pub fn clear_heads(&mut self) {
        self.head_lines.clear();
    }

    pub fn add_heads_line(&mut self, world: &World<'_>, head: &Line, policy: i32) {
        self.head_lines.push(HeadLineEntry::from_line(head, policy));
        self.set_shove_policy_line(world, head, policy);
    }

    pub fn add_heads_via(&mut self, head: ViaHandle, new_pos: V2, policy: i32) {
        let mut ent = HeadLineEntry::from_via(head, policy);
        ent.via_new_pos = new_pos;
        ent.prev_via = Some(head);
        ent.the_via = Some(head);
        self.head_lines.push(ent);
    }

    fn remove_heads(&mut self, world: &mut World<'_>) {
        let (_removed, added) = world.get_updated_items(self.current_node);
        for item in added {
            let uid = world.item(item).uid();
            if self.find_root_line_item(uid).is_some_and(|e| self.root_entries[e].is_head) {
                world.remove(self.current_node, item);
            }
        }
    }

    fn reconstruct_heads(&mut self, world: &World<'_>) {
        for i in 0..self.head_lines.len() {
            if let Some(orig_head) = &self.head_lines[i].orig_head {
                let root_entry = self.find_root_line(world, orig_head).expect("shove head without a root line");
                let entry = &self.root_entries[root_entry];
                if let Some(new_line) = &entry.new_line {
                    let root_line = entry.root_line.as_ref().expect("shove head root entry without a root line");
                    let modified = !new_line.line.compare_geometry(&root_line.line, false, 0);
                    let head = &mut self.head_lines[i];
                    head.new_head = Some(new_line.clone());
                    head.geometry_modified = modified;
                }
            } else {
                let dragged = self.head_lines[i].dragged_via.expect("via head without a dragged via");
                let root_entry = self.find_root_line_item(world.item(dragged).uid()).expect("dragged via without a root entry");
                let entry = &self.root_entries[root_entry];
                let head = &mut self.head_lines[i];
                if let Some(new_via) = entry.new_via {
                    head.geometry_modified = true;
                    head.the_via = Some(via_handle(world, new_via));
                } else {
                    let old_via = entry.old_via.expect("dragged via root entry without the old via");
                    head.the_via = Some(via_handle(world, old_via));
                }
            }
            self.heads_modified |= self.head_lines[i].geometry_modified;
        }
    }

    pub fn run(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> ShoveStatus {
        let _phase = crate::router::pns_counters::phase(crate::router::pns_counters::Counter::PairsInShove, crate::router::pns_counters::Counter::NsShove);
        let mut st = ShoveStatus::Ok;

        self.heads_modified = false;
        self.line_stack.clear();
        self.optimizer_queue.clear();

        let mut head_set = ItemSet::new();
        for l in &self.head_lines {
            match (&l.the_via, &l.orig_head) {
                (Some(via), _) => {
                    let real_via = ctx.world.find_via_by_handle(self.current_node, via).expect("shove head via is not in the node");
                    head_set.add_owned(Item::Via(ctx.world.item(real_via).as_via().expect("via").clone_item()));
                }
                (None, Some(head)) => head_set.add_line(head),
                (None, None) => unreachable!("shove head without a via or a line"),
            }
        }

        let parent = self.reduce_springback(ctx.world, &head_set);
        self.current_node = ctx.world.branch(parent);
        ctx.world.clear_ranks(self.current_node, MK_HEAD | MK_VIOLATION);

        for idx in 0..self.head_lines.len() {
            let node = self.current_node;
            ctx.world.clear_ranks(node, MK_HEAD | MK_VIOLATION);

            if let Some(the_via) = self.head_lines[idx].the_via {
                let Some(via_to_drag) = ctx.world.find_via_by_handle(node, &the_via) else {
                    st = ShoveStatus::Incomplete;
                    break;
                };
                let via_root = self.touch_root_line_item(ctx.world.item(via_to_drag).uid());
                self.root_entries[via_root].old_via = Some(via_to_drag);
                self.head_lines[idx].dragged_via = Some(via_to_drag);

                let pos = ctx.world.item(via_to_drag).as_via().expect("via").pos;
                let force = self.head_lines[idx].via_new_pos - pos;
                st = self.push_or_shove_via(ctx, via_to_drag, force, 0, true);
                if st != ShoveStatus::Ok {
                    break;
                }
            } else {
                let mut orig_head = self.head_lines[idx].orig_head.take().expect("line head");
                ctx.world.add_line(node, &mut orig_head, true);
                let mut head = orig_head.clone();

                if head.segment_count() == 0 && !head.ends_with_via() {
                    self.head_lines[idx].orig_head = Some(orig_head);
                    st = ShoveStatus::Incomplete;
                    break;
                }

                let policy = self.head_lines[idx].policy;
                if policy & SHP_DONT_LOCK_ENDPOINTS == 0 {
                    if head.point_count() > 0 {
                        ctx.world.lock_joint(node, head.cpoint(0), &ItemRef::from(&head), true);
                    }
                    if !head.ends_with_via() {
                        ctx.world.lock_joint(node, head.clast_point(), &ItemRef::from(&head), true);
                    }
                }

                self.set_shove_policy_line(ctx.world, &head, policy);
                head.set_rank(ctx.world, 100000);

                if head.ends_with_via() {
                    let mut head_via = head.via().clone_item();
                    head_via.base.rank = 100000;
                    let via_id = ctx.world.add_via(node, head_via);
                    orig_head.link_via(ctx.world, via_id);
                    head.link_via(ctx.world, via_id);
                }

                let head_root = self.touch_root_line(ctx.world, &orig_head);
                let entry = &mut self.root_entries[head_root];
                entry.is_head = true;
                entry.root_line = Some(orig_head.clone());
                entry.policy = policy;
                if head.ends_with_via() {
                    self.root_line_history.insert(orig_head.via().uid, head_root);
                }
                self.head_lines[idx].orig_head = Some(orig_head);

                if !self.push_line_stack(ctx.world, &head) {
                    st = ShoveStatus::Incomplete;
                    break;
                }
            }

            st = self.shove_main_loop(ctx);
            if st != ShoveStatus::Ok {
                break;
            }
        }

        if st == ShoveStatus::Ok {
            let node = self.current_node;
            self.run_optimizer(ctx, node);
            self.reconstruct_heads(ctx.world);
            self.remove_heads(ctx.world);
            let area = self.affected_area;
            self.push_springback(node, area);
        } else {
            for head in &mut self.head_lines {
                if let Some(prev_via) = head.prev_via {
                    head.the_via = Some(prev_via);
                    head.geometry_modified = true;
                    self.heads_modified = true;
                }
            }
            self.line_stack.clear();
            self.optimizer_queue.clear();
            let node = self.current_node;
            self.prune_root_lines(ctx.world, node);
            ctx.world.delete_node(node);
            self.current_node = parent;
        }
        st
    }

    pub fn heads_modified(&self, index: i32) -> bool {
        if index < 0 {
            self.heads_modified
        } else {
            self.head_lines[index as usize].geometry_modified
        }
    }

    pub fn get_modified_head(&self, index: usize) -> Line {
        self.head_lines[index].new_head.clone().expect("shove head was not modified")
    }

    pub fn get_modified_head_via(&self, index: usize) -> ViaHandle {
        self.head_lines[index].the_via.expect("shove head has no via")
    }
}

fn via_handle(world: &World<'_>, via: ItemId) -> ViaHandle {
    let item = world.item(via);
    ViaHandle::new(item.as_via().expect("via").pos, item.layers(), item.net())
}
