use std::collections::{BTreeMap, BTreeSet};

use super::feeder::{extent, facing};
use super::{CHIP_PINS, Drawing, Island, Marked, Net, NetKind, Part, Pin, Placed, Pt, Rect, Role, Rows, add, back, cells_of, dir_index, feeder, islands_of, spread_caps, times};
use crate::core::sch_tidy::world::{DOWN, LEFT, RIGHT, UP};

const FARTHEST: i32 = 46;
const DROPS: [i32; 9] = [2, 3, 4, 6, 8, 10, 13, 16, 20];
const JOGS: [i32; 9] = [0, 2, -2, 4, -4, 6, -6, 8, -8];
const STRAPPED: usize = 5;
const NODES_WIDE: i32 = 110;
const ROW: usize = 5;
const CROWD: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tap {
    part: usize,
    shape: usize,
    via: usize,
}

#[derive(Debug, Clone, Default)]
struct Rung {
    ups: Vec<Tap>,
    downs: Vec<Tap>,
}

impl Rung {
    fn columns(&self) -> usize {
        self.ups.len().max(self.downs.len())
    }
}

fn halved(rect: Rect) -> (i32, i32) {
    (rect.x0.div_euclid(2), (rect.x1 + 1).div_euclid(2))
}

impl Island<'_> {
    fn hub(&self, part: usize, net: usize) -> Option<(usize, Option<usize>)> {
        let held = &self.parts[part];
        if held.role != Role::Small || held.nets.len() != 2 {
            return None;
        }
        let via = held.nets.iter().position(|one| *one == Some(net))?;
        (held.nets[1 - via] != Some(net)).then_some((via, held.nets[1 - via]))
    }

    fn tap(&self, part: usize, net: usize, toward: Pt) -> Option<Tap> {
        let (via, _) = self.hub(part, net)?;
        let shape = (0..self.parts[part].shapes.len()).filter(|&shape| self.parts[part].shapes[shape].pins[via].1 == back(toward)).min_by_key(|&shape| (self.parts[part].shapes[shape].penalty, shape))?;
        Some(Tap { part, shape, via })
    }

    fn rung(&self, net: usize, members: &[usize]) -> Rung {
        let mut rung = Rung::default();
        for &part in members.iter().filter(|&&part| !self.done.contains(&part) && !self.parts[part].series) {
            let Some((_, Some(other))) = self.hub(part, net) else { continue };
            let (toward, list) = match self.nets[other].kind {
                NetKind::Supply => (UP, &mut rung.ups),
                NetKind::Ground => (DOWN, &mut rung.downs),
                NetKind::Signal => continue,
            };
            list.extend(self.tap(part, net, toward));
        }
        rung
    }

    pub(super) fn clear(&self, net: usize, path: &[Pt]) -> bool {
        let cells = cells_of(path);
        cells.windows(2).all(|pair| {
            let (at, next) = (pair[0], pair[1]);
            !self.world.solid_at((at.0 + next.0, at.1 + next.1)) && self.free(net, next)
        })
    }

    fn free(&self, net: usize, at: Pt) -> bool {
        !self.world.solid_at(times(at, 2)) && self.world.pins.get(&at).is_none_or(|held| *held == net) && self.world.open_to(at, net)
    }

    fn hang(&mut self, net: usize, tap: Tap, joint: Pt, drop: i32) -> Option<usize> {
        let drawn = &self.parts[tap.part].shapes[tap.shape];
        let (offset, outward) = drawn.pins[tap.via];
        let end = add(joint, times(back(outward), drop));
        if !self.clear(net, &[joint, end]) {
            return None;
        }
        let trial = self.trial(tap.part, tap.shape, (end.0 - offset.0, end.1 - offset.1))?;
        if trial.marked.iter().any(|mark| !self.nets[mark.net].marks[mark.outward][mark.mark].path.is_empty()) {
            return None;
        }
        let group = self.groups.len() + tap.via;
        self.settle(tap.part, trial, Vec::new());
        self.world.add_path(net, &[end, joint]);
        Some(group)
    }

    fn spell(&mut self, net: usize, from: Pt, side: Pt, room: i32) -> Option<()> {
        let marks = &self.nets[net].marks[dir_index(side)];
        let mark = marks.iter().position(|mark| mark.path.is_empty())?;
        let start = add(from, side);
        let solid = marks[mark].solids[0].shift(start);
        let (low, high) = halved(solid);
        if (if side == RIGHT { high - from.0 } else { from.0 - low }) > room || !self.world.text_fits(solid, net) {
            return None;
        }
        self.world.add_solid(solid);
        self.marks.push(Marked { net, at: start, outward: dir_index(side), mark });
        self.named_at.insert(start);
        Some(())
    }

    fn spell_wires(&mut self) {
        let spots: Vec<(usize, Pt, Pt)> = self.pins.iter().filter(|(net, _)| self.nets[**net].named && !self.nets[**net].tagged).flat_map(|(net, pins)| pins.iter().filter(|pin| pin.outward.1 == 0).map(|pin| (*net, pin.at, pin.outward))).collect();
        for (net, from, side) in spots {
            if self.connected(net, &[from]).iter().any(|cell| self.named_at.contains(cell)) {
                continue;
            }
            let run = (0..FARTHEST).take_while(|&step| self.world.mask(add(from, times(side, step)), net) & 1 << dir_index(side) != 0).count() as i32;
            if run > self.spelled(net) {
                self.spell(net, from, side, run);
            }
        }
    }

    fn end_label(&mut self, net: usize, at: Pt, side: Pt) -> Option<()> {
        let (index, extra) = self.nets[net].marks[dir_index(side)].iter().enumerate().take(4).filter(|(_, mark)| mark.path.len() < 2).find_map(|(index, mark)| Some((index, self.mark_extra(net, at, mark)?)))?;
        self.keep(&extra);
        self.marks.push(Marked { net, at, outward: dir_index(side), mark: index });
        self.named_at.insert(at);
        Some(())
    }

    pub(super) fn spelled(&self, net: usize) -> i32 {
        let rect = self.nets[net].marks[dir_index(RIGHT)].iter().find(|mark| mark.path.is_empty()).map_or(Rect::point((0, 0)), |mark| mark.solids[0]);
        halved(rect).1 + 1
    }

    fn pitch(&self, rung: &Rung) -> i32 {
        rung.ups.iter().chain(&rung.downs).map(|tap| extent(&self.parts[tap.part], tap.shape)).map(|rect| (rect.x1 - rect.x0 + 1) / 2 + 2).max().unwrap_or(8).max(8)
    }

    fn climb(&mut self, net: usize, from: Pt, side: Pt, group: usize, rung: &Rung, lead: i32, drop: i32) -> Option<Pt> {
        let step = self.pitch(rung);
        let columns = rung.columns() as i32;
        let last = add(from, times(side, lead + step * (columns - 1)));
        if !self.clear(net, &[from, last]) {
            return None;
        }
        self.world.add_path(net, &[from, last]);
        for (index, tap) in rung.ups.iter().chain(&rung.downs).enumerate() {
            let column = if index < rung.ups.len() { index } else { index - rung.ups.len() } as i32;
            let held = self.hang(net, *tap, add(from, times(side, lead + step * column)), drop)?;
            self.join(group, held);
        }
        Some(last)
    }

    fn unit(&mut self, target: usize, net: usize, rung: &Rung, tail: Option<Tap>) -> bool {
        let Some(pin) = self.pins[&net].get(target) else { return false };
        let (from, side, group) = (pin.at, pin.outward, pin.group);
        let (named, crosses) = (self.nets[net].named, self.nets[net].crosses);
        let inside = named && (!crosses || tail.is_some()) && !self.named_at.iter().any(|at| self.world.mask(*at, net) != 0);
        let shortest = if inside { self.spelled(net) + 1 } else if tail.is_some() && rung.columns() == 0 { 3 } else { 4 };
        let mut tries: Vec<(i32, i32, i32, i32)> = Vec::new();
        for lead in shortest..FARTHEST {
            for drop in if rung.columns() == 0 { &DROPS[..1] } else { &DROPS[..] } {
                for jog in if tail.is_some() { &JOGS[..] } else { &JOGS[..1] } {
                    tries.push((2 * lead + 3 * (drop - 2) + 3 * jog.abs() + i32::from(*jog != 0) * 4, lead, *drop, *jog));
                }
            }
        }
        tries.sort_unstable();
        for (_, lead, drop, jog) in tries {
            let mut next = self.clone();
            let done = (|| {
                let mut last = from;
                if rung.columns() > 0 {
                    last = next.climb(net, from, side, group, rung, lead, drop)?;
                }
                if let Some(tap) = tail {
                    let reach = if rung.columns() > 0 { 3 } else { lead };
                    next.tail(net, last, side, group, tap, reach, jog)?;
                } else if crosses {
                    next.end_label(net, last, side)?;
                }
                if inside {
                    next.spell(net, from, side, lead)?;
                }
                Some(())
            })();
            if done.is_some() {
                *self = next;
                return true;
            }
        }
        false
    }

    fn tail(&mut self, net: usize, from: Pt, side: Pt, group: usize, tap: Tap, reach: i32, jog: i32) -> Option<()> {
        let bend = add(from, times(side, reach - i32::from(jog != 0)));
        let level = add(bend, (0, jog));
        let end = add(level, times(side, if jog == 0 { 0 } else { 2 }));
        let path = [from, bend, level, end];
        if !self.clear(net, &path) {
            return None;
        }
        let drawn = &self.parts[tap.part].shapes[tap.shape];
        let offset = drawn.pins[tap.via].0;
        let trial = self.trial(tap.part, tap.shape, (end.0 - offset.0, end.1 - offset.1))?;
        let held = self.groups.len() + tap.via;
        self.settle(tap.part, trial, Vec::new());
        self.world.add_path(net, &path);
        self.join(group, held);
        Some(())
    }

    fn above_others(&self, pin: &Pin) -> bool {
        self.parts.get(pin.part).is_some_and(|part| part.role == Role::Port) && self.pins.values().flatten().any(|other| other.part == pin.part && other.outward == pin.outward && (1..=CROWD).contains(&(other.at.1 - pin.at.1)))
    }

    fn targets(&self, members: &[usize]) -> Vec<(usize, usize, Rung, Option<Tap>)> {
        let mut list = Vec::new();
        for (&net, pins) in self.pins.iter().filter(|(net, _)| !self.nets[**net].tagged) {
            let hung = self.rung(net, members);
            for (target, pin) in pins.iter().enumerate().filter(|(_, pin)| pin.outward.1 == 0) {
                let level = hung.ups.is_empty() && hung.downs.len() == 1 && self.above_others(pin);
                let rung = if level { Rung::default() } else { hung.clone() };
                let tail = members.iter().copied().filter(|part| !self.done.contains(part)).find_map(|part| {
                    let (via, other) = self.hub(part, net)?;
                    let other = other?;
                    let lone = !self.pins.contains_key(&other) || (self.links(part).len() == 1 && other != net);
                    let tap = self.tap(part, net, pin.outward)?;
                    let ahead = match self.nets[other].kind {
                        NetKind::Signal => lone,
                        NetKind::Supply => self.parts[part].series,
                        NetKind::Ground => level,
                    };
                    (ahead && tap.via == via).then_some(tap)
                });
                if rung.columns() > 0 || tail.is_some() {
                    list.push((net, target, rung, tail));
                }
            }
        }
        let place = |net: usize, target: usize| self.pins[&net][target].at.1;
        list.sort_by_key(|(net, target, rung, tail)| {
            let level = place(*net, *target);
            let class = match (tail.is_some(), rung.ups.is_empty(), rung.downs.is_empty()) {
                (true, true, true) => 0,
                (_, false, true) => 1,
                (_, true, false) => 2,
                _ => 3,
            };
            (class, if class == 2 { -level } else { level }, *net, *target)
        });
        list
    }

    fn strap(&mut self, chip: usize, caps: &[(usize, usize, usize)]) -> bool {
        let Some(&(rail, ground, _)) = caps.first() else { return true };
        let Some(placed) = self.placed.iter().find(|placed| placed.part == chip).cloned() else { return false };
        let held = &self.parts[chip];
        let tops: Vec<Pt> = held.shapes[placed.shape].pins.iter().zip(&held.nets).filter(|((_, outward), net)| *outward == UP && **net == Some(rail)).map(|((at, _), _)| add(placed.at, *at)).collect();
        let taps: Vec<Tap> = caps.iter().filter_map(|&(_, _, part)| facing(&self.parts[part], rail, UP).map(|shape| Tap { part, shape, via: self.parts[part].nets.iter().position(|net| *net == Some(rail)).unwrap_or(0) })).collect();
        let (Some(&first), Some(&end)) = (tops.first(), tops.last()) else { return false };
        if taps.len() != caps.len() || !self.held_back.contains(&(chip, rail)) {
            return false;
        }
        let step = taps.iter().map(|tap| extent(&self.parts[tap.part], tap.shape)).map(|rect| (rect.x1 - rect.x0 + 1) / 2 + 2).max().unwrap_or(8);
        let rows: Vec<(i32, i32)> = self.wanted_rows.clone();
        let mut tries = Vec::new();
        for rise in 2..20 {
            for gap in 3..60 {
                tries.push((3 * rise + gap, rise, gap, 1));
                tries.push((3 * rise + gap + 2, rise, gap, -1));
            }
        }
        tries.sort_unstable();
        for (_, rise, gap, way) in tries {
            let line = tops.iter().map(|at| at.1).min().unwrap_or(first.1) - rise;
            let start = if way > 0 { first.0.max(end.0) + gap } else { first.0.min(end.0) - gap };
            let mut next = self.clone();
            let done = (|| {
                for at in &tops {
                    next.clear(rail, &[*at, (at.0, line)]).then_some(())?;
                }
                let far = start + way * step * (taps.len() as i32 - 1);
                let near = if way > 0 { first.0.min(end.0) } else { first.0.max(end.0) };
                next.clear(rail, &[(near, line), (far, line)]).then_some(())?;
                for at in &tops {
                    next.world.add_path(rail, &[*at, (at.0, line)]);
                }
                next.world.add_path(rail, &[(near, line), (far, line)]);
                let mut low = i32::MIN;
                let mut feet = Vec::new();
                for (index, tap) in taps.iter().enumerate() {
                    let drawn = &next.parts[tap.part].shapes[tap.shape];
                    let top = drawn.pins[tap.via].0;
                    let foot = drawn.pins[1 - tap.via].0;
                    let x = start + way * step * index as i32;
                    let at = (x - top.0, line + 2 - top.1);
                    let solids: Vec<Rect> = drawn.solids.iter().map(|rect| rect.shift(at)).collect();
                    solids.iter().all(|rect| next.world.solid_fits(*rect, None)).then_some(())?;
                    next.stand(tap.part, tap.shape, at);
                    next.world.add_path(rail, &[(x, line), (x, line + 2)]);
                    low = low.max(at.1 + foot.1 + 1);
                    feet.push((at.0 + foot.0, at.1 + foot.1));
                }
                let (left, right) = (feet.iter().map(|at| at.0).min()?, feet.iter().map(|at| at.0).max()?);
                next.clear(ground, &[(left, low), (right, low)]).then_some(())?;
                let block = Rect { x0: 2 * left - 5, y0: 2 * line + 1, x1: 2 * right + 2 * step - 4, y1: 2 * low + 7 };
                self.world.solid_fits(block, None).then_some(())?;
                rows.iter().all(|&(side, y)| side != way || y < line || y > low + 4).then_some(())?;
                for at in &feet {
                    next.world.add_path(ground, &[*at, (at.0, low)]);
                }
                if left != right {
                    next.world.add_path(ground, &[(left, low), (right, low)]);
                }
                next.plain_mark(ground, (left, low), DOWN)?;
                next.plain_mark(rail, (first.0, line), UP)
            })();
            if done.is_some() {
                *self = next;
                return true;
            }
        }
        false
    }

    pub(super) fn flag(&mut self, part: usize) -> bool {
        let Some(net) = self.parts[part].nets[0] else { return false };
        let Some(shape) = facing(&self.parts[part], net, DOWN) else { return false };
        let natural = if self.nets[net].kind == NetKind::Supply { UP } else { DOWN };
        let ends: Vec<Pt> = self
            .marks
            .iter()
            .filter(|mark| mark.net == net)
            .map(|mark| (mark, &self.nets[net].marks[mark.outward][mark.mark]))
            .filter(|(_, drawn)| drawn.symbol == dir_index(natural))
            .map(|(mark, drawn)| add(mark.at, drawn.path.last().copied().unwrap_or((0, 0))))
            .collect();
        let spots = (6..14).flat_map(|reach| ends.iter().flat_map(move |&end| [LEFT, RIGHT].map(|side| (end, add(end, times(side, reach))))));
        let found = spots.into_iter().find(|&(end, spot)| {
            self.clear(net, &[end, spot]) && self.parts[part].shapes[shape].solids.iter().all(|rect| self.world.solid_fits(rect.shift(spot), Some(net)))
        });
        let Some((end, spot)) = found else { return false };
        self.world.add_path(net, &[end, spot]);
        self.stand(part, shape, spot);
        true
    }

    fn plain_mark(&mut self, net: usize, at: Pt, outward: Pt) -> Option<()> {
        let mark = self.nets[net].marks[dir_index(outward)].iter().position(|mark| mark.path.is_empty())?;
        let extra = self.mark_extra(net, at, &self.nets[net].marks[dir_index(outward)][mark])?;
        self.keep(&extra);
        self.marks.push(Marked { net, at, outward: dir_index(outward), mark });
        Some(())
    }

    fn unstrapped(&mut self, chip: usize, rail: usize) {
        self.held_back.remove(&(chip, rail));
        let Some(placed) = self.placed.iter().find(|placed| placed.part == chip).cloned() else { return };
        for (net, outward, pins) in self.clusters(chip, placed.shape, placed.at) {
            if net != rail || outward != UP {
                continue;
            }
            for at in pins {
                self.rail_mark(net, at, outward);
            }
        }
    }

    fn fence(&mut self, chip: usize) {
        let Some(placed) = self.placed.iter().find(|placed| placed.part == chip) else { return };
        let held = &self.parts[chip];
        let open: Vec<Pt> = held.shapes[placed.shape].pins.iter().zip(&held.nets).filter(|(_, net)| net.is_none()).map(|((at, _), _)| add(placed.at, *at)).collect();
        for at in open {
            let spot = Rect::point(at);
            self.world.add_solid(Rect { x0: spot.x0 - 2, y0: spot.y0 - 1, x1: spot.x1 + 2, y1: spot.y1 + 1 });
        }
    }

    fn furnish(&mut self, members: &[usize]) {
        loop {
            let list = self.targets(members);
            if !list.into_iter().any(|(net, target, rung, tail)| self.unit(target, net, &rung, tail)) {
                return;
            }
        }
    }

    fn node(&mut self, net: usize, x: i32, rung: &Rung) -> Option<()> {
        let step = self.pitch(rung);
        let columns = rung.columns() as i32;
        let last = (x + step * (columns - 1), 0);
        self.world.add_path(net, &[(x, 0), last]);
        let mut held = Vec::new();
        for (index, tap) in rung.ups.iter().chain(&rung.downs).enumerate() {
            let column = if index < rung.ups.len() { index } else { index - rung.ups.len() } as i32;
            let (offset, outward) = self.parts[tap.part].shapes[tap.shape].pins[tap.via];
            let joint = (x + step * column, 0);
            let end = add(joint, times(back(outward), 2));
            let trial = self.trial(tap.part, tap.shape, (end.0 - offset.0, end.1 - offset.1))?;
            held.push(self.groups.len() + tap.via);
            self.settle(tap.part, trial, Vec::new());
            self.world.add_path(net, &[joint, end]);
        }
        for group in &held[1..] {
            self.join(held[0], *group);
        }
        if self.nets[net].named { self.end_label(net, (x, 0), LEFT) } else { Some(()) }
    }
}

