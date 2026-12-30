use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_spec::{Sizes, Spec};
use super::chip::{Joins, Planes, pitch, side, signal_layers, surface_pads};
use super::copper;
use super::laid::{push_track, refused, through_via};
use super::frame::Frame;
use super::lattice::{Block, SHUT};
use super::outline::Outline;
use super::problem::{Pin, Problem, Rules, SURFACE, Wall, Want, is_array};
use super::sites::{assign, is_crowded};
use super::solve::{Full, Solution, Way, solve};
use super::walls::{Near, Walls, pad_outline};

const REPAIRS: usize = 3;
const WIDER: i32 = 4;
const ROOMY: i32 = 3;
const ROOM_OUTSIDE: i32 = 5;
const NARROWEST: i32 = 90_000;

#[derive(Clone, Debug)]
pub(in crate::core) struct Exit {
    pub(in crate::core) layer: PcbLayerId,
    pub(in crate::core) to_plane: bool,
    pub(in crate::core) copper: Vec<BoardTrack>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::core) enum Stuck {
    NoViaSite,
    Shut,
    OwnRules,
    Refused,
    Harmful,
}

impl Stuck {
    pub(in crate::core) fn why(self) -> &'static str {
        match self {
            Stuck::NoViaSite => "no place for a via of this size beside the pad",
            Stuck::Shut => "every way out is taken by the pins around it",
            Stuck::OwnRules => "its net needs more clearance than the other pins of the chip",
            Stuck::Refused => "the board's rules refuse the copper that was planned",
            Stuck::Harmful => "its way out would cut a pad off its zone or break a rule of the board",
        }
    }
}

pub(in crate::core) struct PinPlan {
    pub(in crate::core) pad: ItemRef,
    pub(in crate::core) net: i32,
    pub(in crate::core) end: Result<Exit, Stuck>,
}

pub(in crate::core) struct ChipPlan {
    pub(in crate::core) footprint: usize,
    pub(in crate::core) layers: Vec<PcbLayerId>,
    pub(in crate::core) rules: Rules,
    pub(in crate::core) pins: Vec<PinPlan>,
    pub(in crate::core) full: Option<Full>,
    pub(in crate::core) crossings: usize,
    pub(in crate::core) pairs: (usize, usize),
}

impl ChipPlan {
    pub(in crate::core) fn copper(&self) -> impl Iterator<Item = &BoardTrack> {
        self.pins.iter().filter_map(|pin| pin.end.as_ref().ok()).flat_map(|exit| &exit.copper)
    }

    fn lost(&self) -> usize {
        self.pins.iter().filter(|pin| pin.end.is_err()).count()
    }
}

#[derive(Clone)]
struct Chip {
    footprint: usize,
    frame: Frame,
    layers: Vec<PcbLayerId>,
    pads: Vec<u32>,
    centres: Vec<V2>,
    gaps: Vec<i32>,
    least: Vec<Vec<i32>>,
}

impl Chip {
    fn fits(&self, pin: usize, rules: &Rules) -> bool {
        self.gaps[pin] <= rules.clearance + rules.width / 4 && self.least[pin].iter().all(|&least| 2 * least <= WIDER * rules.width)
    }

    fn width(&self, pin: usize, layer: usize, rules: &Rules) -> i32 {
        self.least[pin][layer].max(rules.width)
    }
}

pub(in crate::core) struct Planner<'a> {
    inputs: &'a RouterInputs,
    job: &'a Job,
    board: Board,
    design: BoardDesignSettings,
    spec: Spec,
    joins: Joins,
}

fn most_common(values: impl Iterator<Item = Sizes>) -> Option<Sizes> {
    let mut counts: Vec<(Sizes, usize)> = Vec::new();
    for sizes in values {
        match counts.iter_mut().find(|(known, _)| *known == sizes) {
            Some((_, count)) => *count += 1,
            None => counts.push((sizes, 1)),
        }
    }
    let most = counts.iter().map(|&(_, count)| count).max()?;
    counts.into_iter().find(|&(_, count)| count == most).map(|(sizes, _)| sizes)
}

