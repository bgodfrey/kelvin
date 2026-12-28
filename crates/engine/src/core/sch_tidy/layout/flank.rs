use std::collections::{BTreeMap, BTreeSet};

use super::{Extra, Island, Marked, NetKind, Part, Pin, REACH, Role, Rows};
use crate::core::sch_tidy::world::{LEFT, Pt, RIGHT, Rect, UP, add, back, dir_index, distance, times};

const TWIN_REACH: i32 = 4;
const LOOP_REACH: i32 = 14;

pub(super) type Flanks = BTreeMap<(usize, bool), Vec<usize>>;

impl Island<'_> {
    pub(super) fn join_twins(&mut self) {
        let nets: Vec<usize> = self.pins.keys().copied().filter(|&net| !self.nets[net].tagged).collect();
        for net in nets {
            let pins: Vec<(usize, Pt, Pt, usize)> = self.pins[&net].iter().map(|pin| (pin.part, pin.at, pin.outward, pin.group)).collect();
            for (index, &(part, at, outward, group)) in pins.iter().enumerate() {
                let twin = pins[index + 1..].iter().find(|&&(other, spot, side, held)| other == part && side == outward && distance(at, spot) <= TWIN_REACH && self.root(group) != self.root(held));
                let Some(&(_, spot, _, held)) = twin else { continue };
                let goals = BTreeMap::from([(spot, Some(outward))]);
                if let Some((path, _)) = self.world.route(net, at, outward, &goals, &Extra::default(), REACH) {
                    self.world.add_path(net, &path);
                    self.join(group, held);
                }
            }
        }
    }

    pub(super) fn tight_mark(&self, net: usize, at: Pt, outward: Pt) -> Marked {
        let outward = dir_index(outward);
        Marked { net, at, outward, mark: self.nets[net].marks[outward].iter().position(|mark| mark.path.is_empty()).unwrap_or(0) }
    }

    pub(super) fn passed_through(one: &Pin, other: &Pin) -> bool {
        one.part == other.part && Self::facing((one.at, one.outward), (other.at, other.outward))
    }

    pub(super) fn facing(one: (Pt, Pt), other: (Pt, Pt)) -> bool {
        one.0.1 == other.0.1 && one.1.1 == 0 && one.1 == back(other.1)
    }

    pub(super) fn riding_mark(&self, net: usize, cells: &BTreeSet<Pt>) -> Option<Marked> {
        let outward = dir_index(RIGHT);
        let mark = self.nets[net].marks[outward].iter().position(|mark| mark.path.is_empty())?;
        let text = *self.nets[net].marks[outward][mark].solids.first().filter(|text| text.y1 <= 1)?;
        let reach = (text.x1 + 1).div_euclid(2);
        let (rightward, leftward, upward) = (1u8 << outward, 1u8 << dir_index(LEFT), 1u8 << dir_index(UP));
        let run = |from: Pt, step: Pt, way: u8| (0..).take_while(|&count| self.world.mask(add(from, times(step, count)), net) & way != 0).count() as i32;
        cells
            .iter()
            .filter(|&&at| (0..=reach).all(|count| {
                let mask = self.world.mask((at.0 + count, at.1), net);
                (count == reach || mask & rightward != 0) && (count == 0 || mask & upward == 0)
            }))
            .filter(|&&at| self.world.text_fits(text.shift(at), net))
            .max_by_key(|&&at| (run(at, LEFT, leftward).min(run(at, RIGHT, rightward) - reach), -at.1, -at.0))
            .map(|&at| Marked { net, at, outward, mark })
    }

    pub(super) fn loop_path(&self, net: usize, one: &Pin, other: &Pin) -> Option<(i32, Vec<Pt>)> {
        if one.outward.1 != 0 || other.outward.1 != 0 {
            return None;
        }
        let (top, bottom) = (one.at.1.min(other.at.1), one.at.1.max(other.at.1));
        let levels = (2..=LOOP_REACH).flat_map(|away| [top - away, bottom + away]);
        levels
            .flat_map(|level| [2, 1, 3].map(|out| (level, out)))
            .filter_map(|(level, out)| {
                let (a, b) = (add(one.at, times(one.outward, out)), add(other.at, times(other.outward, out)));
                let path = vec![one.at, a, (a.0, level), (b.0, level), b, other.at];
                self.clear(net, &path).then(|| (path.windows(2).map(|ends| distance(ends[0], ends[1])).sum(), path))
            })
            .min()
    }

    pub(super) fn join_loops(&mut self) {
        let nets: Vec<usize> = self.pins.keys().copied().filter(|&net| !self.nets[net].tagged).collect();
        for net in nets {
            let pins = self.pins[&net].clone();
            for (index, one) in pins.iter().enumerate() {
                for other in pins[index + 1..].iter().filter(|other| other.part == one.part && !Self::passed_through(one, other)) {
                    if self.root(one.group) != self.root(other.group)
                        && let Some((_, path)) = self.loop_path(net, one, other)
                    {
                        self.world.add_path(net, &path);
                        self.join(one.group, other.group);
                    }
                }
            }
        }
    }

    pub(super) fn flank(&mut self, chip: usize, parts: &[usize], rightward: bool) {
        for &part in parts {
            let Some(level) = self.placed.iter().find(|placed| placed.part == chip).map(|placed| placed.at.1) else { return };
            let held = &self.parts[part];
            let facing: Pt = if rightward { LEFT } else { RIGHT };
            let shape = (0..held.shapes.len())
                .min_by_key(|&shape| {
                    let drawn = &held.shapes[shape];
                    let wrong = drawn.pins.iter().zip(&held.nets).filter(|((_, points), net)| {
                        if held.role == Role::Port { *points != facing } else { net.is_some_and(|net| self.nets[net].kind == NetKind::Supply) && *points != UP }
                    }).count();
                    (wrong, drawn.penalty, shape)
                })
                .unwrap_or(0);
            let own = held.shapes[shape].solids.iter().copied().reduce(Rect::merge).unwrap_or(Rect::point((0, 0)));
            let around = self.bounds().unwrap_or(Rect::point((0, 0)));
            let found = (0..200).find_map(|gap| {
                let x = if rightward { around.x1.div_euclid(2) - own.x0.div_euclid(2) + 3 + gap } else { around.x0.div_euclid(2) - own.x1.div_euclid(2) - 3 - gap };
                self.trial(part, shape, (x, level))
            });
            match found {
                Some(trial) => self.settle(part, trial, Vec::new()),
                None => self.place_free(part),
            }
        }
    }
}

pub(super) fn flanks(parts: &[Part], nets: &[super::Net], within: &[usize], rows: &mut BTreeMap<usize, Rows>) -> Flanks {
    let mut flanks = Flanks::new();
    let feeders: Vec<(usize, usize)> = within
        .iter()
        .map(|&index| (index, &parts[index]))
        .filter(|(_, part)| part.role == Role::Port && part.nets.iter().flatten().all(|&net| nets[net].tagged && nets[net].kind != NetKind::Signal))
        .filter_map(|(index, part)| part.nets.iter().flatten().copied().find(|&net| nets[net].kind == NetKind::Supply).map(|rail| (index, rail)))
        .collect();
    for &(feeder, rail) in &feeders {
        let Some(chip) = within.iter().copied().find(|&part| parts[part].role == Role::Chip && parts[part].nets.contains(&Some(rail))) else { continue };
        let side = (chip, nets[rail].driven);
        for row in rows.values_mut() {
            let (near, far): (Rows, Rows) = row.iter().copied().partition(|&(supply, _, _)| supply == rail);
            *row = far;
            flanks.entry(side).or_default().extend(near.iter().map(|&(_, _, part)| part));
        }
        flanks.entry(side).or_default().push(feeder);
    }
    flanks
}
