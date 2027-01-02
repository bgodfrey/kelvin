mod extract;
mod field;
mod noise;
mod spice;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde::Serialize;

use super::board::Board;
use crate::geom::V2;

pub use noise::{Noise, SignalTrace};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub volts: f64,
    pub rise_ns: f64,
    pub driver_ohm: f64,
    pub victim_ohm: f64,
    pub load_ohm: f64,
    pub load_pf: f64,
}

impl Default for Drive {
    fn default() -> Drive {
        Drive { volts: 3.3, rise_ns: 1.0, driver_ohm: 50.0, victim_ohm: 50.0, load_ohm: 1e6, load_pf: 5.0 }
    }
}

impl Drive {
    pub fn check(&self) -> Result<(), String> {
        let limits = [
            ("voltage step", "V", self.volts, 1e-3, 1e4),
            ("rise time", "ns", self.rise_ns, 0.01, 1e6),
            ("driver's resistance", "ohm", self.driver_ohm, 0.1, 1e9),
            ("quiet driver's resistance", "ohm", self.victim_ohm, 0.1, 1e9),
            ("input resistance", "ohm", self.load_ohm, 0.1, 1e12),
            ("input capacitance", "pF", self.load_pf, 0.0, 1e6),
        ];
        match limits.into_iter().find(|(_, _, value, least, most)| !(least..=most).contains(&value)) {
            Some((name, unit, value, least, most)) => Err(format!("the {name} is {value} {unit}, and takes {least} to {most} {unit}")),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub width_nm: [f64; 2],
    pub gap_nm: f64,
    pub copper_nm: f64,
    pub height_nm: f64,
    pub epsilon_r: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub ohm_per_m: [f64; 2],
    pub henry_per_m: [f64; 2],
    pub mutual_henry_per_m: f64,
    pub farad_per_m: [f64; 2],
    pub mutual_farad_per_m: f64,
}

impl Line {
    fn seconds_per_m(&self) -> f64 {
        [0, 1].map(|trace| (self.henry_per_m[trace] * (self.farad_per_m[trace] + self.mutual_farad_per_m)).sqrt()).into_iter().fold(0.0, f64::max)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub layer: super::layer::PcbLayerId,
    pub plane: super::layer::PcbLayerId,
    pub plane_net: i32,
    pub aggressor: [V2; 2],
    pub victim: [V2; 2],
    pub length_nm: f64,
    pub shape: Shape,
    pub line: Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Skipped {
    InnerLayer,
    NoPlane,
    CopperBetween,
    Curved,
}

impl Skipped {
    pub fn said(self) -> &'static str {
        match self {
            Skipped::InnerLayer => "on an inner layer",
            Skipped::NoPlane => "without one plane under both",
            Skipped::CopperBetween => "with other copper between them",
            Skipped::Curved => "in arcs",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Crosstalk {
    pub aggressor: i32,
    pub victim: i32,
    pub sections: Vec<Section>,
    pub skipped: BTreeMap<Skipped, f64>,
    pub apart_nm: f64,
    pub pour_beside: bool,
    pub stackup_from_board: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Totals {
    pub length_mm: f64,
    pub least_gap_mm: f64,
    pub ohm: [f64; 2],
    pub nanohenry: [f64; 2],
    pub mutual_nanohenry: f64,
    pub picofarad: [f64; 2],
    pub mutual_picofarad: f64,
}

pub fn between(board: &Board, aggressor: i32, victim: i32) -> Result<Crosstalk, String> {
    extract::between(board, aggressor, victim)
}

impl Crosstalk {
    pub fn totals(&self) -> Totals {
        let along = |of: &dyn Fn(&Line) -> f64| self.sections.iter().map(|section| of(&section.line) * section.length_nm * 1e-9).sum::<f64>();
        Totals {
            length_mm: self.sections.iter().map(|section| section.length_nm).sum::<f64>() / 1e6,
            least_gap_mm: self.sections.iter().map(|section| section.shape.gap_nm).fold(f64::INFINITY, f64::min) / 1e6,
            ohm: [0, 1].map(|trace| along(&|line| line.ohm_per_m[trace])),
            nanohenry: [0, 1].map(|trace| along(&|line| line.henry_per_m[trace]) * 1e9),
            mutual_nanohenry: along(&|line| line.mutual_henry_per_m) * 1e9,
            picofarad: [0, 1].map(|trace| along(&|line| line.farad_per_m[trace]) * 1e12),
            mutual_picofarad: along(&|line| line.mutual_farad_per_m) * 1e12,
        }
    }

    pub fn noise(&self, drive: &Drive) -> Result<Noise, String> {
        drive.check()?;
        Ok(noise::worst(&self.sections, drive))
    }

    pub fn signal_trace(&self, drive: &Drive, same_way: bool) -> Result<SignalTrace, String> {
        noise::trace(&self.sections, drive, same_way)
    }

    pub fn subcircuit(&self, board: &Board, drive: &Drive) -> String {
        spice::subcircuit(self, board, drive)
    }

    pub fn deck(&self, board: &Board, drive: &Drive, noise: &Noise) -> String {
        spice::deck(self, board, drive, noise)
    }

    pub fn notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = self.skipped.iter().map(|(why, nm)| format!("{:.1} mm {} is left out", nm / 1e6, why.said())).collect();
        if self.apart_nm >= 1e5 {
            notes.push("the traces between the sections are left out, so the timing is approximate".into());
        }
        if self.pour_beside {
            notes.push("a pour on the same layer beside the traces is left out, so the real noise is usually lower".into());
        }
        if !self.stackup_from_board {
            notes.push("the board has no stackup of its own, so KiCad's default one is used".into());
        }
        notes
    }
}
