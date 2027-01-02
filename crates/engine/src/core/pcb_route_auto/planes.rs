use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::geom::V2;
use crate::geom::rtree::RTree;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::board_outline::update_board_outline;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::shape_geom::geom_chain;
use crate::pcb::zone_fill::fill_board_zones_subset_with_progress;

use super::{Connection, Job, Plan, RouterInputs, Stop};
use crate::core::pcb_route_field::PITCH;
use crate::core::pcb_route_intent::{DesignIntent, NetRole};

mod drops;
mod islands;
mod shade;
mod under;
pub(super) use islands::bridge;
pub(in crate::core) use under::returns;
pub(in crate::core::pcb_route_auto) use drops::drop_to_plane;

pub(in crate::core) const CELL: i32 = 250_000;
pub(in crate::core) const CUTS_A_RETURN_PATH: u32 = 10;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core) enum ClockRoom {
    Wide,
    Narrow,
    Ignored,
}

const SIDE: i32 = 16;
const CELLS: usize = (SIDE * SIDE) as usize;

impl Plan {
    pub(in crate::core) fn planes(&self) -> &[PcbLayerId] {
        &self.map.planes
    }
}

#[derive(Default)]
struct Copper {
    outlines: Vec<(usize, i32, V2, V2)>,
    edges: OnceCell<RTree<(usize, i32, V2, V2), i32>>,
    blocks: RefCell<HashMap<(i32, i32), Box<[i32; CELLS]>>>,
}

impl Copper {
    fn edges(&self) -> &RTree<(usize, i32, V2, V2), i32> {
        self.edges.get_or_init(|| {
            let mut tree = RTree::default();
            for &(polygon, net, a, b) in &self.outlines {
                tree.insert([a.x.min(b.x), a.y], [a.x.max(b.x), b.y], (polygon, net, a, b));
            }
            tree
        })
    }

    fn block(&self, bx: i32, by: i32) -> Box<[i32; CELLS]> {
        let x = i64::from(bx) * i64::from(SIDE * CELL) + i64::from(CELL / 2);
        let y = i64::from(by) * i64::from(SIDE * CELL) + i64::from(CELL / 2);
        let mut cells = Box::new([0; CELLS]);
        let mut spans = BTreeMap::<(usize, i32), [u16; 16]>::new();
        let bound = |n: i64| n.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        self.edges().search([bound(x), bound(y)], [i32::MAX, bound(y + i64::from((SIDE - 1) * CELL))], |(polygon, net, a, b)| {
            let mask = spans.entry((polygon, net)).or_default();
            for row in 0..SIDE {
                let cy = y + i64::from(row * CELL);
                if cy < i64::from(a.y) || cy >= i64::from(b.y) {
                    continue;
                }
                let dy = i128::from(b.y) - i128::from(a.y);
                let intersection = (i128::from(a.x) - i128::from(x)) * dy + (i128::from(cy) - i128::from(a.y)) * (i128::from(b.x) - i128::from(a.x));
                for col in 0..SIDE {
                    if i128::from(col * CELL) * dy >= intersection {
                        break;
                    }
                    mask[row as usize] ^= 1 << col;
                }
            }
            true
        });
        for ((_, net), mask) in spans {
            for (row, bits) in mask.into_iter().enumerate() {
                for col in 0..16 {
                    if bits & (1 << col) != 0 {
                        cells[row * 16 + col] = net;
                    }
                }
            }
        }
        cells
    }

    fn covers(&self, at: V2) -> i32 {
        let x = at.x.div_euclid(CELL);
        let y = at.y.div_euclid(CELL);
        let key = (x.div_euclid(SIDE), y.div_euclid(SIDE));
        let mut blocks = self.blocks.borrow_mut();
        let block = blocks.entry(key).or_insert_with(|| self.block(key.0, key.1));
        block[(y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)) as usize]
    }
}

#[derive(Default)]
pub(in crate::core) struct PlaneMap {
    copper: BTreeMap<PcbLayerId, Copper>,
    adjacent: BTreeMap<PcbLayerId, Vec<PcbLayerId>>,
    partial: BTreeMap<PcbLayerId, Vec<PcbLayerId>>,
    shade: shade::Shade,
    pub(super) planes: Vec<PcbLayerId>,
}

