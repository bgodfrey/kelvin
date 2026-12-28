use std::collections::{BTreeMap, BTreeSet};

use super::{Drawing, Extra, Island, Marked, Net, NetKind, Pin, Placed, Pt, Rect, Role, add, back, cells_of, dir_index, distance, islands_of, rails_only, spread_caps, times};
use super::bench::bench;
use crate::core::sch_tidy::nets::Sheetwork;
use crate::core::sch_tidy::world::{DIRS, DOWN, LEFT, RIGHT, UP, World};

const RAIL_REACH: i32 = 14;
const WIRE_REACH: i32 = 70;
const CROSSINGS_SHOWN: usize = 4;

#[derive(Debug, Clone)]
pub(in crate::core::sch_tidy) enum Stop {
    Pin(usize, usize),
    At(Pt),
}

#[derive(Debug, Clone, Default)]
pub(in crate::core::sch_tidy) struct Given {
    pub seats: Vec<(usize, Pt)>,
    pub wires: Vec<Vec<Stop>>,
    pub kept: Vec<Vec<Stop>>,
    pub faults: Vec<String>,
    pub moved: Option<BTreeSet<usize>>,
}

fn spot(at: Pt) -> String {
    format!("[{},{}]", at.0, at.1)
}

fn vertical(outward: Pt) -> bool {
    outward.0 == 0
}

struct Desk<'a> {
    sheet: &'a Sheetwork,
    island: Island<'a>,
    bodies: Vec<(usize, Rect)>,
    faults: Vec<String>,
}

