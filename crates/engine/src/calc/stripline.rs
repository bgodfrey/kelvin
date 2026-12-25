// Port of KiCad 10.0.8 common/transline_calculations/stripline.cpp.

use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StriplineInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub substrate_height_m: f64,
    pub distance_to_top_plane_m: f64,
    pub conductor_thickness_m: f64,
    pub mur_conductor: f64,
    pub width_m: f64,
    pub length_m: f64,
    pub z0_ohm: f64,
}

impl Default for StriplineInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            tan_delta: 2e-2,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            substrate_height_m: 0.2e-3,
            distance_to_top_plane_m: 0.2e-3,
            conductor_thickness_m: 0.035e-3,
            mur_conductor: 1.0,
            width_m: 0.2e-3,
            length_m: 50e-3,
            z0_ohm: 50.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StriplineOutput {
    pub z0_ohm: f64,
    pub angle_rad: f64,
    pub length_m: f64,
    pub width_m: f64,
    pub epsilon_eff: f64,
    pub unit_prop_delay_ps_per_cm: f64,
    pub conductor_loss_db: f64,
    pub dielectric_loss_db: f64,
    pub skin_depth_m: f64,
    pub statuses: Vec<ParamStatus>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Stripline {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub sigma: f64,
    pub frequency_hz: f64,
    pub h: f64,
    pub a: f64,
    pub t: f64,
    pub murc: f64,
    pub width: f64,
    pub length: f64,
    pub z0: f64,
    pub ang_l: f64,
    pub epsilon_eff: f64,
    pub skin_depth: f64,
    pub loss_conductor: f64,
    pub loss_dielectric: f64,
    pub unit_prop_delay: f64,
}

impl Stripline {
    fn new(i: &StriplineInput) -> Self {
        let sigma = 1.0 / i.rho_ohm_m;
        Self {
            epsilon_r: i.epsilon_r,
            tan_delta: i.tan_delta,
            sigma,
            frequency_hz: i.frequency_hz,
            h: i.substrate_height_m,
            a: i.distance_to_top_plane_m,
            t: i.conductor_thickness_m,
            murc: i.mur_conductor,
            width: i.width_m,
            length: i.length_m,
            z0: i.z0_ohm,
            epsilon_eff: 1.0,
            skin_depth: skin_depth_m(i.frequency_hz, i.mur_conductor, sigma),
            ..Default::default()
        }
    }

    fn output(&self, synthesis: bool) -> StriplineOutput {
        let invalid = self.a + self.t >= self.h;
        let (hi, lo) = output_input_levels(synthesis);
        let z0_bad = if synthesis { bad_negative(self.z0) } else { invalid };
        let statuses = vec![
            param("z0", z0_bad, Status::Warning),
            param("angle", bad_negative(self.ang_l), hi),
            param("length", bad_negative(self.length), lo),
            param("width", bad_non_positive(self.width) || (synthesis && invalid), lo),
            param("distance_to_top_plane", invalid, Status::Warning),
            param("conductor_thickness", invalid, Status::Warning),
            param("substrate_height", invalid, Status::Warning),
        ];
        StriplineOutput {
            z0_ohm: self.z0,
            angle_rad: self.ang_l,
            length_m: self.length,
            width_m: self.width,
            epsilon_eff: self.epsilon_eff,
            unit_prop_delay_ps_per_cm: self.unit_prop_delay,
            conductor_loss_db: self.loss_conductor,
            dielectric_loss_db: self.loss_dielectric,
            skin_depth_m: self.skin_depth,
            statuses,
        }
    }

    fn line_impedance(&self, height: f64) -> (f64, f64) {
        let hmt = height - self.t;
        let mut ac = (self.frequency_hz / self.sigma / 17.2).sqrt();
        let zl;

        if self.width / hmt >= 0.35 {
            let mut z = self.width
                + (2.0 * height * ((2.0 * height - self.t) / hmt).ln()
                    - self.t * (height * height / hmt / hmt - 1.0).ln())
                    / PI;
            z = ZF0 * hmt / self.epsilon_r.sqrt() / 4.0 / z;
            zl = z;

            ac *= 2.02e-6 * self.epsilon_r * zl / hmt;
            ac *= 1.0
                + 2.0 * self.width / hmt
                + (height + self.t) / hmt / PI * (2.0 * height / self.t - 1.0).ln();
        } else {
            let mut tdw = self.t / self.width;

            if self.t / self.width > 1.0 {
                tdw = self.width / self.t;
            }

            let mut de = 1.0 + tdw / PI * (1.0 + (4.0 * PI / tdw).ln()) + 0.236 * tdw.powf(1.65);

            if self.t / self.width > 1.0 {
                de *= self.t / 2.0;
            } else {
                de *= self.width / 2.0;
            }

            zl = ZF0 / 2.0 / PI / self.epsilon_r.sqrt() * (4.0 * height / PI / de).ln();

            ac *= 0.01141 / zl / de;
            ac *= de / height
                + 0.5
                + tdw / 2.0 / PI
                + 0.5 / PI * (4.0 * PI / tdw).ln()
                + 0.1947 * tdw.powf(0.65)
                - 0.0767 * tdw.powf(1.65);
        }

        (zl, ac)
    }

    pub(crate) fn synthesize(&mut self) -> bool {
        minimise_z0_error_1d(self, |l| &mut l.width, |l| &mut l.z0, 250)
    }
}

impl Analyse for Stripline {
    fn analyse(&mut self) {
        self.skin_depth = skin_depth_m(self.frequency_hz, self.murc, self.sigma);
        self.epsilon_eff = self.epsilon_r;

        let t = self.t;
        let a = self.a;
        let h = self.h;
        let (z1, ac1) = self.line_impedance(2.0 * a + t);
        let (z2, ac2) = self.line_impedance(2.0 * (h - a) - t);
        self.z0 = 2.0 / (1.0 / z1 + 1.0 / z2);
        self.loss_conductor = self.length * (ac1 + ac2);
        self.loss_dielectric = log2db()
            * self.length
            * (PI / C0)
            * self.frequency_hz
            * self.epsilon_r.sqrt()
            * self.tan_delta;

        self.ang_l = 2.0 * PI * self.length * self.epsilon_r.sqrt() * self.frequency_hz / C0;

        self.unit_prop_delay = unit_propagation_delay_ps_per_cm(self.epsilon_eff);
    }
}

pub fn analyse(input: &StriplineInput) -> StriplineOutput {
    let mut line = Stripline::new(input);
    line.analyse();
    line.output(false)
}

pub fn synthesize(input: &StriplineInput) -> Synthesis<StriplineOutput> {
    let mut line = Stripline::new(input);
    let converged = line.synthesize();
    Synthesis {
        converged,
        result: line.output(true),
    }
}
