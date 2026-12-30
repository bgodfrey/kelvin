use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::RouterTool;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::laid::{push_track, refused, through_via};
use super::super::pcb_escape::problem::apart;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_limits::ViaBan;
use super::super::pcb_route_spec::Spec;
use super::chips::Exits;
use super::direct::shifted;
use super::ends::Points;
use super::gate::{End, Link};
use super::plan::{Joined, Laid, sizes_of};
use super::style::Style;

const REACH: f64 = 10_000_000.0;

struct Field<'a> {
    board: &'a Board,
    tool: RouterTool,
    spec: &'a mut Spec,
    design: &'a BoardDesignSettings,
    layers: &'a [PcbLayerId],
    bans: BTreeMap<(i32, i32), ViaBan<'a>>,
}

impl Field<'_> {
    fn join(&mut self, ends: [&End; 2], nets: [i32; 2], style: &Style) -> Option<Laid> {
        let [near, far] = ends;
        let [top, bottom] = ends.map(|end| end.layers.trailing_zeros() as usize);
        let [source, target] = [self.layers[top], self.layers[bottom]];
        let [a, b] = near.at;
        let axes = |p: V2| if a.x == b.x { p } else { V2::new(p.y, p.x) };
        let [a, b] = near.at.map(axes);
        if a.x != b.x || a.y == b.y {
            return None;
        }
        let middle = a.y + (b.y - a.y) / 2;
        let run = axes(far.at[0]).x - a.x;
        let direction = run.signum();
        let order = (b.y - a.y).signum();
        let size = axes(near.half_pad[0]?);
        let [width, other] = [style.widths[top], style.widths[bottom]];
        let rules = &style.rules;
        let (via, drill) = (rules.via, rules.drill);
        let spacing = style.via_pitch() / 2 + 1;
        let pitch = style.pitch(top).max(style.pitch(bottom));
        if via <= width.max(other) || pitch > spacing * 2 {
            return None;
        }
        let ban = self.bans.entry((via, drill)).or_insert_with(|| ViaBan::of(self.board, &[], via, drill, self.design.hole_to_hole_min));
        let stride = (a.y - middle).abs();
        let minimum = size.x + via / 2 + rules.clearance;
        let distances = [stride, minimum, stride + minimum / 2, minimum + via];
        for x in distances.into_iter().filter(|&x| x > 0 && x < run.abs()).map(|x| a.x + direction * x) {
            let vias = [-order, order].map(|sign| axes(V2::new(x, middle + sign * spacing)));
            if !vias.iter().all(|&at| ban.clear(at))
                || !(0..2)
                    .all(|side| self.spec.permits_via(nets[side], vias[side], via, drill) && self.tool.via_free(vias[side], net_handle(nets[side]), via, drill))
            {
                continue;
            }
            let end = End { at: vias, half_pad: [Some(V2::new(via / 2, via / 2)); 2], lead: [0.0; 2], layers: far.layers };
            for lines in shifted(&[end, far.clone()], other, pitch, false) {
                if !(0..2).all(|side| apart(lines[side][0], vias[side]) <= f64::from(via - width.max(other)) / 2.0) {
                    continue;
                }
                let feed = [0, 1].map(|side| {
                    let at = axes(near.at[side]);
                    let half = axes(near.half_pad[side].unwrap()).y;
                    let tip = axes(lines[side][0]);
                    let slack = (half - width / 16).max(0);
                    let slide = (tip.y - at.y).clamp(-slack, slack);
                    let start = V2::new(at.x, at.y + slide);
                    let bend = V2::new(at.x + direction * (tip.y - start.y).abs(), tip.y);
                    [axes(start), axes(bend), axes(tip)]
                });
                let clear = (0..2).all(|side| {
                    let net = net_handle(nets[side]);
                    (axes(feed[side][1]).x - x) * direction <= 0
                        && feed[side].windows(2).all(|leg| leg[0] == leg[1] || self.tool.segment_free(leg[0], leg[1], source, net, width))
                        && lines[side].windows(2).all(|leg| self.tool.segment_free(leg[0], leg[1], target, net, other))
                });
                if !clear {
                    continue;
                }
                let mut copper = Vec::new();
                let mut lengths = [0.0; 2];
                for side in 0..2 {
                    for (leg, layer, width) in [(feed[side].as_slice(), source, width), (lines[side].as_slice(), target, other)] {
                        for segment in leg.windows(2) {
                            push_track(&mut copper, segment[0], segment[1], layer, width, nets[side]);
                            lengths[side] += apart(segment[0], segment[1]);
                        }
                    }
                    copper.push(BoardTrack::Via(through_via(vias[side], nets[side], rules)));
                }
                return Some(Laid { copper, lengths, coupled: 0.0, loose: Vec::new(), vias: 1 });
            }
        }
        None
    }

    fn across(&mut self, link: Link) -> Option<Joined> {
        let Link { ends, length, nets } = link;
        if length > REACH
            || ends[0].layers & ends[1].layers != 0
            || ends.iter().any(|end| end.layers.count_ones() != 1 || end.half_pad.contains(&None))
            || nets.iter().any(|&net| self.spec.net(net).is_none_or(|n| !n.length.is_empty() || n.counted || n.via_count_max == Some(0)))
        {
            return None;
        }
        let between = ends.each_ref().map(|end| end.at[0]);
        let style = sizes_of(self.spec, self.design, self.layers, nets, between, (0, Vec::new()));
        let [a, b] = &ends;
        let mut choices = [[a, b], [b, a]];
        choices.sort_by_key(|ends| {
            let half = ends[0].half_pad[0].unwrap();
            (half.x - half.y).abs()
        });
        let laid = choices.into_iter().find_map(|ends| self.join(ends, nets, &style))?;
        Some(Joined { between, nets, laid: Ok(laid) })
    }
}

pub(super) fn reserve(
    board: &Board,
    inputs: &RouterInputs,
    spec: &mut Spec,
    design: &BoardDesignSettings,
    layers: &[PcbLayerId],
    couples: &[[i32; 2]],
    job: &Job,
) -> Result<Vec<Joined>, CommandError> {
    let nets: BTreeSet<_> = couples.iter().flatten().copied().collect();
    let points = Points::of(board, &nets, layers, &Exits::default());
    let mut tool = inputs.build(board)?;
    tool.use_command_settings();
    let mut field = Field { board, tool, spec, design, layers, bans: BTreeMap::new() };
    let proposals: Vec<Joined> = couples
        .iter()
        .copied()
        .take_while(|_| !job.cancelled())
        .filter_map(|nets| {
            let mut links = points.links(nets, super::world::Mode::Close);
            if links.len() == 1 { links.pop() } else { None }
        })
        .filter_map(|link| field.across(link))
        .collect();
    let owned: Vec<_> =
        proposals.iter().enumerate().flat_map(|(i, joined)| joined.laid.iter().flat_map(move |laid| laid.copper.iter().map(move |item| (i, item)))).collect();
    let dropped: BTreeSet<_> = refused(board, inputs, &owned, job)?.into_iter().map(|bad| bad.owner).collect();
    Ok(proposals.into_iter().enumerate().filter(|(i, _)| !dropped.contains(i)).map(|(_, joined)| joined).collect())
}
