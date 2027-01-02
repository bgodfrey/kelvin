use std::collections::{BTreeMap, BTreeSet};

use crate::pcb::board::Board;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::footprint::Footprint;

pub(crate) const RESISTIVE: [&str; 5] = ["R", "RN", "RA", "RP", "FB"];
const SERIES: [&str; 7] = ["R", "RN", "RA", "RP", "FB", "L", "C"];
const ENDS: [&str; 5] = ["TP", "D", "MH", "FID", "H"];
const MOST_PADS: usize = 10;
const LEAST_PADS: usize = 2;

pub(crate) fn kind(footprint: &Footprint) -> &str {
    footprint.reference().trim_end_matches(|letter: char| letter.is_ascii_digit())
}

pub(crate) fn across<'a>(footprint: &'a Footprint, kinds: &[&str]) -> Vec<[(&'a str, i32); 2]> {
    let mut pads: Vec<(u32, &str, i32)> = footprint.pads.iter().filter_map(|pad| Some((pad.number.parse().ok()?, pad.number.as_str(), pad.net))).collect();
    pads.sort_unstable();
    pads.dedup();
    let numbered = pads.iter().enumerate().all(|(index, &(number, _, _))| number as usize == index + 1);
    if !kinds.contains(&kind(footprint)) || !numbered || !pads.len().is_multiple_of(2) {
        return Vec::new();
    }
    let end = |index: usize| (pads[index].1, pads[index].2);
    (0..pads.len() / 2).map(|index| [end(index), end(pads.len() - 1 - index)]).collect()
}

pub(crate) fn declared(board: &Board) -> BTreeMap<i32, &str> {
    let Some(origin) = &board.kicad11 else { return BTreeMap::new() };
    origin.net_chains.iter().filter_map(|(net, chain)| Some((board.find_net_by_name(net)?, chain.as_str()))).collect()
}

pub(super) fn receives(footprint: &Footprint) -> bool {
    !SERIES.contains(&kind(footprint)) && !ENDS.contains(&kind(footprint))
}

#[derive(Clone, Debug)]
pub(super) struct Link {
    pub(super) footprint: usize,
    pub(super) ends: [(String, i32); 2],
}

impl Link {
    pub(super) fn other(&self, net: i32) -> Option<[&(String, i32); 2]> {
        let [a, b] = &self.ends;
        if a.1 == net { Some([a, b]) } else { (b.1 == net).then_some([b, a]) }
    }
}

pub(super) struct Found {
    pub(super) declared: Vec<Link>,
    pub(super) possible: Vec<Link>,
}

pub(super) fn find(board: &Board) -> Found {
    let chains = declared(board);
    let mut pads: BTreeMap<i32, usize> = BTreeMap::new();
    board.footprints.iter().flat_map(|footprint| &footprint.pads).for_each(|pad| *pads.entry(pad.net).or_default() += 1);
    let poured: BTreeSet<i32> = board.zones.iter().filter(|zone| !zone.is_teardrop_area()).map(|zone| zone.net).collect();
    let signal = |net: i32| net > 0 && !poured.contains(&net) && pads.get(&net).is_some_and(|count| (LEAST_PADS..=MOST_PADS).contains(count));
    let pair = |a: i32, b: i32| match_dp_suffix(board.net_name(a)).1 == board.net_name(b);
    let mut found = Found { declared: Vec::new(), possible: Vec::new() };
    for (index, footprint) in board.footprints.iter().enumerate() {
        for [a, b] in across(footprint, &SERIES) {
            let link = Link { footprint: index, ends: [(a.0.to_owned(), a.1), (b.0.to_owned(), b.1)] };
            if a.1 == b.1 {
                continue;
            }
            if chains.get(&a.1).is_some_and(|chain| chains.get(&b.1) == Some(chain)) {
                found.declared.push(link);
            } else if signal(a.1) && signal(b.1) && !pair(a.1, b.1) {
                found.possible.push(link);
            }
        }
    }
    found
}
