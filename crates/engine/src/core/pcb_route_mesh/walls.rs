use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::item_props::map_pad_numbers_to_net_tie_groups;
use crate::pcb::item::Drawing;
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::{FieldProbe, RouterTool};

use super::super::job::Job;
use super::super::pcb_route_field::{CAP, TILE, stamp};
use super::super::pcb_route_limits::{ViaBan, apart};
use super::super::pcb_route_spec::Spec;
use super::blind::Drilled;
use super::crew::Crew;
use super::lattice::{Lattice, SIDE, TILE_NODES};
use super::setup::Styles;

pub(super) const OPEN: u16 = 0;
pub(super) const SHUT: u16 = u16::MAX;

pub(super) struct Walls {
    pub(super) track: Vec<u16>,
    pub(super) neck: Option<Vec<u16>>,
    pub(super) via: Vec<u16>,
    pub(super) small: Option<Vec<u16>>,
    pub(super) blinds: Vec<Vec<u16>>,
}

pub(super) fn block(cell: &mut u16, owner: u16) {
    *cell = if *cell == OPEN || *cell == owner { owner } else { SHUT };
}

struct Tie {
    pads: Vec<(V2, u16)>,
}

impl Tie {
    fn owner(&self, at: V2) -> u16 {
        let away = |pad: V2| i64::from(pad.x - at.x).pow(2) + i64::from(pad.y - at.y).pow(2);
        self.pads.iter().min_by_key(|&&(pad, net)| (away(pad), net)).map_or(SHUT, |&(_, net)| net)
    }
}

pub(super) struct Ties(BTreeMap<Kiid, Tie>);

impl Ties {
    pub(super) fn of(board: &Board) -> Ties {
        let mut ties = BTreeMap::new();
        for footprint in board.footprints.iter().filter(|footprint| footprint.is_net_tie()) {
            let groups = map_pad_numbers_to_net_tie_groups(footprint);
            let tied = footprint.pads.iter().filter(|pad| pad.net > 0 && groups.get(&pad.number).is_some_and(|&group| group >= 0));
            let pads: Vec<(V2, u16)> = tied.map(|pad| (pad.pos, u16::try_from(pad.net).unwrap_or(SHUT))).collect();
            for drawing in &footprint.drawings {
                if let Drawing::Shape(shape) = drawing {
                    ties.insert(shape.uuid, Tie { pads: pads.clone() });
                }
            }
        }
        Ties(ties)
    }
}

impl Walls {
    pub(super) fn narrowest(&self) -> &[u16] {
        self.neck.as_ref().unwrap_or(&self.track)
    }
}

pub(super) struct Mason<'a> {
    pub(super) ties: Ties,
    pub(super) trapped: &'a BTreeSet<i32>,
    pub(super) lattice: &'a Lattice,
    pub(super) board: &'a Board,
    pub(super) styles: &'a Styles,
    pub(super) job: &'a Job,
}