fn node_of(parts: &[Part], nets: &[Net], members: &[usize]) -> Option<(usize, Rung)> {
    let probe = Island::new(parts, nets, BTreeSet::new());
    let signals: BTreeSet<usize> = members.iter().flat_map(|&part| parts[part].nets.iter().flatten().copied()).filter(|&net| !nets[net].tagged).collect();
    signals.into_iter().find_map(|net| {
        let mut rung = probe.rung(net, members);
        for &part in members {
            let (_, other) = probe.hub(part, net)?;
            let other = other?;
            if nets[other].kind == NetKind::Signal {
                let alone = members.iter().filter(|&&held| parts[held].nets.contains(&Some(other))).count() == 1;
                let (toward, list) = if rung.ups.is_empty() { (UP, &mut rung.ups) } else { (DOWN, &mut rung.downs) };
                if !alone {
                    return None;
                }
                list.push(probe.tap(part, net, toward)?);
            }
        }
        (rung.ups.len() + rung.downs.len() == members.len() && members.len() > 1).then_some((net, rung))
    })
}

fn wanted_rows(parts: &[Part], nets: &[Net], members: &[usize], placed: &Placed) -> Vec<(i32, i32)> {
    let anchor = placed.part;
    let shape = &parts[anchor].shapes[placed.shape];
    shape
        .pins
        .iter()
        .zip(&parts[anchor].nets)
        .filter(|((_, outward), net)| outward.1 == 0 && net.is_some_and(|net| !nets[net].tagged && members.iter().any(|&part| part != anchor && parts[part].nets.contains(&Some(net)))))
        .map(|((at, outward), _)| (outward.0, placed.at.1 + at.1))
        .collect()
}

