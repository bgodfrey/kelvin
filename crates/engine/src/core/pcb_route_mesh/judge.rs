use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::geom::{V2, seg::Seg, shape_line_chain::ShapeLineChain};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::drc::code::DrcCode;
use crate::libeval::drc_rule::Severity;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::report::Violation;
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::track::BoardTrack;

use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::{Checked, Entry, Plan, planes};
use super::super::pcb_route_check::Joins;
use super::super::pcb_route_guard::{Guard, Harm, Openings, layer_of};
use super::super::pcb_route_limits::{apply_to_board, written};
use super::super::pcb_route_verify::{PAIRED, PLACEMENT, SIZES, violations};
use super::couples::{self, Couple};
use super::ground::Cover;
use super::lay::{self, Laid};
use super::negotiate::Mesh;

const POURED: [DrcCode; 6] = [DrcCode::IsolatedCopper, DrcCode::DanglingTrack, DrcCode::DanglingVia, DrcCode::StarvedThermal, DrcCode::SoldermaskBridge, DrcCode::ConnectionWidth];
const ISOLATED: &str = "spokes connected to isolated island";
const NEARBY: i32 = 60;
pub(super) const SCAR: u16 = 15_000;
pub(super) const SCAR_REACH: i32 = 3;
const SPOKE_SCAR: u16 = 500;

type Issue = (DrcCode, Vec<Kiid>, Option<PcbLayerId>, Option<V2>);

pub(super) struct Scar {
    pub(super) layers: Range<usize>,
    pub(super) at: (i32, i32),
    pub(super) reach: i32,
    pub(super) depth: u16,
}

#[derive(Clone, Copy)]
pub(super) enum Cut {
    Path((usize, usize)),
    Couple(usize),
}

pub(super) struct Lost {
    pub(super) net: i32,
    pub(super) at: V2,
    pub(super) cut: Option<Cut>,
}

#[derive(Default)]
pub(super) struct Verdict {
    pub(super) bad: BTreeSet<(usize, usize)>,
    pub(super) couples: BTreeSet<usize>,
    pub(super) scars: Vec<Scar>,
    pub(super) detached: Vec<(i32, PcbLayerId, V2)>,
    pub(super) lost: Vec<Lost>,
    pub(super) unowned: usize,
}

impl Verdict {
    pub(super) fn faults(&self) -> usize {
        self.bad.len() + self.couples.len() + self.detached.len() + self.lost.len() + self.unowned
    }
}

fn issue(violation: &Violation) -> Issue {
    let mut items = violation.items.clone();
    items.sort_unstable();
    let at = matches!(violation.code, DrcCode::ConnectionWidth | DrcCode::IsolatedCopper).then_some(violation.position);
    (violation.code, items, layer_of(violation), at)
}

fn credit(log: &mut [Entry], joined: &[bool], net_of: impl Fn(usize) -> i32) {
    let mut credited = BTreeSet::new();
    for entry in log.iter_mut() {
        entry.of.retain(|&index| joined[index] && credited.insert(index));
    }
    for index in (0..joined.len()).filter(|&index| joined[index] && !credited.contains(&index)) {
        let on_net = log.iter().position(|entry| entry.changes.iter().filter_map(written).any(|item| item.net() == net_of(index)));
        if let Some(entry) = log.get_mut(on_net.unwrap_or(0)) {
            entry.of.push(index);
        }
    }
}

pub(super) struct Judge<'a> {
    plan: &'a Plan,
    base: &'a Board,
    inputs: &'a RouterInputs,
    job: &'a Job,
    design: BoardDesignSettings,
    couple_of: BTreeMap<Kiid, usize>,
    before: Arc<BTreeMap<Issue, usize>>,
    guard: Option<Arc<Guard>>,
    bare: Arc<Board>,
    openings: Arc<Openings>,
    pub(super) bridged: Arc<BTreeSet<Kiid>>,
}

