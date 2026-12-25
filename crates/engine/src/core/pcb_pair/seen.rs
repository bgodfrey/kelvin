use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::gate::Spot;
use super::grid::{Grid, Window};

pub(super) type Waiting = BinaryHeap<Reverse<u64>>;

const WIDE: i32 = 4;
const SPOTS: usize = 256;
pub(super) const UNSEEN: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub(super) struct Seen {
    pub(super) cost: u32,
    pub(super) from: u32,
    pub(super) corner: u32,
    pub(super) dive: bool,
    pub(super) dived: bool,
    pub(super) waits: bool,
}

struct Tile {
    layer: u8,
    x: i32,
    y: i32,
}

#[derive(Default)]
pub(super) struct Scratch {
    pub(super) heap: Waiting,
    pages: Vec<u32>,
    tiles: Vec<Tile>,
    seen: Vec<Seen>,
}

pub(super) struct Record<'a> {
    grid: Grid,
    window: Window,
    held: &'a mut Scratch,
}

impl<'a> Record<'a> {
    pub(super) fn new(grid: Grid, window: Window, layers: usize, held: &'a mut Scratch) -> Record<'a> {
        let across = |count: i32| ((count + WIDE - 1) / WIDE) as usize;
        held.pages.clear();
        held.pages.resize(across(window.nx) * across(window.ny) * layers, UNSEEN);
        held.tiles.clear();
        held.seen.clear();
        Record { grid, window, held }
    }

    fn place(&self, spot: Spot) -> Option<(usize, usize, Tile)> {
        let (x, y) = self.window.cell(&self.grid, spot.cell as usize)?;
        let across = |count: i32| (count + WIDE - 1) / WIDE;
        let page = (i32::from(spot.layer) * across(self.window.ny) + y / WIDE) * across(self.window.nx) + x / WIDE;
        let within = ((y % WIDE) * WIDE + x % WIDE) as usize * 16 + usize::from(spot.way) * 2 + usize::from(spot.left);
        Some((page as usize, within, Tile { layer: spot.layer, x: x - x % WIDE, y: y - y % WIDE }))
    }

    pub(super) fn slot(&mut self, spot: Spot) -> Option<usize> {
        let (page, within, tile) = self.place(spot)?;
        if self.held.pages[page] == UNSEEN {
            self.held.pages[page] = self.held.tiles.len() as u32;
            self.held.tiles.push(tile);
            self.held.seen.extend([Seen { cost: u32::MAX, from: UNSEEN, corner: UNSEEN, dive: false, dived: false, waits: false }; SPOTS]);
        }
        Some(self.held.pages[page] as usize * SPOTS + within)
    }

    pub(super) fn cost(&self, spot: Spot) -> u32 {
        let Some((page, within, _)) = self.place(spot) else { return 0 };
        let tile = self.held.pages[page];
        if tile == UNSEEN { u32::MAX } else { self.held.seen[tile as usize * SPOTS + within].cost }
    }

    pub(super) fn get(&self, slot: usize) -> Seen {
        self.held.seen[slot]
    }

    pub(super) fn heap(&mut self) -> &mut Waiting {
        &mut self.held.heap
    }

    pub(super) fn take(&mut self, slot: usize) -> bool {
        std::mem::replace(&mut self.held.seen[slot].waits, false)
    }

    pub(super) fn set(&mut self, slot: usize, seen: Seen) {
        self.held.seen[slot] = seen;
    }

    pub(super) fn at(&self, slot: usize) -> Spot {
        let Tile { layer, x, y } = self.held.tiles[slot / SPOTS];
        let within = slot % SPOTS;
        let cell = (within / 16) as i32;
        let (x, y) = (self.window.low.0 + x + cell % WIDE, self.window.low.1 + y + cell / WIDE);
        Spot { cell: (y * self.grid.nx + x) as u32, layer, way: (within % 16 / 2) as u8, left: within % 2 == 1 }
    }

    pub(super) fn back(&self, slot: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(slot), |&slot| Some(self.held.seen[slot].from).filter(|&from| from != UNSEEN).map(|from| from as usize))
    }
}
