use super::{Extra, Island, Marked, Net, NetKind, Part, Placed, Role, rails_only};
use crate::core::sch_tidy::world::{DOWN, LEFT, Pt, RIGHT, Rect, UP, add, dir_index};

const PITCH: i32 = 6;

struct Ends {
    shape: usize,
    input: usize,
    output: usize,
    ground: usize,
}

fn ends(part: &Part, nets: &[Net]) -> Option<Ends> {
    if part.role != Role::Chip {
        return None;
    }
    (0..part.shapes.len()).filter(|&shape| part.shapes[shape].penalty < 7).find_map(|shape| {
        let (mut input, mut output, mut ground) = (None, None, None);
        for ((_, outward), net) in part.shapes[shape].pins.iter().zip(&part.nets) {
            let Some(net) = *net else { continue };
            let (slot, kind) = match *outward {
                LEFT => (&mut input, NetKind::Supply),
                RIGHT => (&mut output, NetKind::Supply),
                DOWN => (&mut ground, NetKind::Ground),
                _ => return None,
            };
            if nets[net].kind != kind || slot.is_some_and(|held| held != net) {
                return None;
            }
            *slot = Some(net);
        }
        let (input, output, ground) = (input?, output?, ground?);
        (input != output).then_some(Ends { shape, input, output, ground })
    })
}

pub(in crate::core::sch_tidy) fn is_feeder(part: &Part, nets: &[Net]) -> bool {
    ends(part, nets).is_some()
}

impl Island<'_> {
    pub(super) fn stand(&mut self, part: usize, shape: usize, at: Pt) {
        let held = &self.parts[part];
        let drawn = &held.shapes[shape];
        let extra = Extra { solids: drawn.solids.iter().map(|rect| rect.shift(at)).collect(), pins: drawn.pins.iter().zip(&held.nets).map(|((offset, _), net)| (add(at, *offset), net.unwrap_or(usize::MAX))).collect(), wires: Vec::new() };
        self.keep(&extra);
        self.done.insert(part);
        self.placed.push(Placed { part, shape, at });
    }

    pub(super) fn rail_mark(&mut self, net: usize, at: Pt, outward: Pt) {
        let index = match self.choose_mark(net, at, outward, &Extra::default()) {
            Some((index, extra)) => {
                self.keep(&extra);
                index
            }
            None => 0,
        };
        self.marks.push(Marked { net, at, outward: dir_index(outward), mark: index });
    }
}

pub(super) fn extent(part: &Part, shape: usize) -> Rect {
    part.shapes[shape].solids.iter().copied().reduce(Rect::merge).unwrap_or(Rect::point((0, 0)))
}

pub(super) fn facing(part: &Part, net: usize, outward: Pt) -> Option<usize> {
    (0..part.shapes.len()).find(|&shape| part.shapes[shape].pins.iter().zip(&part.nets).any(|((_, points), held)| *held == Some(net) && *points == outward))
}

