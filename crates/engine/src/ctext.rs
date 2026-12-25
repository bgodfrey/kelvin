use std::cmp::Ordering;

use crate::geom::{V2, V2D};
use crate::pcb::layer::{PcbLayerId, USER_1};
use crate::plot::plotter::clamp_to_i32;

pub(crate) fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

pub(crate) fn trim_c_space(mut text: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = text && is_c_space(*first) {
        text = rest;
    }
    while let [rest @ .., last] = text && is_c_space(*last) {
        text = rest;
    }
    text
}

pub(crate) fn is_dsn_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | 0)
}

pub(crate) fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub(crate) fn cmp_no_case(a: &str, b: &str) -> Ordering {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    a.chars().map(lower).cmp(b.chars().map(lower))
}

pub(crate) fn has_text_vars(text: &str) -> bool {
    text.contains("${") || text.contains("@{")
}

pub(crate) fn ki_round(value: f64) -> i32 {
    if value < 0.0 { (value - 0.5) as i32 } else { (value + 0.5) as i32 }
}

pub(crate) fn to_v2i(v: V2D) -> V2 {
    V2::new(clamp_to_i32(v.x), clamp_to_i32(v.y))
}

pub(crate) fn user_layer(n: i32) -> PcbLayerId {
    PcbLayerId(USER_1.0 + 2 * (n - 1))
}

pub(crate) fn mils(value: i32) -> i32 {
    crate::sch::format::mils_to_iu(f64::from(value))
}

pub(crate) fn iu_to_mils(iu: i32) -> i32 {
    let mils = f64::from(iu) / crate::sch::format::IU_PER_MILS;
    (if mils < 0.0 { mils - 0.5 } else { mils + 0.5 }) as i32
}
