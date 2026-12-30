use super::super::{
    Inspection,
    lattice::Lattice,
    search::{Bounds, Errand, STEP, Scratch, Terrain},
    walls::{OPEN, SHUT, Walls},
};
use super::{
    BTreeMap, BTreeSet, Board, BoardTrack, CopperIds, Desk, Draft, F_CU, FieldProbe, ItemRef, Joins, Mesh, PcbLayerId, RouterTool, V2, ViaBan,
    fine, interior, net_handle, segment,
};
use crate::geom::box2::Box2I;
use crate::pcb::connectivity::{UnconnectedEdge, items::ZoneLayer};
use rustc_hash::FxHashMap;

const MAX_CELLS: usize = 16_000_000;

struct Gap {
    net: i32,
    groups: [usize; 2],
    items: [ItemRef; 2],
    ends: [V2; 2],
    span: i32,
}

impl Gap {
    fn new(joins: &Joins, e: &UnconnectedEdge) -> Option<Gap> {
        let group = |item, at| {
            if let ItemRef::Zone(_) = item {
                let mut hits = joins.fills(e.net).filter(|(_, _, fill)| fill.contains_point(at));
                let (id, _, _) = hits.next()?;
                hits.all(|(g, _, _)| g == id).then_some(id)
            } else {
                joins.group_of(item)
            }
        };
        let groups = [group(e.source, e.source_pos)?, group(e.target, e.target_pos)?];
        let ends = [e.source_pos, e.target_pos];
        let span = (ends[0] - ends[1]).euclidean_norm();
        (groups[0] != groups[1] && !groups.contains(&0)).then_some(Gap { net: e.net, groups, items: [e.source, e.target], ends, span })
    }

    fn grid(&self, draft: &Draft<'_>, desk: &Desk<'_>, tool: &mut RouterTool, launch: Option<V2>, step: i32) -> Option<(Lattice, Vec<i32>)> {
        let [a, b] = self.ends;
        let planes = desk.request.plan.planes();
        let (layers, widths): (Vec<_>, Vec<_>) = draft
            .mesh
            .lattice
            .layers
            .iter()
            .filter(|l| !planes.contains(l))
            .filter_map(|&l| Some((l, draft.trace_width(desk, tool, self.net, l, a, b)?)))
            .unzip();
        if layers.is_empty() {
            return None;
        }
        let short = self.span <= 4_000_000;
        let area = Box2I::by_corners(a, b).inflated_by(if launch.is_some() {
            5_000_000
        } else if short {
            4_000_000
        } else {
            12_000_000
        });
        let phase = launch.unwrap_or(if short { a } else { draft.mesh.lattice.origin });
        for pitch in [12_500, 25_000, 50_000, 75_000, 100_000] {
            if pitch < step || (pitch < 25_000 && !short) {
                continue;
            }
            let grid = Lattice::over(&area, pitch, phase, layers.clone());
            if grid.nodes() <= MAX_CELLS {
                return Some((grid, widths));
            }
        }
        None
    }

    fn endpoints(&self, board: &Board, joins: &Joins, grid: &Lattice, clear: &[u16], widths: &[i32]) -> [Vec<u32>; 2] {
        let mut both = [Vec::new(), Vec::new()];
        let mut contact = |id, at: V2, permits: &dyn Fn(PcbLayerId, V2) -> bool| {
            let Some(which) = joins.group_of(id).and_then(|g| self.groups.iter().position(|&h| h == g)) else { return };
            let (x, y) = grid.nearest(at);
            for (layer, &l) in grid.layers.iter().enumerate() {
                let node = grid.node(layer, x, y);
                if clear[node as usize] == OPEN && permits(l, grid.at(node)) {
                    both[which].push(node)
                }
            }
        };
        for (i, t) in board.tracks.iter().enumerate().filter(|(_, t)| t.net() == self.net) {
            let id = ItemRef::Track(i as u32);
            match t {
                BoardTrack::Via(v) => {
                    let layers = crate::pcb::track::via_layer_set(board, v);
                    contact(id, v.pos, &|l, p| layers.contains(l) && (p - v.pos).euclidean_norm() < v.width(l) / 2);
                }
                BoardTrack::Track(t) => {
                    for at in [t.start, t.end] {
                        contact(id, at, &|l, p| t.layer == l && (p - at).euclidean_norm() < t.width / 2);
                    }
                }
            }
        }
        for (i, fp) in board.footprints.iter().enumerate() {
            for (j, pad) in fp.pads.iter().enumerate().filter(|(_, p)| p.net == self.net) {
                let id = ItemRef::Pad { footprint: i as u32, pad: j as u32 };
                contact(id, pad.pos, &|l, p| pad.is_on_layer(l) && pad.hit_test_on_layer(p, 0, l, super::PAD_ERROR));
            }
        }
        for (g, face, fill) in joins.fills(self.net) {
            if let Some(which) = self.groups.iter().position(|&h| h == g)
                && let Some(layer) = grid.layer_index(face)
            {
                interior::interior(grid, layer, fill, clear, widths[layer], &mut both[which]);
            }
        }
        for points in &mut both {
            points.sort_unstable();
            points.dedup()
        }
        both
    }
}

