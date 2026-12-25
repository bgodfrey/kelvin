use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::gate::{Gate, Spot};
use super::grid::{WAYS, Window};
use super::pace::POLLED;
use super::seek::{BARRED, Field, SLANT, STRAIGHT, dive_price};

pub(super) const FINE: i32 = 4;
const NOWHERE: u32 = u32::MAX;
const EAGER: u64 = 150;
const BEYOND: u32 = 3;

pub(super) struct Far {
    window: Window,
    nx: i32,
    ny: i32,
    costs: Vec<u32>,
    last: u32,
}

impl Far {
    pub(super) fn to(field: &Field, window: Window, from: &[Gate], to: &[Gate], tolls: &[Vec<u64>; 2]) -> Far {
        let world = field.world;
        let (nx, ny) = ((window.nx + FINE - 1) / FINE, (window.ny + FINE - 1) / FINE);
        let cells = nx as usize * ny as usize;
        let layers = world.layers();
        let dive = dive_price(world);
        let mut far = Far { window, nx, ny, costs: vec![NOWHERE; cells * layers * 2], last: NOWHERE };
        let mut open = BinaryHeap::new();
        for (gate, toll) in to.iter().zip(&tolls[1]).filter(|(_, toll)| **toll < BARRED) {
            let Some(node) = far.node(field, gate.spot) else { continue };
            let cost = ((gate.cost * STRAIGHT as f64 / f64::from(world.grid.step)) as u64 + toll).min(u64::from(NOWHERE - 1)) as u32;
            if cost < far.costs[node] {
                far.costs[node] = cost;
                open.push(Reverse((cost, node)));
            }
        }
        let mut wanted: Vec<usize> = from.iter().zip(&tolls[0]).filter(|(_, toll)| **toll < BARRED).filter_map(|(gate, _)| far.node(field, gate.spot)).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut tolls = vec![NOWHERE; cells * layers];
        let mut toll_at = |layer: usize, x: i32, y: i32| {
            let held = &mut tolls[(layer * ny as usize + y as usize) * nx as usize + x as usize];
            if *held == NOWHERE {
                *held = field.least_toll(layer, (window.low.0 + x * FINE, window.low.1 + y * FINE), FINE).map_or(NOWHERE - 1, |toll| toll as u32);
            }
            (*held < NOWHERE - 1).then_some(u64::from(*held))
        };
        let mut via_at: Vec<Option<bool>> = vec![None; cells];
        let mut popped = 0_usize;
        while let Some(Reverse((cost, node))) = open.pop() {
            popped += 1;
            if popped.is_multiple_of(POLLED) && field.pace.is_over() {
                break;
            }
            if cost > far.costs[node] {
                continue;
            }
            if cost > far.last {
                break;
            }
            if far.last == NOWHERE && wanted.binary_search(&node).is_ok() {
                far.last = cost + (cost / 4).max(BEYOND * dive as u32);
            }
            let (sided, cell) = (node / cells, node % cells);
            let layer = sided / 2;
            let (x, y) = ((cell % nx as usize) as i32, (cell / nx as usize) as i32);
            let mut reach = |next: usize, price: u64| {
                let total = u64::from(cost).saturating_add(price).min(u64::from(NOWHERE - 1)) as u32;
                if total < far.costs[next] {
                    far.costs[next] = total;
                    open.push(Reverse((total, next)));
                }
            };
            for (way, (dx, dy)) in WAYS.into_iter().enumerate() {
                let (x, y) = (x + dx, y + dy);
                if x < 0 || y < 0 || x >= nx || y >= ny {
                    continue;
                }
                if let Some(toll) = toll_at(layer, x, y) {
                    let price = FINE as u64 * (toll + if way.is_multiple_of(2) { STRAIGHT } else { SLANT });
                    reach(sided * cells + y as usize * nx as usize + x as usize, price);
                }
            }
            if !*via_at[cell].get_or_insert_with(|| world.may_dive((window.low.0 + x * FINE, window.low.1 + y * FINE), FINE)) {
                continue;
            }
            for other in (0..layers).filter(|&other| other != layer) {
                if toll_at(other, x, y).is_some() {
                    [0, 1].into_iter().for_each(|side| reach((other * 2 + side) * cells + cell, dive));
                }
            }
        }
        far
    }

    fn node(&self, field: &Field, spot: Spot) -> Option<usize> {
        let (x, y) = self.window.cell(&field.world.grid, spot.cell as usize)?;
        let sided = usize::from(spot.layer) * 2 + usize::from(spot.left);
        Some((sided * self.ny as usize + (y / FINE) as usize) * self.nx as usize + (x / FINE) as usize)
    }

    pub(super) fn least(&self, field: &Field, spot: Spot) -> Option<u64> {
        let cost = self.costs[self.node(field, spot)?].min(self.last);
        (cost != NOWHERE).then(|| u64::from(cost) * EAGER / 100)
    }
}