#[derive(Clone, Copy)]
enum Course {
    Track(usize),
    Via((i32, i32)),
    Blind(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ban {
    Nothing,
    Some,
    All,
}

type Laid = [Vec<u16>; 2];

impl Mason<'_> {
    pub(super) fn build(&self, crew: &mut Crew, spec: &RefCell<Spec>) -> Vec<Walls> {
        let mut courses: Vec<(usize, Course)> = Vec::new();
        for (index, style) in self.styles.all.iter().enumerate() {
            let vias = std::iter::once(style.via).chain((style.small != style.via).then_some(style.small));
            courses.extend((0..self.lattice.layers.len()).map(Course::Track).chain(vias.map(Course::Via)).chain((0..self.lattice.blinds.len()).map(Course::Blind)).map(|course| (index, course)));
        }
        let bans: Vec<Vec<Ban>> = if spec.borrow().has_disallows() {
            (0..self.styles.all.len()).map(|style| self.bans(&mut spec.borrow_mut(), style)).collect()
        } else {
            Vec::new()
        };
        let mut laid = crew.each(courses.len(), |tool, at| self.course(tool, courses[at].0, courses[at].1, bans.get(courses[at].0).filter(|bans| !bans.is_empty()).map(Vec::as_slice))).into_iter();
        let mut walls = Vec::new();
        for (index, style) in self.styles.all.iter().enumerate() {
            let sheets: Vec<Laid> = laid.by_ref().take(self.lattice.layers.len()).collect();
            let [track, neck] = [0, 1].map(|side| sheets.iter().flat_map(|sheet| sheet[side].iter().copied()).collect::<Vec<u16>>());
            let via = laid.next().map(|[via, _]| via).unwrap_or_default();
            let mut small = (style.small != style.via).then(|| laid.next().map(|[small, _]| small).unwrap_or_default());
            if !style.local.is_empty() && let Some(cells) = &mut small {
                self.restrict_vias(&mut spec.borrow_mut(), index, cells);
            }
            let blinds = laid.by_ref().take(self.lattice.blinds.len()).map(|[cells, _]| cells).collect();
            let mut built = Walls { track, neck: style.necks().then_some(neck), via, small, blinds };
            if let Some(bans) = bans.get(index).filter(|_| !self.job.cancelled()) {
                self.disallow(&mut spec.borrow_mut(), index, bans, &mut built);
            }
            walls.push(built);
        }
        walls
    }

    fn course(&self, tool: &mut RouterTool, style: usize, course: Course, bans: Option<&[Ban]>) -> Laid {
        let tiles = self.lattice.flat / (SIDE * SIDE);
        let sheet = match course {
            Course::Track(layer) => layer,
            Course::Via(_) | Course::Blind(_) => self.lattice.layers.len(),
        };
        let bans = bans.map(|bans| &bans[sheet * tiles..(sheet + 1) * tiles]);
        let nets = &self.styles.members[style];
        let style = &self.styles.all[style];
        let mut out = [vec![OPEN; self.lattice.flat], Vec::new()];
        let (probe, reach, thinner) = match course {
            Course::Track(index) => {
                if style.necks() {
                    out[1] = vec![OPEN; self.lattice.flat];
                }
                (FieldProbe::Track { layer: self.lattice.layers[index], width: style.width[index] }, style.width[index] / 2, style.width[index] / 2 - style.neck[index] / 2)
            }
            Course::Via((diameter, drill)) => (FieldProbe::Via { diameter, drill }, diameter / 2, 0),
            Course::Blind(at) => {
                let blind = &self.lattice.blinds[at];
                let ends = [blind.low, blind.high].map(|end| self.lattice.layers[end]);
                (FieldProbe::Blind { ends, diameter: blind.diameter, drill: blind.drill }, blind.diameter / 2, 0)
            }
        };
        self.shapes_seen_by(tool, probe, (reach, thinner), (nets[0], None), bans, &mut out);
        if let Some(&second) = nets.get(1) {
            self.shapes_seen_by(tool, probe, (reach, thinner), (second, Some(nets[0])), bans, &mut out);
        }
        match course {
            Course::Via(size) => self.ban(tool, size, &mut out[0]),
            Course::Blind(at) => self.keep_off_holes(tool, at, &mut out[0]),
            Course::Track(_) => {}
        }
        out
    }

    fn shapes_seen_by(&self, tool: &mut RouterTool, probe: FieldProbe, (reach, thinner): (i32, i32), (net, only): (i32, Option<i32>), bans: Option<&[Ban]>, out: &mut Laid) {
        let Lattice { pitch, nx, ny, .. } = *self.lattice;
        let half = TILE * pitch / 2;
        let radius = (f64::from(half) * std::f64::consts::SQRT_2).ceil() as i32 + reach + CAP;
        let tracks = matches!(probe, FieldProbe::Track { .. });
        let mut cells = [CAP; SIDE * SIDE];
        for ty in 0..ny / SIDE {
            if self.job.cancelled() {
                return;
            }
            for tx in 0..nx / SIDE {
                if bans.is_some_and(|bans| bans[ty * (nx / SIDE) + tx] == Ban::All) {
                    continue;
                }
                let corner = self.lattice.place((tx * SIDE) as i32, (ty * SIDE) as i32);
                let centre = V2::new(corner.x + half, corner.y + half);
                tool.visit_obstacle_items(net_handle(net), None, only.map(net_handle), None, probe, centre, radius, &mut |shape, reach, owner, id| {
                    let owner = u16::try_from(owner).ok().filter(|&owner| owner != OPEN).unwrap_or(SHUT);
                    let tie = id.and_then(|id| self.ties.0.get(&id));
                    for (out, reach) in out.iter_mut().zip([reach, reach - thinner]).filter(|(out, _)| !out.is_empty()) {
                        cells.fill(CAP);
                        if stamp(&mut cells, corner, pitch, &shape, reach) == 0 {
                            continue;
                        }
                        let sag = if tracks { (i64::from(pitch).pow(2) / (4 * i64::from(reach.max(pitch)))) as i32 } else { 0 };
                        for (row, slack) in cells.chunks_exact(SIDE).enumerate() {
                            let start = (ty * (nx / SIDE) + tx) * SIDE * SIDE + row * SIDE;
                            for (at, (cell, &slack)) in out[start..start + SIDE].iter_mut().zip(slack).enumerate() {
                                if slack < sag {
                                    block(cell, tie.map_or(owner, |tie| tie.owner(V2::new(corner.x + at as i32 * pitch, corner.y + row as i32 * pitch))));
                                }
                            }
                        }
                    }
                });
            }
        }
    }

    fn ban(&self, tool: &mut RouterTool, (diameter, drill): (i32, i32), via: &mut [u16]) {
        let mut ban = ViaBan::of(self.board, &[], diameter, drill, tool.hole_to_hole_min());
        ban.approach(self.trapped, drill);
        for (index, cell) in via.iter_mut().enumerate().filter(|(_, cell)| **cell != SHUT) {
            if index.is_multiple_of(SIDE * SIDE) && self.job.cancelled() {
                return;
            }
            if !ban.clear(self.lattice.at(index as u32)) {
                *cell = SHUT;
            }
        }
    }

    fn keep_off_holes(&self, tool: &mut RouterTool, at: usize, cells: &mut [u16]) {
        let lattice = self.lattice;
        let blind = &lattice.blinds[at];
        let drilled = Drilled::of(self.board, &lattice.layers);
        for (at, keep, stacks) in drilled.beside(blind, tool.hole_to_hole_min()) {
            let (cx, cy) = lattice.nearest(at);
            let reach = keep / lattice.pitch + 1;
            for (x, y) in (cx - reach..=cx + reach).flat_map(|x| (cy - reach..=cy + reach).map(move |y| (x, y))) {
                if lattice.holds(x, y) && apart(lattice.place(x, y), at) < f64::from(keep) && !(stacks && lattice.place(x, y) == at) {
                    cells[lattice.spot(x, y)] = SHUT;
                }
            }
        }
    }

    fn permits(&self, spec: &mut Spec, style: usize, layer: usize, at: V2) -> bool {
        let (net, style) = (self.styles.members[style][0], &self.styles.all[style]);
        match self.lattice.layers.get(layer) {
            Some(&copper) => spec.permits_track(net, copper, at, style.width[layer]),
            None => spec.permits_via(net, at, style.via.0, style.via.1),
        }
    }

    fn restrict_vias(&self, spec: &mut Spec, style: usize, cells: &mut [u16]) {
        let lattice = self.lattice;
        let net = self.styles.members[style][0];
        let size = self.styles.all[style].small;
        let fits = |spec: &mut Spec, at| {
            let rule = spec.sizes(net, lattice.layers[0], at);
            rule.via_diameter <= size.0 && rule.via_drill <= size.1
        };
        for (tile, cells) in cells.chunks_exact_mut(TILE_NODES).enumerate() {
            if self.job.cancelled() {
                return;
            }
            let start = tile * TILE_NODES;
            let centre = lattice.at((start + (SIDE + 1) * (SIDE / 2)) as u32);
            if spec.uniform_sizes(centre, lattice.pitch * SIDE as i32) {
                if !fits(spec, centre) {
                    cells.fill(SHUT);
                }
            } else {
                for (index, cell) in cells.iter_mut().enumerate() {
                    if *cell != SHUT && !fits(spec, lattice.at((start + index) as u32)) {
                        *cell = SHUT;
                    }
                }
            }
        }
    }

    fn bans(&self, spec: &mut Spec, style: usize) -> Vec<Ban> {
        let lattice = self.lattice;
        let last = SIDE as i32 - 1;
        let mut bans = Vec::with_capacity((lattice.layers.len() + 1) * lattice.flat / (SIDE * SIDE));
        for layer in 0..=lattice.layers.len() {
            for ty in (0..lattice.ny as i32).step_by(SIDE) {
                if self.job.cancelled() {
                    return Vec::new();
                }
                for tx in (0..lattice.nx as i32).step_by(SIDE) {
                    let probes = [(0, 0), (last, 0), (0, last), (last, last), (last / 2, last / 2)].map(|(x, y)| self.permits(spec, style, layer, lattice.place(tx + x, ty + y)));
                    bans.push(match probes {
                        [true, true, true, true, true] => Ban::Nothing,
                        [false, false, false, false, false] => Ban::All,
                        _ => Ban::Some,
                    });
                }
            }
        }
        bans
    }

    fn disallow(&self, spec: &mut Spec, style: usize, bans: &[Ban], walls: &mut Walls) {
        let lattice = self.lattice;
        let tiles = lattice.flat / (SIDE * SIDE);
        for (index, &ban) in bans.iter().enumerate().filter(|&(_, &ban)| ban != Ban::Nothing) {
            if self.job.cancelled() {
                return;
            }
            let (layer, tile) = (index / tiles, index % tiles);
            let (tx, ty) = ((tile % (lattice.nx / SIDE) * SIDE) as i32, (tile / (lattice.nx / SIDE) * SIDE) as i32);
            for (x, y) in (0..(SIDE * SIDE) as i32).map(|cell| (tx + cell % SIDE as i32, ty + cell / SIDE as i32)) {
                if ban == Ban::Some && self.permits(spec, style, layer, lattice.place(x, y)) {
                    continue;
                }
                let spot = lattice.spot(x, y);
                if layer == lattice.layers.len() {
                    walls.via[spot] = SHUT;
                    walls.small.iter_mut().for_each(|small| small[spot] = SHUT);
                    walls.blinds.iter_mut().for_each(|cells| cells[spot] = SHUT);
                } else {
                    walls.track[layer * lattice.flat + spot] = SHUT;
                    walls.neck.iter_mut().for_each(|neck| neck[layer * lattice.flat + spot] = SHUT);
                }
            }
        }
    }
}