pub(super) fn bench<'a>(parts: &'a [Part], nets: &'a [Net], members: &[usize], rows: &BTreeMap<usize, Rows>) -> Island<'a> {
    let pins = |part: usize| parts[part].nets.len();
    let anchor = members.iter().copied().filter(|&part| parts[part].role != Role::Small).max_by_key(|&part| {
        let chip = parts[part].role == Role::Chip;
        let large = (chip || parts[part].input) && pins(part) >= CHIP_PINS;
        (large, if large { pins(part) } else { 0 }, parts[part].input, chip, pins(part), std::cmp::Reverse(part))
    });
    let count = |net: usize| members.iter().flat_map(|&part| &parts[part].nets).filter(|held| **held == Some(net)).count();
    let mut labelled: BTreeSet<(usize, usize)> = members
        .iter()
        .flat_map(|&part| parts[part].nets.iter().enumerate().filter_map(move |(pin, net)| net.map(|net| (part, pin, net))))
        .filter(|&(_, _, net)| !nets[net].tagged && nets[net].named && count(net) == 1)
        .map(|(part, pin, _)| (part, pin))
        .collect();
    if let Some(port) = anchor.filter(|&part| parts[part].role == Role::Port) {
        for &chip in members.iter().filter(|&&part| parts[part].role == Role::Chip) {
            let shared = |net: &usize| nets[*net].named && !nets[*net].tagged && parts[port].nets.contains(&Some(*net)) && parts[chip].nets.contains(&Some(*net));
            labelled.extend([port, chip].into_iter().flat_map(|part| parts[part].nets.iter().enumerate().filter(|(_, net)| net.as_ref().is_some_and(shared)).map(move |(pin, _)| (part, pin))));
        }
    }
    let mut tries = 0;
    loop {
        let mut drawn = Island::new(parts, nets, labelled.clone());
        if let Some(chip) = anchor {
            drawn.labels_first = true;
            let mut straps: BTreeMap<usize, Rows> = BTreeMap::new();
            for &row in rows.get(&chip).into_iter().flatten() {
                straps.entry(row.0).or_default().push(row);
            }
            straps.retain(|rail, caps| caps.len() <= STRAPPED && caps.iter().all(|cap| cap.1 == caps[0].1) && parts[chip].shapes[0].pins.iter().zip(&parts[chip].nets).any(|((_, outward), net)| *outward == UP && *net == Some(*rail)));
            drawn.held_back = straps.keys().map(|rail| (chip, *rail)).collect();
            drawn.place_free(chip);
            drawn.fence(chip);
            drawn.wanted_rows = wanted_rows(parts, nets, members, &drawn.placed[0]);
            for (rail, caps) in &straps {
                if !drawn.strap(chip, caps) {
                    drawn.unstrapped(chip, *rail);
                }
            }
            drawn.furnish(members);
        }
        drawn.grow(members);
        for (chip, row) in rows.iter().filter(|(chip, _)| members.contains(chip)) {
            let left: Rows = row.iter().copied().filter(|(_, _, part)| !drawn.done.contains(part)).collect();
            for part in left.chunks(left.len().div_ceil(left.len().div_ceil(ROW).max(1)).max(1)) {
                drawn.row(part, Some(*chip));
            }
        }
        drawn.join_twins();
        drawn.join_loops();
        drawn.spell_wires();
        drawn.name_groups();
        tries += 1;
        if tries > 8 || drawn.crowded.iter().all(|pin| labelled.contains(pin)) {
            return drawn;
        }
        labelled.extend(drawn.crowded.iter().copied());
    }
}

