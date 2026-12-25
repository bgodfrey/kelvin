use super::gate::Spot;
use super::grid::WAYS;
use super::seek::{Field, Shunned};

const TALLEST: i32 = 3_000_000;

#[derive(Clone, Copy)]
struct Bump {
    slant: i32,
    out: i32,
    top: i32,
}

impl Bump {
    fn legs(&self) -> [(usize, i32); 7] {
        [(1, self.slant), (2, self.out), (1, self.slant), (0, self.top), (7, self.slant), (6, self.out), (7, self.slant)]
    }

    fn spots(&self, field: &Field, from: Spot, side: usize, avoid: &[Shunned]) -> Option<Vec<Spot>> {
        let grid = &field.world.grid;
        let mut spots = Vec::new();
        let mut at = from.cell as usize;
        for (turn, steps) in self.legs() {
            let way = (usize::from(from.way) + if side == 0 { turn } else { 8 - turn }) % 8;
            for _ in 0..steps {
                at = grid.ahead(at, way, 1).filter(|&cell| field.is_open(from.layer.into(), cell) && !avoid.iter().any(|shunned| shunned.holds(from.layer.into(), grid.at(cell))))?;
            }
            if steps > 0 {
                spots.push(Spot { cell: at as u32, way: way as u8, ..from });
            }
        }
        Some(spots)
    }

    fn gain(&self, field: &Field, way: u8) -> f64 {
        let step = |way: usize| f64::from(field.world.grid.step) * f64::from(WAYS[way].0.abs() + WAYS[way].1.abs()).sqrt();
        let long: f64 = self.legs().into_iter().map(|(turn, steps)| f64::from(steps) * step((usize::from(way) + turn) % 8)).sum();
        long - f64::from(self.ahead(way)) * step(way.into())
    }

    fn ahead(&self, way: u8) -> i32 {
        self.top + if way.is_multiple_of(2) { 4 * self.slant } else { 2 * self.slant }
    }
}

fn run(spots: &[Spot], from: usize) -> usize {
    let first = spots[from];
    spots[from + 1..].iter().take_while(|spot| (spot.layer, spot.way) == (first.layer, first.way)).count()
}

pub(super) fn stretch(field: &Field, spots: &[Spot], (mut missing, straight): (f64, f64), avoid: &[Shunned]) -> Option<Vec<Spot>> {
    let mut folded = Vec::new();
    let mut from = 0;
    let mut found = false;
    let kept = (straight / f64::from(field.world.grid.step)) as usize;
    while from < spots.len() {
        folded.push(spots[from]);
        let layer = usize::from(spots[from].layer);
        let slant = field.world.style.pitch(layer) / field.world.grid.step + 1;
        let tallest = TALLEST / field.world.grid.step;
        let room = run(spots, from);
        let shape = |out: i32| Bump { slant, out, top: 2 * slant };
        let ahead = shape(0).ahead(spots[from].way) as usize;
        let fitting = |out: i32| {
            let bump = shape(out);
            let gain = bump.gain(field, spots[from].way);
            (gain <= missing).then(|| (0..2).find_map(|side| bump.spots(field, spots[from], side, avoid))).flatten().map(|spots| (spots, gain))
        };
        let bump = (from >= kept && room > ahead + 2 * slant as usize).then(|| (0..=tallest).rev().find_map(fitting)).flatten();
        let Some((bump, gain)) = bump else {
            from += 1;
            continue;
        };
        folded.extend(bump);
        missing -= gain;
        found = true;
        let rest = from + ahead + 2 * slant as usize;
        folded.extend(&spots[from + ahead + 1..=rest]);
        from = rest + 1;
    }
    found.then_some(folded)
}