pub(in crate::core) fn classify(board: &Board) -> Vec<PcbLayerId> {
    if !board.zones.iter().any(|z| z.is_filled && !z.is_rule_area && z.net > 0) {
        return Vec::new();
    }
    let area = update_board_outline(board).area();
    if area <= 0.0 {
        return Vec::new();
    }
    let mut layers = BTreeMap::new();
    for zone in board.zones.iter().filter(|z| z.is_filled && !z.is_rule_area && z.net > 0) {
        for (&layer, fill) in &zone.fills {
            let covered = layers.entry(layer).or_insert(0.0);
            for outline in &fill.outlines {
                let mut chain = geom_chain(outline);
                chain.set_closed(true);
                *covered += chain.area(true);
            }
        }
    }
    layers.into_iter().filter_map(|(layer, copper)| (copper >= area * 0.55).then_some(layer)).collect()
}

impl PlaneMap {
    pub(in crate::core) fn new(board: &Board) -> Self {
        let mut map = Self::default();
        let mut polygon = 0;
        for zone in board.zones.iter().filter(|z| z.is_filled && !z.is_rule_area) {
            let net = if zone.net > 0 { zone.net } else { -1 };
            for (&layer, fill) in &zone.fills {
                let copper = map.copper.entry(layer).or_default();
                for outline in &fill.outlines {
                    polygon += 1;
                    for (&a, &b) in outline.points.iter().zip(outline.points.iter().cycle().skip(1)) {
                        if a.y == b.y {
                            continue;
                        }
                        let (a, b) = if a.y < b.y { (a, b) } else { (b, a) };
                        copper.outlines.push((polygon, net, a, b));
                    }
                }
            }
        }
        if map.copper.is_empty() {
            return map;
        }
        map.planes = classify(board);
        if !map.planes.is_empty() {
            for pair in board.enabled_layers.cu_stack().windows(2) {
                for (layer, neighbor) in [(pair[0], pair[1]), (pair[1], pair[0])] {
                    if map.planes.contains(&neighbor) {
                        map.adjacent.entry(layer).or_default().push(neighbor);
                    }
                }
            }
        }
        map
    }

    pub(in crate::core) fn shaded(board: &Board, intent: &DesignIntent) -> Self {
        let map = Self::with_small_pours(board);
        let shade = shade::Shade::of(&map, board, intent);
        Self { shade, ..map }
    }

    pub(in crate::core) fn with_small_pours(board: &Board) -> Self {
        let map = Self::new(board);
        let mut partial = BTreeMap::<_, Vec<_>>::new();
        for pair in board.enabled_layers.cu_stack().windows(2) {
            for (layer, beside) in [(pair[0], pair[1]), (pair[1], pair[0])] {
                if !map.adjacent.contains_key(&layer) && map.copper.contains_key(&beside) {
                    partial.entry(layer).or_default().push(beside);
                }
            }
        }
        Self { partial, ..map }
    }

    pub(in crate::core) fn return_paths(&self, layer: PcbLayerId) -> impl Iterator<Item = [V2; 4]> {
        self.shade.squares(layer)
    }

    pub(in crate::core) fn has_ground(&self, layer: PcbLayerId, names: &[String]) -> bool {
        self.adjacent.get(&layer).is_some_and(|planes| planes.iter().any(|key| {
            self.copper[key].outlines.iter().any(|&(_, net, _, _)| net > 0 && crate::ax::review::ground_named(&names[net as usize]))
        }))
    }

    pub(in crate::core) fn reference(&self, layer: PcbLayerId, at: V2) -> i32 {
        let Some(planes) = self.adjacent.get(&layer) else { return 0 };
        planes.iter().map(|key| self.copper[key].covers(at)).find(|&net| net > 0).unwrap_or(-1)
    }

    pub(in crate::core) fn penalty<'p>(self: &'p Arc<Self>, plan: &Plan, net: i32, relaxed: bool, avoid: Option<(PcbLayerId, i32)>) -> Option<Penalty<'p>> {
        if !plan.plane_cost || self.adjacent.is_empty() && self.partial.is_empty() && self.shade.is_empty() && avoid.is_none() {
            return None;
        }
        let intent = plan.net_intent(net);
        let strong = intent.is_some_and(|i| matches!(i.role, NetRole::Clock | NetRole::DiffPair));
        let cost = if !relaxed && intent.is_some_and(|i| i.forbid_plane_split) {
            None
        } else if strong {
            Some(12)
        } else {
            Some(4)
        };
        let returns = returns(plan, net);
        Some(Penalty { map: self, cost, avoid, net, returns })
    }
}