fn shield(grid: &Lattice, layer: usize, fill: &ZoneLayer, reach: i32, wall: &mut [u16]) {
    let base = grid.flat * layer;
    interior::bands(grid, fill, reach, true, |y, a, b| {
        for r in grid.row(y, a, b - 1) {
            wall[r.start + base..r.end + base].fill(SHUT);
        }
    });
}

impl Draft<'_> {
    fn pad_launch(&self, desk: &Desk<'_>, tool: &mut RouterTool, gap: &Gap) -> Option<(usize, V2, Vec<BoardTrack>)> {
        let net = gap.net;
        if !self.can_drill(desk, net) {
            return None;
        }
        for (side, &item) in gap.items.iter().enumerate() {
            let ItemRef::Pad { footprint, pad } = item else { continue };
            let pad = &self.board.footprints[footprint as usize].pads[pad as usize];
            if pad.attribute != super::PadAttrib::Smd {
                continue;
            }
            let Some(layer) = [F_CU, super::B_CU].into_iter().find(|&l| pad.is_on_layer(l)) else { continue };
            let a = pad.pos;
            let Some(width) = self.trace_width(desk, tool, net, layer, a, a) else { continue };
            let reach = 1_500_000;
            let area = Box2I::by_corners(a, a).inflated_by(reach);
            let grid = Lattice::over(&area, 10_000, a, vec![layer]);
            let Some(steps) = super::nearby::reachable(desk, tool, &grid, layer, a, net, width) else { continue };
            let mut sites: Vec<_> = steps
                .into_iter()
                .enumerate()
                .filter_map(|(id, d)| {
                    if d == 0 || d == u32::MAX {
                        return None;
                    }
                    let at = grid.at(id as u32);
                    let dist = (at - a).euclidean_norm();
                    (dist <= reach).then_some((dist, d, at))
                })
                .collect();
            sites.sort_unstable();
            let mut mask = fine::ViaMask::default();
            let mut bans = BTreeMap::new();
            let mut count = 0;
            for (_, _, at) in sites {
                if desk.request.job.cancelled() || count == 8 {
                    break;
                }
                if mask.blocked(desk, tool, &grid, net, at) {
                    continue;
                }
                let Some(via) = self.drill(desk, tool, &mut bans, net, at) else { continue };
                count += 1;
                if let Some(mut items) = self.links(desk, tool, &segment(net, layer, width, at, a), 800_000) {
                    items.push(via);
                    return Some((side, at, items));
                }
            }
        }
        None
    }

    fn layered_path(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        joins: &Joins,
        gap: &Gap,
        launch: Option<(usize, V2)>,
        step: i32,
        room: i32,
    ) -> Option<Vec<BoardTrack>> {
        let net = gap.net;
        let (grid, widths) = gap.grid(self, desk, tool, launch.map(|p| p.1), step)?;
        let nodes = self.layer_steps(desk, tool, joins, gap, launch, &grid, &widths, room)?;
        let items = self.link_nodes(desk, tool, net, &grid, &widths, &nodes);
        if items.is_none() && room == 0 && !desk.request.job.cancelled() {
            return self.layered_path(desk, tool, joins, gap, launch, step, (grid.pitch / 10).max(1_000));
        }
        items
    }

    fn layer_steps(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        joins: &Joins,
        gap: &Gap,
        launch: Option<(usize, V2)>,
        grid: &Lattice,
        widths: &[i32],
        room: i32,
    ) -> Option<Vec<u32>> {
        let net = gap.net;
        let mut track = Vec::with_capacity(grid.nodes());
        for (&layer, &width) in grid.layers.iter().zip(widths) {
            track.extend(fine::clearance(desk, tool, grid, net, layer, width + 2 * room)?);
        }
        let size = |at| {
            let sizes = desk.request.spec.borrow_mut().sizes(net, F_CU, at);
            (sizes.via_diameter, sizes.via_drill)
        };
        let mut via = if self.can_drill(desk, net) && grid.layers.len() > 1 {
            fine::field(desk, tool, grid, net, |at| {
                let (diameter, drill) = size(at);
                FieldProbe::Via { diameter, drill }
            })?
        } else {
            vec![SHUT; grid.flat]
        };
        let rules = desk.request.spec.borrow_mut().sizes(net, F_CU, crate::core::pcb_route_spec::NOWHERE);
        let others: BTreeSet<_> = self.board.zones.iter().filter_map(|z| (z.net != net && z.net > 0).then_some(z.net)).collect();
        for n in others {
            for (_, face, fill) in joins.fills(n) {
                let Some(layer) = grid.layer_index(face) else { continue };
                shield(grid, layer, fill, rules.clearance + widths[layer] / 2 + grid.pitch, &mut track);
                shield(grid, 0, fill, rules.clearance + rules.via_diameter / 2 + grid.pitch, &mut via);
            }
        }
        let [mut a, mut b] = gap.endpoints(&self.board, joins, grid, &track, widths);
        if let Some((side, at)) = launch {
            let found = if side == 0 { &mut a } else { &mut b };
            found.clear();
            let (x, y) = grid.nearest(at);
            if !grid.holds(x, y) || grid.place(x, y) != at {
                return None;
            }
            for l in 0..grid.layers.len() {
                let id = grid.node(l, x, y);
                if track[id as usize] == OPEN {
                    found.push(id)
                }
            }
        }
        if a.is_empty() || b.is_empty() {
            return None;
        }
        if a.len() > b.len() {
            std::mem::swap(&mut a, &mut b)
        }
        let sources: Vec<_> = a.iter().map(|&p| (p, 0)).collect();
        let walls = Walls { track, neck: None, via, small: None, blinds: Vec::new() };
        let count = grid.nodes() + grid.flat;
        let empty = vec![0; count];
        let terrain = Terrain {
            lattice: grid,
            walls: &walls,
            crowd: [&empty; 2],
            history: &vec![0; count],
            returns: &[],
            dues: [None; super::super::pours::MARKS],
            layer_cost: &vec![STEP; grid.layers.len()],
            tolls: &vec![[0; 8]; grid.layers.len()],
            allowed: u32::MAX,
            net: u16::try_from(net).ok()?,
            present: 0,
            job: desk.request.job,
            via_cost: (if launch.is_some() { 6_000_000 } else { 12_000_000 }) / grid.pitch as u32 * STEP,
            lone: 0,
            soft: 300,
            beside_mate: None,
        };
        let window = Bounds { low: (0, 0), high: (grid.nx as i32 - 1, grid.ny as i32 - 1) };
        let (diameter, drill) = gap.ends.map(size).into_iter().min()?;
        let ban = ViaBan::of(&self.board, &[], diameter, drill, tool.hole_to_hole_min());
        let errand = Errand {
            sources: &sources,
            goals: &b,
            doors: &FxHashMap::default(),
            pool: &[],
            window,
            lands: &|_| false,
            via_clear: &|x, y| ban.clear(grid.place(x, y)),
        };
        Scratch::new(grid).find(&terrain, &errand)
    }

    fn link_nodes(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        net: i32,
        grid: &Lattice,
        widths: &[i32],
        nodes: &[u32],
    ) -> Option<Vec<BoardTrack>> {
        let mut items = Vec::new();
        let mut bans = BTreeMap::new();
        let mut i = 0;
        while i + 1 < nodes.len() {
            let start = grid.at(nodes[i]);
            let layer = grid.split(nodes[i]).0;
            let step = grid.at(nodes[i + 1]) - start;
            if grid.stacked(nodes[i], nodes[i + 1]) {
                let via = self.drill(desk, tool, &mut bans, net, start)?;
                items.push(via);
                i += 1;
            } else {
                i += 1;
                while i + 1 < nodes.len() && grid.at(nodes[i + 1]) - grid.at(nodes[i]) == step {
                    i += 1
                }
                let end = grid.at(nodes[i]);
                let width = widths[layer];
                let face = grid.layers[layer];
                let item = BoardTrack::Track(segment(net, face, width, start, end));
                if !tool.segment_free(start, end, face, net_handle(net), width)
                    || ![start, end].into_iter().all(|at| desk.request.spec.borrow_mut().permits_track(net, face, at, width))
                    || desk.request.plan.protect.kept(&self.board, &item)
                {
                    return None;
                }
                items.push(item);
            }
        }
        (!items.is_empty()).then_some(items)
    }
}

