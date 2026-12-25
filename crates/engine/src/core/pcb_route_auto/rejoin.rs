use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{CommandError, Connection, Entry, FieldStats, Job, Layers, Plan, PnsMode, RouterInputs, Spec, Worlds, layers_of, try_connection};
use crate::core::pcb_route_limits::{CopperIds, ViaBan, apart, replaced, written};
use crate::kiid::Kiid;
use crate::core::pcb_route_verify::{BaseFills, Breach, Remedy, board_with};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::connectivity::items::{CnItem, ZoneLayer};
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};
use crate::router::router_tool::RouterTool;

const NEAR_STEP: i32 = 100_000;
const NEAR_REACH: i32 = 8_000_000;
const FAR_STEP: i32 = 400_000;
const FAR_SITES: i64 = 250_000;
const MARGIN: i32 = 20_000;
const STUB_REACH: i32 = 2_000_000;
const PAIRS: usize = 3;
const RING: [(f64, f64); 8] = [(1.0, 0.0), (0.7071, 0.7071), (0.0, 1.0), (-0.7071, 0.7071), (-1.0, 0.0), (-0.7071, -0.7071), (0.0, -1.0), (0.7071, -0.7071)];

struct Island {
    layer: PcbLayerId,
    fill: Arc<ZoneLayer>,
}

struct Cluster {
    pads: Vec<V2>,
    anchors: Vec<(ItemRef, V2)>,
    islands: Vec<Island>,
    size: usize,
}

fn clusters(board: &Board, data: &ConnectivityData, net: i32) -> Vec<Cluster> {
    let items = &data.algo.list.items;
    data.algo
        .ratsnest_clusters
        .iter()
        .filter(|cluster| cluster.origin_net() == net)
        .map(|cluster| {
            let mut found = Cluster { pads: Vec::new(), anchors: Vec::new(), islands: Vec::new(), size: cluster.size() };
            for &id in cluster.items() {
                let item = &items[id];
                if !item.valid() {
                    continue;
                }
                if let Some(fill) = &item.zone {
                    found.islands.push(Island { layer: item.board_layer(), fill: fill.clone() });
                    continue;
                }
                match board.item(item.parent) {
                    Item::Pad(pad) => {
                        found.pads.push(pad.pos);
                        found.anchors.push((item.parent, pad.pos));
                    }
                    Item::Via(via) => found.anchors.push((item.parent, via.pos)),
                    _ => {}
                }
            }
            found.anchors.sort_by_key(|&(_, at)| (at.x, at.y));
            found
        })
        .filter(|cluster| !cluster.pads.is_empty())
        .collect()
}

fn inside(fill: &ZoneLayer, at: V2, radius: i32) -> bool {
    fill.contains_point(at)
        && RING.iter().all(|&(dx, dy)| fill.contains_point(V2::new(at.x + (dx * f64::from(radius)).round() as i32, at.y + (dy * f64::from(radius)).round() as i32)))
}

fn sites(near: &[V2], lows: &[Island], highs: &[Island]) -> Vec<(i64, V2)> {
    let mut found = Vec::new();
    let steps = NEAR_REACH / NEAR_STEP;
    for &pad in near {
        for dx in -steps..=steps {
            for dy in -steps..=steps {
                let at = V2::new(pad.x + dx * NEAR_STEP, pad.y + dy * NEAR_STEP);
                found.push((apart(at, pad) as i64, at));
            }
        }
    }
    for low in lows {
        for high in highs.iter().filter(|high| high.layer != low.layer) {
            let (a, b) = (low.fill.outline().bbox(0), high.fill.outline().bbox(0));
            let (left, right) = (a.x().max(b.x()), a.right().min(b.right()));
            let (top, bottom) = (a.y().max(b.y()), a.bottom().min(b.bottom()));
            if left > right || top > bottom {
                continue;
            }
            let count = (i64::from(right - left) / i64::from(FAR_STEP) + 1) * (i64::from(bottom - top) / i64::from(FAR_STEP) + 1);
            if count > FAR_SITES {
                continue;
            }
            for x in (left..=right).step_by(FAR_STEP as usize) {
                for y in (top..=bottom).step_by(FAR_STEP as usize) {
                    let at = V2::new(x, y);
                    let closest = near.iter().map(|&pad| apart(at, pad) as i64).min().unwrap_or(0);
                    found.push((closest + i64::from(NEAR_REACH), at));
                }
            }
        }
    }
    found.sort_unstable_by_key(|&(cost, at)| (cost, at.x, at.y));
    found
}