impl<'a> Judge<'a> {
    pub(super) fn new(plan: &'a Plan, before: &'a Board, base: &'a Board, couple_of: BTreeMap<Kiid, usize>, inputs: &'a RouterInputs, job: &'a Job, guard: Option<Arc<Guard>>) -> Judge<'a> {
        let mut judge = Judge { plan, base: before, inputs, job, design: BoardDesignSettings::load(inputs.project_file(), before), couple_of, before: Arc::default(), guard, bare: Arc::default(), openings: Arc::default(), bridged: Arc::default() };
        let zones: Vec<u32> = (0..before.zones.len() as u32).collect();
        let mut found = Vec::new();
        if let Some(poured) = judge.pour(&[]) {
            found = judge.check(poured.clone(), &POURED, &zones);
            judge.bare = Arc::new(poured);
        }
        let mut known = BTreeMap::new();
        found.iter().map(issue).for_each(|issue| *known.entry(issue).or_default() += 1);
        judge.before = Arc::new(known);
        judge.openings = Arc::new(Openings::of(before, &found));
        judge.bridged = Arc::new(judge.openings.shapes());
        judge.base = base;
        judge
    }

    pub(super) fn over<'b>(&'b self, base: &'b Board, couple_of: BTreeMap<Kiid, usize>) -> Judge<'b> {
        Judge { base, couple_of, design: self.design.clone(), before: self.before.clone(), guard: self.guard.clone(), bare: self.bare.clone(), openings: self.openings.clone(), bridged: self.bridged.clone(), ..*self }
    }

    pub(super) fn with_copper(&self, laid: &[Laid]) -> Board {
        let mut board = self.base.clone();
        laid.iter().for_each(|laid| apply_to_board(&mut board, &laid.changes));
        board
    }

    fn check(&self, board: Board, codes: &[DrcCode], filled: &[u32]) -> Vec<Violation> {
        let mut found = violations(&self.plan.file, self.inputs.project_file(), self.inputs.rules(), board, Some(codes), filled, self.job);
        found.retain(|violation| violation.code != DrcCode::ConnectionWidth || violation.severity(&self.design) == Severity::Error);
        found
    }

    pub(super) fn cuts(&self, net: i32, layer: PcbLayerId, at: V2) -> bool {
        let fills = self.bare.zones.iter().filter(|zone| zone.net == net).filter_map(|zone| zone.fills.get(&layer));
        fills.into_iter().flat_map(|fill| &fill.outlines).any(|edge| ShapeLineChain::from_points(&edge.points, true).point_inside(at, 0, false))
    }

    fn is_ours(&self, owner: &BTreeMap<Kiid, (usize, usize)>, violation: &Violation) -> bool {
        violation.items.iter().any(|id| owner.contains_key(id) || self.couple_of.contains_key(id))
    }

    pub(super) fn placed(&self, mesh: &Mesh<'_>, laid: &[Laid]) -> Verdict {
        let codes: Vec<DrcCode> = PLACEMENT.iter().chain(&PAIRED).chain(&SIZES).copied().collect();
        let board = self.with_copper(laid);
        let mut found = self.check(board.clone(), &codes, &[]);
        self.openings.keep_new(&board, &mut found);
        let owner = self.owners(laid);
        let ours: Vec<Violation> = found.into_iter().filter(|violation| self.is_ours(&owner, violation)).collect();
        self.blame(mesh, &owner, &ours, true)
    }

    pub(super) fn pour(&self, laid: &[Laid]) -> Option<Board> {
        let mut board = self.with_copper(laid);
        planes::refill(&mut board, self.inputs, self.job, false).ok()?;
        Some(board)
    }

    pub(super) fn poured(&self, mesh: &Mesh<'_>, laid: &[Laid], board: &Board) -> Verdict {
        let zones: Vec<u32> = (0..board.zones.len() as u32).collect();
        let mut found = self.check(board.clone(), &POURED, &zones);
        self.openings.keep_new(board, &mut found);
        let owner = self.owners(laid);
        found.retain(|violation| violation.code != DrcCode::SoldermaskBridge || self.is_ours(&owner, violation));
        let mut known = (*self.before).clone();
        found.retain(|violation| match known.get_mut(&issue(violation)).filter(|left| **left > 0) {
            Some(left) => {
                *left -= 1;
                false
            }
            None => true,
        });
        self.blame(mesh, &owner, &found, true)
    }

    pub(super) fn checked(&self, laid: &[Laid], couples: &[&Couple], poured: &Board, mesh: &Mesh<'_>) -> Result<Checked, Verdict> {
        let now = Joins::new(poured);
        let harms = self.guard.as_ref().and_then(|guard| guard.harms_poured(poured, &now, self.job));
        let Some((guard, harms)) = self.guard.as_ref().zip(harms) else { return Err(Verdict { unowned: 1, ..Verdict::default() }) };
        if !harms.is_empty() {
            let mut found = Vec::new();
            let mut lost = Vec::new();
            for harm in harms {
                match harm {
                    Harm::Split { pad, .. } => lost.push(pad),
                    Harm::Rule(violation) => found.push(violation),
                }
            }
            let mut verdict = self.blame(mesh, &self.owners(laid), &found, false);
            verdict.lost.extend(self.cuts_of(mesh, &now, lost));
            return Err(verdict);
        }
        let connections = &self.plan.connections;
        let meshed: BTreeSet<i32> = mesh.nets.iter().map(|net| net.code).collect();
        let joined: Vec<bool> = connections.iter().map(|connection| now.met(guard.joins(), poured, connection)).collect();
        let open = (0..joined.len()).filter(|&index| !joined[index] && meshed.contains(&connections[index].net)).count();
        let mut log = lay::entries(mesh, laid, connections);
        for (entry, laid) in log.iter_mut().zip(laid) {
            entry.narrowed = lay::narrowed(mesh, self.base, laid, entry.of.first().map(|&index| &connections[index]));
        }
        log.extend(couples::entries(couples, connections));
        credit(&mut log, &joined, |index| connections[index].net);
        let tried = mesh.nets.iter().filter(|net| net.tries > 0).map(|net| net.code).collect();
        Ok(Checked { open, pairs: couples.len(), log, tried })
    }

    pub(super) fn splits(&self, mesh: &Mesh<'_>, poured: &Board) -> Vec<Lost> {
        let Some(guard) = &self.guard else { return Vec::new() };
        let now = Joins::new(poured);
        let lost = guard.joins().split_off(&now).into_iter().collect();
        self.cuts_of(mesh, &now, lost)
    }

    fn cuts_of(&self, mesh: &Mesh<'_>, now: &Joins, lost: Vec<ItemRef>) -> Vec<Lost> {
        let lattice = mesh.lattice;
        let mut covers: BTreeMap<i32, Option<Cover>> = BTreeMap::new();
        lost.into_iter().filter_map(|item| {
            let ItemRef::Pad { footprint, pad } = item else { return None };
            let pad = &self.base.footprints[footprint as usize].pads[pad as usize];
            let islands = now.fills(pad.net).filter_map(|(group, layer, fill)| Some((group, lattice.layer_index(layer)?, fill)));
            let cover = covers.entry(pad.net).or_insert_with(|| Cover::of(lattice, islands));
            let cut = cover.as_ref().zip(now.group_of(item)).and_then(|(cover, own)| self.between(mesh, cover, pad.net, own));
            Some(Lost { net: pad.net, at: pad.pos, cut })
        }).collect()
    }

    fn between(&self, mesh: &Mesh<'_>, cover: &Cover, net: i32, own: usize) -> Option<Cut> {
        let lattice = mesh.lattice;
        let room = self.base.zones.iter().filter(|zone| zone.net == net).map(|zone| zone.clearance + zone.min_thickness).max().unwrap_or(0);
        let reach = |size: i32| (room + size / 2) / lattice.pitch + 2;
        let parts = |spots: &mut dyn Iterator<Item = (usize, i32, i32)>, reach: i32| {
            let (mut touches_own, mut touches_other) = (false, false);
            for (layer, x, y) in spots {
                for (step, (dx, dy)) in (1..=reach).flat_map(|step| [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)].map(|way| (step, way))) {
                    let (x, y) = (x + step * dx, y + step * dy);
                    match lattice.holds(x, y).then(|| cover.group(lattice, lattice.node(layer, x, y))).flatten() {
                        Some(group) if group == own => touches_own = true,
                        Some(_) => touches_other = true,
                        None => {}
                    }
                }
            }
            touches_own && touches_other
        };
        let every = 0..lattice.layers.len();
        let paths = mesh.nets.iter().enumerate().filter(|(_, other)| other.code != net).flat_map(|(index, other)| other.paths.iter().enumerate().map(move |(slot, path)| (index, slot, path)));
        let cutting = paths.filter(|&(index, _, path)| {
            let style = &mesh.styles[mesh.nets[index].style];
            let vias: Vec<(i32, i32)> = path.vias(lattice).collect();
            parts(&mut path.nodes.iter().map(|&node| lattice.split(node)), reach(style.width[0])) || parts(&mut every.clone().flat_map(|layer| vias.iter().map(move |&(x, y)| (layer, x, y))), reach(style.via.0))
        });
        if let Some((_, index, slot)) = cutting.map(|(index, slot, path)| (path.nodes.len(), index, slot)).min() {
            return Some(Cut::Path((index, slot)));
        }
        self.base.tracks.iter().filter(|item| item.net() != net).find_map(|item| {
            let couple = *self.couple_of.get(&item.uuid())?;
            let cuts = match item {
                BoardTrack::Track(track) => {
                    let layer = lattice.layer_index(track.layer)?;
                    let ((x, y), (to_x, to_y)) = (lattice.nearest(track.start), lattice.nearest(track.end));
                    let steps = (to_x - x).abs().max((to_y - y).abs()).max(1);
                    parts(&mut (0..=steps).map(|step| (layer, x + (to_x - x) * step / steps, y + (to_y - y) * step / steps)), reach(track.width))
                }
                BoardTrack::Via(via) => {
                    let (x, y) = lattice.nearest(via.pos);
                    parts(&mut every.clone().map(|layer| (layer, x, y)), reach(via.width(F_CU)))
                }
            };
            cuts.then_some(Cut::Couple(couple))
        })
    }

