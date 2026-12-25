use std::collections::{BTreeMap, BTreeSet};

use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;

use super::super::pcb_route_spec::Spec;

const SERIES: [&str; 5] = ["R", "RN", "RA", "RP", "FB"];
const MOST_PADS: usize = 10;
const STUB_PADS: usize = 2;

struct Link {
    nets: [i32; 2],
    part: usize,
    span: i64,
}

pub(super) struct Chains {
    links: Vec<Link>,
}

fn declared(board: &Board) -> BTreeMap<i32, usize> {
    let chains = board.kicad11.as_ref().map(|origin| origin.net_chains()).unwrap_or_default();
    let code = |name: &String| board.nets.iter().position(|net| net == name).map(|code| code as i32);
    chains.iter().enumerate().flat_map(|(chain, nets)| nets.iter().filter_map(code).map(move |net| (net, chain))).collect()
}

fn span(footprint: &Footprint, nets: [i32; 2]) -> i64 {
    let [from, to] = nets.map(|net| footprint.pads.iter().filter(move |pad| pad.net == net));
    let spans = from.flat_map(|from| to.clone().map(|to| i64::from((from.pos - to.pos).euclidean_norm())));
    spans.max().unwrap_or(0)
}

fn across(footprint: &Footprint) -> Vec<[i32; 2]> {
    let kind = footprint.reference().trim_end_matches(|letter: char| letter.is_ascii_digit());
    let mut pads: Vec<(u32, i32)> = footprint.pads.iter().filter_map(|pad| Some((pad.number.parse().ok()?, pad.net))).collect();
    pads.sort_unstable();
    pads.dedup();
    let numbered = pads.iter().enumerate().all(|(index, &(number, _))| number as usize == index + 1);
    if !SERIES.contains(&kind) || !numbered || !pads.len().is_multiple_of(2) {
        return Vec::new();
    }
    (0..pads.len() / 2).map(|index| [pads[index].1, pads[pads.len() - 1 - index].1]).collect()
}

impl Chains {
    pub(super) fn of(board: &Board, spec: &Spec) -> Chains {
        let declared = declared(board);
        let mut pads: BTreeMap<i32, usize> = BTreeMap::new();
        board.footprints.iter().flat_map(|footprint| &footprint.pads).for_each(|pad| *pads.entry(pad.net).or_default() += 1);
        let poured: BTreeSet<i32> = board.zones.iter().map(|zone| zone.net).collect();
        let signal = |net: i32| net > 0 && !poured.contains(&net) && !declared.contains_key(&net) && pads.get(&net).is_some_and(|&count| (STUB_PADS..=MOST_PADS).contains(&count));
        let mut links = Vec::new();
        for (part, footprint) in board.footprints.iter().enumerate() {
            let terminated = |a: i32, b: i32| spec.net(a).is_some_and(|net| net.partner == Some(b));
            let guessed = across(footprint).into_iter().filter(|&[a, b]| a != b && !terminated(a, b) && signal(a) && signal(b) && pads[&a].min(pads[&b]) == STUB_PADS);
            let members: BTreeSet<i32> = footprint.pads.iter().map(|pad| pad.net).filter(|net| declared.contains_key(net)).collect();
            let told = members.iter().flat_map(|&a| members.range(a + 1..).map(move |&b| [a, b])).filter(|[a, b]| declared[a] == declared[b]);
            links.extend(guessed.chain(told).map(|nets| Link { nets, part, span: span(footprint, nets) }));
        }
        Chains { links }
    }

    pub(super) fn from(&self, net: i32) -> Vec<i32> {
        let mut found = vec![net];
        let mut at = 0;
        while let Some(&next) = found.get(at) {
            for link in self.links.iter().filter(|link| link.nets.contains(&next)) {
                found.extend(link.nets.into_iter().find(|other| !found.contains(other)));
            }
            at += 1;
        }
        found
    }

    pub(super) fn bridged(&self, nets: &[i32]) -> i64 {
        let mut spans: BTreeMap<usize, i64> = BTreeMap::new();
        for link in self.links.iter().filter(|link| link.nets.iter().all(|net| nets.contains(net))) {
            let span = spans.entry(link.part).or_default();
            *span = link.span.max(*span);
        }
        spans.values().sum()
    }
}
