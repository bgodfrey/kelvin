use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::PcbLayerId;

use super::super::CommandError;
use super::super::pcb_route_spec::Spec;
use super::couples::Couple;
use super::negotiate::Mesh;
use super::nets::Path;
use super::search::Scratch;
use super::setup::Survey;
use super::walls::{OPEN, Walls};
use super::retie;

const TOLL: u16 = 2_000;

impl Walls {
    pub(super) fn shuts_track(&self, net: i32, at: usize) -> bool {
        let shut = |wall: u16| wall != OPEN && i32::from(wall) != net;
        shut(self.track[at]) && self.neck.as_ref().is_none_or(|neck| shut(neck[at]))
    }

    fn shuts_bore(&self, net: i32, at: usize, flat: usize) -> bool {
        match (at / flat).checked_sub(1) {
            None => self.shuts_via(net, at),
            Some(blind) => ![OPEN, u16::try_from(net).unwrap_or(OPEN)].contains(&self.blinds[blind][at % flat]),
        }
    }

    pub(super) fn shuts_via(&self, net: i32, spot: usize) -> bool {
        let shut = |wall: u16| wall != OPEN && i32::from(wall) != net;
        shut(self.via[spot]) && self.small.as_ref().is_none_or(|small| shut(small[spot]))
    }
}

pub(super) fn in_the_way(bare: &Survey<'_>, spec: &RefCell<Spec>, bridged: &BTreeSet<Kiid>, couples: &[&Couple], mesh: &Mesh<'_>) -> Result<BTreeSet<usize>, CommandError> {
    let mut blamed = BTreeSet::new();
    let lattice = mesh.lattice;
    let (mut crew, styles) = bare.prepare(&mut spec.borrow_mut())?;
    let mut open = bare.mesh(lattice, styles, &mut crew, spec, bridged);
    drop(crew);
    if bare.job.cancelled() {
        return Ok(blamed);
    }
    retie(&mut open, bare.base, bare.base.tracks.len());
    let free = std::mem::take(&mut open.history);
    let mut scratch = Scratch::new(lattice);
    let held: BTreeMap<i32, usize> = mesh.nets.iter().enumerate().map(|(index, net)| (net.code, index)).collect();
    for index in 0..open.nets.len() {
        if bare.job.cancelled() {
            break;
        }
        let code = open.nets[index].code;
        let held = &mesh.nets[held[&code]];
        let walls = &mesh.walls[held.style];
        let nodes = lattice.nodes();
        let shut = |at: usize| if at < nodes { walls.shuts_track(code, at) } else { walls.shuts_bore(code, at - nodes, lattice.flat) };
        open.history = free.iter().enumerate().map(|(at, &price)| if shut(at) { price.saturating_add(TOLL) } else { price }).collect();
        for path in &open.connect(index, Vec::new(), 0, &mut scratch).paths {
            let spots = crossed(&open, index, path, &shut, |node, points| held.stubs.iter().any(|stub| stub.node == node && stub.points == points));
            blamed.extend(spots.into_iter().filter_map(|(layer, at)| nearest(couples, layer.map(|layer| lattice.layers[layer]), at)));
        }
    }
    Ok(blamed)
}

fn crossed(open: &Mesh<'_>, index: usize, path: &Path, shut: &dyn Fn(usize) -> bool, has: impl Fn(u32, &[V2]) -> bool) -> Vec<(Option<usize>, V2)> {
    let lattice = open.lattice;
    let tracks = path.nodes.iter().filter(|&&node| shut(node as usize)).map(|&node| (Some(lattice.split(node).0), lattice.at(node)));
    let vias = path.holes(lattice).filter(|&((x, y), hole)| shut(lattice.bore(hole, lattice.spot(x, y)))).map(|((x, y), _)| (None, lattice.place(x, y)));
    let stubs = path.stubs.iter().map(|&stub| &open.nets[index].stubs[stub]).filter(|stub| !has(stub.node, &stub.points)).map(|stub| (Some(stub.layer), lattice.at(stub.node)));
    tracks.chain(vias).chain(stubs).collect()
}

fn nearest(couples: &[&Couple], layer: Option<PcbLayerId>, at: V2) -> Option<usize> {
    couples.iter().enumerate().filter_map(|(index, couple)| Some((couple.distance_to(layer, at)?, index))).min().map(|(_, index)| index)
}
