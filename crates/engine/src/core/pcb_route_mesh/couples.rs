use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_pair;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::{Connection, Entry, PAD_ERROR};
use super::super::pcb_route_limits::CopperIds;
use super::Request;
use super::negotiate::Mesh;

const SHARE: u32 = 4;

pub(super) struct Couple {
    pub(super) nets: [i32; 2],
    copper: Vec<BoardTrack>,
}

pub(super) fn couples(base: &Board, inputs: &RouterInputs, nets: &BTreeSet<i32>, job: &Job) -> Result<Vec<Couple>, CommandError> {
    let mut ids = CopperIds::new(base, []);
    let joined = match pcb_pair::plan(base, inputs, Some(nets), (job, SHARE)) {
        Err(_) if job.cancelled() => return Ok(Vec::new()),
        joined => joined?,
    };
    Ok(joined.into_iter().filter(|joined| joined.nets.iter().all(|net| nets.contains(net))).filter_map(|joined| {
        let mut copper = joined.laid.ok()?.copper;
        copper.iter_mut().for_each(|item| ids.assign(item));
        Some(Couple { nets: joined.nets, copper })
    }).collect())
}

pub(super) struct Tip {
    pub(super) item: ItemRef,
    pub(super) layer: PcbLayerId,
    pub(super) at: V2,
    pub(super) back: V2,
}

pub(super) fn tips(base: &Board, coupled: usize) -> BTreeMap<i32, Vec<Tip>> {
    let first = base.tracks.len() - coupled;
    let mut ends: BTreeMap<(i32, i32, i32), Vec<(usize, &Track)>> = BTreeMap::new();
    let mut joined = BTreeSet::new();
    for (index, item) in base.tracks.iter().enumerate().skip(first) {
        match item {
            BoardTrack::Track(track) => {
                for at in [track.start, track.end] {
                    ends.entry((track.net, at.x, at.y)).or_default().push((index, track));
                }
            }
            BoardTrack::Via(via) => {
                joined.insert((via.net, via.pos.x, via.pos.y));
            }
        }
    }
    let mut tips: BTreeMap<i32, Vec<Tip>> = BTreeMap::new();
    for ((net, x, y), ends) in ends {
        let at = V2::new(x, y);
        let mut pads = base.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == net);
        if let [(index, track)] = ends[..] && !joined.contains(&(net, x, y)) && !pads.any(|pad| pad.hit_test_on_layer(at, 0, track.layer, PAD_ERROR)) {
            let back = if track.start == at { track.end } else { track.start };
            tips.entry(net).or_default().push(Tip { item: ItemRef::Track(index as u32), layer: track.layer, at, back });
        }
    }
    tips
}

pub(super) fn with_couples(base: &Board, couples: &[&Couple]) -> Board {
    let mut board = base.clone();
    board.tracks.extend(couples.iter().flat_map(|couple| couple.copper.iter().cloned()));
    board
}

pub(super) fn again(request: &Request<'_>, finished: &Board, couples: &[&Couple], nets: &BTreeSet<i32>) -> Result<Vec<Couple>, CommandError> {
    let fixed = request.base.tracks.len() + couples.iter().map(|couple| couple.copper.len()).sum::<usize>();
    let mut board = finished.clone();
    let mut index = 0;
    board.tracks.retain(|item| {
        index += 1;
        index <= fixed || !nets.contains(&item.net())
    });
    self::couples(&board, request.inputs, nets, request.job)
}

pub(super) fn blockers(couples: &[&Couple], mesh: &Mesh<'_>, in_the_way: impl FnOnce(&BTreeSet<i32>) -> Result<BTreeSet<usize>, CommandError>) -> Result<BTreeSet<usize>, CommandError> {
    let stuck = mesh.stuck();
    let holds = |nets: [i32; 2]| nets.iter().any(|net| stuck.contains(net));
    let mut blockers: BTreeSet<usize> = (0..couples.len()).filter(|&couple| holds(couples[couple].nets)).collect();
    let paired = |net: &i32| couples.iter().any(|couple| couple.nets.contains(net));
    let single: BTreeSet<i32> = stuck.iter().copied().filter(|net| !paired(net)).collect();
    if !couples.is_empty() && !single.is_empty() {
        blockers.extend(in_the_way(&single)?);
    }
    Ok(blockers)
}

impl Couple {
    pub(super) fn distance_to(&self, layer: Option<PcbLayerId>, at: V2) -> Option<i32> {
        self.copper.iter().filter_map(|item| match item {
            BoardTrack::Track(track) => layer.is_none_or(|layer| layer == track.layer).then(|| Seg::new(track.start, track.end).distance(at)),
            BoardTrack::Via(via) => Some((via.pos - at).euclidean_norm()),
        }).min()
    }
}

pub(super) fn owners(couples: &[&Couple]) -> BTreeMap<Kiid, usize> {
    let owned = |(index, couple): (usize, &&Couple)| couple.copper.iter().map(|item| (item.uuid(), index)).collect::<Vec<_>>();
    couples.iter().enumerate().flat_map(owned).collect()
}

pub(super) fn entries(couples: &[&Couple], connections: &[Connection]) -> Vec<Entry> {
    couples.iter().map(|couple| {
        let of = (0..connections.len()).filter(|&index| couple.nets.contains(&connections[index].net)).collect();
        Entry { of, changes: couple.copper.iter().cloned().map(|item| BoardChange::Add { item, group: None }).collect(), narrowed: None }
    }).collect()
}