impl<'a> Planner<'a> {
    pub(in crate::core) fn new(board: &Board, inputs: &'a RouterInputs, chips: &[usize], job: &'a Job) -> Planner<'a> {
        let nets: BTreeSet<i32> = chips.iter().flat_map(|&chip| board.footprints[chip].pads.iter().map(|pad| pad.net)).filter(|&net| net > 0).collect();
        let spec = Spec::read(board, inputs.board_file(), inputs.project_file(), inputs.rules(), &nets, Some(job));
        let design = BoardDesignSettings::load(inputs.project_file(), board);
        Planner { inputs, job, board: board.clone(), design, spec, joins: Joins::of(board) }
    }

    pub(in crate::core) fn plan(&mut self, footprint: usize) -> Result<Option<ChipPlan>, CommandError> {
        self.climb(footprint, true)
    }

    fn climb(&mut self, footprint: usize, checked: bool) -> Result<Option<ChipPlan>, CommandError> {
        let Some((chip, sizes, pins)) = self.read(footprint) else { return Ok(None) };
        let mut best: Option<ChipPlan> = None;
        let ladder = self.ladder(&chip, &sizes);
        for (step, &rules) in ladder.iter().enumerate() {
            let Some(plan) = self.attempt(&chip, rules, &pins, (step + 1 == ladder.len(), checked))? else { continue };
            let done = plan.lost() == 0;
            if best.as_ref().is_none_or(|best| plan.lost() < best.lost()) {
                best = Some(plan);
            }
            if done {
                break;
            }
        }
        if let Some(plan) = &best {
            self.board.tracks.extend(plan.copper().cloned());
        }
        Ok(best)
    }

    pub(in crate::core) fn sketch_array(&mut self, footprint: usize) -> Result<Option<ChipPlan>, CommandError> {
        let owner = &self.board.footprints[footprint];
        let places: Vec<V2> = surface_pads(&self.board, owner).into_iter().map(|pad| Frame::of(owner).local(owner.pads[pad as usize].pos)).collect();
        if pitch(&places).is_some_and(|pitch| is_array(&places, pitch)) { self.climb(footprint, false) } else { Ok(None) }
    }

    fn read(&mut self, footprint: usize) -> Option<(Chip, Sizes, Vec<Pin>)> {
        let owner = &self.board.footprints[footprint];
        let frame = Frame::of(owner);
        let layers = signal_layers(&self.board, owner);
        if layers.first() != Some(&side(owner)) {
            return None;
        }
        let planes = Planes::new(&self.board, owner);
        let mut pads = Vec::new();
        let mut pins = Vec::new();
        for index in surface_pads(&self.board, owner) {
            let pad = &owner.pads[index as usize];
            let Some(outline) = pad_outline(pad, layers[SURFACE], &frame) else { continue };
            let want = self.want(footprint as u32, pad.net, pad.pos, &planes, &frame);
            pads.push(index);
            pins.push(Pin { at: frame.local(pad.pos), net: if pad.net > 0 { pad.net } else { SHUT }, outline, want, gap: 0, mate: None, open: false });
        }
        if pins.is_empty() {
            return None;
        }
        let by_net: BTreeMap<i32, usize> = pins.iter().enumerate().filter(|(_, pin)| matches!(pin.want, Want::Leave { .. })).map(|(index, pin)| (pin.net, index)).collect();
        for pin in &mut pins {
            pin.mate = self.spec.net(pin.net).and_then(|spec| spec.partner).and_then(|partner| by_net.get(&partner).copied());
        }
        let wanting: Vec<(i32, V2)> = pins.iter().filter(|pin| pin.want != Want::Nothing).map(|pin| (pin.net, frame.board(pin.at))).collect();
        let sizes: Vec<Sizes> = wanting.iter().map(|&(net, at)| self.spec.sizes(net, layers[SURFACE], at)).collect();
        let common = most_common(sizes.into_iter())?;
        let gaps = pins.iter().map(|pin| if pin.net > 0 { self.spec.sizes(pin.net, layers[SURFACE], frame.board(pin.at)).clearance } else { 0 }).collect();
        let mut least = Vec::new();
        for pin in &pins {
            let wants = pin.want != Want::Nothing;
            least.push(layers.iter().map(|&layer| if wants { self.spec.least_width(pin.net, layer, frame.board(pin.at)).unwrap_or(0) } else { 0 }).collect());
        }
        let centres = pads.iter().map(|&pad| owner.pads[pad as usize].pos).collect();
        Some((Chip { footprint, frame, layers, pads, centres, gaps, least }, common, pins))
    }

    fn want(&self, footprint: u32, net: i32, at: V2, planes: &Planes, frame: &Frame) -> Want {
        if net <= 0 || !self.joins.is_open(footprint, net, at) {
            Want::Nothing
        } else if planes.below(net, at) {
            Want::Plane
        } else {
            self.joins.target(footprint, net, at).map_or(Want::Nothing, |to| Want::Leave { toward: frame.local(to) })
        }
    }

    fn ladder(&self, chip: &Chip, sizes: &Sizes) -> Vec<Rules> {
        let design = &self.design;
        let widest_gap = chip.gaps.iter().copied().max().unwrap_or_default();
        let rules = |clearance: i32, width: i32, via: i32, drill: i32| Rules { width, clearance, via, drill, hole_gap: design.hole_to_hole_min, hole_clearance: design.hole_clearance };
        let least_width = if sizes.explicit_width { sizes.width } else { design.track_min_width.max(NARROWEST).min(sizes.width) };
        let least_drill = if design.min_through_drill > 0 { design.min_through_drill.min(sizes.via_drill) } else { sizes.via_drill };
        let least_via = if design.vias_min_size > 0 { design.vias_min_size.max(least_drill + 2 * design.vias_min_annular_width).min(sizes.via_diameter) } else { sizes.via_diameter };
        let mut steps: Vec<Rules> = [widest_gap.max(sizes.clearance), sizes.clearance]
            .into_iter()
            .flat_map(|gap| [rules(gap, sizes.width, sizes.via_diameter, sizes.via_drill), rules(gap, least_width, sizes.via_diameter, sizes.via_drill), rules(gap, least_width, least_via, least_drill)])
            .collect();
        steps.dedup();
        steps
    }

    fn problem(&mut self, chip: &Chip, rules: Rules, pins: &[Pin]) -> Problem {
        let places: Vec<V2> = pins.iter().map(|pin| pin.at).collect();
        let pitch = pitch(&places).unwrap_or(rules.via_step());
        let mut pins = pins.to_vec();
        for (index, pin) in pins.iter_mut().enumerate() {
            let bounds = pin.outline.bounds();
            pin.open = (bounds.high.x - bounds.low.x).min(bounds.high.y - bounds.low.y) >= ROOMY * rules.via;
            pin.gap = chip.gaps[index];
            if !chip.fits(index, &rules) {
                pin.want = Want::Nothing;
            }
        }
        let widest = |layer: usize| (0..pins.len()).filter(|&pin| pins[pin].want != Want::Nothing).map(|pin| chip.width(pin, layer, &rules)).max().unwrap_or(rules.width);
        let widths = (0..chip.layers.len()).map(widest).collect();
        let mut problem = Problem { rules, widths, pitch, margin: 0, pins, walls: Vec::new() };
        let (centres, edges) = (problem.pads(), problem.outlines());
        let beyond = [centres.low.x - edges.low.x, centres.low.y - edges.low.y, edges.high.x - centres.high.x, edges.high.y - centres.high.y];
        problem.margin = beyond.into_iter().max().unwrap_or_default() + ROOM_OUTSIDE * rules.via_step() / 2;
        let area = problem.pads().grown(problem.margin + pitch);
        let (spec, frame, surface) = (&mut self.spec, chip.frame, chip.layers[SURFACE]);
        let middle = frame.board(problem.middle());
        let gap = |near: Near| if near.net > 0 { spec.sizes(near.net, surface, middle).clearance.max(rules.clearance) } else { rules.clearance };
        let walls = Walls::new(&self.board, &self.design, frame, area, &chip.layers, rules);
        let own: HashSet<u32> = chip.pads.iter().copied().collect();
        problem.walls = walls.collect(|footprint, pad| footprint == chip.footprint && own.contains(&(pad as u32)), gap);
        problem
    }

    fn attempt(&mut self, chip: &Chip, rules: Rules, pins: &[Pin], (last, checked): (bool, bool)) -> Result<Option<ChipPlan>, CommandError> {
        let mut problem = self.problem(chip, rules, pins);
        let mut round = 0;
        let mut seats = assign(&problem);
        if !last && problem.is_array() && is_crowded(&problem, &seats) {
            return Ok(None);
        }
        loop {
            if self.job.cancelled() {
                return Err(CommandError::Refused("the escape was stopped: nothing changed".to_string()));
            }
            let solution = solve(&problem, &seats);
            let lines = copper::lines(&problem, &solution.ways);
            let mut plan = lay(chip, &problem, solution, lines);
            if !checked {
                return Ok(Some(plan));
            }
            let owned: Vec<(usize, &BoardTrack)> = plan.pins.iter().enumerate().flat_map(|(pin, data)| data.end.iter().flat_map(move |exit| exit.copper.iter().map(move |item| (pin, item)))).collect();
            let refused = refused(&self.board, self.inputs, &owned, self.job)?;
            if refused.is_empty() {
                return Ok(Some(plan));
            }
            for bad in &refused {
                plan.pins[bad.owner].end = Err(Stuck::Refused);
            }
            round += 1;
            if round > REPAIRS {
                return Ok(Some(plan));
            }
            problem.walls.extend(refused.iter().map(|bad| wall_at(chip, &bad.item, rules)));
            seats = assign(&problem);
        }
    }
}