impl Desk<'_> {
    fn pin_name(&self, part: usize, index: usize) -> String {
        format!("{}.{}", self.sheet.unit_name(part), self.sheet.pin_number(part, index))
    }

    fn pin_at(&self, net: usize, at: Pt) -> String {
        self.island.pins.get(&net).into_iter().flatten().find(|pin| pin.at == at).map_or_else(|| spot(at), |pin| self.pin_name(pin.part, pin.index))
    }

    fn seat(&mut self, part: usize, at: Pt) {
        let held = &self.island.parts[part];
        let drawn = &held.shapes[0];
        let hard: Vec<Rect> = drawn.solids[..drawn.texts].iter().map(|rect| rect.shift(at)).collect();
        let name = self.sheet.unit_name(part);
        if let Some((other, _)) = self.bodies.iter().find(|(_, rect)| hard.iter().any(|own| own.overlaps(*rect))) {
            self.faults.push(format!("{name} at {} lies on {}, so it was placed elsewhere: move one of them", spot(at), self.sheet.unit_name(*other)));
            return;
        }
        let taken = drawn.pins.iter().zip(&held.nets).find_map(|((offset, _), net)| {
            let cell = add(at, *offset);
            self.island.world.pins.get(&cell).filter(|other| net.is_none_or(|net| **other != net)).map(|_| cell)
        });
        if let Some(cell) = taken {
            self.faults.push(format!("{name} at {} puts a pin on another net's pin at {}, so it was placed elsewhere", spot(at), spot(cell)));
            return;
        }
        for rect in hard {
            self.island.world.add_solid(rect);
            self.bodies.push((part, rect));
        }
        for (index, ((offset, outward), net)) in drawn.pins.iter().zip(&held.nets).enumerate() {
            let cell = add(at, *offset);
            let group = self.island.groups.len();
            self.island.groups.push(group);
            self.island.world.pins.insert(cell, net.unwrap_or(usize::MAX));
            if let Some(net) = net {
                self.island.pins.entry(*net).or_default().push(Pin { part, index, at: cell, outward: *outward, group });
            }
        }
        self.island.done.insert(part);
        self.island.placed.push(Placed { part, shape: 0, at });
    }

    fn step(&self, net: usize, path: &[Pt]) -> Result<(), String> {
        let world = &self.island.world;
        let cells = cells_of(path);
        let last = cells.len() - 1;
        for (index, &cell) in cells.iter().enumerate() {
            if let Some(&other) = world.pins.get(&cell).filter(|other| **other != net) {
                let owner = if other == usize::MAX { format!("the unused pin at {}", spot(cell)) } else { self.pin_at(other, cell) };
                return Err(format!("runs over {owner}"));
            }
            let through = (index > 0 && index < last).then(|| (crate::core::sch_tidy::world::sub(cell, cells[index - 1]), crate::core::sch_tidy::world::sub(cells[index + 1], cell))).filter(|(one, two)| one == two).map(|(one, _)| 0b1111 & !(1u8 << dir_index(one) | 1u8 << dir_index(back(one))));
            if let Some(other) = world.nets_at(cell).into_iter().find(|&other| other != net && Some(world.mask(cell, other)) != through) {
                return Err(format!("touches the wire of {} at {}", self.sheet.net_name(other), spot(cell)));
            }
            if index < last {
                let half = add(cell, cells[index + 1]);
                if let Some((part, _)) = self.bodies.iter().find(|(_, rect)| rect.holds(half) || (index + 1 < last && rect.holds(times(cells[index + 1], 2)))) {
                    return Err(format!("runs through {} at {}", self.sheet.unit_name(*part), spot(cells[index + 1])));
                }
            }
        }
        Ok(())
    }

    fn corners(&self, net: usize, stops: &[Pt]) -> Result<Vec<Pt>, String> {
        let mut path = vec![stops[0]];
        for pair in stops.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a == b {
                continue;
            }
            if a.0 == b.0 || a.1 == b.1 {
                self.step(net, &[a, b])?;
                path.push(b);
                continue;
            }
            let bends = [(b.0, a.1), (a.0, b.1)].map(|corner| (corner, self.step(net, &[a, corner, b])));
            match bends {
                [(corner, Ok(())), _] | [_, (corner, Ok(()))] => path.extend([corner, b]),
                [(_, Err(why)), _] => return Err(why),
            }
        }
        Ok(path)
    }

    fn keep_wires(&mut self, wires: &[Vec<Stop>]) {
        let said = self.faults.len();
        self.wires(wires);
        self.faults.truncate(said);
    }

    fn wires(&mut self, wires: &[Vec<Stop>]) {
        let mut waiting: Vec<&Vec<Stop>> = wires.iter().collect();
        while !waiting.is_empty() {
            let count = waiting.len();
            waiting.retain(|wire| !self.wire(wire));
            if waiting.len() == count {
                break;
            }
        }
        for wire in waiting {
            self.faults.push(format!("the wire {} touches no pin and no other wire, so it was left out", self.told(wire)));
        }
    }

    fn told(&self, wire: &[Stop]) -> String {
        let one = |stop: Option<&Stop>| match stop {
            Some(&Stop::Pin(part, index)) => self.pin_name(part, index),
            Some(&Stop::At(at)) => spot(at),
            None => String::new(),
        };
        format!("{} to {}", one(wire.first()), one(wire.last()))
    }

    fn wire(&mut self, wire: &[Stop]) -> bool {
        let mut nets: BTreeSet<usize> = BTreeSet::new();
        let mut stops = Vec::new();
        for stop in wire {
            match *stop {
                Stop::At(at) => stops.push(at),
                Stop::Pin(part, index) => {
                    let Some(placed) = self.island.placed.iter().find(|placed| placed.part == part) else {
                        self.faults.push(format!("the wire {} was left out: {} is not where you put it", self.told(wire), self.sheet.unit_name(part)));
                        return true;
                    };
                    stops.push(add(placed.at, self.island.parts[part].shapes[0].pins[index].0));
                    match self.island.parts[part].nets[index] {
                        Some(net) => {
                            nets.insert(net);
                        }
                        None => {
                            self.faults.push(format!("the wire {} was left out: {} is in no net", self.told(wire), self.pin_name(part, index)));
                            return true;
                        }
                    }
                }
            }
        }
        if nets.is_empty() {
            let touched: Vec<usize> = stops.iter().flat_map(|at| self.island.world.pins.get(at).copied().into_iter().chain(self.island.world.nets_at(*at))).filter(|net| *net != usize::MAX).collect();
            let Some(&net) = touched.first() else { return false };
            nets.insert(net);
        }
        if nets.len() > 1 {
            let names: Vec<&str> = nets.iter().map(|&net| self.sheet.net_name(net)).collect();
            self.faults.push(format!("the wire {} was left out: it would join {}", self.told(wire), names.join(" and ")));
            return true;
        }
        let net = *nets.first().unwrap_or(&0);
        match self.corners(net, &stops) {
            Ok(path) => self.island.world.add_path(net, &path),
            Err(why) => self.faults.push(format!("the wire {} was left out: it {why}", self.told(wire))),
        }
        true
    }

    fn regroup(&mut self, net: usize) {
        let pins: Vec<(Pt, usize)> = self.island.pins.get(&net).into_iter().flatten().map(|pin| (pin.at, pin.group)).collect();
        for (index, &(at, group)) in pins.iter().enumerate() {
            let cells = self.island.connected(net, &[at]);
            for &(other, held) in &pins[index + 1..] {
                if cells.contains(&other) {
                    self.island.join(group, held);
                }
            }
        }
    }

    fn free_ends(&self, net: usize) -> Vec<(Pt, Pt)> {
        let world = &self.island.world;
        world
            .wire_cells(net)
            .into_iter()
            .filter(|cell| !world.pins.contains_key(cell))
            .filter_map(|cell| {
                let mask = world.mask(cell, net);
                (mask.count_ones() == 1).then(|| (cell, back(DIRS[mask.trailing_zeros() as usize])))
            })
            .collect()
    }

    fn stub(&self, net: usize, end: Pt, outward: Pt) -> Vec<Pt> {
        let mut path = vec![end];
        let (mut at, mut from) = (end, outward);
        loop {
            let mask = self.island.world.mask(at, net) & !(1u8 << dir_index(from));
            if at != end && (self.island.world.pins.contains_key(&at) || mask.count_ones() != 1) {
                return path;
            }
            let step = DIRS[mask.trailing_zeros() as usize];
            at = add(at, step);
            from = back(step);
            path.push(at);
        }
    }

    fn drop_old_stubs(&mut self, net: usize, kept: &BTreeSet<Pt>) {
        for (end, outward) in self.free_ends(net).into_iter().filter(|(end, _)| kept.contains(end)) {
            let path = self.stub(net, end, outward);
            self.island.world.cut_path(net, &path);
            let left = self.island.connected(net, &path[path.len() - 1..]);
            if self.island.riding_mark(net, &left).is_none() {
                self.island.world.add_path(net, &path);
            }
        }
    }

    fn trim(&mut self, net: usize) {
        for (end, outward) in self.free_ends(net) {
            let path = self.stub(net, end, outward);
            self.island.world.cut_path(net, &path);
            self.faults.push(format!("a wire of {} ended in the air at {} and was cut back", self.sheet.net_name(net), spot(end)));
        }
    }

    fn join_rails(&mut self, net: usize) {
        loop {
            let pins = self.island.pins.get(&net).cloned().unwrap_or_default();
            let mut near: Vec<(i32, usize, usize)> = Vec::new();
            for (one, a) in pins.iter().enumerate() {
                for (two, b) in pins.iter().enumerate().skip(one + 1) {
                    let level = a.at.1 == b.at.1;
                    let facing = a.outward == back(b.outward);
                    let suits = if level { vertical(a.outward) && a.outward == b.outward || !vertical(a.outward) && facing } else { a.at.0 == b.at.0 && vertical(a.outward) && facing };
                    let length = distance(a.at, b.at);
                    if suits && length > 0 && length <= RAIL_REACH && self.island.root(a.group) != self.island.root(b.group) {
                        near.push((length, one, two));
                    }
                }
            }
            near.sort_unstable();
            let next = near.into_iter().map(|(_, one, two)| [pins[one].at, pins[two].at]).find(|path| self.step(net, path).is_ok() && self.island.clear(net, path));
            let Some(path) = next else { return };
            self.island.world.add_path(net, &path);
            self.regroup(net);
        }
    }

    fn shortest(&self, net: usize, world: &World) -> Option<(i32, Vec<Pt>)> {
        let pins = &self.island.pins[&net];
        let roots: BTreeSet<usize> = pins.iter().map(|pin| self.island.root(pin.group)).collect();
        if roots.len() < 2 {
            return None;
        }
        let all = self.island.goals(net);
        roots
            .into_iter()
            .filter_map(|root| {
                let held: Vec<&Pin> = pins.iter().filter(|pin| self.island.root(pin.group) == root).collect();
                let own = self.island.connected(net, &held.iter().map(|pin| pin.at).collect::<Vec<Pt>>());
                let mut goals = all.clone();
                let beyond: Vec<Pt> = pins.iter().filter(|pin| held.iter().any(|own| Island::passed_through(own, pin))).map(|pin| pin.at).collect();
                let beyond = if beyond.is_empty() { BTreeSet::new() } else { self.island.connected(net, &beyond) };
                goals.retain(|cell, _| !own.contains(cell) && !beyond.contains(cell));
                held.into_iter().filter_map(|pin| world.route(net, pin.at, pin.outward, &goals, &Extra::default(), WIRE_REACH)).map(|(path, price)| (price, path)).min()
            })
            .min()
    }

    fn join_signals(&mut self, active: &[usize], bare: &mut World) {
        let nets: Vec<usize> = active.iter().copied().filter(|&net| !self.island.nets[net].tagged).collect();
        for worded in [true, false] {
            let find = |desk: &Self, bare: &World, net: usize| desk.shortest(net, if worded { &desk.island.world } else { bare });
            let mut waiting: BTreeSet<(i32, usize)> = nets.iter().filter_map(|&net| find(self, bare, net).map(|(price, _)| (price, net))).collect();
            while let Some((price, net)) = waiting.pop_first() {
                let Some((now, path)) = find(self, bare, net) else { continue };
                if now > price {
                    waiting.insert((now, net));
                    continue;
                }
                self.island.world.add_path(net, &path);
                bare.add_path(net, &path);
                self.regroup(net);
                waiting.extend(find(self, bare, net).map(|(next, _)| (next, net)));
            }
        }
    }

    fn mark(&mut self, net: usize, at: Pt, outward: Pt, natural: Option<Pt>) -> bool {
        let island = &mut self.island;
        let marks = &island.nets[net].marks[dir_index(outward)];
        let found = marks.iter().enumerate().filter(|(_, mark)| natural.is_none_or(|natural| mark.symbol == dir_index(natural))).find_map(|(index, mark)| Some((index, island.mark_extra(net, at, mark)?)));
        let Some((index, extra)) = found else { return false };
        island.keep(&extra);
        island.marks.push(Marked { net, at, outward: dir_index(outward), mark: index });
        island.named_at.insert(at);
        true
    }

    fn plain(&mut self, net: usize, at: Pt, outward: Pt) -> bool {
        let island = &mut self.island;
        let bare = island.nets[net].marks[dir_index(outward)].iter().position(|mark| mark.path.is_empty()).and_then(|index| Some((index, island.mark_extra(net, at, &island.nets[net].marks[dir_index(outward)][index])?)));
        let Some((index, extra)) = bare else { return false };
        island.keep(&extra);
        island.marks.push(Marked { net, at, outward: dir_index(outward), mark: index });
        island.named_at.insert(at);
        true
    }

    fn name_ends(&mut self, net: usize) {
        for (end, outward) in self.free_ends(net) {
            let natural = match self.island.nets[net].kind {
                NetKind::Supply => UP,
                NetKind::Ground => DOWN,
                NetKind::Signal => outward,
            };
            if !self.plain(net, end, natural) && !self.mark(net, end, outward, None) {
                self.island.marks.push(self.island.tight_mark(net, end, outward));
                self.island.named_at.insert(end);
                self.faults.push(format!("{} has no clear room for its name at {}", self.sheet.net_name(net), spot(end)));
            }
        }
    }

    fn name_rails(&mut self, net: usize) {
        let natural = if self.island.nets[net].kind == NetKind::Ground { DOWN } else { UP };
        let mut groups: BTreeMap<usize, Vec<Pt>> = BTreeMap::new();
        for pin in self.island.pins.get(&net).into_iter().flatten() {
            groups.entry(self.island.root(pin.group)).or_default().push(pin.at);
        }
        for starts in groups.into_values() {
            let mut cells: Vec<Pt> = self.island.connected(net, &starts).into_iter().collect();
            if cells.iter().any(|cell| self.island.named_at.contains(cell)) || starts.iter().all(|at| self.island.world.mask(*at, net) == 0) {
                continue;
            }
            cells.sort_by_key(|cell| (-cell.1 * natural.1, cell.0));
            let sides = [natural, LEFT, RIGHT, back(natural)];
            let found = sides.iter().find_map(|&side| cells.iter().copied().find(|&cell| {
                let toward = 1u8 << dir_index(side);
                self.island.world.mask(cell, net) & toward == 0 && self.island.nets[net].marks[dir_index(side)].iter().any(|mark| mark.symbol == dir_index(natural) && self.island.mark_extra(net, cell, mark).is_some())
            }).map(|cell| (cell, side)));
            match found {
                Some((cell, side)) => {
                    self.mark(net, cell, side, Some(natural));
                }
                None => {
                    self.island.marks.push(self.island.tight_mark(net, cells[0], natural));
                    self.faults.push(format!("{} has no clear room for its symbol near {}", self.sheet.net_name(net), spot(cells[0])));
                }
            }
        }
    }

    fn name_pins(&mut self) {
        for placed in self.island.placed.clone() {
            for (net, outward, mut pins) in self.island.clusters(placed.part, placed.shape, placed.at) {
                pins.retain(|at| self.island.world.mask(*at, net) == 0);
                if pins.is_empty() {
                    continue;
                }
                let (mut extra, mut marked) = (Extra::default(), Vec::new());
                if self.island.mark_cluster(net, outward, &pins, &mut extra, &mut marked).is_none() {
                    for pin in pins.chunks(1) {
                        if self.island.mark_cluster(net, outward, pin, &mut extra, &mut marked).is_none() {
                            marked.push(self.island.tight_mark(net, pin[0], outward));
                            self.faults.push(format!("{} has no clear room for its symbol at {}", self.sheet.net_name(net), self.pin_at(net, pin[0])));
                        }
                    }
                }
                self.island.keep(&extra);
                self.island.marks.extend(marked);
            }
        }
    }

    fn tell_labels(&mut self, active: &[usize]) {
        for (&net, pins) in self.island.pins.iter().filter(|(net, _)| active.contains(net)) {
            let mut roots: BTreeMap<usize, &Pin> = BTreeMap::new();
            let entered: BTreeSet<usize> = pins.iter().filter(|pin| pins.iter().any(|other| other.outward == RIGHT && Island::passed_through(other, pin))).map(|pin| self.island.root(pin.group)).collect();
            for pin in pins.iter().filter(|pin| !entered.contains(&self.island.root(pin.group))) {
                roots.entry(self.island.root(pin.group)).or_insert(pin);
            }
            if self.island.nets[net].tagged || roots.len() < 2 {
                continue;
            }
            let ends: Vec<String> = roots.values().map(|pin| self.pin_name(pin.part, pin.index)).collect();
            self.faults.push(format!("{} is joined by labels, not a wire, between {}: no clear path", self.sheet.net_name(net), ends.join(" and ")));
        }
        let cells: BTreeSet<Pt> = self.island.world.edges.keys().map(|(at, _)| *at).filter(|at| Some(self.island.world.nets_at(*at)).is_some_and(|nets| nets.len() > 1 && nets.iter().any(|net| active.contains(net)))).collect();
        if !cells.is_empty() {
            let shown: Vec<String> = cells.iter().take(CROSSINGS_SHOWN).map(|at| spot(*at)).collect();
            self.faults.push(format!("{} wire crossings, at {}", cells.len(), shown.join(" ")));
        }
    }
}

