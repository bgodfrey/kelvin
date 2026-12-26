use crate::backplane::compatible;
use crate::geom::V2;
use crate::pcb::track::Track;

use super::super::pcb_escape::cells::Cells;
use super::super::pcb_escape::lattice::Block;
use super::super::pcb_escape::outline::{Bounds, Outline};
use super::super::pcb_escape::problem::Wall;

const CELL: i32 = 1_000_000;
const WIDEST_GAP: i32 = 1_000_000;
const ROUNDING: i32 = 2_000;
const AS_BEFORE: f64 = 2.0;

pub(super) struct Piece {
    pub(super) layer: usize,
    pub(super) a: V2,
    pub(super) b: V2,
    pub(super) radius: i32,
}

#[derive(Clone)]
pub(super) struct Room {
    walls: Vec<Wall>,
    index: Cells,
}

impl Room {
    pub(super) fn new(walls: Vec<Wall>) -> Room {
        let mut room = Room { walls: Vec::new(), index: Cells::new(CELL) };
        walls.into_iter().for_each(|wall| room.add(wall));
        room
    }

    fn add(&mut self, wall: Wall) {
        self.index.put(wall.block.outline.bounds(), self.walls.len() as u32);
        self.walls.push(wall);
    }

    pub(super) fn add_track(&mut self, piece: &Piece, net: i32) {
        let outline = Outline::Capsule { a: piece.a, b: piece.b, radius: piece.radius };
        self.add(Wall { layers: 1 << piece.layer, vias: true, block: Block { outline, net, gap: 0 } });
    }

    pub(super) fn remove_track(&mut self, track: &Track) {
        let outline = Outline::Capsule { a: track.start, b: track.end, radius: track.width / 2 };
        let same: Vec<usize> = self.index.near(outline.bounds()).map(|item| item as usize).filter(|&item| self.walls[item].block.net == track.net && self.walls[item].block.outline == outline).collect();
        same.into_iter().for_each(|item| self.walls[item].layers = 0);
    }

    pub(super) fn beside(&self, piece: &Piece) -> Vec<i32> {
        self.nets(Bounds::of([piece.a, piece.b]).expect("two points").grown(piece.radius))
    }

    fn near(&self, area: Bounds) -> impl Iterator<Item = &Wall> {
        self.index.near(area.grown(WIDEST_GAP)).map(|item| &self.walls[item as usize])
    }

    pub(super) fn nets(&self, area: Bounds) -> Vec<i32> {
        let mut nets: Vec<i32> = self.near(area).map(|wall| wall.block.net).collect();
        nets.sort_unstable();
        nets.dedup();
        nets
    }

    pub(super) fn clear(&self, piece: &Piece, gap: impl Fn(i32) -> Option<i32>, replaced: &[Outline]) -> bool {
        let area = Bounds::of([piece.a, piece.b]).expect("two points").grown(piece.radius);
        self.near(area).filter(|wall| wall.layers >> piece.layer & 1 == 1).all(|wall| {
            let Block { outline, net, gap: least } = &wall.block;
            let away = outline.distance(piece.a, piece.b);
            let as_before = || compatible() && replaced.iter().any(|old| matches!(old, Outline::Capsule { a, b, .. } if away + AS_BEFORE >= outline.distance(*a, *b)));
            gap(*net).is_none_or(|gap| {
                let least = f64::from(piece.radius + gap.max(*least));
                away >= least + f64::from(ROUNDING) || (away >= least && as_before())
            }) || replaced.contains(outline)
        })
    }
}
