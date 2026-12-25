// Port of KiCad 10.0.8 pcb_calculator/transline/coax.cpp.

use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoaxSolveFor {
    InnerDiameter,
    OuterDiameter,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoaxInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub mur_insulator: f64,
    pub mur_conductor: f64,
    pub inner_diameter_m: f64,
    pub outer_diameter_m: f64,
    pub length_m: f64,
    pub z0_ohm: f64,
    pub angle_rad: f64,
}

impl Default for CoaxInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            tan_delta: 2e-2,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            mur_insulator: 1.0,
            mur_conductor: 1.0,
            inner_diameter_m: 1e-3,
            outer_diameter_m: 8e-3,
            length_m: 50e-3,
            z0_ohm: 50.0,
            angle_rad: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoaxOutput {
    pub z0_ohm: f64,
    pub angle_rad: f64,
    pub inner_diameter_m: f64,
    pub outer_diameter_m: f64,
    pub length_m: f64,
    pub epsilon_eff: f64,
    pub conductor_loss_db: f64,
    pub dielectric_loss_db: f64,
    pub te_modes: String,
    pub tm_modes: String,
    pub statuses: Vec<ParamStatus>,
}

fn output(i: &CoaxInput, z0: f64, angle: f64, d_in: f64, d_out: f64, length: f64, synthesis: Option<CoaxSolveFor>) -> CoaxOutput {
    let sigma = 1.0 / i.rho_ohm_m;
    let f = i.frequency_hz;
    let mur = i.mur_insulator;

    let alphad = (PI / C0) * f * i.epsilon_r.sqrt() * i.tan_delta * 20.0 / 10f64.ln();
    let rs = (PI * f * i.mur_conductor * MU0 / sigma).sqrt();
    let alphac = i.epsilon_r.sqrt() * (((1.0 / d_in) + (1.0 / d_out)) / (d_out / d_in).ln()) * (rs / ZF0)
        * 20.0
        / 10f64.ln();

    let mut te_modes = String::new();
    let n = 1.0;
    let mut cutoff = C0 / (PI * (d_out + mur) / n);
    if cutoff > f {
        te_modes.push_str("none");
    } else {
        te_modes.push_str("H(1,1) ");
        let mut m = 2;
        cutoff = C0 / (2.0 * (d_out - mur) / f64::from(m - 1));
        while cutoff <= f && m < 10 {
            te_modes.push_str(&format!("H(n,{m}) "));
            m += 1;
            cutoff = C0 / (2.0 * (d_out - mur) / f64::from(m - 1));
        }
    }

    let mut tm_modes = String::new();
    let mut m = 1;
    cutoff = C0 / (2.0 * (d_out - mur) / f64::from(m));
    if cutoff > f {
        tm_modes.push_str("none");
    } else {
        while cutoff <= f && m < 10 {
            tm_modes.push_str(&format!("E(n,{m}) "));
            m += 1;
            cutoff = C0 / (2.0 * (d_out - mur) / f64::from(m));
        }
    }

    let (hi, lo) = output_input_levels(synthesis.is_some());
    let crossed = d_in > d_out;
    let diameter = |name, bad: bool, selected: bool| match synthesis {
        None => param(name, bad || crossed, Status::Warning),
        Some(_) if selected && (bad || crossed) => param(name, true, Status::Error),
        Some(_) => param(name, bad, Status::Warning),
    };

    CoaxOutput {
        z0_ohm: z0,
        angle_rad: angle,
        inner_diameter_m: d_in,
        outer_diameter_m: d_out,
        length_m: length,
        epsilon_eff: i.epsilon_r,
        conductor_loss_db: alphac * length,
        dielectric_loss_db: alphad * length,
        te_modes,
        tm_modes,
        statuses: vec![
            diameter(
                "inner_diameter",
                bad_non_positive(d_in),
                synthesis == Some(CoaxSolveFor::InnerDiameter),
            ),
            diameter(
                "outer_diameter",
                bad_non_positive(d_out),
                synthesis == Some(CoaxSolveFor::OuterDiameter),
            ),
            param("length", bad_negative(length), lo),
            param("z0", bad_negative(z0), hi),
            param("angle", bad_negative(angle), hi),
        ],
    }
}

pub fn analyse(i: &CoaxInput) -> CoaxOutput {
    let z0 = (ZF0 / 2.0 / PI / i.epsilon_r.sqrt()) * (i.outer_diameter_m / i.inner_diameter_m).ln();

    let lambda_g = (C0 / i.frequency_hz) / (i.epsilon_r * i.mur_insulator).sqrt();
    let angle = (2.0 * PI * i.length_m) / lambda_g;

    output(i, z0, angle, i.inner_diameter_m, i.outer_diameter_m, i.length_m, None)
}

pub fn synthesize(i: &CoaxInput, solve_for: CoaxSolveFor) -> CoaxOutput {
    let mut d_in = i.inner_diameter_m;
    let mut d_out = i.outer_diameter_m;

    match solve_for {
        CoaxSolveFor::InnerDiameter => {
            d_in = d_out / (i.z0_ohm * i.epsilon_r.sqrt() / ZF0 * 2.0 * PI).exp();
        }
        CoaxSolveFor::OuterDiameter => {
            d_out = d_in * (i.z0_ohm * i.epsilon_r.sqrt() / ZF0 * 2.0 * PI).exp();
        }
    }

    let lambda_g = (C0 / i.frequency_hz) / (i.epsilon_r * i.mur_insulator).sqrt();
    let length = (lambda_g * i.angle_rad) / (2.0 * PI);

    output(i, i.z0_ohm, i.angle_rad, d_in, d_out, length, Some(solve_for))
}
