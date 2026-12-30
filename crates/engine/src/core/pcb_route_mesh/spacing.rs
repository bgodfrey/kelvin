use std::collections::{BTreeMap, BTreeSet};

use crate::core::pcb_route_auto::PAD_ERROR;
use crate::core::pcb_route_check::Joins;
use crate::core::pcb_route_limits::{CopperIds, ViaBan, written};
use crate::geom::{V2, seg::Seg};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};
use crate::router::router_tool::{FieldProbe, RouterTool};

use super::{
    Checked, Desk, Inspection, Mesh,
    lay::{self, Laid},
    style,
};

mod areas;
mod bridge;
mod clusters;
mod fine;
mod interior;
mod layers;
mod nearby;
mod redundant;
mod supply;
mod surface;
mod through;
mod transfer;

const STEP: i32 = 25_000;
const MAX_LINK: i64 = 6_000_000;
pub(super) const EAGER_SURFACE: usize = 8;

struct Exit {
    layer: PcbLayerId,
    along: V2,
    across: V2,
    length: i32,
    neighbour: V2,
    rail: i32,
    signal: i32,
    start: V2,
    end: V2,
    cut: BTreeSet<Kiid>,
    moves_via: bool,
}

fn offset(axis: V2, amount: i32) -> V2 {
    V2::new(axis.x * amount, axis.y * amount)
}

pub(super) fn segment(net: i32, layer: PcbLayerId, width: i32, start: V2, end: V2) -> Track {
    Track { start, mid: None, end, width, layer, net, locked: false, has_solder_mask: false, local_solder_mask_margin: None, uuid: Kiid::NIL }
}

impl Exit {
    fn branch(&mut self, pad: &Pad, tracks: &[&BoardTrack], reach: i32) -> bool {
        let door = Seg::new(self.start, self.start + offset(self.along, self.length + reach));
        let mut at = None;
        let mut crosses = false;
        for _ in 0..16 {
            let mut next = tracks.iter().filter(|item| item.net() == self.rail && !self.cut.contains(&item.uuid())).filter_map(|item| match item {
                BoardTrack::Track(track) if track.layer == self.layer && track.mid.is_none() => {
                    let inside = |p| at.map_or_else(|| pad.hit_test(p, 0, PAD_ERROR), |at| at == p);
                    match (inside(track.start), inside(track.end)) {
                        (true, false) => Some((track, track.end)),
                        (false, true) => Some((track, track.start)),
                        _ => None,
                    }
                }
                _ => None,
            });
            let Some((track, to)) = next.next() else { return false };
            if next.next().is_some() {
                return at.is_some() && crosses;
            }
            crosses |= door.distance_seg(&Seg::new(track.start, track.end)) <= track.width / 2;
            self.cut.insert(track.uuid);
            at = Some(to);
            if let Some(via) = tracks.iter().find_map(|item| match item {
                BoardTrack::Via(via) if via.pos == to && via.net == self.rail => Some(via),
                _ => None,
            }) {
                if door.distance(to) > via.width(F_CU) / 2 {
                    return false;
                }
                self.cut.insert(via.uuid);
                self.moves_via = true;
                return true;
            }
        }
        false
    }

    fn sites(&self, board: &Board, tool: &mut RouterTool, size: (i32, i32), tracks: &[&BoardTrack]) -> Vec<(V2, BTreeSet<Kiid>)> {
        let (diameter, drill) = size;
        let ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
        let mut sites = Vec::new();
        let handle = net_handle(self.rail);
        let probe = FieldProbe::Via { diameter, drill };
        for advance in (diameter / 2..=diameter).step_by(STEP as usize) {
            for side in -6..=6 {
                let at = self.neighbour + offset(self.along, self.length + advance) + offset(self.across, side * STEP);
                if !ban.clear(at) {
                    continue;
                }
                let mut hits = BTreeSet::new();
                let mut blocked = false;
                tool.visit_obstacle_items(handle, None, None, None, probe, at, diameter, &mut |shape, reach, _, id| {
                    if blocked || !shape.collide_seg(&Seg::new(at, at), reach, None, None) {
                        return;
                    }
                    if let Some(id) = id.filter(|&id| tracks.iter().any(|item| matches!(item, BoardTrack::Track(t) if t.uuid == id && t.mid.is_none()))) {
                        hits.insert(id);
                    } else {
                        blocked = true;
                    }
                });
                if !blocked && hits.len() <= 6 {
                    sites.push((at, hits));
                }
            }
        }
        sites.sort_by_key(|(at, hits)| (hits.len(), (*at - self.neighbour).euclidean_norm()));
        sites
    }
}