fn wall_at(chip: &Chip, item: &BoardTrack, rules: Rules) -> Wall {
    match item {
        BoardTrack::Track(track) => {
            let (a, b) = (chip.frame.local(track.start), chip.frame.local(track.end));
            let layer = chip.layers.iter().position(|&layer| layer == track.layer).unwrap_or(SURFACE);
            Wall { layers: 1 << layer, vias: false, block: Block { outline: Outline::Capsule { a, b, radius: 0 }, net: SHUT, gap: 1 - rules.width / 2 } }
        }
        BoardTrack::Via(via) => Wall { layers: 0, vias: true, block: Block { outline: Outline::Disc { at: chip.frame.local(via.pos), radius: 0 }, net: SHUT, gap: rules.via / 4 - rules.via / 2 } },
    }
}

fn lay(chip: &Chip, problem: &Problem, solution: Solution, lines: Vec<Option<(usize, Vec<V2>)>>) -> ChipPlan {
    let mut pins = Vec::new();
    for (pin, (way, line)) in solution.ways.iter().zip(&lines).enumerate() {
        let line = line.as_ref().map_or(&[][..], |(_, line)| line);
        let end = match way {
            Way::Rest if !chip.fits(pin, &problem.rules) => Err(Stuck::OwnRules),
            Way::NoSite => Err(Stuck::NoViaSite),
            Way::Shut => Err(Stuck::Shut),
            _ => match exit(chip, problem, pin, way, line) {
                Some(exit) => Ok(exit),
                None => continue,
            },
        };
        pins.push(PinPlan { pad: ItemRef::Pad { footprint: chip.footprint as u32, pad: chip.pads[pin] }, net: problem.pins[pin].net, end });
    }
    let Solution { full, crossings, pairs, .. } = solution;
    ChipPlan { footprint: chip.footprint, layers: chip.layers.clone(), rules: problem.rules, pins, full, crossings, pairs }
}

fn exit(chip: &Chip, problem: &Problem, index: usize, way: &Way, line: &[V2]) -> Option<Exit> {
    let (layer, via) = match way {
        Way::Plane { via } => (SURFACE, Some(*via)),
        Way::Out { layer, via, .. } => (*layer, *via),
        _ => return None,
    };
    let rules = &problem.rules;
    let net = problem.pins[index].net;
    let mut copper = Vec::new();
    let mut here = chip.centres[index];
    if let Some(at) = via {
        let at = chip.frame.board(at);
        push_track(&mut copper, here, at, chip.layers[SURFACE], chip.width(index, SURFACE, rules), net);
        copper.push(BoardTrack::Via(through_via(at, net, rules)));
        here = at;
    }
    for &at in line {
        let at = chip.frame.board(at);
        push_track(&mut copper, here, at, chip.layers[layer], chip.width(index, layer, rules), net);
        here = at;
    }
    Some(Exit { layer: chip.layers[layer], to_plane: line.is_empty(), copper })
}
