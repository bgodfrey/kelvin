// Port of KiCad 10.0.8 pcb_calculator/transline/coplanar.cpp.

use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoplanarSolveFor {
    Width,
    Gap,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoplanarInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub substrate_height_m: f64,
    pub conductor_thickness_m: f64,
    pub mur_conductor: f64,
    pub width_m: f64,
    pub gap_m: f64,
    pub length_m: f64,
    pub z0_ohm: f64,
    pub angle_rad: f64,
    pub back_metal: bool,
}

impl Default for CoplanarInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            tan_delta: 2e-2,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            substrate_height_m: 0.2e-3,
            conductor_thickness_m: 0.035e-3,
            mur_conductor: 1.0,
            width_m: 0.2e-3,
            gap_m: 0.2e-3,
            length_m: 50e-3,
            z0_ohm: 50.0,
            angle_rad: 0.0,
            back_metal: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoplanarOutput {
    pub z0_ohm: f64,
    pub angle_rad: f64,
    pub width_m: f64,
    pub gap_m: f64,
    pub length_m: f64,
    pub epsilon_eff: f64,
    pub unit_prop_delay_ps_per_cm: f64,
    pub conductor_loss_db: f64,
    pub dielectric_loss_db: f64,
    pub skin_depth_m: f64,
    pub statuses: Vec<ParamStatus>,
}

#[derive(Debug, Clone, Default)]
struct Coplanar {
    epsilon_r: f64,
    tan_delta: f64,
    sigma: f64,
    frequency_hz: f64,
    h: f64,
    t: f64,
    murc: f64,
    width: f64,
    gap: f64,
    length: f64,
    z0: f64,
    ang_l: f64,
    back_metal: bool,
    epsilon_eff: f64,
    skin_depth: f64,
    loss_conductor: f64,
    loss_dielectric: f64,
    unit_prop_delay: f64,
}

impl Coplanar {
    fn new(i: &CoplanarInput) -> Self {
        let sigma = 1.0 / i.rho_ohm_m;
        Self {
            epsilon_r: i.epsilon_r,
            tan_delta: i.tan_delta,
            sigma,
            frequency_hz: i.frequency_hz,
            h: i.substrate_height_m,
            t: i.conductor_thickness_m,
            murc: i.mur_conductor,
            width: i.width_m,
            gap: i.gap_m,
            length: i.length_m,
            z0: i.z0_ohm,
            ang_l: i.angle_rad,
            back_metal: i.back_metal,
            epsilon_eff: 1.0,
            skin_depth: skin_depth_m(i.frequency_hz, i.mur_conductor, sigma),
            ..Default::default()
        }
    }

    fn output(&self, synthesis: Option<CoplanarSolveFor>) -> CoplanarOutput {
        let (hi, lo) = output_input_levels(synthesis.is_some());
        let level = |selected: bool| {
            if synthesis.is_some() && selected {
                Status::Error
            } else {
                Status::Warning
            }
        };
        CoplanarOutput {
            z0_ohm: self.z0,
            angle_rad: self.ang_l,
            width_m: self.width,
            gap_m: self.gap,
            length_m: self.length,
            epsilon_eff: self.epsilon_eff,
            unit_prop_delay_ps_per_cm: self.unit_prop_delay,
            conductor_loss_db: self.loss_conductor,
            dielectric_loss_db: self.loss_dielectric,
            skin_depth_m: self.skin_depth,
            statuses: vec![
                param(
                    "gap",
                    bad_non_positive(self.gap),
                    level(synthesis == Some(CoplanarSolveFor::Gap)),
                ),
                param(
                    "width",
                    bad_non_positive(self.width),
                    level(synthesis == Some(CoplanarSolveFor::Width)),
                ),
                param("length", bad_negative(self.length), lo),
                param("z0", bad_negative(self.z0), hi),
                param("angle", bad_negative(self.ang_l), hi),
            ],
        }
    }

    fn synthesize(&mut self, solve_for: CoplanarSolveFor) -> bool {
        let z0_dest = self.z0;
        let angl_l_dest = self.ang_l;

        let var: fn(&mut Self) -> &mut f64 = match solve_for {
            CoplanarSolveFor::Width => |l| &mut l.width,
            CoplanarSolveFor::Gap => |l| &mut l.gap,
        };
        let converged = minimise_z0_error_1d(self, var, |l| &mut l.z0, 100);
        if !z0_dest.is_finite() {
            return false;
        }

        self.z0 = z0_dest;
        self.ang_l = angl_l_dest;
        self.length = C0 / self.frequency_hz / self.epsilon_eff.sqrt() * self.ang_l / 2.0 / PI;
        self.analyse();

        self.z0 = z0_dest;
        self.ang_l = angl_l_dest;
        self.length = C0 / self.frequency_hz / self.epsilon_eff.sqrt() * self.ang_l / 2.0 / PI;
        converged
    }
}