fn remove(laid: &mut [Laid], ids: &BTreeSet<Kiid>) {
    for path in laid {
        path.changes.retain(|change| !written(change).is_some_and(|item| ids.contains(&item.uuid())));
    }
}

struct Draft<'a> {
    mesh: &'a Mesh<'a>,
    board: Board,
    laid: Vec<Laid>,
    ids: CopperIds,
}

impl Desk<'_> {
    fn can_add(&self, net: i32) -> bool {
        let plan = self.request.plan;
        !plan.windows.contains_key(&net)
            && !plan.net_intent(net).is_some_and(|intent| intent.skip || intent.protect || intent.pair_mate.is_some())
            && self.request.spec.borrow().net(net).is_some_and(|n| n.partner.is_none() && !n.counted && n.length.is_empty() && n.skew.is_none())
    }
}

impl Draft<'_> {
    fn can_drill(&self, desk: &Desk<'_>, net: i32) -> bool {
        let plan = desk.request.plan;
        plan.vias && !plan.connections.iter().zip(&plan.layers_for).any(|(c, layers)| c.net == net && !layers.vias)
    }

    fn drill<'b>(&'b self, desk: &Desk<'_>, tool: &mut RouterTool, bans: &mut BTreeMap<(i32, i32), ViaBan<'b>>, net: i32, at: V2) -> Option<BoardTrack> {
        let mut spec = desk.request.spec.borrow_mut();
        let sizes = spec.sizes(net, F_CU, at);
        let (diameter, drill) = (sizes.via_diameter, sizes.via_drill);
        if drill <= 0 || diameter <= drill
            || !bans.entry((diameter, drill)).or_insert_with(|| ViaBan::of(&self.board, &[], diameter, drill, tool.hole_to_hole_min())).clear(at)
            || !tool.via_free(at, net_handle(net), diameter, drill)
            || !spec.fits_via(net, at, diameter, drill) || !spec.permits_via(net, at, diameter, drill)
        {
            return None;
        }
        let via = lay::through(at, net, (diameter, drill));
        (!desk.request.plan.protect.kept(&self.board, &via)).then_some(via)
    }

    fn links(&self, desk: &Desk<'_>, tool: &mut RouterTool, track: &Track, margin: i32) -> Option<Vec<BoardTrack>> {
        let mut spec = desk.request.spec.borrow_mut();
        let Track { net, layer, start, end, width, .. } = *track;
        if width <= 0 || start == end || !spec.permits_track(net, layer, start, width) || !spec.permits_track(net, layer, end, width) {
            return None;
        }
        let path = fine::line(desk, &self.board, tool, track, margin)?;
        if !path.iter().all(|&at| spec.permits_track(net, layer, at, width)) {
            return None;
        }
        let links: Vec<_> = path.windows(2).filter(|p| p[0] != p[1]).map(|p| BoardTrack::Track(segment(net, layer, width, p[0], p[1]))).collect();
        (!links.is_empty() && !links.iter().any(|item| desk.request.plan.protect.kept(&self.board, item))).then_some(links)
    }
    fn attach(&mut self, desk: &Desk<'_>, items: Vec<BoardTrack>, tool: &mut RouterTool) -> Option<()> {
        for item in items {
            self.add(item)?;
        }
        *tool = desk.request.inputs.build(&self.board).ok()?;
        tool.use_command_settings();
        Some(())
    }

    fn add(&mut self, mut item: BoardTrack) -> Option<()> {
        let net = self.mesh.nets.iter().position(|net| net.code == item.net())?;
        self.ids.assign(&mut item);
        self.board.tracks.push(item.clone());
        let change = BoardChange::Add { item, group: None };
        if let Some(path) = self.laid.iter_mut().find(|path| path.net == net) {
            path.changes.push(change);
        } else {
            self.laid.push(Laid { net, path: usize::MAX, changes: vec![change] });
        }
        Some(())
    }

    fn route(&mut self, desk: &Desk<'_>, track: &Track, margin: i32) -> Option<()> {
        let mut tool = desk.request.inputs.build(&self.board).ok()?;
        tool.use_command_settings();
        self.wire(desk, &mut tool, track, margin)
    }

    fn wire(&mut self, desk: &Desk<'_>, tool: &mut RouterTool, track: &Track, margin: i32) -> Option<()> {
        if track.start == track.end || track.width <= 0 || !desk.request.plan.allows(track.net, track.layer) || desk.request.job.cancelled() {
            return None;
        }
        let points = fine::line(desk, &self.board, tool, track, margin)?;
        for pair in points.windows(2) {
            if !desk.request.spec.borrow_mut().permits_track(track.net, track.layer, pair[0], track.width) {
                return None;
            }
        }
        for pair in points.windows(2) {
            self.add(BoardTrack::Track(segment(track.net, track.layer, track.width, pair[0], pair[1])))?;
        }
        Some(())
    }

    fn widths(&self, net: i32, layer: PcbLayerId) -> Option<[i32; 2]> {
        let index = self.mesh.nets.iter().find(|n| n.code == net)?.style;
        let style = &self.mesh.styles[index];
        let layer = self.mesh.lattice.layer_index(layer)?;
        Some([style.width[layer], style.neck[layer]])
    }

    fn review(self, desk: &Desk<'_>, before: &Checked, joins: &Joins, batch: Option<&mut nearby::Batch<'_>>) -> Option<(Inspection, Joins)> {
        if desk.judge.placed(self.mesh, &self.laid).faults() > 0 {
            return None;
        }
        let board = desk.judge.pour(&self.laid)?;
        let mut islands = Vec::new();
        if desk.judge.screen(self.mesh, &self.laid, &board, batch.is_some().then_some(&mut islands)).faults() > 0 {
            return None;
        }
        let result = if islands.is_empty()
            && let Ok(checked) = desk.judge.checked(&self.laid, desk.couples, desk.request.fixed, &board, self.mesh)
        {
            Inspection { checked, board, laid: self.laid }
        } else if batch.is_some() && let Some(pass) = desk.reconnect(self.mesh, &self.laid, &board, &islands) {
            pass
        } else {
            if let Some(batch) = batch {
                batch.isolate(joins, &Joins::new(&board), &board, &islands);
            }
            return None;
        };
        let checked = &result.checked;
        if checked.open >= before.open || checked.board_open >= before.board_open {
            return None;
        }
        let joined: BTreeSet<_> = checked.log.iter().flat_map(|entry| &entry.of).copied().collect();
        if !before.log.iter().flat_map(|entry| &entry.of).all(|id| joined.contains(id)) {
            return None;
        }
        let next = Joins::new(&result.board);
        if joins.lost_pad(&next).is_some() {
            if let Some(batch) = batch {
                batch.isolate(joins, &next, &result.board, &[]);
            }
            return None;
        }
        Some((result, next))
    }

    fn try_site(&mut self, desk: &Desk<'_>, exit: &Exit, at: V2, size: (i32, i32), hits: &BTreeSet<Kiid>) -> Option<()> {
        let mut hits = hits.clone();
        let mut displaced: Vec<Track> = Vec::new();
        for id in hits.clone() {
            let track = self.board.tracks.iter().find_map(|item| match item {
                BoardTrack::Track(t) if t.uuid == id => Some(t),
                _ => None,
            })?;
            let mut leg = track.clone();
            for _ in 0..6 {
                let mut absorbed = false;
                for end in [&mut leg.start, &mut leg.end] {
                    let mut next = self.laid.iter().flat_map(|path| path.changes.iter().filter_map(written)).filter_map(|item| match item {
                        BoardTrack::Track(t)
                            if t.layer == leg.layer && t.net == leg.net && t.mid.is_none() && !hits.contains(&t.uuid) && (t.start == *end || t.end == *end) =>
                        {
                            Some(t)
                        }
                        _ => None,
                    });
                    let Some(t) = next.next() else { continue };
                    if next.next().is_some() || (t.start - t.end).euclidean_norm() > size.0 / 2 {
                        continue;
                    }
                    *end = if t.start == *end { t.end } else { t.start };
                    leg.width = leg.width.min(t.width);
                    hits.insert(t.uuid);
                    absorbed = true;
                }
                if !absorbed {
                    break;
                }
            }
            while let Some(index) = displaced.iter().position(|t| {
                t.layer == leg.layer && t.net == leg.net && [t.start, t.end].iter().any(|&p| p == leg.start || p == leg.end)
            }) {
                let previous = displaced.remove(index);
                let shared = if leg.start == previous.start || leg.start == previous.end { &mut leg.start } else { &mut leg.end };
                *shared = if *shared == previous.start { previous.end } else { previous.start };
                leg.width = leg.width.min(previous.width);
            }
            displaced.push(leg);
        }
        if displaced.len() > 3 {
            return None;
        }
        self.board.tracks.retain(|item| !hits.contains(&item.uuid()));
        remove(&mut self.laid, &hits);
        if !desk.request.spec.borrow_mut().permits_via(exit.rail, at, size.0, size.1) {
            return None;
        }
        self.add(lay::through(at, exit.rail, size))?;
        for track in &displaced {
            self.route(desk, track, fine::MARGIN)?;
        }
        let [width, neck] = self.widths(exit.rail, exit.layer)?;
        self.route(desk, &segment(exit.rail, exit.layer, neck, exit.neighbour, at), fine::MARGIN)?;
        if !exit.moves_via {
            let other = self
                .board
                .tracks
                .iter()
                .filter_map(|item| match item {
                    BoardTrack::Via(via) if via.net == exit.rail && via.pos != at => Some(via.pos),
                    _ => None,
                })
                .min_by_key(|&p| (p - at).euclidean_norm())?;
            let layers = &self.mesh.lattice.layers;
            let mut inner = layers.iter().copied().filter(|layer| ![F_CU, B_CU].contains(layer) && !desk.request.plan.planes().contains(layer));
            if !inner.any(|layer| self.route(desk, &segment(exit.rail, layer, width, at, other), fine::MARGIN).is_some()) {
                return None;
            }
        }
        let [_, neck] = self.widths(exit.signal, exit.layer)?;
        let signal = segment(exit.signal, exit.layer, neck, exit.start, exit.end);
        if self.route(desk, &signal, fine::MARGIN).is_some() {
            return Some(());
        }
        let span = Seg::new(exit.start, exit.end);
        let via = self
            .laid
            .iter()
            .flat_map(|path| &path.changes)
            .filter_map(|change| match change {
                BoardChange::Add { item: BoardTrack::Via(via), .. }
                    if !via.locked
                        && via.width(F_CU) > size.0
                        && via.padstack.drill.size == V2::new(size.1, size.1)
                        && displaced.iter().any(|track| track.net == via.net)
                        && span.distance(via.pos) <= via.width(F_CU) / 2 => Some(via),
                _ => None,
            })
            .min_by_key(|via| span.distance(via.pos))?;
        let (id, pos, net) = (via.uuid, via.pos, via.net);
        if !desk.request.spec.borrow_mut().permits_via(net, pos, size.0, size.1) {
            return None;
        }
        self.board.tracks.retain(|item| item.uuid() != id);
        remove(&mut self.laid, &BTreeSet::from([id]));
        self.add(lay::through(pos, net, size))?;
        self.route(desk, &signal, fine::MARGIN + size.0 / 2)
    }
}

