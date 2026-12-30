use crate::pcb::layer_direction::Pace;

use super::lattice::Lattice;
use super::search::{Bounds, DIAGONAL, STEP};

const FAR: u32 = u32::MAX / 4;
const LEVEL: Pace = Pace { across: STEP, along: STEP, slant: DIAGONAL };

struct Sheet {
    across: usize,
    cells: Vec<u32>,
    pace: Pace,
}

pub(super) struct Distance {
    low: (i32, i32),
    home: Option<usize>,
    via: u32,
    away: Sheet,
    near: Sheet,
    own: Vec<Sheet>,
}

impl Distance {
    pub(super) fn unset() -> Distance {
        Distance { low: (0, 0), home: None, via: 0, away: Sheet::unset(), near: Sheet::unset(), own: Vec::new() }
    }

    pub(super) fn start(&mut self, window: Bounds, home: Option<usize>, via: u32, paces: &[Pace]) {
        let home = home.filter(|_| paces.is_empty());
        (self.low, self.home, self.via) = (window.low, home, via);
        let (across, down) = ((window.high.0 - window.low.0 + 1) as usize, (window.high.1 - window.low.1 + 1) as usize);
        self.away.start(across, down, paces.iter().copied().reduce(Pace::least).unwrap_or(LEVEL));
        self.near.start(across, if home.is_some() { down } else { 0 }, LEVEL);
        self.own.resize_with(paces.len(), Sheet::unset);
        self.own.iter_mut().zip(paces).for_each(|(sheet, &pace)| sheet.start(across, down, pace));
    }

    pub(super) fn seed(&mut self, lattice: &Lattice, node: u32, cost: u32) {
        let (layer, x, y) = lattice.split(node);
        if (0..self.away.across as i32).contains(&(x - self.low.0)) && y >= self.low.1 {
            let at = self.spot(x, y);
            let sheet = if self.home == Some(layer) { &mut self.near } else { &mut self.away };
            if let Some(cell) = sheet.cells.get_mut(at) {
                *cell = cost.min(*cell);
            }
            if let Some(cell) = self.own.get_mut(layer).and_then(|sheet| sheet.cells.get_mut(at)) {
                *cell = cost.min(*cell);
            }
        }
    }

    pub(super) fn spread(&mut self) {
        self.away.spread();
        self.near.spread();
        self.own.iter_mut().for_each(Sheet::spread);
    }

    fn spot(&self, x: i32, y: i32) -> usize {
        (y - self.low.1) as usize * self.away.across + (x - self.low.0) as usize
    }

    pub(super) fn left(&self, layer: usize, x: i32, y: i32) -> u32 {
        let at = self.spot(x, y);
        let away = self.away.cells[at];
        if let Some(own) = self.own.get(layer) {
            return own.cells[at].min(away + self.via);
        }
        match self.home {
            None => away,
            Some(home) if home == layer => self.near.cells[at].min(away + self.via),
            Some(_) => away.min(self.near.cells[at] + self.via),
        }
    }
}

impl Sheet {
    fn unset() -> Sheet {
        Sheet { across: 0, cells: Vec::new(), pace: LEVEL }
    }

    fn start(&mut self, across: usize, down: usize, pace: Pace) {
        (self.across, self.pace) = (across, pace);
        self.cells.clear();
        self.cells.resize(across * down, FAR);
    }

    fn spread(&mut self) {
        let pace = self.pace;
        let mut previous = None;
        for row in self.cells.chunks_exact_mut(self.across) {
            Self::sweep(row, previous, pace, true);
            previous = Some(&*row);
        }
        previous = None;
        for row in self.cells.chunks_exact_mut(self.across).rev() {
            Self::sweep(row, previous, pace, false);
            previous = Some(&*row);
        }
    }

    fn sweep(near: &mut [u32], previous: Option<&[u32]>, pace: Pace, forward: bool) {
        if let Some(far) = previous {
            let across = near.len();
            assert_eq!(across, far.len());
            near[0] = near[0].min(far[0] + pace.along);
            if across > 1 {
                let last = across - 1;
                near[0] = near[0].min(far[1] + pace.slant);
                near[last] = near[last].min(far[last] + pace.along).min(far[last - 1] + pace.slant);
                for x in 1..last {
                    near[x] = near[x].min(far[x] + pace.along).min(far[x - 1].min(far[x + 1]) + pace.slant);
                }
            }
        }
        let mut value = FAR;
        let step = |cell: &mut u32| {
            value = (*cell).min(value + pace.across);
            *cell = value;
        };
        if forward {
            near.iter_mut().for_each(step);
        } else {
            near.iter_mut().rev().for_each(step);
        }
    }
}
