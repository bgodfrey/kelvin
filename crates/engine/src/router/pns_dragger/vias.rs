// Port of KiCad 10.0.8 pcbnew/router/pns_dragger.cpp.

use crate::geom::direction45::Direction45;
use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{Item, ItemId, ItemRef, ANY_T};
use super::super::pns_itemset::{ItemSet, SetEntry};
use super::super::pns_line::Line;
use super::super::pns_link_holder::LinkHolder;
use super::super::pns_node::NodeId;
use super::super::pns_via::{Via, ViaHandle};
use super::Dragger;

impl Dragger {
    pub(super) fn drag_vias_mark_obstacles(&mut self, ctx: &mut AlgoCtx<'_, '_>, handles: &[ViaHandle], node: NodeId, p: V2) -> bool {
        let last = self.last_node.expect("via drag needs a drag node");
        self.dragged_items.clear();

        let fanouts: Vec<ItemSet> =
            handles.iter().map(|handle| Dragger::find_via_fanout_by_handle(ctx.world, node, handle)).collect();

        for (i, fanout) in fanouts.into_iter().enumerate() {
            let target = self.via_target(i, p);

            for entry in fanout.items {
                match entry {
                    SetEntry::Owned(item) => {
                        let Item::Line(l) = *item else { continue };
                        let l = Dragger::start_at_via(l, &handles[i], handles.len());
                        let other = Dragger::find_via_at_line_end(handles, i, &l);

                        if other.is_some_and(|other| other < i) {
                            continue;
                        }

                        let mut orig_line = l.clone();
                        let mut dragged_line = l;

                        if other.is_some() {
                            dragged_line.line.move_by(target - handles[i].pos);
                        } else {
                            dragged_line.drag_corner(
                                target,
                                orig_line.line.find(handles[i].pos, 0),
                                self.free_angle_mode,
                                Direction45::default(),
                            );
                        }

                        dragged_line.clear_links();

                        self.dragged_items.add_line(&dragged_line);

                        ctx.world.remove_line(last, &mut orig_line);
                        ctx.world.add_line(last, &mut dragged_line, false);
                    }
                    SetEntry::Stored(id) => {
                        let Some(via) = ctx.world.item(id).as_via() else { continue };
                        let mut nvia = via.clone_item();

                        nvia.set_pos(target);

                        ctx.world.remove(last, id);
                        let nid = ctx.world.add_via(last, nvia);
                        self.dragged_items.add(nid);
                    }
                }
            }
        }

        true
    }
    pub(super) fn drag_vias_walkaround(&mut self, ctx: &mut AlgoCtx<'_, '_>, handles: &[ViaHandle], node: NodeId, p: V2) -> bool {
        struct FanoutLine {
            orig: Line,
            via: usize,
            other_via: Option<usize>,
        }

        let last = self.last_node.expect("via drag needs a drag node");
        self.dragged_items.clear();

        let mut vias: Vec<Option<(ItemId, Via)>> = handles.iter().map(|_| None).collect();
        let mut lines: Vec<FanoutLine> = Vec::new();

        for (i, handle) in handles.iter().enumerate() {
            let fanout = Dragger::find_via_fanout_by_handle(ctx.world, node, handle);

            for entry in fanout.items {
                match entry {
                    SetEntry::Owned(item) => {
                        let Item::Line(l) = *item else { continue };
                        let l = Dragger::start_at_via(l, handle, handles.len());
                        let other_via = Dragger::find_via_at_line_end(handles, i, &l);

                        if other_via.is_none_or(|other| other > i) {
                            lines.push(FanoutLine { orig: l, via: i, other_via });
                        }
                    }
                    SetEntry::Stored(id) => {
                        if let Some(via) = ctx.world.item(id).as_via() {
                            vias[i] = Some((id, via.clone_item()));
                        }
                    }
                }
            }
        }

        for (id, _) in vias.iter().flatten() {
            ctx.world.remove(last, *id);
        }

        for line in &mut lines {
            ctx.world.remove_line(last, &mut line.orig);
        }

        let mut via_pos: Vec<V2> = handles.iter().map(|handle| handle.pos).collect();

        for (i, entry) in vias.into_iter().enumerate() {
            let Some((_, mut dragged_via)) = entry else { continue };

            dragged_via.set_pos(self.via_target(i, p));

            if !self.propagate_via_forces(ctx, last, &mut dragged_via) {
                return false;
            }

            via_pos[i] = dragged_via.pos;
            let nid = ctx.world.add_via(last, dragged_via);
            self.dragged_items.add(nid);
        }

        for line in lines {
            let mut dragged_line = line.orig.clone();
            let delta = via_pos[line.via] - handles[line.via].pos;

            match line.other_via {
                Some(other) if via_pos[other] - handles[other].pos == delta => dragged_line.line.move_by(delta),
                _ => {
                    dragged_line.drag_corner(
                        via_pos[line.via],
                        line.orig.line.find(handles[line.via].pos, 0),
                        self.free_angle_mode,
                        Direction45::default(),
                    );

                    if let Some(other) = line.other_via {
                        let end = dragged_line.point_count() - 1;
                        dragged_line.drag_corner(via_pos[other], end, self.free_angle_mode, Direction45::default());
                    }
                }
            }

            dragged_line.clear_links();

            if ctx.world.check_colliding(last, ItemRef::from(&dragged_line), ANY_T).is_some() {
                let Some(mut walk_line) = Dragger::try_walkaround(ctx, last, &dragged_line) else {
                    return false;
                };

                let target = self.via_target(line.via, p);
                self.optimize_and_update_dragged_line(ctx, &mut walk_line, &line.orig, target);
            } else {
                self.dragged_items.add_line(&dragged_line);
                ctx.world.add_line(last, &mut dragged_line, false);
            }
        }

        true
    }}
