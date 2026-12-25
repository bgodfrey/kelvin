use crate::geom::V2;

use super::outline::{Bounds, Outline};

pub(crate) const FREE: i32 = 0;
pub(crate) const SHUT: i32 = -1;

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub(crate) outline: Outline,
    pub(crate) net: i32,
    pub(crate) gap: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub(crate) at: i32,
    pub(crate) half: i32,
}

#[derive(Clone)]
pub(crate) struct Lattice {
    pub(crate) xs: Vec<i32>,
    pub(crate) ys: Vec<i32>,
    pub(crate) nodes: Vec<i32>,
    right: Vec<i32>,
    up: Vec<i32>,
    reach: i32,
}

pub(crate) fn columns(mut found: Vec<Column>, near: i32) -> Vec<Column> {
    found.sort_by_key(|column| (column.at, column.half));
    let mut merged: Vec<(Column, i64, i64)> = Vec::new();
    for column in found {
        match merged.last_mut() {
            Some((last, sum, count)) if column.at - last.at <= near => {
                *sum += i64::from(column.at);
                *count += 1;
                last.half = last.half.max(column.half);
            }
            _ => merged.push((column, i64::from(column.at), 1)),
        }
    }
    merged.into_iter().map(|(column, sum, count)| Column { at: (sum / count) as i32, half: column.half }).collect()
}

fn channel(lines: &mut Vec<i32>, from: i32, to: i32, width: i32, clearance: i32) {
    let span = to - from;
    let tracks = (span - clearance).div_euclid(width + clearance).max(0);
    for index in 1..=tracks {
        let gap_sum = i64::from(span - tracks * width) * i64::from(index) / i64::from(tracks + 1);
        lines.push(from + gap_sum as i32 + (index - 1) * width + width / 2);
    }
}

fn open_side(lines: &mut Vec<i32>, from: i32, to: i32, step: i32) {
    let count = (to - from).abs() / step;
    lines.extend((1..=count).map(|index| from + (to - from).signum() * index * step));
}

pub(crate) fn lines(columns: &[Column], low: i32, high: i32, width: i32, clearance: i32) -> Vec<i32> {
    let step = width + clearance;
    let mut lines: Vec<i32> = columns.iter().map(|column| column.at).collect();
    for pair in columns.windows(2) {
        channel(&mut lines, pair[0].at + pair[0].half, pair[1].at - pair[1].half, width, clearance);
    }
    match (columns.first(), columns.last()) {
        (Some(first), Some(last)) => {
            open_side(&mut lines, first.at - (first.half + clearance + width / 2 - step).max(0), low, step);
            open_side(&mut lines, last.at + (last.half + clearance + width / 2 - step).max(0), high, step);
        }
        _ => open_side(&mut lines, low, high, step),
    }
    lines.sort_unstable();
    lines.dedup_by(|next, kept| *next - *kept < step);
    lines
}

fn claim(cell: &mut i32, net: i32) {
    if *cell != net {
        *cell = if *cell == FREE { net } else { SHUT };
    }
}

impl Lattice {
    pub(crate) fn new(xs: Vec<i32>, ys: Vec<i32>, width: i32) -> Lattice {
        let count = xs.len() * ys.len();
        Lattice { xs, ys, nodes: vec![FREE; count], right: vec![FREE; count], up: vec![FREE; count], reach: (width + 1) / 2 }
    }

    pub(crate) fn at(&self, node: usize) -> V2 {
        V2::new(self.xs[node % self.xs.len()], self.ys[node / self.xs.len()])
    }

    pub(crate) fn nearest(&self, at: V2) -> usize {
        let closest = |lines: &[i32], value: i32| {
            let after = lines.partition_point(|&line| line < value).min(lines.len() - 1);
            if after > 0 && value - lines[after - 1] < lines[after] - value { after - 1 } else { after }
        };
        closest(&self.ys, at.y) * self.xs.len() + closest(&self.xs, at.x)
    }

    pub(crate) fn is_exit(&self, node: usize) -> bool {
        let (x, y) = (node % self.xs.len(), node / self.xs.len());
        let (side_x, side_y) = (x == 0 || x + 1 == self.xs.len(), y == 0 || y + 1 == self.ys.len());
        side_x != side_y
    }

    pub(crate) fn neighbours(&self, node: usize) -> impl Iterator<Item = (usize, i32)> + '_ {
        let wide = self.xs.len();
        let (x, y) = (node % wide, node / wide);
        let steps = [
            (x + 1 < wide).then(|| (node + 1, self.right[node])),
            (y + 1 < self.ys.len()).then(|| (node + wide, self.up[node])),
            (x > 0).then(|| (node - 1, self.right[node - 1])),
            (y > 0).then(|| (node - wide, self.up[node - wide])),
        ];
        steps.into_iter().flatten()
    }

    pub(crate) fn stamp(&mut self, block: &Block) {
        let need = block.gap + self.reach;
        let bounds: Bounds = block.outline.bounds().grown(need);
        let wide = self.xs.len();
        let range = |lines: &[i32], low: i32, high: i32| (lines.partition_point(|&line| line < low).saturating_sub(1), lines.partition_point(|&line| line <= high));
        let (x0, x1) = range(&self.xs, bounds.low.x, bounds.high.x);
        let (y0, y1) = range(&self.ys, bounds.low.y, bounds.high.y);
        let near = |a: V2, b: V2| block.outline.distance(a, b) < f64::from(need);
        for y in y0..y1 {
            for x in x0..x1 {
                let node = y * wide + x;
                let here = V2::new(self.xs[x], self.ys[y]);
                if near(here, here) {
                    claim(&mut self.nodes[node], block.net);
                }
                if x + 1 < wide && near(here, V2::new(self.xs[x + 1], here.y)) {
                    claim(&mut self.right[node], block.net);
                }
                if y + 1 < self.ys.len() && near(here, V2::new(here.x, self.ys[y + 1])) {
                    claim(&mut self.up[node], block.net);
                }
            }
        }
    }
}
