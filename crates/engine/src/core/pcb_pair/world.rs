use std::collections::BTreeMap;

use crate::geom::V2;

use super::super::pcb_escape::cells::Cells;
use super::super::pcb_escape::lattice::Block;
use super::super::pcb_escape::outline::{Bounds, Outline};
use super::super::pcb_escape::problem::Wall;
use super::grid::{Grid, aside};
use super::style::Style;

const CELL: i32 = 1_000_000;
const SIMPLE: usize = 16;

#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub(super) layer: Option<usize>,
    pub(super) net: i32,
    pub(super) a: V2,
    pub(super) b: V2,
    pub(super) radius: i32,
    pub(super) gap: i32,
}

impl Piece {
    pub(super) fn outline(&self) -> Outline {
        Outline::Capsule { a: self.a, b: self.b, radius: self.radius }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Standard,
    Close,
    Matched,
}

pub(super) struct World {
    pub(super) grid: Grid,
    pub(super) style: Style,
    pub(super) mode: Mode,
    pub(super) layer_cost: Vec<u64>,
    walls: Vec<Wall>,
    index: Cells,
    shut: Vec<u32>,
    no_via: Vec<bool>,
    crowd: Vec<Vec<u8>>,
    mates: BTreeMap<i32, i32>,
}

fn reach(grid: &Grid, far: i32) -> f64 {
    let half = f64::from(grid.step) * std::f64::consts::FRAC_1_SQRT_2;
    f64::from(far).hypot(half)
}

impl World {
    pub(super) fn new(grid: Grid, style: Style, walls: Vec<Wall>, couples: &[[i32; 2]], mode: Mode) -> World {
        let layers = style.widths.len();
        let narrowest = (0..layers).map(|layer| style.pitch(layer)).min().unwrap_or(1).max(1);
        let layer_cost = (0..layers).map(|layer| {
            if mode == Mode::Standard { return 0; }
            super::seek::STRAIGHT * (style.pitch(layer) - narrowest).max(0) as u64 / narrowest as u64
        }).collect();
        let mut world = World { mode, layer_cost, crowd: vec![vec![0; grid.cells()]; layers + 1], style, walls: Vec::with_capacity(walls.len()), index: Cells::new(CELL), shut: vec![0; grid.cells()], no_via: vec![false; grid.cells()], grid, mates: couples.iter().flat_map(|&[p, n]| [(p, n), (n, p)]).collect() };
        walls.into_iter().for_each(|wall| world.build(wall));
        world
    }

    pub(super) fn build(&mut self, wall: Wall) {
        let World { grid, style, shut, no_via, .. } = self;
        let Block { outline, gap, net } = &wall.block;
        for layer in (0..style.widths.len()).filter(|layer| wall.layers >> layer & 1 == 1) {
            let far = reach(grid, style.half(layer) + gap);
            grid.near(outline, far, |cell| shut[cell] |= 1 << layer);
        }
        if wall.vias {
            let far = f64::from(style.rules.via / 2 + gap - grid.step);
            grid.near(outline, far, |cell| no_via[cell] = true);
        }
        let Outline::Polygon { points, radius } = outline else { return self.put(wall) };
        if points.len() <= SIMPLE {
            return self.put(wall);
        }
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let outline = Outline::Capsule { a, b, radius: *radius };
            self.put(Wall { block: Block { outline, net: *net, gap: *gap }, ..wall });
        }
    }

    fn put(&mut self, wall: Wall) {
        let Block { outline, gap, .. } = &wall.block;
        self.index.put(outline.bounds().grown((*gap).max(self.style.rules.via_gap())), self.walls.len() as u32);
        self.walls.push(wall);
    }

    pub(super) fn layers(&self) -> usize {
        self.style.widths.len()
    }

    pub(super) fn is_open(&self, layer: usize, cell: usize) -> bool {
        self.shut[cell] >> layer & 1 == 0
    }

    pub(super) fn crowd(&self, layer: usize, cell: usize) -> u8 {
        self.crowd[layer][cell]
    }

    pub(super) fn via_crowd(&self, at: V2) -> u8 {
        self.grid.nearest(at).map_or(0, |cell| self.crowd[self.layers()][cell])
    }

    pub(super) fn clear(&self, piece: &Piece) -> bool {
        let area = Bounds::of([piece.a, piece.b]).expect("two points").grown(piece.radius);
        let mate = self.mates.get(&piece.net);
        self.index.near(area).map(|item| &self.walls[item as usize]).all(|wall| {
            let touches = piece.layer.map_or(wall.vias, |layer| wall.layers >> layer & 1 == 1);
            let ring = if piece.layer.is_none() && wall.layers != 0 && wall.block.gap > 0 { self.style.rules.ring_gap() } else { 0 };
            let gap = if mate == Some(&wall.block.net) { self.style.clearance } else { wall.block.gap };
            !touches || wall.block.net == piece.net || wall.block.outline.distance(piece.a, piece.b) >= f64::from(piece.radius + gap.max(ring))
        })
    }

    pub(super) fn holds_via(&self, at: V2, net: i32) -> bool {
        let free = self.grid.nearest(at).is_some_and(|cell| !self.no_via[cell]);
        free && self.clear(&Piece { layer: None, net, a: at, b: at, radius: self.style.rules.via / 2, gap: self.style.rules.ring_gap() })
    }

    pub(super) fn may_dive(&self, low: (i32, i32), wide: i32) -> bool {
        let far = f64::from(self.style.via_pitch()) / 2.0;
        let free = |cell: usize, way: usize, far: f64| self.grid.nearest(aside(self.grid.at(cell), way, far)).is_some_and(|cell| !self.no_via[cell]);
        let mut cells = (low.1..low.1 + wide).flat_map(|y| (low.0..low.0 + wide).filter_map(move |x| self.grid.cell(x, y)));
        cells.any(|cell| (0..4).any(|way| free(cell, way, far) && free(cell, way, -far)))
    }

    pub(super) fn crowd_with(&mut self, (piece, class): (&Piece, usize), add: bool) {
        let outline = piece.outline();
        let grid = self.grid;
        let gap = piece.gap.max(self.style.aparts[class]);
        let layers = self.layers();
        let mut stamp = |on: usize, far: i32| {
            let far = reach(&grid, far + gap);
            for cell in grid.inside(outline.bounds().grown(far as i32 + grid.step)) {
                if outline.distance(grid.at(cell), grid.at(cell)) < far {
                    let count = &mut self.crowd[on][cell];
                    *count = if add { count.saturating_add(1) } else { count.saturating_sub(1) };
                }
            }
        };
        for layer in (0..layers).filter(|&layer| piece.layer.is_none_or(|on| on == layer)) {
            stamp(layer, self.style.half(layer));
        }
        stamp(layers, self.style.rules.via / 2);
    }
}