impl Analyse for Coplanar {
    fn analyse(&mut self) {
        self.skin_depth = skin_depth_m(self.frequency_hz, self.murc, self.sigma);

        let k1 = self.width / (self.width + self.gap + self.gap);
        let kk1 = ellipk(k1);
        let kpk1 = ellipk((1.0 - k1 * k1).sqrt());
        let q1 = kk1 / kpk1;

        let mut q3 = 0.0;
        let mut er0;
        let mut zl_factor;

        if self.back_metal {
            let k3 = ((PI / 4.0) * (self.width / self.h)).tanh()
                / ((PI / 4.0) * (self.width + self.gap + self.gap) / self.h).tanh();
            q3 = ellipk(k3) / ellipk((1.0 - k3 * k3).sqrt());
            let qz = 1.0 / (q1 + q3);
            er0 = 1.0 + q3 * qz * (self.epsilon_r - 1.0);
            zl_factor = ZF0 / 2.0 * qz;
        } else {
            let k2 = ((PI / 4.0) * (self.width / self.h)).sinh()
                / ((PI / 4.0) * (self.width + self.gap + self.gap) / self.h).sinh();
            let q2 = ellipk(k2) / ellipk((1.0 - k2 * k2).sqrt());
            er0 = 1.0 + (self.epsilon_r - 1.0) / 2.0 * q2 / q1;
            zl_factor = ZF0 / 4.0 / q1;
        }

        if self.t > 0.0 {
            let d = (self.t * 1.25 / PI) * (1.0 + (4.0 * PI * self.width / self.t).ln());
            let se = self.gap - d;
            let we = self.width + d;

            let ke = we / (we + se + se);
            let qe = ellipk(ke) / ellipk((1.0 - ke * ke).sqrt());

            if self.back_metal {
                let qz = 1.0 / (qe + q3);
                er0 = 1.0 + q3 * qz * (self.epsilon_r - 1.0);
                zl_factor = ZF0 / 2.0 * qz;
            } else {
                zl_factor = ZF0 / 4.0 / qe;
            }

            er0 -= (0.7 * (er0 - 1.0) * self.t / self.gap) / (q1 + (0.7 * self.t / self.gap));
        }

        let sr_er = self.epsilon_r.sqrt();
        let sr_er0 = er0.sqrt();

        let fte = (C0 / 4.0) / (self.h * (self.epsilon_r - 1.0).sqrt());

        let p = (self.width / self.h).ln();
        let u = 0.54 - (0.64 - 0.015 * p) * p;
        let v = 0.43 - (0.86 - 0.54 * p) * p;
        let g = (u * (self.width / self.gap).ln() + v).exp();

        let mut ac = 0.0;

        if self.t > 0.0 {
            let n = (1.0 - k1) * 8.0 * PI / (self.t * (1.0 + k1));
            let a = self.width / 2.0;
            let b = a + self.gap;
            ac = (PI + (n * a).ln()) / a + (PI + (n * b).ln()) / b;
        }

        let ac_factor = ac / (4.0 * ZF0 * kk1 * kpk1 * (1.0 - k1 * k1));
        let ad_factor = (self.epsilon_r / (self.epsilon_r - 1.0)) * self.tan_delta * PI / C0;

        let mut sr_er_f = sr_er0;

        sr_er_f += (sr_er - sr_er0) / (1.0 + g * (self.frequency_hz / fte).powf(-1.8));

        self.loss_conductor = 20.0 / 10f64.ln()
            * self.length
            * ac_factor
            * sr_er0
            * (PI * MU0 * self.frequency_hz / self.sigma).sqrt();
        self.loss_dielectric = 20.0 / 10f64.ln()
            * self.length
            * ad_factor
            * self.frequency_hz
            * (sr_er_f * sr_er_f - 1.0)
            / sr_er_f;

        self.ang_l = 2.0 * PI * self.length * sr_er_f * self.frequency_hz / C0;

        self.epsilon_eff = sr_er_f * sr_er_f;
        self.z0 = zl_factor / sr_er_f;

        self.unit_prop_delay = unit_propagation_delay_ps_per_cm(self.epsilon_eff);
    }
}

pub fn analyse(input: &CoplanarInput) -> CoplanarOutput {
    let mut line = Coplanar::new(input);
    line.analyse();
    line.output(None)
}

pub fn synthesize(input: &CoplanarInput, solve_for: CoplanarSolveFor) -> Synthesis<CoplanarOutput> {
    let mut line = Coplanar::new(input);
    let converged = line.synthesize(solve_for);
    Synthesis {
        converged,
        result: line.output(Some(solve_for)),
    }
}
