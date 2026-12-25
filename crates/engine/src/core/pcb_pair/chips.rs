use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::chip::dense;
use super::super::pcb_escape::laid::refused;
use super::super::pcb_escape::plan::{Exit, Planner};
use super::super::pcb_escape::problem::apart;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_spec::{NOWHERE, Spec};
use super::pace::Pace;

const FARTHEST: f64 = 1_500_000.0;
const BESIDE: f64 = 1_200_000.0;

#[derive(Clone, Copy)]
pub(super) struct Leave {
    pub(super) at: V2,
    pub(super) lead: f64,
    pub(super) layer: Option<PcbLayerId>,
    taken: usize,
}

#[derive(Default)]
pub(super) struct Exits {
    pub(super) at: BTreeMap<(u32, u32), Leave>,
    pub(super) copper: BTreeMap<i32, Vec<BoardTrack>>,
}

impl Exits {
    pub(super) fn plan(board: &Board, inputs: &RouterInputs, couples: &[[i32; 2]], spec: &mut Spec, (job, pace): (&Job, &Pace)) -> Result<Exits, CommandError> {
        let nets: BTreeSet<i32> = couples.iter().flatten().copied().collect();
        let mut chips = dense(board);
        chips.retain(|&chip| board.footprints[chip].pads.iter().any(|pad| nets.contains(&pad.net)));
        let mut exits = Exits::default();
        let mut planner = Planner::new(board, inputs, &chips, job);
        for chip in chips {
            if pace.is_over() {
                break;
            }
            let Some(plan) = planner.sketch_array(chip)? else { continue };
            let out: BTreeMap<i32, (ItemRef, &Exit)> = plan.pins.iter().filter(|pin| nets.contains(&pin.net)).filter_map(|pin| Some((pin.net, (pin.pad, pin.end.as_ref().ok()?)))).collect();
            for [p, n] in couples {
                let (Some(p), Some(n)) = (out.get(p), out.get(n)) else { continue };
                if p.1.layer != n.1.layer {
                    continue;
                }
                let whole = [p, n].map(|&(_, exit)| edge(exit));
                let near = [p, n].map(|&(_, exit)| first_via(exit).filter(|leave| leave.lead < FARTHEST));
                let leaves = if is_narrower(board, spec, p.0, p.1.layer) && beside(whole) { whole } else { near };
                if let [Some(a), Some(b)] = leaves {
                    exits.take(board, *p, a);
                    exits.take(board, *n, b);
                }
            }
        }
        exits.keep_allowed(board, inputs, couples, job)?;
        Ok(exits)
    }

    fn keep_allowed(&mut self, board: &Board, inputs: &RouterInputs, couples: &[[i32; 2]], job: &Job) -> Result<(), CommandError> {
        let owned: Vec<(usize, &BoardTrack)> = self.copper.iter().flat_map(|(&net, copper)| copper.iter().map(move |item| (net as usize, item))).collect();
        let bad: BTreeSet<i32> = refused(board, inputs, &owned, job)?.into_iter().map(|bad| bad.owner as i32).collect();
        for net in couples.iter().filter(|nets| nets.iter().any(|net| bad.contains(net))).flatten() {
            self.copper.remove(net);
            self.at.retain(|&(footprint, pad), _| board.footprints[footprint as usize].pads[pad as usize].net != *net);
        }
        Ok(())
    }

    fn take(&mut self, board: &Board, (pad, exit): (ItemRef, &Exit), leave: Leave) {
        let ItemRef::Pad { footprint, pad } = pad else { return };
        self.at.insert((footprint, pad), leave);
        let net = board.footprints[footprint as usize].pads[pad as usize].net;
        self.copper.entry(net).or_default().extend(exit.copper[..leave.taken].iter().cloned());
    }
}

fn first_via(exit: &Exit) -> Option<Leave> {
    let mut lead = 0.0;
    exit.copper.iter().enumerate().find_map(|(index, item)| match item {
        BoardTrack::Via(via) => Some(Leave { at: via.pos, lead, layer: None, taken: index + 1 }),
        BoardTrack::Track(track) => {
            lead += apart(track.start, track.end);
            None
        }
    })
}

fn edge(exit: &Exit) -> Option<Leave> {
    let lengths = exit.copper.iter().map(|item| match item {
        BoardTrack::Via(_) => 0.0,
        BoardTrack::Track(track) => apart(track.start, track.end),
    });
    match exit.copper.last()? {
        BoardTrack::Track(last) => Some(Leave { at: last.end, lead: lengths.sum(), layer: Some(last.layer), taken: exit.copper.len() }),
        BoardTrack::Via(_) => None,
    }
}

fn beside(leaves: [Option<Leave>; 2]) -> bool {
    matches!(leaves, [Some(a), Some(b)] if a.layer == b.layer && apart(a.at, b.at) < BESIDE)
}

fn is_narrower(board: &Board, spec: &mut Spec, pad: ItemRef, layer: PcbLayerId) -> bool {
    let ItemRef::Pad { footprint, pad } = pad else { return false };
    let pad = &board.footprints[footprint as usize].pads[pad as usize];
    let [here, away] = [pad.pos, NOWHERE].map(|at| spec.sizes(pad.net, layer, at)).map(|sizes| sizes.pair_gap.unwrap_or(sizes.clearance));
    here < away
}
