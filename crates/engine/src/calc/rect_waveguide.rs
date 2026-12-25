// Port of KiCad 10.0.8 pcb_calculator/transline/rectwaveguide.cpp.

use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

const MAX_MODE_TEXT: usize = 128;
const MAX_MODE_INDEX: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RectWaveguideInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub mur_insulator: f64,
    pub mur_conductor: f64,
    pub width_a_m: f64,
    pub height_b_m: f64,
    pub length_m: f64,
    pub z0_ohm: f64,
    pub angle_rad: f64,
}

impl Default for RectWaveguideInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            tan_delta: 2e-2,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            mur_insulator: 1.0,
            mur_conductor: 1.0,
            width_a_m: 10e-3,
            height_b_m: 5e-3,
            length_m: 50e-3,
            z0_ohm: 50.0,
            angle_rad: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RectWaveguideOutput {
    pub z0_ohm: f64,
    pub z_field_ohm: f64,
    pub angle_rad: f64,
    pub width_a_m: f64,
    pub height_b_m: f64,
    pub length_m: f64,
    pub epsilon_eff: f64,
    pub conductor_loss_db: f64,
    pub dielectric_loss_db: f64,
    pub te_modes: String,
    pub tm_modes: String,
    pub statuses: Vec<ParamStatus>,
}

#[derive(Debug, Clone)]
struct RectWaveguide {
    i: RectWaveguideInput,
    sigma: f64,
    a: f64,
    length: f64,
    z0: f64,
    ang_l: f64,
    epsilon_eff: f64,
    loss_conductor: f64,
    loss_dielectric: f64,
}

impl RectWaveguide {
    fn new(i: &RectWaveguideInput) -> Self {
        Self {
            i: *i,
            sigma: 1.0 / i.rho_ohm_m,
            a: i.width_a_m,
            length: i.length_m,
            z0: i.z0_ohm,
            ang_l: i.angle_rad,
            epsilon_eff: 1.0,
            loss_conductor: 0.0,
            loss_dielectric: 0.0,
        }
    }

    fn kval_square(&self) -> f64 {
        let kval = 2.0 * PI * self.i.frequency_hz * (self.i.mur_insulator * self.i.epsilon_r).sqrt() / C0;
        kval * kval
    }

    fn kc_square(&self, m: i32, n: i32) -> f64 {
        (f64::from(m) * PI / self.a).powf(2.0) + (f64::from(n) * PI / self.i.height_b_m).powf(2.0)
    }

    fn fc(&self, m: i32, n: i32) -> f64 {
        (self.kc_square(m, n) / self.i.mur_insulator / self.i.epsilon_r).sqrt() * C0 / 2.0 / PI
    }

    fn alphac(&self) -> f64 {
        let a = self.a;
        let b = self.i.height_b_m;
        let f = self.i.frequency_hz;

        let rs = (PI * f * self.i.mur_conductor * MU0 / self.sigma).sqrt();
        let mut ac = 0.0;
        let mmax = (f / self.fc(1, 0)).floor() as i32;
        let nmax = mmax;

        for n in 0..=nmax {
            for m in 1..=mmax {
                let f_c = self.fc(m, n);

                if f > f_c {
                    let mf = f64::from(m);
                    let nf = f64::from(n);
                    match n {
                        0 => {
                            ac += (rs / (b * ZF0 * (1.0 - (f_c / f).powf(2.0)).sqrt()))
                                * (1.0 + ((2.0 * b / a) * (f_c / f).powf(2.0)));
                        }
                        _ => {
                            ac += ((2.0 * rs) / (b * ZF0 * (1.0 - (f_c / f).powf(2.0)).sqrt()))
                                * (((1.0 + (b / a)) * (f_c / f).powf(2.0))
                                    + ((1.0 - (f_c / f).powf(2.0))
                                        * (((b / a) * (((b / a) * mf.powf(2.0)) + nf.powf(2.0)))
                                            / ((b * mf / a).powf(2.0) + nf.powf(2.0)))));
                        }
                    }
                }
            }
        }

        for n in 1..=nmax {
            for m in 1..=mmax {
                let f_c = self.fc(m, n);

                if f > f_c {
                    let mf = f64::from(m);
                    let nf = f64::from(n);
                    ac += ((2.0 * rs) / (b * ZF0 * (1.0 - (f_c / f).powf(2.0)).sqrt()))
                        * (((mf.powf(2.0) * (b / a).powf(3.0)) + nf.powf(2.0))
                            / ((mf * b / a).powf(2.0) + nf.powf(2.0)));
                }
            }
        }

        ac * 20.0 * 1f64.exp().log10()
    }

    fn alphac_cutoff(&self) -> f64 {
        let acc = (self.kc_square(1, 0) - self.kval_square()).sqrt();
        20.0 * 1f64.exp().log10() * acc
    }

