use rustc_hash::FxHashMap;

use super::super::lattice::Lattice;
use super::super::search::{Bounds, Errand, STEP, Scratch, Terrain};
use super::super::walls::{OPEN, SHUT, Walls};
use super::{Board, BoardTrack, Desk, F_CU, PcbLayerId, RouterTool, Track, V2, net_handle};
use crate::core::pcb_route_field::{CAP, TILE, stamp};
use crate::geom::box2::Box2I;
use crate::router::router_tool::FieldProbe;

pub(super) const PITCH: i32 = 12_500;
pub(super) const MARGIN: i32 = 600_000;

fn paint(tool: &mut RouterTool, grid: &Lattice, net: i32, from: usize, probe: FieldProbe, radius: i32, cells: &mut [i32]) {
    let half = TILE * grid.pitch / 2;
    let corner = grid.at(from as u32);
    let centre = corner + V2::new(half, half);
    tool.visit_obstacles(net_handle(net), None, None, probe, centre, 2 * half + radius + CAP, &mut |shape, reach, _| {
        stamp(cells, corner, grid.pitch, &shape, reach);
    });
}

const CELLS: usize = (TILE * TILE) as usize;

#[derive(Default)]
pub(super) struct ViaMask {
    tiles: FxHashMap<(i32, i32, usize), Box<[i32]>>,
}

impl ViaMask {
    pub(super) fn blocked(&mut self, desk: &Desk<'_>, tool: &mut RouterTool, grid: &Lattice, net: i32, at: V2) -> bool {
        let (x, y) = grid.nearest(at);
        let cell = grid.spot(x, y);
        let from = cell / CELLS * CELLS;
        let size = desk.request.spec.borrow_mut().sizes(net, F_CU, at);
        let (diameter, drill) = (size.via_diameter, size.via_drill);
        let tile = self.tiles.entry((diameter, drill, from)).or_insert_with(|| {
            let mut cells = vec![CAP; CELLS];
            paint(tool, grid, net, from, FieldProbe::Via { diameter, drill }, diameter / 2, &mut cells);
            cells.into_boxed_slice()
        });
        tile[cell - from] < 0
    }
}

pub(super) fn clearance(desk: &Desk<'_>, tool: &mut RouterTool, grid: &Lattice, net: i32, layer: super::PcbLayerId, width: i32) -> Option<Vec<u16>> {
    field(desk, tool, grid, net, |_| FieldProbe::Track { layer, width })
}

pub(super) fn field(desk: &Desk<'_>, tool: &mut RouterTool, grid: &Lattice, net: i32, probe_at: impl Fn(V2) -> FieldProbe) -> Option<Vec<u16>> {
    let mut clear = vec![OPEN; grid.flat];
    for (tile, out) in clear.chunks_exact_mut(CELLS).enumerate() {
        if desk.request.job.cancelled() {
            return None;
        }
        let mut cells = [CAP; CELLS];
        let half = TILE * grid.pitch / 2;
        let probe = probe_at(grid.at((tile * CELLS) as u32) + V2::new(half, half));
        let span = match probe { FieldProbe::Track { width, .. } => width, FieldProbe::Via { diameter, .. } | FieldProbe::Blind { diameter, .. } => diameter };
        paint(tool, grid, net, tile * CELLS, probe, span / 2, &mut cells);
        for (cell, slack) in out.iter_mut().zip(cells) {
            if slack < 0 {
                *cell = SHUT;
            }
        }
    }
    Some(clear)
}

fn touches_end(board: &Board, net: i32, layer: PcbLayerId, end: V2, at: V2) -> bool {
    let offset = (at - end).euclidean_norm();
    board.tracks.iter().filter(|item| item.net() == net).any(|item| match item {
        BoardTrack::Track(track) => track.layer == layer && (track.start == end || track.end == end) && offset < track.width / 2,
        BoardTrack::Via(via) => via.pos == end && crate::pcb::track::via_layer_set(board, via).contains(layer) && offset < via.width(layer) / 2,
    })
}

pub(super) fn line(desk: &Desk<'_>, board: &Board, tool: &mut RouterTool, track: &Track, margin: i32) -> Option<Vec<V2>> {
    let Track { net, layer, start, end, width, .. } = *track;
    let handle = net_handle(net);
    let delta = end - start;
    if delta.x == 0 || delta.y == 0 || delta.x.abs() == delta.y.abs() {
        if tool.segment_free(start, end, layer, handle, width) {
            return Some(vec![start, end]);
        }
    }
    let area = Box2I::by_corners(start, end).inflated_by(margin);
    if area.size_max() > 8_000_000 {
        return None;
    }
    let phase = V2::new(start.x.rem_euclid(PITCH), start.y.rem_euclid(PITCH));
    let grid = Lattice::over(&area, PITCH, phase, vec![layer]);
    let node = |at| {
        let (x, y) = grid.nearest(at);
        grid.node(0, x, y)
    };
    let (a, b) = (node(start), node(end));
    let snapped = grid.at(b);
    if snapped != end
        && !board
            .footprints
            .iter()
            .flat_map(|part| &part.pads)
            .any(|pad| pad.net == net && pad.pos == end && pad.hit_test_on_layer(snapped, 0, layer, super::PAD_ERROR))
        && !touches_end(board, net, layer, end, snapped)
    {
        return None;
    }
    find(desk, tool, &grid, net, layer, width, &[(a, 0)], &[b])
}

pub(super) fn find(
    desk: &Desk<'_>,
    tool: &mut RouterTool,
    grid: &Lattice,
    net: i32,
    layer: super::PcbLayerId,
    width: i32,
    sources: &[(u32, u32)],
    goals: &[u32],
) -> Option<Vec<V2>> {
    let handle = net_handle(net);
    let clear = clearance(desk, tool, grid, net, layer, width)?;
    let walls = Walls { track: clear, neck: None, via: vec![SHUT; grid.flat], small: None, blinds: Vec::new() };
    let sources: Vec<_> = sources.iter().copied().filter(|&(p, _)| walls.track[p as usize] == OPEN).collect();
    let goals: Vec<_> = goals.iter().copied().filter(|&p| walls.track[p as usize] == OPEN).collect();
    if sources.is_empty() || goals.is_empty() {
        return None;
    }
    let empty = vec![0; grid.flat * 2];
    let terrain = Terrain {
        lattice: grid,
        walls: &walls,
        crowd: [&empty; 2],
        history: &vec![0; grid.flat * 2],
        returns: &[],
        dues: [None; super::super::pours::MARKS],
        layer_cost: &[STEP],
        tolls: &[[0; 8]],
        allowed: 1,
        net: u16::try_from(net).ok()?,
        present: 0,
        job: desk.request.job,
        via_cost: STEP,
        lone: 0,
        soft: 300,
        beside_mate: None,
    };
    let window = Bounds { low: (0, 0), high: (grid.nx as i32 - 1, grid.ny as i32 - 1) };
    let errand =
        Errand { sources: &sources, goals: &goals, doors: &FxHashMap::default(), pool: &[], window, lands: &|_| false, via_clear: &|_, _| false };
    let nodes = Scratch::new(grid).find(&terrain, &errand)?;
    let mut points = vec![grid.at(*nodes.first()?)];
    let mut last = None;
    for pair in nodes.windows(2) {
        let at = grid.at(pair[0]);
        let step = grid.at(pair[1]) - at;
        if last.is_some_and(|before| before != step) {
            points.push(at);
        }
        last = Some(step);
    }
    points.push(grid.at(*nodes.last()?));
    points.windows(2).all(|pair| tool.segment_free(pair[0], pair[1], layer, handle, width)).then_some(points)
}
