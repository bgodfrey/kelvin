use std::collections::BTreeSet;

use super::{DOWN, Drawing, Island, Net, NetKind, Part, Pin, Pt, Rect, UP, distance, turned};
use crate::core::sch_tidy::beside::Surroundings;

pub(in crate::core::sch_tidy) fn beside(parts: &[Part], nets: &[Net], around: &Surroundings) -> Option<Drawing> {
    let mut labelled = BTreeSet::new();
    let mut tries = 0;
    loop {
        let mut drawn = Island::new(parts, nets, labelled.clone());
        drawn.surround(around);
        if !drawn.fill(around) {
            return None;
        }
        drawn.name_groups();
        tries += 1;
        if tries > 8 || drawn.crowded.iter().all(|pin| labelled.contains(pin)) {
            return Some(drawn.drawing());
        }
        labelled.extend(drawn.crowded.iter().copied());
    }
}

impl Island<'_> {
    fn surround(&mut self, around: &Surroundings) {
        self.world.frame = around.frame;
        for rect in &around.solids {
            self.world.add_solid(*rect);
        }
        self.world.pins.extend(around.taken.iter().copied());
        for &(net, from, to) in &around.wires {
            self.world.add_path(net, &[from, to]);
        }
        self.drawn_edges = self.world.edges.keys().copied().collect();
        self.drawn_junctions = around.junctions.clone();
        self.named_at = around.named.clone();
        self.lost = around.lost.clone();
        for pin in &around.pins {
            let group = self.groups.len();
            self.groups.push(group);
            let reached = self.connected(pin.net, &[pin.at]);
            let held = self.pins.get(&pin.net).into_iter().flatten().find(|other| reached.contains(&other.at)).map(|other| other.group);
            self.pins.entry(pin.net).or_default().push(Pin { part: usize::MAX, index: group, at: pin.at, outward: pin.outward, group });
            if let Some(held) = held {
                self.join(group, held);
            }
        }
    }

    fn fill(&mut self, around: &Surroundings) -> bool {
        loop {
            let mut waiting: Vec<usize> = (0..self.parts.len()).filter(|part| !self.done.contains(part)).collect();
            if waiting.is_empty() {
                return true;
            }
            waiting.sort_by_key(|&part| (self.links(part).is_empty(), self.rank(part)));
            let linked = waiting.iter().copied().find(|&part| !self.links(part).is_empty() && self.place_linked(part));
            if linked.is_none() && !self.place_near(waiting[0], around) {
                return false;
            }
        }
    }

    fn anchor(&self, part: usize, around: &Surroundings) -> Pt {
        let mut nets: Vec<usize> = self.parts[part].nets.iter().flatten().copied().collect();
        nets.sort_by_key(|&net| (self.nets[net].kind == NetKind::Ground, self.nets[net].kind == NetKind::Signal, net));
        let near = nets.iter().find_map(|net| self.pins.get(net).and_then(|pins| pins.first()).map(|pin| pin.at).or_else(|| around.anchors.get(net).and_then(|held| held.first().copied())));
        near.or_else(|| self.bounds().map(|held| ((held.x0 + held.x1) / 4, (held.y0 + held.y1) / 4))).unwrap_or((0, 0))
    }

    fn place_near(&mut self, part: usize, around: &Surroundings) -> bool {
        let anchor = self.anchor(part, around);
        let held = &self.parts[part];
        let costs: Vec<i32> = held
            .shapes
            .iter()
            .map(|drawn| {
                let upright: i32 = drawn.pins.iter().zip(&held.nets).map(|((_, points), net)| match net.map(|net| self.nets[net].kind) {
                    Some(NetKind::Ground) => turned(*points, DOWN),
                    Some(NetKind::Supply) => turned(*points, UP),
                    _ => 0,
                }).sum();
                drawn.penalty + upright
            })
            .collect();
        let Some(frame) = around.frame else { return false };
        let mut spots: Vec<(i32, i32, i32, usize)> = Vec::new();
        for y in (frame.y0 / 2..=frame.y1 / 2).filter(|y| y % 2 == 0) {
            for x in (frame.x0 / 2..=frame.x1 / 2).filter(|x| x % 2 == 0) {
                spots.extend(costs.iter().enumerate().map(|(shape, cost)| (distance((x, y), anchor) + 3 * cost, y, x, shape)));
            }
        }
        spots.sort_unstable();
        for room in [4, 1] {
            for &(_, y, x, shape) in &spots {
                let at = (x, y);
                let clear = self.parts[part].shapes[shape].solids.iter().all(|rect| {
                    let wide = Rect { x0: rect.x0 - room, y0: rect.y0 - room, x1: rect.x1 + room, y1: rect.y1 + room }.shift(at);
                    !self.world.solids.iter().any(|other| other.overlaps(wide))
                });
                if clear && let Some(trial) = self.trial(part, shape, at) {
                    self.settle(part, trial, Vec::new());
                    return true;
                }
            }
        }
        false
    }
}
