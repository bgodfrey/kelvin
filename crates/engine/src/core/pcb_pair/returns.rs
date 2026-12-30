use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Via};

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::chip::signal_stack;
use super::super::pcb_escape::frame::Frame;
use super::super::pcb_escape::laid::{refused, through_via};
use super::super::pcb_escape::outline::{Bounds, Outline};
use super::super::pcb_escape::problem::apart;
use super::super::pcb_escape::walls::{Near, Walls};
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::planes::refill;
use super::super::pcb_route_spec::{Beside, Spec};
use super::grid::Grid;
use super::plan::{clearance_near, couples, sizes_of};
use super::world::World;

const STEP: i32 = 100_000;
const MOST_CELLS: usize = 25_000_000;
const RADII: [f64; 5] = [1.0, 1.2, 1.5, 2.0, 2.5];
const ANGLES: [i32; 9] = [0, 2, -2, 4, -4, 6, -6, 8, -8];
const FARTHEST_MATE: f64 = 3.0;

struct Plane {
    net: i32,
    layer: PcbLayerId,
    priority: u32,
    outline: Outline,
}

fn planes(board: &Board) -> Vec<Plane> {
    let poured = board.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0);
    poured.filter_map(|zone| Some((zone, zone.outline.first()?))).flat_map(|(zone, outline)| {
        let layers = zone.layers.copper_only().cu_stack();
        layers.into_iter().map(move |layer| Plane { net: zone.net, layer, priority: zone.priority, outline: Outline::Polygon { points: outline.points.to_vec(), radius: 0 } })
    }).collect()
}

fn ground(planes: &[Plane], at: V2) -> Option<i32> {
    let mut on: BTreeMap<PcbLayerId, &Plane> = BTreeMap::new();
    for plane in planes.iter().filter(|plane| plane.outline.distance(at, at) <= 0.0) {
        let top = on.entry(plane.layer).or_insert(plane);
        if plane.priority > top.priority {
            *top = plane;
        }
    }
    let mut layers: BTreeMap<i32, usize> = BTreeMap::new();
    on.values().for_each(|plane| *layers.entry(plane.net).or_default() += 1);
    layers.into_iter().filter(|&(_, count)| count > 1).max_by_key(|&(net, count)| (count, -net)).map(|(net, _)| net)
}

fn poured(filled: &Board) -> Vec<Plane> {
    let zones = filled.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0);
    zones.flat_map(|zone| zone.fills.iter().flat_map(move |(&layer, fill)| {
        let joined = fill.outlines.iter().enumerate().filter(|(index, _)| !fill.islands.contains(index));
        joined.map(move |(_, outline)| Plane { net: zone.net, layer, priority: zone.priority, outline: Outline::Polygon { points: outline.points.to_vec(), radius: 0 } })
    })).collect()
}

fn joins_planes(poured: &[Plane], net: i32, at: V2) -> bool {
    let holding = poured.iter().filter(|plane| plane.net == net && plane.outline.bounds().holds(at) && plane.outline.distance(at, at) <= 0.0);
    holding.map(|plane| plane.layer).collect::<BTreeSet<PcbLayerId>>().len() > 1
}

fn around(at: V2, away: (f64, f64), eighths: i32, far: f64) -> V2 {
    let (sin, cos) = (f64::from(eighths) * std::f64::consts::PI / 16.0).sin_cos();
    V2::new(at.x + ((away.0 * cos - away.1 * sin) * far).round() as i32, at.y + ((away.0 * sin + away.1 * cos) * far).round() as i32)
}

