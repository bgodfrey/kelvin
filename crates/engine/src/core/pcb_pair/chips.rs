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
    pub(super) copper: BTreeMap<(i32, V2), Vec<BoardTrack>>,
}

impl Exits {
    pub(super) fn plan(
        board: &Board,
        inputs: &RouterInputs,
        couples: &[[i32; 2]],
        spec: &mut Spec,
        mode: super::world::Mode,
        (job, pace): (&Job, &Pace),
    ) -> Result<Exits, CommandError> {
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
            let out: BTreeMap<i32, (ItemRef, &Exit)> =
                plan.pins.iter().filter(|pin| nets.contains(&pin.net)).filter_map(|pin| Some((pin.net, (pin.pad, pin.end.as_ref().ok()?)))).collect();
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
        if mode == super::world::Mode::Matched {
            exits.diagonal_exits(board, inputs, couples, spec, job)?;
        }
        exits.keep_allowed(board, inputs, couples, job)?;
        Ok(exits)
    }

    fn diagonal_exits(&mut self, board: &Board, inputs: &RouterInputs, couples: &[[i32; 2]], spec: &mut Spec, job: &Job) -> Result<(), CommandError> {
        use super::super::pcb_escape::laid::{push_track, through_via};
        use super::super::pcb_escape::problem::Rules;
        use super::super::pcb_route_limits::{CopperIds, ViaBan};
        use crate::pcb::layer::{B_CU, F_CU, LayerType};
        use crate::router::pns_kicad_iface::net_handle;
        let mut prev = board.clone();
        let mut ids = CopperIds::new(board, []);
        for mut item in self.copper.values().flatten().cloned() {
            ids.assign(&mut item);
            prev.tracks.push(item);
        }
        let mut tool = inputs.build(&prev)?;
        tool.use_command_settings();
        let gap = tool.hole_to_hole_min();
        let mut bans = BTreeMap::new();
        let mut picked: Vec<V2> = Vec::new();
        for chip in dense(board) {
            let part = &board.footprints[chip];
            let layer = if part.is_flipped() { B_CU } else { F_CU };
            if board.layer_type(layer) == LayerType::Power {
                continue;
            }
            let mut by_net = BTreeMap::new();
            let mut many = BTreeSet::new();
            for (i, pad) in part.pads.iter().enumerate().filter(|(_, p)| p.net > 0 && p.is_on_layer(layer)) {
                if by_net.insert(pad.net, i).is_some() {
                    many.insert(pad.net);
                }
            }
            let Some(pitch) = super::super::pcb_escape::chip::pitch(&part.pads.iter().map(|p| p.pos).collect::<Vec<_>>()) else { continue };
            for &nets in couples {
                if job.cancelled() {
                    return Ok(());
                }
                let [Some(i), Some(j)] = nets.map(|n| by_net.get(&n).copied().filter(|i| !many.contains(&n) && !self.at.contains_key(&(chip as u32, *i as u32))))
                else {
                    continue;
                };
                let pads = [i, j].map(|i| &part.pads[i]);
                let across = pads[0].pos - pads[1].pos;
                if apart(pads[0].pos, pads[1].pos) > f64::from(pitch) * 2.0 {
                    continue;
                }
                let normal = spec.sizes(nets[0], layer, NOWHERE);
                let here = spec.sizes(nets[0], layer, pads[0].pos);
                let (via, drill, width) = (here.via_diameter, here.via_drill, here.width);
                if via >= normal.via_diameter || drill <= 0 || via <= drill {
                    continue;
                }
                let ban = bans.entry((via, drill)).or_insert_with(|| ViaBan::of(&prev, &[], via, drill, gap));
                let rules = Rules { via, drill, width, clearance: here.clearance, hole_clearance: 0, hole_gap: gap };
                let delta = pitch / 2;
                let probes = [V2::new(-delta, -delta), V2::new(-delta, delta), V2::new(delta, -delta), V2::new(delta, delta)];
                let slots = [0, 1].map(|s| {
                    let h = net_handle(nets[s]);
                    let p = pads[s].pos;
                    probes
                        .into_iter()
                        .map(|offset| p + offset)
                        .filter(|&at| {
                            let size = spec.sizes(nets[s], layer, at);
                            size.via_diameter <= via
                                && size.via_drill <= drill
                                && ban.clear(at)
                                && spec.permits_via(nets[s], at, via, drill)
                                && picked.iter().all(|&q| (at - q).euclidean_norm() >= rules.via_step())
                                && tool.via_free(at, h, via, drill)
                                && tool.segment_free(p, at, layer, h, width)
                        })
                        .collect::<Vec<_>>()
                });
                let pair = slots[0]
                    .iter()
                    .flat_map(|&a| slots[1].iter().map(move |&b| [a, b]))
                    .filter(|p| (p[0] - p[1]).dot(across) >= 0 && (p[0] - p[1]).euclidean_norm() >= rules.via_step())
                    .min_by_key(|p| ((p[0] - p[1]) - across).euclidean_norm());

                let Some(vias) = pair else {
                    continue;
                };
                for (s, k) in [i, j].into_iter().enumerate() {
                    let pos = pads[s].pos;
                    let net = nets[s];
                    let at = vias[s];
                    let mut copper = Vec::new();
                    push_track(&mut copper, pos, at, layer, width, net);
                    copper.push(BoardTrack::Via(through_via(at, net, &rules)));
                    let exit = Exit { layer, to_plane: false, copper };
                    self.take(board, (ItemRef::Pad { footprint: chip as u32, pad: k as u32 }, &exit), first_via(&exit).unwrap());
                    picked.push(at);
                }
            }
        }
        Ok(())
    }

    fn keep_allowed(&mut self, board: &Board, inputs: &RouterInputs, couples: &[[i32; 2]], job: &Job) -> Result<(), CommandError> {
        let owned: Vec<(usize, &BoardTrack)> = self.copper.iter().flat_map(|(&(net, _), copper)| copper.iter().map(move |item| (net as usize, item))).collect();
        let bad: BTreeSet<i32> = refused(board, inputs, &owned, job)?.into_iter().map(|bad| bad.owner as i32).collect();
        for net in couples.iter().filter(|nets| nets.iter().any(|net| bad.contains(net))).flatten() {
            self.copper.retain(|(code, _), _| code != net);
            self.at.retain(|&(footprint, pad), _| board.footprints[footprint as usize].pads[pad as usize].net != *net);
        }
        Ok(())
    }

    fn take(&mut self, board: &Board, (pad, exit): (ItemRef, &Exit), leave: Leave) {
        let ItemRef::Pad { footprint, pad } = pad else { return };
        self.at.insert((footprint, pad), leave);
        let net = board.footprints[footprint as usize].pads[pad as usize].net;
        self.copper.entry((net, leave.at)).or_default().extend(exit.copper[..leave.taken].iter().cloned());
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
