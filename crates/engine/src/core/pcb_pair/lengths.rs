use std::collections::{BTreeMap, HashSet};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::track::BoardTrack;

use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_spec::{Spec, Window};
use super::super::pcb_route_tune::{Measured, measured};
use super::gate::Link;

const WITHIN: i64 = 250_000;

struct Asked {
    link: usize,
    window: Window,
    skew: bool,
    found: Measured,
}

impl Asked {
    fn missing(&self, longest: &BTreeMap<&str, i64>) -> Option<f64> {
        let Asked { window, found, .. } = self;
        let (low, spread) = match (window.min, window.max) {
            (_, Some(max)) if self.skew => (longest[window.rule.as_str()] - max, max),
            (None, None) => return None,
            (min, max) => (min.unwrap_or(0), max.map_or(2 * WITHIN, |max| max - min.unwrap_or(0))),
        };
        if found.length > low + spread && window.max.is_some() {
            return Some((low + spread - found.length) as f64);
        }
        (found.length < low).then(|| (low + (spread / 2).min(WITHIN) - found.length) as f64)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Need {
    pub(super) missing: f64,
    pub(super) skew: Option<f64>,
    pub(super) broken: bool,
}

pub(super) fn needs(bare: &Board, drawn: &[Vec<BoardTrack>], inputs: &RouterInputs, spec: &Spec, links: &[Link]) -> Vec<Need> {
    let mut board = bare.clone();
    board.tracks.extend(drawn.iter().flatten().cloned());
    let mut asked = Vec::new();
    for (index, (link, copper)) in links.iter().zip(drawn).enumerate() {
        let own: HashSet<Kiid> = copper.iter().map(BoardTrack::uuid).collect();
        for (window, skew, net) in link.nets.iter().flat_map(|&net| windows(spec, net).into_iter().map(move |(window, skew)| (window, skew, net))) {
            let found = measured(&board, inputs, net, &window).filter(|found| !own.is_disjoint(&found.items));
            asked.extend(found.map(|found| Asked { link: index, window, skew, found }));
        }
    }
    let mut longest: BTreeMap<&str, i64> = BTreeMap::new();
    for asked in asked.iter().filter(|asked| asked.skew) {
        let held = longest.entry(&asked.window.rule).or_default();
        *held = (*held).max(asked.found.length);
    }
    let mut by_rule: BTreeMap<(usize, bool, &str), Vec<(&Asked, f64)>> = BTreeMap::new();
    for asked in &asked {
        by_rule.entry((asked.link, asked.skew, &asked.window.rule)).or_default().push((asked, asked.missing(&longest).unwrap_or_default()));
    }
    let mut needs = vec![Need::default(); links.len()];
    for ((link, ..), sides) in by_rule {
        let need = &mut needs[link];
        let least = sides.iter().map(|&(_, missing)| missing).fold(f64::MAX, f64::min);
        if least < 0.0 || need.missing >= 0.0 {
            need.missing = if least < 0.0 { least } else { need.missing.max(least) };
        }
        need.broken |= sides.iter().any(|&(_, missing)| missing != 0.0);
        if let [(p, _), (n, _)] = sides[..] {
            need.skew = Some((p.found.length - n.found.length) as f64);
        }
    }
    needs
}

pub(in crate::core) fn windows(spec: &Spec, net: i32) -> Vec<(Window, bool)> {
    let Some(net) = spec.net(net) else { return Vec::new() };
    let matched = net.skew.iter().filter(|skew| !skew.within_pair).map(|skew| (skew.window.clone(), true));
    net.length.iter().map(|window| (window.clone(), false)).chain(matched).collect()
}