pub(super) fn feeder<'a>(parts: &'a [Part], nets: &'a [Net], within: &[usize]) -> Option<(Vec<usize>, Island<'a>)> {
    let (chip, ends) = within.iter().find_map(|&part| ends(&parts[part], nets).map(|ends| (part, ends)))?;
    let mut drawn = Island::new(parts, nets, Default::default());
    drawn.stand(chip, ends.shape, (0, 0));
    let pins: Vec<(Pt, Pt)> = parts[chip].shapes[ends.shape].pins.iter().zip(&parts[chip].nets).filter(|(_, net)| net.is_some()).map(|(pin, _)| *pin).collect();
    let of = |side: Pt| pins.iter().filter(|(_, outward)| *outward == side).map(|(at, _)| *at).collect::<Vec<_>>();
    let body = extent(&parts[chip], ends.shape);
    let mut used = vec![chip];
    let caps = |rail: usize| within.iter().copied().filter(move |&part| rails_only(&parts[part], nets) == Some((rail, ends.ground))).collect::<Vec<_>>();
    let flag = |rail: usize| within.iter().copied().find(|&part| parts[part].nets.len() == 1 && parts[part].role == Role::Small && parts[part].nets[0] == Some(rail));
    let mut low = of(DOWN).iter().map(|at| at.1).max()? + 1;
    let mut columns: Vec<(i32, Pt)> = Vec::new();
    let mut tops: Vec<(usize, i32, i32, Pt)> = Vec::new();
    for (rail, side) in [(ends.input, LEFT), (ends.output, RIGHT)] {
        let held = of(side);
        let level = held.iter().map(|at| at.1).min()?;
        let edge = held[0].0;
        let mut x = edge;
        let mut limit = if side == LEFT { body.x0.div_euclid(2).min(edge) } else { (body.x1 + 1).div_euclid(2).max(edge) };
        for cap in caps(rail) {
            let Some(shape) = facing(&parts[cap], rail, UP) else { continue };
            let own = extent(&parts[cap], shape);
            let top = parts[cap].shapes[shape].pins.iter().map(|(at, _)| at.1).min()?;
            let bottom = parts[cap].shapes[shape].pins.iter().map(|(at, _)| at.1).max()?;
            x = if side == LEFT { limit - 2 - (own.x1 + 1).div_euclid(2) } else { limit + 2 - own.x0.div_euclid(2) };
            limit = if side == LEFT { x + own.x0.div_euclid(2) } else { x + (own.x1 + 1).div_euclid(2) };
            drawn.stand(cap, shape, (x, level + 2 - top));
            drawn.world.add_path(rail, &[(x, level), (x, level + 2)]);
            columns.push((x, (x, level + 2 - top + bottom)));
            low = low.max(level + 2 - top + bottom + 1);
            used.push(cap);
        }
        if x == edge {
            x = edge + 4 * side.0;
        }
        tops.push((rail, x, level, side));
        drawn.world.add_path(rail, &[(edge, level), (x, level)]);
        for at in held.iter().filter(|at| at.1 != level) {
            let bend = edge + 2 * side.0;
            drawn.world.add_path(rail, &[*at, (bend, at.1), (bend, level)]);
        }
    }
    for at in of(DOWN) {
        drawn.world.add_path(ends.ground, &[at, (at.0, low)]);
    }
    let grounds: Vec<i32> = of(DOWN).iter().map(|at| at.0).chain(columns.iter().map(|(x, _)| *x)).collect();
    for (x, bottom) in &columns {
        drawn.world.add_path(ends.ground, &[*bottom, (*x, low)]);
    }
    let (first, last) = (*grounds.iter().min()?, *grounds.iter().max()?);
    if first != last {
        drawn.world.add_path(ends.ground, &[(first, low), (last, low)]);
    }
    let ground_at = of(DOWN)[0].0;
    for (rail, x, level, side) in tops {
        drawn.rail_mark(rail, (x, level), UP);
        if let Some(part) = flag(rail)
            && let Some(shape) = facing(&parts[part], rail, DOWN)
        {
            let own = extent(&parts[part], shape);
            let reach = if side == LEFT { drawn.bounds()?.x0.div_euclid(2).min(x) - (own.x1 + 1).div_euclid(2) } else { (drawn.bounds()?.x1 + 1).div_euclid(2).max(x) - own.x0.div_euclid(2) };
            let spot = if side == LEFT { reach.min(x - PITCH) } else { reach.max(x + PITCH) };
            drawn.world.add_path(rail, &[(x, level), (spot, level)]);
            drawn.stand(part, shape, (spot, level));
            used.push(part);
        }
    }
    drawn.rail_mark(ends.ground, (ground_at, low), DOWN);
    if let Some(part) = flag(ends.ground)
        && let Some(shape) = facing(&parts[part], ends.ground, DOWN)
    {
        let spot = drawn.placed.iter().filter(|placed| parts[placed.part].nets.len() == 1).map(|placed| placed.at.0).min().unwrap_or(first - PITCH).min(first - PITCH);
        drawn.world.add_path(ends.ground, &[(first, low), (spot, low)]);
        drawn.stand(part, shape, (spot, low));
        used.push(part);
    }
    Some((used, drawn))
}