fn beside(board: &Board, poured: &[Plane], spec: &mut Spec, design: &BoardDesignSettings, layers: &[PcbLayerId], couples: &[[i32; 2]], job: &Job) -> Vec<Via> {
    let planes = planes(board);
    let vias: Vec<&Via> = board.tracks.iter().filter_map(|item| if let BoardTrack::Via(via) = item { Some(via) } else { None }).collect();
    let of = |net: i32| vias.iter().filter(move |via| via.net == net).map(|via| via.pos);
    let area = Bounds::whole(board);
    let wide = (STEP..).step_by(STEP as usize).find(|&wide| Grid::over(area, wide).cells() <= MOST_CELLS).unwrap_or(STEP);
    let mut places: BTreeMap<i32, Vec<(i32, V2, V2)>> = BTreeMap::new();
    for &[p, n] in couples {
        for a in of(p) {
            let Some(b) = of(n).min_by_key(|b| (b.x - a.x).unsigned_abs().max((b.y - a.y).unsigned_abs())) else { continue };
            if let Some(net) = ground(&planes, a) {
                places.entry(net).or_default().push((p, a, b));
            }
        }
    }
    let mut standing: Vec<(i32, V2)> = vias.iter().map(|via| (via.net, via.pos)).collect();
    let mut found = Vec::new();
    for (net, places) in places {
        if job.cancelled() {
            break;
        }
        let (p, a, b) = places[0];
        let near = Near { net: p, at: a, beside: Beside::Track, layers: 1 };
        let apart_from = clearance_near(spec, layers, net, near);
        let style = sizes_of(spec, design, layers, [net, p], [a, b], (0, vec![apart_from]));
        let gap = |near: Near| clearance_near(spec, layers, net, near);
        let walls = Walls::new(board, design, Frame::whole_board(), area, layers, style.rules).collect(|_, _| false, gap);
        let world = World::new(Grid::over(area, wide), style, walls, &[], super::world::Mode::Standard);
        for (_, a, b) in places {
            let step = f64::from(world.style.rules.via_step());
            let span = apart(a, b);
            if span > FARTHEST_MATE * step {
                continue;
            }
            let away = (f64::from(a.x - b.x) / span, f64::from(a.y - b.y) / span);
            let far = RADII[RADII.len() - 1] * step;
            let served = |at: V2, standing: &[(i32, V2)]| standing.iter().any(|&(other, via)| other == net && apart(at, via) <= far);
            let free = |at: V2, standing: &[(i32, V2)]| world.holds_via(at, net) && joins_planes(poured, net, at) && standing.iter().all(|&(_, via)| apart(at, via) >= step);
            let places = || RADII.into_iter().flat_map(|radius| ANGLES.map(|angle| (radius * step, angle)));
            let mirrored = places().map(|(far, angle)| [around(a, away, angle, far), around(b, (-away.0, -away.1), angle, far)]).find(|pair| pair.iter().all(|&at| free(at, &standing)));
            let single = |at: V2, away: (f64, f64)| places().map(|(far, angle)| around(at, away, angle, far)).find(|&at| free(at, &standing));
            let chosen = match mirrored.filter(|_| !served(a, &standing) && !served(b, &standing)) {
                Some(pair) => pair.to_vec(),
                None => {
                    let sides = [(a, away), (b, (-away.0, -away.1))].into_iter().filter(|&(at, _)| !served(at, &standing));
                    sides.filter_map(|(at, away)| single(at, away)).take(1).collect()
                }
            };
            standing.extend(chosen.iter().map(|&at| (net, at)));
            found.extend(chosen.into_iter().map(|at| through_via(at, net, &world.style.rules)));
        }
    }
    found
}

pub(super) fn returns(board: &Board, inputs: &RouterInputs, wanted: Option<&BTreeSet<i32>>, job: &Job) -> Result<Vec<BoardTrack>, CommandError> {
    let every: BTreeSet<i32> = (1..board.nets.len() as i32).collect();
    let mut spec = Spec::read(board, inputs.board_file(), inputs.project_file(), inputs.rules(), &every, Some(job));
    let design = BoardDesignSettings::load(inputs.project_file(), board);
    let mut couples = couples(board, &spec);
    couples.retain(|nets| wanted.is_none_or(|wanted| nets.iter().any(|net| wanted.contains(net))));
    if !board.tracks.iter().any(|item| matches!(item, BoardTrack::Via(via) if couples.iter().flatten().any(|&net| net == via.net))) {
        return Ok(Vec::new());
    }
    let mut filled = board.clone();
    refill(&mut filled, inputs, job, false).map_err(CommandError::Refused)?;
    let vias: Vec<BoardTrack> = beside(board, &poured(&filled), &mut spec, &design, &signal_stack(board), &couples, job).into_iter().map(BoardTrack::Via).collect();
    let bad: BTreeSet<usize> = refused(board, inputs, &vias.iter().enumerate().collect::<Vec<_>>(), job)?.into_iter().map(|bad| bad.owner).collect();
    let mut kept: Vec<BoardTrack> = vias.into_iter().enumerate().filter(|(via, _)| !bad.contains(via)).map(|(_, via)| via).collect();
    if !kept.is_empty() {
        filled.tracks.extend(kept.iter().cloned());
        refill(&mut filled, inputs, job, false).map_err(CommandError::Refused)?;
        let poured = poured(&filled);
        kept.retain(|item| matches!(item, BoardTrack::Via(via) if joins_planes(&poured, via.net, via.pos)));
    }
    Ok(kept)
}