fn through(at: V2, net: i32, diameter: i32, drill: i32) -> Via {
    let mut via = Via { pos: at, net, ..Via::new() };
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
    via.padstack.drill.start = F_CU;
    via.padstack.drill.end = B_CU;
    via.padstack.drill.size = V2::new(drill, drill);
    via
}

struct Placer<'a> {
    board: &'a Board,
    log: &'a [Entry],
    tool: RouterTool,
    gap: i32,
    ids: CopperIds,
    placed: Vec<BoardChange>,
    rules: &'a RefCell<Spec>,
}

struct Room<'b> {
    ban: ViaBan<'b>,
    taken: Vec<V2>,
    diameter: i32,
    drill: i32,
}

impl<'a> Placer<'a> {
    fn new(plan: &Plan, board: &'a Board, inputs: &RouterInputs, log: &'a [Entry], rules: &'a RefCell<Spec>) -> Result<Placer<'a>, CommandError> {
        let mut tool = inputs.build(&plan.world_board(board))?;
        tool.use_command_settings();
        let gap = tool.hole_to_hole_min();
        let ids = CopperIds::new(board, log.iter().flat_map(|entry| &entry.changes));
        Ok(Placer { board, log, tool, gap, ids, placed: Vec::new(), rules })
    }

    fn room(&self, diameter: i32, drill: i32) -> Room<'a> {
        let laid: Vec<BoardChange> = self.log.iter().flat_map(|entry| entry.changes.iter().cloned()).chain(self.placed.iter().cloned()).collect();
        let taken = self.placed.iter().filter_map(written).filter_map(|item| match item {
            BoardTrack::Via(via) => Some(via.pos),
            BoardTrack::Track(_) => None,
        }).collect();
        Room { ban: ViaBan::of(self.board, &laid, diameter, drill, self.gap), taken, diameter, drill }
    }

    fn fits(&mut self, room: &Room, net: i32, at: V2) -> bool {
        room.ban.clear(at)
            && room.taken.iter().all(|&other| apart(at, other) >= f64::from(room.diameter + self.gap))
            && self.rules.borrow_mut().allows_via(net, at)
            && self.tool.via_free(at, net_handle(net), room.diameter, room.drill)
    }

    fn add(&mut self, mut item: BoardTrack) {
        self.ids.assign(&mut item);
        self.placed.push(BoardChange::Add { item, group: None });
    }

    fn via(&mut self, net: i32, layer: PcbLayerId, near: &[V2], lows: &[Island], highs: &[Island]) -> bool {
        let Some(&first) = near.first() else { return false };
        let sizes = self.rules.borrow_mut().sizes(net, layer, first);
        let room = self.room(sizes.via_diameter, sizes.via_drill);
        let radius = room.diameter / 2 + MARGIN;
        let site = sites(near, lows, highs).into_iter().map(|(_, at)| at).find(|&at| {
            lows.iter().any(|low| highs.iter().any(|high| high.layer != low.layer && inside(&low.fill, at, radius) && inside(&high.fill, at, radius)))
                && self.fits(&room, net, at)
        });
        let Some(at) = site else { return false };
        self.add(BoardTrack::Via(through(at, net, room.diameter, room.drill)));
        true
    }

