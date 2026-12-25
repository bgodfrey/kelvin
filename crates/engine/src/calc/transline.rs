// Port of KiCad 10.0.8 common/transline_calculations/transline_calculation_base.cpp and units.h.

use serde::Serialize;
use std::f64::consts::{FRAC_PI_2, PI};

pub const MU0: f64 = 12.566370614e-7;
pub const E0: f64 = 8.854e-12;
pub const C0: f64 = 299792458.0;
pub const ZF0: f64 = 376.730313668;
pub const MAX_ERROR: f64 = 0.000001;
pub const UNIT_MIL_M: f64 = 1e-5 * 2.54;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Status {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ParamStatus {
    pub param: &'static str,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Synthesis<T> {
    pub converged: bool,
    pub result: T,
}

pub fn bad_negative(v: f64) -> bool {
    !v.is_finite() || v < 0.0
}

pub fn bad_non_positive(v: f64) -> bool {
    !v.is_finite() || v <= 0.0
}

pub fn status(bad: bool, level: Status) -> Status {
    if bad {
        level
    } else {
        Status::Ok
    }
}

pub fn param(param: &'static str, bad: bool, level: Status) -> ParamStatus {
    ParamStatus {
        param,
        status: status(bad, level),
    }
}

pub fn output_input_levels(synthesis: bool) -> (Status, Status) {
    if synthesis { (Status::Warning, Status::Error) } else { (Status::Error, Status::Warning) }
}

pub fn log2db() -> f64 {
    20.0 / 10f64.ln()
}

pub fn skin_depth_m(frequency_hz: f64, murc: f64, sigma_s_per_m: f64) -> f64 {
    1.0 / (PI * frequency_hz * murc * MU0 * sigma_s_per_m).sqrt()
}

pub fn unit_propagation_delay_ps_per_cm(epsilon_eff: f64) -> f64 {
    epsilon_eff.sqrt() * (1.0e10 / 2.99e8)
}

pub fn coth(x: f64) -> f64 {
    ((2.0 * x).exp() + 1.0) / ((2.0 * x).exp() - 1.0)
}

pub fn sech(x: f64) -> f64 {
    2.0 / (x.exp() + (-x).exp())
}

pub fn elliptic_integral(arg: f64) -> (f64, f64) {
    const NR_EPSI: f64 = 2.2204460492503131e-16;
    const I_MAX: usize = 16;

    if arg == 1.0 {
        return (f64::INFINITY, 0.0);
    }
    if arg.is_infinite() && arg < 0.0 {
        return (0.0, f64::INFINITY);
    }

    let mut fk = 1.0;
    let mut fe = 1.0;
    let mut da = arg;
    if arg < 0.0 {
        fk = 1.0 / (1.0 - arg).sqrt();
        fe = (1.0 - arg).sqrt();
        da = -arg / (1.0 - arg);
    }

    let mut a = 1.0;
    let mut b = (1.0 - da).sqrt();
    let mut c = da.sqrt();
    let mut fr = 0.5;
    let mut s = fr * c * c;

    let mut i = 0;
    while i < I_MAX {
        let t = (a + b) / 2.0;
        c = (a - b) / 2.0;
        b = (a * b).sqrt();
        a = t;
        fr *= 2.0;
        s += fr * c * c;
        if c / a < NR_EPSI {
            break;
        }
        i += 1;
    }

    if i >= I_MAX {
        return (0.0, 0.0);
    }

    let mut k = FRAC_PI_2 / a;
    let mut e = FRAC_PI_2 * (1.0 - s) / a;
    if arg < 0.0 {
        k *= fk;
        e *= fe;
    }
    (k, e)
}

pub fn ellipk(k: f64) -> f64 {
    elliptic_integral(k).0
}

pub trait Analyse {
    fn analyse(&mut self);
}

pub fn minimise_z0_error_1d<L: Analyse>(
    line: &mut L,
    var: fn(&mut L) -> &mut f64,
    z0: fn(&mut L) -> &mut f64,
    max_iterations: u32,
) -> bool {
    if !z0(line).is_finite() {
        *var(line) = f64::NAN;
        return false;
    }

    if !var(line).is_finite() || *var(line) == 0.0 {
        *var(line) = 0.001;
    }

    let z0_dest = *z0(line);

    let mut iteration = 0;

    line.analyse();
    let mut z0_current = *z0(line);

    let mut error = (z0_dest - z0_current).abs();

    while error > MAX_ERROR {
        iteration += 1;
        let increment = *var(line) / 100.0;
        *var(line) += increment;

        line.analyse();
        let z0_result = *z0(line);

        let mut slope = (z0_result - z0_current) / increment;
        slope = (z0_dest - z0_current) / slope - increment;
        *var(line) += slope;

        if *var(line) <= 0.0 {
            *var(line) = increment;
        }

        line.analyse();
        z0_current = *z0(line);
        error = (z0_dest - z0_current).abs();

        if iteration > max_iterations {
            break;
        }
    }

    error <= MAX_ERROR
}