    fn owners(&self, laid: &[Laid]) -> BTreeMap<Kiid, (usize, usize)> {
        laid.iter().flat_map(|laid| laid.changes.iter().filter_map(written).map(move |item| (item.uuid(), (laid.net, laid.path)))).collect()
    }

    fn closest_couple(&self, layer: Option<PcbLayerId>, at: V2) -> Option<(i32, usize)> {
        let away = |item: &BoardTrack| match item {
            BoardTrack::Via(via) => Some(Seg::new(via.pos, via.pos)),
            BoardTrack::Track(track) => layer.is_none_or(|layer| track.layer == layer).then(|| Seg::new(track.start, track.end)),
        };
        let couples = self.base.tracks.iter().filter_map(|item| Some((item, *self.couple_of.get(&item.uuid())?)));
        let nearest = couples.filter_map(|(item, couple)| Some((away(item)?.squared_distance(at), couple))).min()?;
        Some(((nearest.0 as f64).sqrt() as i32, nearest.1))
    }

    fn blame(&self, mesh: &Mesh<'_>, owner: &BTreeMap<Kiid, (usize, usize)>, found: &[Violation], may_wait: bool) -> Verdict {
        let mut verdict = Verdict::default();
        for violation in found {
            let index = layer_of(violation).and_then(|layer| mesh.lattice.layer_index(layer));
            let every = mesh.lattice.layers.len();
            let layers = index.map_or(0..every + 1, |index| index..index + 1);
            let at = mesh.lattice.nearest(violation.position);
            let ends_open = may_wait && matches!(violation.code, DrcCode::DanglingTrack | DrcCode::DanglingVia) && self.base.tracks.iter().any(|item| self.couple_of.contains_key(&item.uuid()) && violation.items.contains(&item.uuid()) && mesh.is_open(item.net()));
            if ends_open {
                continue;
            }
            if let Some(&own) = violation.items.iter().filter_map(|id| owner.get(id)).max() {
                verdict.bad.insert(own);
                verdict.scars.push(Scar { layers, at, reach: SCAR_REACH, depth: SCAR });
            } else if let Some(&couple) = violation.items.iter().find_map(|id| self.couple_of.get(id)) {
                verdict.couples.insert(couple);
            } else if violation.code == DrcCode::StarvedThermal
                && let Some(pad) = self.base.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| violation.items.contains(&pad.uuid))
            {
                if let Some(layer) = layer_of(violation).filter(|_| violation.message.contains(ISOLATED)) {
                    verdict.detached.push((pad.net, layer, violation.position));
                    continue;
                }
                let room = self.base.zones.iter().filter(|zone| zone.net == pad.net).map(|zone| zone.thermal_gap + zone.min_thickness + zone.clearance).max().unwrap_or(0);
                let reach = (pad.bounding_radius(self.base.design.max_error) + room + mesh.styles[0].width[0] / 2) / mesh.lattice.pitch + 1;
                let at = mesh.lattice.nearest(pad.pos);
                let mut near = mesh.passing(pad.net, layers.clone(), at, reach);
                if near.is_empty() {
                    near.extend(mesh.closest(pad.net, layers.clone(), at, NEARBY));
                }
                if near.is_empty() {
                    verdict.lost.push(Lost { net: pad.net, at: pad.pos, cut: None });
                }
                verdict.bad.extend(near);
                verdict.scars.extend([layers, every..every + 1].map(|layers| Scar { layers, at, reach, depth: SPOKE_SCAR }));
            } else {
                let net = self.base.zones.iter().find(|zone| violation.items.contains(&zone.uuid)).map_or(0, |zone| zone.net);
                let couple = self.closest_couple(layer_of(violation), violation.position).filter(|_| violation.code == DrcCode::IsolatedCopper);
                let reach = couple.map_or(if violation.code == DrcCode::IsolatedCopper { i32::MAX } else { NEARBY }, |(away, _)| away / mesh.lattice.pitch);
                match mesh.closest(net, layers.clone(), at, reach) {
                    Some(path) => {
                        verdict.bad.insert(path);
                        verdict.scars.push(Scar { layers, at, reach: SCAR_REACH, depth: SCAR });
                    }
                    None => match couple {
                        Some((_, couple)) => _ = verdict.couples.insert(couple),
                        None => verdict.lost.push(Lost { net, at: violation.position, cut: None }),
                    },
                }
            }
        }
        verdict
    }
}