impl Desk<'_> {
    pub(super) fn layered(&self, mesh: &Mesh<'_>, pass: &Inspection, unpoured: bool) -> Option<Vec<Vec<BoardTrack>>> {
        let board = &pass.board;
        let joins = Joins::new(board);
        let mut gaps = Vec::new();
        for edge in joins.unconnected_edges() {
            let net = edge.net;
            if !self.can_add(net) || !mesh.nets.iter().any(|n| n.code == net) || joins.fills(net).next().is_none() != unpoured {
                continue;
            }
            if let Some(gap) = Gap::new(&joins, &edge) {
                gaps.push(gap)
            }
        }
        gaps.sort_by_key(|g| (g.span, g.net, g.ends));
        if gaps.is_empty() {
            return None;
        }
        let mut draft = Draft { mesh, board: board.clone(), laid: vec![], ids: CopperIds::new(board, []) };
        let mut tool = self.request.inputs.build(board).ok()?;
        tool.use_command_settings();
        let mut proposed = Vec::new();
        for gap in gaps {
            if mesh.job.cancelled() {
                break;
            }
            let items = if unpoured {
                let Some((side, at, mut lead)) = draft.pad_launch(self, &mut tool, &gap) else { continue };
                let Some(mut wire) =
                    [75_000, 50_000].into_iter().find_map(|step| draft.layered_path(self, &mut tool, &joins, &gap, Some((side, at)), step, 0))
                else {
                    continue;
                };
                lead.append(&mut wire);
                lead
            } else {
                let Some(items) = draft.layered_path(self, &mut tool, &joins, &gap, None, 0, 0) else { continue };
                items
            };
            draft.attach(self, items.clone(), &mut tool)?;
            proposed.push(items);
        }
        Some(proposed)
    }
}
