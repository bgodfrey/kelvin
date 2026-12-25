// Port of zint 2.15.0.9 backend/code128.c (Code 128 without the extra-escape input mode, so no manual code set or FNC1 positions).

use super::bar_tables::C128_TABLE;
use super::common::Symbol;
use super::{error, ZintError};

const C128_SYMBOL_MAX: usize = 102;
const C128_MAX: usize = 256;

const C128_A0: u8 = 1;
const C128_B0: u8 = 2;
const C128_C0: u8 = 5;
const C128_STATES: usize = 7;

const LATCH_SEQ: [[&[u8]; C128_STATES]; C128_STATES] = [
    [&[], &[], &[], &[], &[], &[], &[]],
    [&[], &[], &[100], &[101, 101], &[100, 100, 100], &[99], &[101, 101, 99]],
    [&[], &[101], &[], &[101, 101, 101], &[100, 100], &[99], &[100, 100, 99]],
    [&[], &[101, 101], &[100, 100, 100], &[], &[100], &[101, 101, 99], &[99]],
    [&[], &[101, 101, 101], &[100, 100], &[101], &[], &[100, 100, 99], &[99]],
    [&[], &[101], &[100], &[101, 101, 101], &[100, 100, 100], &[], &[]],
    [&[], &[101, 101, 101], &[100, 100, 100], &[101], &[100], &[], &[]],
];

const LATCH_LEN: [[i32; C128_STATES]; C128_STATES] = [
    [0, 0, 0, 0, 0, 0, 0],
    [0, 0, 1, 2, 3, 1, 3],
    [0, 1, 0, 3, 2, 1, 3],
    [0, 2, 3, 0, 1, 3, 1],
    [0, 3, 2, 1, 0, 3, 1],
    [0, 1, 1, 3, 3, 0, 64],
    [0, 3, 3, 1, 1, 64, 0],
];

const START_LATCH_SEQ: [&[u8]; C128_STATES] = [&[], &[103], &[104], &[103, 101, 101], &[104, 100, 100], &[105], &[]];
const START_LATCH_LEN: [i32; C128_STATES] = [0, 1, 1, 3, 3, 1, 64];

fn is_c(cset: u8) -> bool {
    cset >= C128_C0
}

fn is_a0a1(cset: u8) -> bool {
    cset & 1 != 0
}

fn cost_ab(cset: u8, ch: u8, mode: &mut u8) -> i32 {
    let mask_0x60 = ch & 0x60;
    let ga = is_a0a1(cset);
    let mut cost = 1;
    if (ga && mask_0x60 == 0x60) || (!ga && mask_0x60 == 0) {
        cost += 1;
        *mode |= 0x10;
    }
    if (cset <= C128_B0) == !ch.is_ascii() {
        cost += 1;
        *mode |= 0x20;
    }
    cost
}

struct Costing<'a> {
    source: &'a [u8],
    priority: Vec<u8>,
    costs: Vec<[i16; C128_STATES]>,
    modes: Vec<[u8; C128_STATES]>,
}

impl Costing<'_> {
    fn at(&self, i: usize) -> u8 {
        self.source.get(i).copied().unwrap_or(0)
    }

    fn cost(&mut self, i: usize, prior_cset: u8) -> i32 {
        let length = self.source.len();
        let ch = self.source[i];
        let latch = |cset: usize| if prior_cset == 0 { START_LATCH_LEN[cset] } else { LATCH_LEN[prior_cset as usize][cset] };
        let can_c = ch.is_ascii_digit() && self.at(i + 1).is_ascii_digit();
        let mut min_cost = 999999;
        let mut min_mode = 0u8;
        for p in 0..self.priority.len() {
            let cset = self.priority[p];
            if is_c(cset) {
                if can_c {
                    let incr = 2;
                    let mut mode = prior_cset;
                    let mut cost = 1;
                    if prior_cset != cset {
                        cost += latch(cset as usize);
                        mode = cset;
                    }
                    if i + incr < length {
                        let memo = self.costs[i + incr][cset as usize];
                        cost += if memo != 0 { i32::from(memo) } else { self.cost(i + incr, cset) };
                    }
                    if cost < min_cost {
                        min_cost = cost;
                        min_mode = mode;
                    }
                }
            } else {
                let mut mode = cset;
                let mut cost = cost_ab(cset, ch, &mut mode);
                if prior_cset != cset {
                    cost += latch(cset as usize);
                }
                if i + 1 < length {
                    let memo = self.costs[i + 1][cset as usize];
                    cost += if memo != 0 { i32::from(memo) } else { self.cost(i + 1, cset) };
                }
                if cost < min_cost {
                    min_cost = cost;
                    min_mode = mode;
                }
            }
        }
        self.costs[i][prior_cset as usize] = min_cost as i16;
        self.modes[i][prior_cset as usize] = min_mode;
        min_cost
    }
}