pub(in crate::core) struct Penalty<'a> {
    map: &'a Arc<PlaneMap>,
    cost: Option<u32>,
    avoid: Option<(PcbLayerId, i32)>,
    net: i32,
    returns: bool,
}

impl Penalty<'_> {
    pub(in crate::core) fn identity(&self) -> (Arc<PlaneMap>, Option<u32>, Option<(PcbLayerId, i32)>, bool) {
        (self.map.clone(), self.cost, self.avoid, self.returns)
    }

    pub(in crate::core) fn crosses(&self, changes: &[crate::router::pns_kicad_iface::BoardChange], net: i32) -> bool {
        if self.cost.is_some() && self.avoid.is_none() {
            return false;
        }
        changes.iter().filter_map(crate::core::pcb_route_limits::written).any(|item| {
            let crate::pcb::track::BoardTrack::Track(track) = item else { return false };
            if track.net != net || self.avoid.is_none() && !self.map.adjacent.contains_key(&track.layer) {
                return false;
            }
            let delta = track.end - track.start;
            let steps = (delta.euclidean_norm() / (CELL / 2) + 1) as i64;
            let start = self.map.reference(track.layer, track.start);
            (1..=steps).any(|step| {
                let at = track.start + V2::new((i64::from(delta.x) * step / steps) as i32, (i64::from(delta.y) * step / steps) as i32);
                self.blocked(track.layer, at) || self.cost.is_none() && self.map.reference(track.layer, at) != start
            })
        })
    }

    fn blocked(&self, layer: PcbLayerId, at: V2) -> bool {
        self.avoid.is_some_and(|(side, net)| side == layer && self.map.copper.get(&side).is_some_and(|c| c.covers(at) == net))
    }

    pub(in crate::core) fn transition(&self, from: PcbLayerId, to: PcbLayerId, at: V2) -> Option<u32> {
        if self.blocked(to, at) { return None; }
        let new = self.map.reference(to, at);
        let gap = if new == 0 || self.map.reference(from, at) == new { 0 } else { self.cost? };
        Some(gap + if self.returns { under::across(self.map, from, to, at) } else { 0 })
    }

    pub(in crate::core) fn step(&self, layer: PcbLayerId, from: V2, to: V2) -> Option<u32> {
        if self.blocked(layer, to) { return None; }
        if from.x.div_euclid(CELL) == to.x.div_euclid(CELL) && from.y.div_euclid(CELL) == to.y.div_euclid(CELL) {
            return Some(0);
        }
        let gap = if self.map.reference(layer, from) == self.map.reference(layer, to) { 0 } else { self.cost? };
        let cuts = self.map.shade.covers(layer, to) && self.map.copper[&layer].covers(to) != self.net;
        let back = if self.returns { under::along(self.map, layer, from, to) } else { 0 };
        Some(gap + back + if cuts { CUTS_A_RETURN_PATH * (CELL / PITCH) as u32 } else { 0 })
    }
}

pub(in crate::core) fn needs_fill(zone: &crate::pcb::zone::Zone, enabled: crate::pcb::layer::Lset) -> bool {
    let layers = zone.layers.and(enabled);
    !zone.is_rule_area && layers.any() && (!zone.is_filled || zone.fills.keys().filter(|&&layer| layers.contains(layer)).count() != layers.count() as usize)
}

pub(in crate::core) fn prepare(board: &Board, inputs: &RouterInputs, job: &Job) -> Result<(Board, usize), String> {
    let mut base = board.clone();
    let count = if board.zones.iter().any(|zone| needs_fill(zone, board.enabled_layers)) {
        refill(&mut base, inputs, job, false)?
    } else { 0 };
    Ok((base, count))
}

pub(in crate::core) fn prepare_plan(board: &Board, inputs: &RouterInputs, job: &Job, retry: bool) -> Result<(Board, usize), String> {
    let rebuild = inputs.rebuild_teardrops && !board.legacy_teardrops && board.zones.iter().any(|z| z.is_teardrop_area());
    if !rebuild && !retry {
        return prepare(board, inputs, job);
    }
    let mut base = board.clone();
    let count = refill(&mut base, inputs, job, rebuild)?;
    Ok((base, count))
}