pub(in crate::core::sch_tidy) fn draw_neat(parts: &[Part], nets: &[Net], within: &[usize]) -> Vec<Drawing> {
    let mut left = within.to_vec();
    let mut islands = Vec::new();
    while let Some((used, island)) = feeder(parts, nets, &left) {
        left.retain(|part| !used.contains(part));
        islands.push(island);
    }
    let flags: Vec<usize> = left.iter().copied().filter(|&part| parts[part].nets.len() == 1 && parts[part].role == Role::Small && parts[part].nets[0].is_some_and(|net| nets[net].kind != NetKind::Signal)).collect();
    left.retain(|part| !flags.contains(part));
    let (rows, loose) = spread_caps(parts, nets, &left);
    let capped: BTreeSet<usize> = rows.values().chain(loose.values()).flatten().map(|&(_, _, part)| part).collect();
    let rest: Vec<usize> = left.iter().copied().filter(|part| !capped.contains(part)).collect();
    let mut nodes: Option<Island> = None;
    for members in islands_of(parts, nets, &rest) {
        let Some((net, rung)) = node_of(parts, nets, &members) else {
            islands.push(bench(parts, nets, &members, &rows));
            continue;
        };
        if nodes.as_ref().and_then(Island::bounds).is_some_and(|held| (held.x1 - held.x0) / 2 > NODES_WIDE) {
            islands.extend(nodes.take());
        }
        let row = nodes.get_or_insert_with(|| Island::new(parts, nets, BTreeSet::new()));
        let edge = row.bounds().map(|held| held.x1.div_euclid(2) + 4);
        let own = {
            let mut alone = Island::new(parts, nets, BTreeSet::new());
            alone.node(net, 0, &rung).and_then(|()| alone.bounds()).map_or(0, |held| held.x0.div_euclid(2))
        };
        let mut next = row.clone();
        let found = next.node(net, edge.map_or(0, |edge| edge - own), &rung).map(|()| next);
        match found {
            Some(next) => *row = next,
            None => islands.push(bench(parts, nets, &members, &rows)),
        }
    }
    islands.extend(nodes.filter(|row| !row.placed.is_empty()).map(|mut row| {
        row.name_groups();
        row
    }));
    for row in loose.values() {
        let mut drawn = Island::new(parts, nets, BTreeSet::new());
        drawn.row(row, None);
        islands.push(drawn);
    }
    let spare: Vec<usize> = flags.into_iter().filter(|&flag| !islands.iter_mut().any(|island| island.flag(flag))).collect();
    islands.extend(islands_of(parts, nets, &spare).iter().map(|members| bench(parts, nets, members, &BTreeMap::new())));
    islands.into_iter().map(|island| island.drawing()).collect()
}
