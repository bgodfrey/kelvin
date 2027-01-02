use super::{Drive, Line, Section};

const RAMP_SHARE: f64 = 0.8;
const RUNGS_PER_RAMP: f64 = 20.0;
const STEPS_PER_RAMP: f64 = 40.0;
const MOST_RUNGS: f64 = 200.0;
const MOST_STEPS: f64 = 10_000.0;
const TRIPS: f64 = 20.0;
const SETTLE: f64 = 5.0;

type Pair = [f64; 2];
type Square = [[f64; 2]; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub volts: f64,
    pub at_ns: f64,
    pub same_way: bool,
}

pub(super) struct Rungs<'a> {
    pub line: &'a Line,
    pub count: usize,
    pub metres: f64,
}

fn one_way(sections: &[Section]) -> f64 {
    sections.iter().map(|section| section.line.seconds_per_m() * section.length_nm * 1e-9).sum()
}

pub(super) fn ramp_s(drive: &Drive) -> f64 {
    drive.rise_ns * 1e-9 / RAMP_SHARE
}

pub(super) fn rungs<'a>(sections: &'a [Section], drive: &Drive) -> impl Iterator<Item = Rungs<'a>> {
    let finest = (one_way(sections) / MOST_RUNGS).max(ramp_s(drive) / RUNGS_PER_RAMP);
    sections.iter().map(move |section| {
        let metres = section.length_nm * 1e-9;
        let count = (section.line.seconds_per_m() * metres / finest).ceil().max(1.0);
        Rungs { line: &section.line, count: count as usize, metres: metres / count }
    })
}

fn times(m: &Square, v: Pair) -> Pair {
    [m[0][0] * v[0] + m[0][1] * v[1], m[1][0] * v[0] + m[1][1] * v[1]]
}

fn product(a: &Square, b: &Square) -> Square {
    let columns = [times(a, [b[0][0], b[1][0]]), times(a, [b[0][1], b[1][1]])];
    [[columns[0][0], columns[1][0]], [columns[0][1], columns[1][1]]]
}

fn sum(a: Square, b: &Square, scale: f64) -> Square {
    [[a[0][0] + scale * b[0][0], a[0][1] + scale * b[0][1]], [a[1][0] + scale * b[1][0], a[1][1] + scale * b[1][1]]]
}

fn inverse(m: &Square) -> Square {
    let determinant = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    [[m[1][1] / determinant, -m[0][1] / determinant], [-m[1][0] / determinant, m[0][0] / determinant]]
}

fn joined([first, second]: Pair, mutual: f64) -> Square {
    [[first, mutual], [mutual, second]]
}

struct Ladder {
    branch: Vec<Square>,
    hold: Vec<Square>,
    charge: Vec<Square>,
    solved: Vec<Square>,
}

impl Ladder {
    fn new(sections: &[Section], drive: &Drive, same_way: bool, dt: f64) -> Ladder {
        let mut branch = Vec::new();
        let mut hold = Vec::new();
        let mut charge = vec![[[0.0; 2]; 2]];
        for rung in rungs(sections, drive) {
            let Line { ohm_per_m, henry_per_m, mutual_henry_per_m, farad_per_m, mutual_farad_per_m } = *rung.line;
            let coil = joined(henry_per_m.map(|henry| 2.0 / dt * henry * rung.metres), 2.0 / dt * mutual_henry_per_m * rung.metres);
            let resistance = joined(ohm_per_m.map(|ohm| ohm * rung.metres), 0.0);
            let half = joined(farad_per_m.map(|farad| (farad + mutual_farad_per_m) * rung.metres / dt), -mutual_farad_per_m * rung.metres / dt);
            for _ in 0..rung.count {
                branch.push(inverse(&sum(coil, &resistance, 1.0)));
                hold.push(sum(coil, &resistance, -1.0));
                let last = charge.len() - 1;
                charge[last] = sum(charge[last], &half, 1.0);
                charge.push(half);
            }
        }
        let last = charge.len() - 1;
        let load = 2.0 / dt * drive.load_pf * 1e-12;
        let victim_load = if same_way { last } else { 0 };
        charge[last][0][0] += load;
        charge[victim_load][1][1] += load;
        let mut diagonal = charge.clone();
        diagonal[0][0][0] += 1.0 / drive.driver_ohm;
        diagonal[last][0][0] += 1.0 / drive.load_ohm;
        diagonal[last - victim_load][1][1] += 1.0 / drive.victim_ohm;
        diagonal[victim_load][1][1] += 1.0 / drive.load_ohm;
        for (at, conductance) in branch.iter().enumerate() {
            diagonal[at] = sum(diagonal[at], conductance, 1.0);
            diagonal[at + 1] = sum(diagonal[at + 1], conductance, 1.0);
        }
        let mut solved: Vec<Square> = Vec::with_capacity(diagonal.len());
        for (at, own) in diagonal.into_iter().enumerate() {
            let left = match at.checked_sub(1) {
                Some(before) => sum(own, &product(&product(&branch[before], &solved[before]), &branch[before]), -1.0),
                None => own,
            };
            solved.push(inverse(&left));
        }
        Ladder { branch, hold, charge, solved }
    }

    fn solve(&self, given: &mut [Pair]) {
        for at in 1..given.len() {
            let carried = times(&self.branch[at - 1], times(&self.solved[at - 1], given[at - 1]));
            given[at] = [given[at][0] + carried[0], given[at][1] + carried[1]];
        }
        let last = given.len() - 1;
        given[last] = times(&self.solved[last], given[last]);
        for at in (0..last).rev() {
            let next = times(&self.branch[at], given[at + 1]);
            given[at] = times(&self.solved[at], [given[at][0] + next[0], given[at][1] + next[1]]);
        }
    }
}

