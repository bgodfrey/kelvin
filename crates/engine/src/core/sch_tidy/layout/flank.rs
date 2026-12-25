use std::collections::BTreeMap;

use super::{Island, NetKind, Part, Role, Rows};
use crate::core::sch_tidy::world::{LEFT, Pt, RIGHT, Rect, UP};

pub(super) type Flanks = BTreeMap<(usize, bool), Vec<usize>>;

impl Island<'_> {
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

pub(super) fn flanks(parts: &[Part], nets: &[super::Net], rows: &mut BTreeMap<usize, Rows>) -> Flanks {
    let mut flanks = Flanks::new();
    let feeders: Vec<(usize, usize)> = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| part.role == Role::Port && part.nets.iter().flatten().all(|&net| nets[net].tagged && nets[net].kind != NetKind::Signal))
        .filter_map(|(index, part)| part.nets.iter().flatten().copied().find(|&net| nets[net].kind == NetKind::Supply).map(|rail| (index, rail)))
        .collect();
    for &(feeder, rail) in &feeders {
        let Some(chip) = parts.iter().position(|part| part.role == Role::Chip && part.nets.contains(&Some(rail))) else { continue };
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
