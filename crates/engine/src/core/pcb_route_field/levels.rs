use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

pub(super) type Spot = (u8, i32, i32);

const BIAS: i32 = 1 << 27;
const AXIS: u32 = 28;
const MASK: u128 = (1 << AXIS) - 1;

#[derive(Default)]
pub(super) struct Levels {
    near: BinaryHeap<Reverse<u128>>,
    at: (u32, u32),
    ranks: VecDeque<Vec<u128>>,
    later: BTreeMap<u32, Vec<u128>>,
}

impl Levels {
    pub(super) fn push(&mut self, worst: u32, rank: u32, (layer, x, y): Spot) {
        let key = (u128::from(worst) << 96) | (u128::from(rank) << 64) | (u128::from(layer) << (2 * AXIS)) | (((x + BIAS) as u128) << AXIS) | (y + BIAS) as u128;
        if (worst, rank) <= self.at {
            self.near.push(Reverse(key));
        } else if worst == self.at.0 {
            self.file(rank, key);
        } else {
            self.later.entry(worst).or_default().push(key);
        }
    }

    fn file(&mut self, rank: u32, key: u128) {
        let index = (rank - self.at.1) as usize;
        if index >= self.ranks.len() {
            self.ranks.resize_with(index + 1, Vec::new);
        }
        self.ranks[index].push(key);
    }

    pub(super) fn pop(&mut self) -> Option<(u32, u32, Spot)> {
        loop {
            if let Some(Reverse(key)) = self.near.pop() {
                let axis = |value: u128| (value & MASK) as i32 - BIAS;
                return Some(((key >> 96) as u32, (key >> 64) as u32, ((key >> (2 * AXIS)) as u8, axis(key >> AXIS), axis(key))));
            }
            if self.ranks.pop_front().is_some() {
                self.at.1 += 1;
                if let Some(next) = self.ranks.front_mut() {
                    self.near = std::mem::take(next).into_iter().map(Reverse).collect();
                }
                continue;
            }
            let (worst, keys) = self.later.pop_first()?;
            let rank = keys.iter().map(|&key| (key >> 64) as u32).min().unwrap_or(0);
            self.at = (worst, rank);
            for key in keys {
                if (key >> 64) as u32 == rank {
                    self.near.push(Reverse(key));
                } else {
                    self.file((key >> 64) as u32, key);
                }
            }
        }
    }
}