    fn alphad(&self) -> f64 {
        let k_square = self.kval_square();
        let beta = (k_square - self.kc_square(1, 0)).sqrt();

        let ad = (k_square * self.i.tan_delta) / (2.0 * beta);
        ad * 20.0 * 1f64.exp().log10()
    }

    fn analyse(&mut self) {
        let k_square = self.kval_square();

        if self.kc_square(1, 0) <= k_square {
            self.z0 = ZF0 * (self.i.mur_insulator / self.i.epsilon_r).sqrt()
                / (1.0 - (self.fc(1, 0) / self.i.frequency_hz).powf(2.0)).sqrt();

            let lambda_g = 2.0 * PI / (k_square - self.kc_square(1, 0)).sqrt();
            self.ang_l = 2.0 * PI * self.length / lambda_g;
            self.loss_conductor = self.alphac() * self.length;
            self.loss_dielectric = self.alphad() * self.length;
            self.epsilon_eff = 1.0 - (self.fc(1, 0) / self.i.frequency_hz).powf(2.0);
        } else {
            self.z0 = 0.0;
            self.ang_l = 0.0;
            self.epsilon_eff = 0.0;
            self.loss_dielectric = 0.0;
            self.loss_conductor = self.alphac_cutoff() * self.length;
        }
    }

    fn synthesize(&mut self) {
        self.a = C0
            / ((self.i.mur_insulator * self.i.epsilon_r).sqrt()
                * 2.0
                * self.i.frequency_hz
                * (1.0
                    - ((ZF0 * (self.i.mur_insulator / self.i.epsilon_r).sqrt()) / self.z0)
                        .powf(2.0))
                .sqrt());

        let k_square = self.kval_square();
        let beta = (k_square - self.kc_square(1, 0)).sqrt();
        let lambda_g = 2.0 * PI / beta;
        self.length = (self.ang_l * lambda_g) / (2.0 * PI);

        if self.kc_square(1, 0) <= k_square {
            self.loss_conductor = self.alphac() * self.length;
            self.loss_dielectric = self.alphad() * self.length;
            self.epsilon_eff = 1.0 - (self.fc(1, 0) / self.i.frequency_hz).powf(2.0);
        } else {
            self.z0 = 0.0;
            self.ang_l = 0.0;
            self.epsilon_eff = 0.0;
            self.loss_dielectric = 0.0;
            self.loss_conductor = self.alphac_cutoff() * self.length;
        }
    }

    fn modes(&self, first_m: i32, first_n: i32, letter: char, cutoff_floor: (i32, i32)) -> String {
        let f = self.i.frequency_hz;
        if f < self.fc(cutoff_floor.0, cutoff_floor.1) {
            return "none".to_string();
        }
        let mut text = String::new();
        let mut m = first_m;
        'outer: while m <= MAX_MODE_INDEX {
            let mut n = first_n;
            while n <= MAX_MODE_INDEX {
                if !(letter == 'H' && m == 0 && n == 0) && f >= self.fc(m, n) {
                    let txt = format!("{letter}({m},{n}) ");
                    if text.len() + txt.len() + 5 < MAX_MODE_TEXT {
                        text.push_str(&txt);
                    } else {
                        text.push_str("...");
                        break 'outer;
                    }
                }
                n += 1;
            }
            m += 1;
        }
        text
    }

    fn output(&self, synthesis: bool) -> RectWaveguideOutput {
        let (hi, lo) = output_input_levels(synthesis);
        let z_field_ohm = ZF0 * (self.kval_square() / (self.kval_square() - self.kc_square(1, 0))).sqrt();
        RectWaveguideOutput {
            z0_ohm: self.z0,
            z_field_ohm,
            angle_rad: self.ang_l,
            width_a_m: self.a,
            height_b_m: self.i.height_b_m,
            length_m: self.length,
            epsilon_eff: self.epsilon_eff,
            conductor_loss_db: self.loss_conductor,
            dielectric_loss_db: self.loss_dielectric,
            te_modes: self.modes(0, 0, 'H', (1, 0)),
            tm_modes: self.modes(1, 1, 'E', (1, 1)),
            statuses: vec![
                param("width_a", bad_non_positive(self.a), lo),
                param("height_b", bad_non_positive(self.i.height_b_m), lo),
                param("z0", bad_negative(self.z0), hi),
                param("angle", bad_negative(self.ang_l), hi),
            ],
        }
    }
}

pub fn analyse(input: &RectWaveguideInput) -> RectWaveguideOutput {
    let mut line = RectWaveguide::new(input);
    line.analyse();
    line.output(false)
}

pub fn synthesize(input: &RectWaveguideInput) -> RectWaveguideOutput {
    let mut line = RectWaveguide::new(input);
    line.synthesize();
    line.output(true)
}