pub(in crate::core::sch_tidy) fn draw_given(sheet: &Sheetwork, nets: &[Net], within: &[usize], given: &Given) -> (Vec<Drawing>, Vec<String>) {
    let parts = &sheet.parts;
    let mut nets = nets.to_vec();
    for net in &mut nets {
        net.tagged = net.kind != NetKind::Signal;
    }
    let mut desk = Desk { sheet, island: Island::new(parts, &nets, BTreeSet::new()), bodies: Vec::new(), faults: given.faults.clone() };
    for &(part, at) in &given.seats {
        desk.seat(part, at);
    }
    desk.wires(&given.wires);
    desk.keep_wires(&given.kept);
    let held: Vec<usize> = desk.island.pins.keys().copied().collect();
    for &net in &held {
        desk.regroup(net);
        if !nets[net].tagged && !nets[net].named {
            desk.trim(net);
        }
    }
    let mut bare = desk.island.world.clone();
    for placed in &desk.island.placed {
        let shape = &parts[placed.part].shapes[placed.shape];
        for rect in &shape.solids[shape.texts..] {
            desk.island.world.add_solid(rect.shift(placed.at));
        }
        for ((offset, outward), net) in shape.pins.iter().zip(&parts[placed.part].nets) {
            let cell = add(placed.at, *offset);
            if let Some(net) = net.filter(|&net| nets[net].tagged && desk.island.world.mask(cell, net) == 0) {
                for world in [&mut desk.island.world, &mut bare] {
                    world.reserve(add(cell, *outward), net);
                    world.reserve(add(cell, times(*outward, 2)), net);
                }
            }
        }
    }
    let active: Vec<usize> = held.iter().copied().filter(|net| given.moved.as_ref().is_none_or(|moved| moved.contains(net))).collect();
    for &net in active.iter().filter(|&&net| nets[net].tagged) {
        desk.join_rails(net);
    }
    bare = { let mut next = bare; for (&(a, b), &net) in &desk.island.world.edges { next.add_path(net, &[a, b]); } next };
    desk.join_signals(&active, &mut bare);
    desk.island.join_loops();
    for &net in &active {
        desk.regroup(net);
    }
    desk.tell_labels(&active);
    let old_ends: BTreeSet<Pt> = given.kept.iter().flatten().filter_map(|stop| match stop { Stop::At(at) => Some(*at), Stop::Pin(..) => None }).collect();
    for &net in held.iter().filter(|&&net| !nets[net].tagged) {
        desk.drop_old_stubs(net, &old_ends);
    }
    for &net in &held {
        desk.name_ends(net);
    }
    for &net in held.iter().filter(|&&net| nets[net].tagged) {
        desk.name_rails(net);
    }
    desk.name_pins();

    let left: Vec<usize> = within.iter().copied().filter(|part| !desk.island.done.contains(part)).collect();
    let flags: Vec<usize> = left.iter().copied().filter(|&part| parts[part].nets.len() == 1 && parts[part].role == Role::Small && parts[part].nets[0].is_some_and(|net| nets[net].kind != NetKind::Signal)).collect();
    let (capped, rest): (Vec<usize>, Vec<usize>) = left.iter().copied().filter(|part| !flags.contains(part)).partition(|&part| rails_only(&parts[part], &nets).is_some());
    if !rest.is_empty() {
        desk.island.grow(&rest);
    }
    for row in spread_caps(parts, &nets, &capped).1.values() {
        desk.island.row(row, None);
    }
    desk.island.name_groups();
    for &net in &active {
        let pins: Vec<&Pin> = desk.island.pins.get(&net).into_iter().flatten().filter(|pin| desk.island.crowded.contains(&(pin.part, pin.index))).collect();
        let fits = |one: &Pin| pins.iter().any(|other| other.at.1 == one.at.1 && (other.at.0 - one.at.0).abs() >= desk.island.spelled(net));
        if let Some(first) = pins.first().filter(|_| !pins.iter().any(|pin| fits(pin))) {
            desk.faults.push(format!("the net name at {} is squeezed: give it {} units of free wire", desk.pin_name(first.part, first.index), desk.island.spelled(net) + 1));
        }
    }
    let spare: Vec<usize> = flags.into_iter().filter(|&flag| !desk.island.flag(flag)).collect();
    let mut drawings = vec![desk.island.drawing()];
    drawings.extend(islands_of(parts, &nets, &spare).iter().map(|members| bench(parts, &nets, members, &BTreeMap::new()).drawing()));
    (drawings, desk.faults)
}