pub(in crate::core) fn refill(board: &mut Board, inputs: &RouterInputs, job: &Job, rebuild: bool) -> Result<usize, String> {
    refill_until(board, inputs, job, rebuild, || job.cancelled())
}

pub(in crate::core) fn refill_until(board: &mut Board, inputs: &RouterInputs, job: &Job, rebuild: bool, stopped: impl Fn() -> bool) -> Result<usize, String> {
    if stopped() {
        return Err("zone preparation stopped".into());
    }
    let indices: Vec<_> = board.zones.iter().enumerate()
        .filter(|(_, z)| !z.is_rule_area && z.layers.and(board.enabled_layers).any())
        .map(|(i, _)| i as u32).collect();
    if indices.is_empty() {
        return Ok(0);
    }
    if indices.iter().any(|&i| board.zones[i as usize].total_vertices() <= 2) {
        return Err("invalid zone outline".into());
    }
    let rules = inputs.rules().ok_or("missing router rules source")?;
    let progress = job.reporter_until(Stop::Finish);
    let report = if rebuild {
        crate::pcb::zone_fill::fill_board_zones_with_progress(board, inputs.board_file(), inputs.project_file(), &progress, rules.text.as_deref(), &rules.name)
    } else {
        fill_board_zones_subset_with_progress(board, inputs.board_file(), inputs.project_file(), &indices, &progress, rules.text.as_deref(), &rules.name)
    };
    if let Some(message) = report.rules_refusal("zone preparation stopped") {
        return Err(message);
    }
    if stopped() || progress.is_cancelled() || !report.refill_converged || !report.refused.is_empty()
        || board.zones.iter().any(|zone| needs_fill(zone, board.enabled_layers))
    {
        return Err("could not complete zone preparation".into());
    }
    Ok(indices.len())
}

pub(in crate::core) fn drop_ends(board: &Board, source: ItemRef, target: ItemRef) -> Option<(ItemRef, u32)> {
    let (pad, zone) = match (source, target) {
        (pad @ ItemRef::Pad { .. }, ItemRef::Zone(z)) | (ItemRef::Zone(z), pad @ ItemRef::Pad { .. }) => (pad, z),
        _ => return None,
    };
    let target = &board.zones[zone as usize];
    if !target.is_filled { return None; }
    let held = board.item_layer_set(pad);
    if target.layers.cu_stack().iter().any(|&layer| !held.contains(layer)) {
        return Some((pad, zone));
    }
    let crate::pcb::board_connected_item::Item::Pad(pin) = board.item(pad) else { return None };
    let [layer] = held.cu_stack()[..] else { return None };
    if target.is_rule_area || target.is_teardrop_area() || !target.layers.contains(layer)
        || target.outline.first().is_some_and(|outline| geom_chain(outline).point_inside(pin.pos, 0, false))
    {
        return None;
    }
    drops::nearby_fill(target, layer, pin.pos).next().map(|_| (pad, zone))
}

pub(in crate::core) fn is_drop(connection: &Connection) -> bool {
    matches!(connection.target, ItemRef::Zone(_))
}

pub(super) fn isolated_pad_edges(board: &Board, edges: &mut Vec<crate::pcb::connectivity::UnconnectedEdge>) {
    let mut single = BTreeMap::new();
    for (footprint, fp) in board.footprints.iter().enumerate() {
        for (pad, item) in fp.pads.iter().enumerate().filter(|(_, p)| p.net > 0) {
            let id = ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 };
            single.entry(item.net).and_modify(|slot| *slot = None).or_insert(Some((id, item.pos)));
        }
    }
    for track in board.tracks.iter() {
        single.remove(&track.net());
    }
    for edge in edges.iter() {
        single.remove(&edge.net);
    }
    for (index, zone) in board.zones.iter().enumerate().filter(|(_, z)| !z.is_rule_area && z.is_filled) {
        let Some(&Some((source, at))) = single.get(&zone.net) else { continue };
        let target = ItemRef::Zone(index as u32);
        if drop_ends(board, source, target).is_none() || !zone.fills.keys().any(|&layer| zone.hit_test_filled_area(layer, at, 0)) {
            continue;
        }
        edges.push(crate::pcb::connectivity::UnconnectedEdge { net: zone.net, source, target, source_pos: at, target_pos: at, visible: true });
        single.remove(&zone.net);
    }
}