fn peak(sections: &[Section], drive: &Drive, same_way: bool, mut sample: impl FnMut(f64, f64, f64, f64)) -> Noise {
    let ramp = ramp_s(drive);
    let slowest = drive.driver_ohm.max(drive.victim_ohm).min(drive.load_ohm);
    let farads: f64 = sections.iter().map(|section| (section.line.farad_per_m[0].max(section.line.farad_per_m[1]) + section.line.mutual_farad_per_m) * section.length_nm * 1e-9).sum::<f64>() + drive.load_pf * 1e-12;
    let span = ramp + TRIPS * one_way(sections) + SETTLE * slowest * farads;
    let dt = (ramp / STEPS_PER_RAMP).max(span / MOST_STEPS);
    let ladder = Ladder::new(sections, drive, same_way, dt);
    let nodes = ladder.charge.len();
    let listened = if same_way { nodes - 1 } else { 0 };
    let mut volts = vec![[0.0; 2]; nodes];
    let mut stored = vec![[0.0; 2]; nodes];
    let mut amps = vec![[0.0; 2]; ladder.branch.len()];
    let mut worst = Noise { volts: 0.0, at_ns: 0.0, same_way };
    for step in 1..=(span / dt).ceil() as usize {
        let now = step as f64 * dt;
        let mut next: Vec<Pair> = volts.iter().zip(&stored).zip(&ladder.charge).map(|((v, i), charge)| {
            let kept = times(charge, *v);
            [kept[0] + i[0], kept[1] + i[1]]
        }).collect();
        next[0][0] += drive.volts * (now / ramp).min(1.0) / drive.driver_ohm;
        let pushed: Vec<Pair> = amps.iter().enumerate().map(|(at, i)| {
            let held = times(&ladder.hold[at], *i);
            times(&ladder.branch[at], [volts[at][0] - volts[at + 1][0] + held[0], volts[at][1] - volts[at + 1][1] + held[1]])
        }).collect();
        for (at, i) in pushed.iter().enumerate() {
            for line in 0..2 {
                next[at][line] -= i[line];
                next[at + 1][line] += i[line];
            }
        }
        ladder.solve(&mut next);
        for (at, i) in amps.iter_mut().enumerate() {
            let driven = times(&ladder.branch[at], [next[at][0] - next[at + 1][0], next[at][1] - next[at + 1][1]]);
            *i = [driven[0] + pushed[at][0], driven[1] + pushed[at][1]];
        }
        for (at, i) in stored.iter_mut().enumerate() {
            let change = times(&ladder.charge[at], [next[at][0] - volts[at][0], next[at][1] - volts[at][1]]);
            *i = [change[0] - i[0], change[1] - i[1]];
        }
        volts = next;
        sample(now, volts[0][0], volts[nodes - 1][0], volts[listened][1]);
        if volts[listened][1].abs() > worst.volts.abs() {
            worst = Noise { volts: volts[listened][1], at_ns: now * 1e9, same_way };
        }
    }
    worst
}

pub(super) fn worst(sections: &[Section], drive: &Drive) -> Noise {
    let [same, against] = [true, false].map(|same_way| peak(sections, drive, same_way, |_, _, _, _| {}));
    if against.volts.abs() > same.volts.abs() { against } else { same }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct SignalTrace {
    pub load_ohm: f64,
    pub reference_ohm: f64,
    pub receiver_dc_v: f64,
    pub receiver_peak_v: f64,
    pub reflected_peak_v: f64,
    pub quiet_peak_v: f64,
    pub quiet_peak_ns: f64,
    pub samples: Vec<[f64; 5]>,
}

pub(super) fn trace(sections: &[Section], drive: &Drive, same_way: bool) -> Result<SignalTrace, String> {
    drive.check()?;
    let first = sections.first().ok_or("No coupled trace sections")?.line;
    let reference_ohm = (first.henry_per_m[0] / (first.farad_per_m[0] + first.mutual_farad_per_m)).sqrt();
    let copper: f64 = sections.iter().map(|s| s.line.ohm_per_m[0] * s.length_nm * 1e-9).sum();
    let receiver_dc_v = drive.volts * drive.load_ohm / (drive.driver_ohm + copper + drive.load_ohm);
    let mut samples = vec![[0.0; 5]];
    let mut receiver_peak_v = 0.0_f64;
    let mut reflected_peak_v = 0.0_f64;
    let ramp = ramp_s(drive);
    let noise = peak(sections, drive, same_way, |time, source, received, quiet| {
        let current = (drive.volts * (time / ramp).min(1.0) - source) / drive.driver_ohm;
        let reflected = (source - reference_ohm * current) / 2.0;
        receiver_peak_v = receiver_peak_v.max(received);
        if reflected.abs() > reflected_peak_v.abs() {
            reflected_peak_v = reflected;
        }
        samples.push([time * 1e9, source, received, reflected, quiet]);
    });
    if samples.iter().flatten().any(|v| !v.is_finite()) {
        return Err("The coupled line calculation did not converge".into());
    }
    Ok(SignalTrace {
        load_ohm: drive.load_ohm, reference_ohm, receiver_dc_v, receiver_peak_v,
        reflected_peak_v, quiet_peak_v: noise.volts, quiet_peak_ns: noise.at_ns, samples,
    })
}
