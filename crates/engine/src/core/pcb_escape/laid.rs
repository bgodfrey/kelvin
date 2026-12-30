use std::collections::BTreeMap;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::track::{BoardTrack, Track, Via};

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_verify::window::Window;
use super::super::pcb_route_verify::{PLACEMENT, SIZES};
use super::problem::Rules;

const AROUND: i32 = 1_000_000;

pub(in crate::core) fn push_track(copper: &mut Vec<BoardTrack>, start: V2, end: V2, layer: PcbLayerId, width: i32, net: i32) {
    if start != end {
        copper.push(BoardTrack::Track(Track { start, mid: None, end, width, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() }));
    }
}

pub(in crate::core) fn through_via(at: V2, net: i32, rules: &Rules) -> Via {
    let mut via = Via { pos: at, net, ..Via::new() };
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(rules.via, rules.via);
    via.padstack.drill.start = F_CU;
    via.padstack.drill.end = B_CU;
    via.padstack.drill.size = V2::new(rules.drill, rules.drill);
    via
}

pub(in crate::core) struct Refused {
    pub(in crate::core) owner: usize,
    pub(in crate::core) item: BoardTrack,
    pub(in crate::core) at: V2,
}

pub(in crate::core) fn refused(board: &Board, inputs: &RouterInputs, planned: &[(usize, &BoardTrack)], job: &Job) -> Result<Vec<Refused>, CommandError> {
    let mut trial = board.clone();
    trial.zones.retain(|zone| zone.is_rule_area || zone.is_teardrop_area());
    trial.tracks.extend(planned.iter().map(|(_, item)| (*item).clone()));
    let order: BTreeMap<_, _> = planned.iter().enumerate().map(|(i, (_, item))| (item.uuid(), i)).collect();
    let points = planned.iter().flat_map(|(_, item)| match item {
        BoardTrack::Track(track) => [track.start, track.end],
        BoardTrack::Via(via) => [via.pos, via.pos],
    });
    let Some(rect) = points.map(|at| Box2I::by_corners(at, at)).reduce(|mut all, next| {
        all.merge(&next);
        all
    }) else {
        return Ok(Vec::new());
    };
    let codes: Vec<DrcCode> = PLACEMENT.into_iter().chain(SIZES).filter(|&code| code != DrcCode::SoldermaskBridge).collect();
    let found = Window::new(&trial, inputs).check_edit(rect.inflated_by(AROUND), &codes, job).map_err(CommandError::Refused)?;
    let mut blamed = BTreeMap::new();
    for violation in found {
        if let Some(&i) = violation.items.iter().filter_map(|id| order.get(id)).min() {
            let at = violation.position;
            blamed.entry(i).and_modify(|p: &mut V2| *p = (*p).min(at)).or_insert(at);
        }
    }
    Ok(blamed
        .into_iter()
        .map(|(i, at)| {
            let (owner, item) = planned[i];
            Refused { owner, item: item.clone(), at }
        })
        .collect())
}