impl Desk<'_> {
    fn rejoin(&self, mesh: &Mesh<'_>, laid: &[Laid], exit: &Exit, before: &Checked, index: usize, joins: &mut Joins) -> Option<(Checked, Vec<Laid>)> {
        let mut trial = laid.to_vec();
        remove(&mut trial, &exit.cut);
        let board = self.judge.with_copper(&trial);
        let tracks: Vec<_> = trial.iter().flat_map(|path| path.changes.iter().filter_map(written)).collect();
        let size = style::via_sizes(&board, self.request.inputs.project_file()).minimum;
        if size.1 <= 0 || size.0 <= size.1 || size.0 > 1_000_000 {
            return None;
        }
        let mut tool = self.request.inputs.build(&board).ok()?;
        tool.use_command_settings();
        let sites = exit.sites(&board, &mut tool, size, &tracks);
        for (at, hits) in sites.into_iter().take(12) {
            if self.request.job.cancelled() {
                break;
            }
            let mut draft = Draft { mesh, board: board.clone(), laid: trial.clone(), ids: CopperIds::new(&board, []) };
            if draft.try_site(self, exit, at, size, &hits).is_none() {
                continue;
            }
            if let Some((Inspection { checked, laid, .. }, next)) = draft.review(self, before, joins, None)
                && checked.log.iter().any(|entry| entry.of.contains(&index))
            {
                *joins = next;
                return Some((checked, laid));
            }
        }
        None
    }

    pub(super) fn respace(&self, mesh: &Mesh<'_>, laid: &[Laid], board: &Board, mut checked: Checked) -> Checked {
        let mut joins = None;
        let mut now = None;
        if (1..=EAGER_SURFACE).contains(&checked.board_open) && let Some((better, next, paths)) = self.surface(mesh, laid, board, &checked) {
            checked = better;
            joins = Some(next);
            now = Some(paths);
        }
        if !(1..=2).contains(&checked.open) || self.request.job.cancelled() {
            return checked;
        }

        let mut budget = 2;
        for (i, c) in self.request.plan.connections.iter().enumerate() {
            if checked.open == 0 || budget == 0 || self.request.job.cancelled() {
                break;
            }
            if c.length > MAX_LINK || !mesh.is_open(c.net) || checked.log.iter().any(|e| e.of.contains(&i)) {
                continue;
            }
            let (ItemRef::Pad { footprint: f, pad: p }, ItemRef::Pad { footprint: g, pad: q }) = (c.source, c.target) else { continue };
            'ends: for (footprint, pad, target, end) in [(f, p, (g, q), c.to), (g, q, (f, p), c.from)] {
                let part = &self.base.footprints[footprint as usize];
                let pad = &part.pads[pad as usize];
                let far = &self.base.footprints[target.0 as usize].pads[target.1 as usize];
                if pad.attribute != PadAttrib::Smd {
                    continue;
                }
                let Some(layer) = [F_CU, B_CU].into_iter().find(|&layer| pad.is_on_layer(layer) && far.is_on_layer(layer)) else { continue };
                let size = pad.size(layer);
                if size.x.max(size.y) < 2 * size.x.min(size.y) {
                    continue;
                }
                let (sin, cos) = pad.padstack.orientation.as_radians().sin_cos();
                let (dx, dy) = if size.x > size.y { (cos, -sin) } else { (sin, cos) };
                if dx.abs().min(dy.abs()) > 1e-9 {
                    continue;
                }
                let length = size.x.max(size.y) / 2;
                let axis = V2::new(dx.round() as i32, dy.round() as i32);
                let paths = now.as_deref().unwrap_or(laid);
                let tracks: Vec<_> = paths.iter().flat_map(|path| path.changes.iter().filter_map(written)).collect();
                for neighbour in &part.pads {
                    let delta = neighbour.pos - pad.pos;
                    if neighbour.attribute != PadAttrib::Smd
                        || !neighbour.is_on_layer(layer)
                        || neighbour.net <= 0
                        || neighbour.net == c.net
                        || neighbour.size(layer) != size
                        || delta.x * axis.x + delta.y * axis.y != 0
                    {
                        continue;
                    }
                    let Some(net) = mesh.nets.iter().find(|n| n.code == neighbour.net) else { continue };
                    let reach = mesh.styles[net.style].via.0;
                    if delta.euclidean_norm() > reach {
                        continue;
                    }
                    for along in [axis, offset(axis, -1)] {
                        let mut exit = Exit {
                            layer,
                            along,
                            across: V2::new(delta.x.signum(), delta.y.signum()),
                            length,
                            neighbour: neighbour.pos,
                            rail: neighbour.net,
                            signal: c.net,
                            start: pad.pos,
                            end,
                            cut: BTreeSet::new(),
                            moves_via: false,
                        };
                        if !exit.branch(neighbour, &tracks, reach) {
                            continue;
                        }
                        if budget == 0 {
                            return checked;
                        }
                        budget -= 1;
                        if let Some((better, updated)) = self.rejoin(mesh, paths, &exit, &checked, i, joins.get_or_insert_with(|| Joins::new(board))) {
                            checked = better;
                            now = Some(updated);
                            break 'ends;
                        }
                    }
                }
            }
        }
        checked
    }
}