fn set_values(source: &[u8], priority: Vec<u8>, values: &mut Vec<usize>) -> usize {
    let length = source.len();
    let mut costing =
        Costing { source, priority, costs: vec![[0; C128_STATES]; length], modes: vec![[0; C128_STATES]; length] };
    costing.cost(0, 0);
    let total = costing.costs[0][0] as usize;
    if total > C128_SYMBOL_MAX {
        return total;
    }
    let mut cset = 0u8;
    let mut i = 0;
    while i < length {
        let ch = source[i];
        let mode = costing.modes[i][cset as usize];
        let prior_cset = cset;
        cset = mode & 0x0F;
        if cset != prior_cset {
            let seq = if prior_cset == 0 { START_LATCH_SEQ[cset as usize] } else { LATCH_SEQ[prior_cset as usize][cset as usize] };
            values.extend(seq.iter().map(|&v| v as usize));
        }
        if mode >= 0x30 {
            values.push(100 + usize::from(is_a0a1(cset)));
            values.push(98);
        } else if mode >= 0x20 {
            values.push(100 + usize::from(is_a0a1(cset)));
        } else if mode >= 0x10 {
            values.push(98);
        }
        if is_c(cset) {
            i += 1;
            values.push((ch - b'0') as usize * 10 + (source[i] - b'0') as usize);
        } else {
            values.push((ch & 0x7F) as usize + 96 * usize::from(ch & 0x60 == 0) - 32);
        }
        i += 1;
    }
    debug_assert_eq!(values.len(), total);
    values.len()
}

fn set_priority(have_a: bool, have_b: bool, have_c: bool, have_extended: bool) -> Vec<u8> {
    const C128_C1: u8 = 6;
    const C128_B1: u8 = 4;
    const C128_A1: u8 = 3;
    let mut priority = Vec::new();
    if have_c {
        priority.push(C128_C0);
    }
    if have_b || !have_a {
        priority.push(C128_B0);
    }
    if have_a {
        priority.push(C128_A0);
    }
    if have_extended {
        if have_c {
            priority.push(C128_C1);
        }
        if have_b || !have_a {
            priority.push(C128_B1);
        }
        if have_a {
            priority.push(C128_A1);
        }
    }
    priority
}

fn expand(symbol: &mut Symbol, values: &[usize]) {
    let mut dest = String::new();
    let mut total_sum = values[0];
    dest.push_str(C128_TABLE[values[0]]);
    for (i, &value) in values.iter().enumerate().skip(1) {
        dest.push_str(C128_TABLE[value]);
        total_sum += value * i;
    }
    total_sum %= 103;
    dest.push_str(C128_TABLE[total_sum]);
    dest.push_str("2331112");
    symbol.expand(dest.as_bytes());
}

pub fn code128(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let length = source.len();
    if length > C128_MAX {
        return Err(error(340, format!("Input length {length} too long (maximum 256)")));
    }
    let (mut have_a, mut have_b, mut have_c, mut have_extended) = (false, false, false, false);
    let mut digit = false;
    for &ch in source {
        let mask_0x60 = ch & 0x60;
        have_extended |= ch & 0x80 != 0;
        have_a |= mask_0x60 == 0;
        have_b |= mask_0x60 == 0x60;
        let prev_digit = digit;
        digit = ch.is_ascii_digit();
        have_c |= prev_digit && digit;
    }
    let priority = set_priority(have_a, have_b, have_c, have_extended);
    let mut values = Vec::new();
    let glyph_count = set_values(source, priority, &mut values);
    if glyph_count > C128_SYMBOL_MAX {
        return Err(error(341, format!("Input too long, requires {glyph_count} symbol characters (maximum 102)")));
    }
    expand(symbol, &values);
    Ok(())
}