    fn stub(&mut self, plan: &Plan, net: i32, anchors: &[(ItemRef, V2)], highs: &[Island]) -> bool {
        let steps = STUB_REACH / NEAR_STEP;
        let mut tries: Vec<(i64, V2, V2, PcbLayerId)> = Vec::new();
        for &(item, from) in anchors {
            for layer in layers_of(self.board, item).into_iter().filter(|layer| plan.searched_layers().contains(layer)) {
                for dx in -steps..=steps {
                    for dy in -steps..=steps {
                        let at = V2::new(from.x + dx * NEAR_STEP, from.y + dy * NEAR_STEP);
                        let length = apart(at, from) as i64;
                        if length > 0 && length <= i64::from(STUB_REACH) {
                            tries.push((length, from, at, layer));
                        }
                    }
                }
            }
        }
        tries.sort_unstable_by_key(|&(length, from, at, layer)| (length, from.x, from.y, at.x, at.y, layer.0));
        let mut rooms: BTreeMap<(i32, i32), Room<'a>> = BTreeMap::new();
        for (_, from, at, layer) in tries {
            let sizes = self.rules.borrow_mut().sizes(net, layer, from);
            let flat = highs.iter().any(|high| high.layer == layer && inside(&high.fill, at, sizes.width / 2 + MARGIN));
            let down = !flat && highs.iter().any(|high| high.layer != layer && inside(&high.fill, at, sizes.via_diameter / 2 + MARGIN));
            if !(flat || down) || !self.tool.segment_free(from, at, layer, net_handle(net), sizes.width) {
                continue;
            }
            if down {
                let room = rooms.entry((sizes.via_diameter, sizes.via_drill)).or_insert_with(|| self.room(sizes.via_diameter, sizes.via_drill));
                if !self.fits(room, net, at) {
                    continue;
                }
            }
            self.add(BoardTrack::Track(Track { start: from, mid: None, end: at, width: sizes.width, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::NIL }));
            if down {
                self.add(BoardTrack::Via(through(at, net, sizes.via_diameter, sizes.via_drill)));
            }
            return true;
        }
        false
    }
}

