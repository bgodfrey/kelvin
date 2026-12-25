use std::collections::BTreeMap;
use std::ops::Range;

use crate::geom::V2;
use crate::pcb::connectivity::items::ZoneLayer;

use super::lattice::{Lattice, TILE_NODES};
use super::search::Bounds;

#[derive(Clone)]
struct Sheet {
    tiles: Vec<u32>,
    cells: Vec<u16>,
}

impl Sheet {
    fn fill(&mut self, cells: Range<usize>, label: u16) {
        let tile = &mut self.tiles[cells.start / TILE_NODES];
        if *tile == 0 {
            self.cells.resize(self.cells.len() + TILE_NODES, 0);
            *tile = (self.cells.len() / TILE_NODES) as u32;
        }
        let first = (*tile as usize - 1) * TILE_NODES + cells.start % TILE_NODES;
        self.cells[first..first + cells.len()].fill(label);
    }

    fn cells(&self, cells: Range<usize>) -> &[u16] {
        match self.tiles[cells.start / TILE_NODES] as usize {
            0 => &[],
            tile => &self.cells[(tile - 1) * TILE_NODES + cells.start % TILE_NODES..][..cells.len()],
        }
    }
}

#[derive(Clone)]
pub(super) struct Cover {
    layers: BTreeMap<usize, Sheet>,
}

impl Cover {
    pub(super) fn of<'z>(lattice: &Lattice, islands: impl Iterator<Item = (usize, usize, &'z ZoneLayer)>) -> Option<Cover> {
        let mut cover = Cover { layers: BTreeMap::new() };
        for (group, layer, fill) in islands {
            let sheet = cover.layers.entry(layer).or_insert_with(|| Sheet { tiles: vec![0; lattice.flat / TILE_NODES], cells: Vec::new() });
            let label = u16::try_from(group + 1).unwrap_or(0);
            fill_rows(lattice, fill.outline().cpoints(), |cells| sheet.fill(cells, label));
        }
        (!cover.layers.is_empty()).then_some(cover)
    }

    pub(super) fn group(&self, lattice: &Lattice, node: u32) -> Option<usize> {
        let at = node as usize % lattice.flat;
        let label = self.layers.get(&(node as usize / lattice.flat))?.cells(at..at + 1).first()?;
        (*label as usize).checked_sub(1)
    }

    pub(super) fn within(&self, lattice: &Lattice, window: Bounds, wanted: impl Fn(usize) -> bool) -> Vec<u32> {
        let mut nodes = Vec::new();
        for (&layer, sheet) in &self.layers {
            for cells in (window.low.1..=window.high.1).flat_map(|y| lattice.row(y, window.low.0, window.high.0)) {
                let start = layer * lattice.flat + cells.start;
                nodes.extend(sheet.cells(cells).iter().enumerate().filter(|&(_, &group)| group > 0 && wanted(group as usize - 1)).map(|(at, _)| (start + at) as u32));
            }
        }
        nodes
    }

    pub(super) fn nodes<'c>(&'c self, lattice: &'c Lattice, wanted: impl Fn(usize) -> bool + 'c) -> impl Iterator<Item = u32> + 'c {
        let cells = self.layers.iter().flat_map(move |(&layer, sheet)| (0..sheet.tiles.len()).flat_map(move |tile| {
            let start = tile * TILE_NODES;
            sheet.cells(start..start + TILE_NODES).iter().enumerate().map(move |(at, &group)| (layer * lattice.flat + start + at, group))
        }));
        cells.filter(move |&(_, group)| group > 0 && wanted(group as usize - 1)).map(|(node, _)| node as u32)
    }
}

pub(super) fn fill_rows(lattice: &Lattice, points: &[V2], mut fill: impl FnMut(Range<usize>)) {
    let mut crossings: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
        if a.y == b.y {
            continue;
        }
        let (a, b) = if a.y < b.y { (a, b) } else { (b, a) };
        let row = |y: i32| (y - lattice.origin.y + lattice.pitch - 1).div_euclid(lattice.pitch).clamp(0, lattice.ny as i32);
        for row in row(a.y)..row(b.y) {
            let y = f64::from(lattice.origin.y + row * lattice.pitch);
            let x = f64::from(a.x) + (y - f64::from(a.y)) * (f64::from(b.x) - f64::from(a.x)) / (f64::from(b.y) - f64::from(a.y));
            crossings.entry(row as usize).or_default().push((x - f64::from(lattice.origin.x)) / f64::from(lattice.pitch));
        }
    }
    for (row, mut xs) in crossings {
        xs.sort_by(f64::total_cmp);
        for pair in xs.chunks_exact(2) {
            let (first, last) = (pair[0].ceil().max(0.0), pair[1].floor().min(lattice.nx as f64 - 1.0));
            if last >= first {
                lattice.row(row as i32, first as i32, last as i32).for_each(&mut fill);
            }
        }
    }
}