fn entry(placed: Vec<BoardChange>) -> Option<Entry> {
    (!placed.is_empty()).then(|| Entry { of: Vec::new(), changes: placed, narrowed: None })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stitch(plan: &Plan, base: &Board, inputs: &RouterInputs, log: &[Entry], filled: &Board, nets: &[i32], rules: &RefCell<Spec>, job: &Job) -> Result<Option<Entry>, CommandError> {
    if !plan.vias {
        return Ok(None);
    }
    let data = ConnectivityData::build(&mut filled.clone());
    let board = board_with(base, log);
    let mut placer = Placer::new(plan, &board, inputs, log, rules)?;
    let mut wanted: Vec<Vec<Connection>> = Vec::new();
    for &net in nets {
        let mut found = clusters(filled, &data, net);
        found.sort_by_key(|cluster| std::cmp::Reverse((cluster.pads.len(), cluster.size)));
        let Some((main, orphans)) = found.split_first() else { continue };
        for orphan in orphans {
            if job.cancelled() {
                return Ok(None);
            }
            let layer = orphan.islands.first().map_or(F_CU, |island| island.layer);
            if placer.via(net, layer, &orphan.pads, &orphan.islands, &main.islands) {
                continue;
            }
            if placer.stub(plan, net, &orphan.anchors, &main.islands) {
                continue;
            }
            let mut ends: Vec<(i64, (ItemRef, V2), (ItemRef, V2))> = orphan.anchors.iter().flat_map(|&from| main.anchors.iter().map(move |&to| (apart(from.1, to.1) as i64, from, to))).collect();
            ends.sort_by_key(|&(length, from, to)| (length, from.1.x, from.1.y, to.1.x, to.1.y));
            let mut targets = Vec::new();
            let pairs: Vec<Connection> = ends.into_iter().filter(|&(_, _, to)| !targets.contains(&to.1) && { targets.push(to.1); true }).take(PAIRS)
                .map(|(length, from, to)| Connection { net, source: from.0, target: to.0, from: from.1, to: to.1, length }).collect();
            if !pairs.is_empty() {
                wanted.push(pairs);
            }
        }
    }
    let Placer { tool, mut placed, .. } = placer;
    if !wanted.is_empty() && !job.cancelled() {
        wanted.sort_by_key(|pairs| pairs.iter().map(|c| (c.length, c.net, c.from.x, c.from.y, c.to.x, c.to.y)).collect::<Vec<_>>());
        let world = plan.world_board(&board);
        let mut worlds = Worlds::new(tool, inputs, world, job);
        worlds.rules = Some(rules);
        worlds.keep(&placed).map_err(CommandError::Refused)?;
        let mut stats = FieldStats::default();
        let protected: BTreeSet<Kiid> = base.tracks.iter().filter(|track| !plan.movable(base, track)).map(BoardTrack::uuid).collect();
        for pairs in &wanted {
            if job.cancelled() {
                break;
            }
            let joined = [PnsMode::Walkaround, PnsMode::Shove].into_iter().flat_map(|mode| pairs.iter().map(move |connection| (mode, connection))).find_map(|(mode, connection)| {
                let layers = Layers { source: layers_of(&board, connection.source), target: layers_of(&board, connection.target), middle: plan.searched_layers().to_vec(), planes: plan.planes().to_vec(), vias: plan.vias, bias: None, avoid_pour: None };
                match try_connection(&mut worlds, &board, connection, &layers, plan, mode, &mut stats) {
                    Ok(changes) if changes.iter().filter_map(replaced).any(|id| protected.contains(&id)) => worlds.forget(&changes).err().map(Err),
                    Ok(changes) => Some(Ok(changes)),
                    Err(_) => None,
                }
            });
            placed.extend(joined.transpose().map_err(CommandError::Refused)?.unwrap_or_default());
        }
    }
    Ok(entry(placed))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn mend(plan: &Plan, base: &Board, inputs: &RouterInputs, log: &mut Vec<Entry>, found: &[(usize, Breach)], fills: &mut BaseFills, rules: &RefCell<Spec>, job: &Job) -> Result<bool, CommandError> {
    if found.iter().any(|(_, breach)| breach.remedy == Remedy::Rejoin) {
        let (kind, entry) = match (fills.severed.take(), fills.starved.take()) {
            (Some((filled, nets)), _) => (0, stitch(plan, base, inputs, log, &filled, &nets, rules, job)?),
            (None, Some((filled, starved))) => (1, thermals(plan, base, inputs, log, &filled, &starved, rules, job)?),
            (None, None) => return Ok(false),
        };
        log.extend(entry);
        fills.mended[kind] = Some(log.len());
        return Ok(true);
    }
    let stitched: BTreeSet<usize> = found.iter().map(|&(at, _)| at).filter(|&at| log[at].of.is_empty()).collect();
    for &at in stitched.iter().rev() {
        log.remove(at);
    }
    if !stitched.is_empty() {
        fills.mended = [Some(log.len()); 2];
    }
    Ok(!stitched.is_empty())
}

#[allow(clippy::too_many_arguments)]
fn thermals(plan: &Plan, base: &Board, inputs: &RouterInputs, log: &[Entry], filled: &Board, starved: &[(V2, PcbLayerId, i32)], rules: &RefCell<Spec>, job: &Job) -> Result<Option<Entry>, CommandError> {
    if !plan.vias {
        return Ok(None);
    }
    let data = ConnectivityData::build(&mut filled.clone());
    let items = &data.algo.list.items;
    let board = board_with(base, log);
    let mut placer = Placer::new(plan, &board, inputs, log, rules)?;
    for &(at, layer, net) in starved {
        if job.cancelled() {
            return Ok(None);
        }
        let island = |item: &CnItem| (item.valid() && item.net() == net).then_some(()).and(item.zone.as_ref()).map(|fill| Island { layer: item.board_layer(), fill: fill.clone() });
        let lows: Vec<Island> = items.iter().filter_map(island).filter(|low| low.layer == layer && low.fill.contains_point(at)).collect();
        let highs: Vec<Island> = items.iter().filter(|item| item.board_layer() != layer && !item.has_single_connection(items)).filter_map(island).collect();
        if !lows.is_empty() {
            placer.via(net, layer, &[at], &lows, &highs);
        }
    }
    Ok(entry(placer.placed))
}

pub(in crate::core) fn zones_of(board: &Board, log: &[Entry]) -> Vec<u32> {
    let nets: Vec<i32> = log.iter().filter(|entry| entry.of.is_empty()).flat_map(|entry| entry.changes.iter().filter_map(written)).map(BoardTrack::net).collect();
    board.zones.iter().enumerate().filter(|(_, zone)| nets.contains(&zone.net) && !zone.is_rule_area).map(|(index, _)| index as u32).collect()
}
