// Port of KiCad 10.0.8 common/transline_calculations/microstrip.cpp.

use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::{E, PI};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MicrostripInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub substrate_height_m: f64,
    pub cover_height_m: f64,
    pub conductor_thickness_m: f64,
    pub roughness_m: f64,
    pub mur_substrate: f64,
    pub mur_conductor: f64,
    pub width_m: f64,
    pub length_m: f64,
    pub z0_ohm: f64,
    pub angle_rad: f64,
}

impl Default for MicrostripInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            tan_delta: 2e-2,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            substrate_height_m: 0.2e-3,
            cover_height_m: 1e17,
            conductor_thickness_m: 0.035e-3,
            roughness_m: 0.0,
            mur_substrate: 1.0,
            mur_conductor: 1.0,
            width_m: 0.2e-3,
            length_m: 50e-3,
            z0_ohm: 50.0,
            angle_rad: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MicrostripOutput {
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
pub(crate) struct Microstrip {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub sigma: f64,
    pub frequency_hz: f64,
    pub h: f64,
    pub h_t: f64,
    pub t: f64,
    pub rough: f64,
    pub mur: f64,
    pub murc: f64,
    pub width: f64,
    pub length: f64,
    pub z0: f64,
    pub ang_l: f64,
    pub epsilon_eff: f64,
    pub skin_depth: f64,
    pub unit_prop_delay: f64,
    pub atten_cond: f64,
    pub atten_dielectric: f64,
    pub z0_0: f64,
    pub er_eff_0: f64,
    pub mur_eff: f64,
    pub w_eff: f64,
    pub z0_h_1: f64,
}

impl Microstrip {
    fn new(i: &MicrostripInput) -> Self {
        let sigma = 1.0 / i.rho_ohm_m;
        Self {
            epsilon_r: i.epsilon_r,
            tan_delta: i.tan_delta,
            sigma,
            frequency_hz: i.frequency_hz,
            h: i.substrate_height_m,
            h_t: i.cover_height_m,
            t: i.conductor_thickness_m,
            rough: i.roughness_m,
            mur: i.mur_substrate,
            murc: i.mur_conductor,
            width: i.width_m,
            length: i.length_m,
            z0: i.z0_ohm,
            ang_l: i.angle_rad,
            epsilon_eff: 1.0,
            skin_depth: skin_depth_m(i.frequency_hz, i.mur_conductor, sigma),
            ..Default::default()
        }
    }

    fn output(&self, synthesis: bool) -> MicrostripOutput {
        let (hi, lo) = output_input_levels(synthesis);
        MicrostripOutput {
            z0_ohm: self.z0,
            angle_rad: self.ang_l,
            length_m: self.length,
            width_m: self.width,
            epsilon_eff: self.epsilon_eff,
            unit_prop_delay_ps_per_cm: self.unit_prop_delay,
            conductor_loss_db: self.atten_cond,
            dielectric_loss_db: self.atten_dielectric,
            skin_depth_m: self.skin_depth,
            statuses: vec![
                param("z0", bad_negative(self.z0), hi),
                param("angle", bad_negative(self.ang_l), hi),
                param("length", bad_negative(self.length), lo),
                param("width", bad_non_positive(self.width), lo),
            ],
        }
    }

    pub(crate) fn synthesize_width(&self) -> f64 {
        let e_r = self.epsilon_r;
        let a = ((self.z0 / ZF0 / 2.0 / PI) * ((e_r + 1.0) / 2.0).sqrt())
            + ((e_r - 1.0) / (e_r + 1.0) * (0.23 + (0.11 / e_r)));
        let b = ZF0 / 2.0 * PI / (self.z0 * e_r.sqrt());

        let w_h = if a > 1.52 {
            8.0 * a.exp() / ((2.0 * a).exp() - 2.0)
        } else {
            (2.0 / PI)
                * (b - 1.0 - ((2.0 * b) - 1.0).ln()
                    + ((e_r - 1.0) / (2.0 * e_r)) * ((b - 1.0).ln() + 0.39 - 0.61 / e_r))
        };

        if self.h > 0.0 {
            w_h * self.h
        } else {
            0.0
        }
    }

    fn z0_dispersion(u: f64, e_r: f64, e_r_eff_0: f64, e_r_eff_f: f64, f_n: f64) -> f64 {
        let r_1 = 0.03891 * e_r.powf(1.4);
        let r_2 = 0.267 * u.powf(7.0);
        let r_3 = 4.766 * (-3.228 * u.powf(0.641)).exp();
        let r_4 = 0.016 + (0.0514 * e_r).powf(4.524);
        let r_5 = (f_n / 28.843).powf(12.0);
        let r_6 = 22.2 * u.powf(1.92);
        let r_7 = 1.206 - 0.3144 * (-r_1).exp() * (1.0 - (-r_2).exp());
        let r_8 = 1.0
            + 1.275
                * (1.0
                    - (-0.004625 * r_3 * e_r.powf(1.674) * (f_n / 18.365).powf(2.745)).exp());
        let mut tmpf = (e_r - 1.0).powf(6.0);
        let r_9 = 5.086
            * r_4
            * (r_5 / (0.3838 + 0.386 * r_4))
            * ((-r_6).exp() / (1.0 + 1.2992 * r_5))
            * (tmpf / (1.0 + 10.0 * tmpf));
        let r_10 = 0.00044 * e_r.powf(2.136) + 0.0184;
        tmpf = (f_n / 19.47).powf(6.0);
        let r_11 = tmpf / (1.0 + 0.0962 * tmpf);
        let r_12 = 1.0 / (1.0 + 0.00245 * u * u);
        let r_13 = 0.9408 * e_r_eff_f.powf(r_8) - 0.9603;
        let r_14 = (0.9408 - r_9) * e_r_eff_0.powf(r_8) - 0.9603;
        let r_15 = 0.707 * r_10 * (f_n / 12.3).powf(1.097);
        let r_16 = 1.0 + 0.0503 * e_r * e_r * r_11 * (1.0 - (-(u / 15.0).powf(6.0)).exp());
        let r_17 = r_7
            * (1.0 - 1.1241 * (r_12 / r_16) * (-0.026 * f_n.powf(1.15656) - r_15).exp());

        (r_13 / r_14).powf(r_17)
    }

    fn z0_homogeneous(u: f64) -> f64 {
        let freq = 6.0 + (2.0 * PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
        (ZF0 / (2.0 * PI)) * (freq / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
    }

    fn filling_factor(u: f64, e_r: f64) -> f64 {
        let u2 = u * u;
        let u3 = u2 * u;
        let u4 = u3 * u;
        let a = 1.0
            + ((u4 + u2 / 2704.0) / (u4 + 0.432)).ln() / 49.0
            + (1.0 + u3 / 5929.741).ln() / 18.7;
        let b = 0.564 * ((e_r - 0.9) / (e_r + 3.0)).powf(0.053);
        (1.0 + 10.0 / u).powf(-a * b)
    }

    fn delta_q_cover(h2h: f64) -> f64 {
        (1.043 + 0.121 * h2h - 1.164 / h2h).tanh()
    }

    pub(crate) fn delta_q_thickness(u: f64, t_h: f64) -> f64 {
        (2.0 * 2f64.ln() / PI) * (t_h / u.sqrt())
    }

    fn e_r_effective(e_r: f64, q: f64) -> f64 {
        0.5 * (e_r + 1.0) + 0.5 * q * (e_r - 1.0)
    }

    fn delta_u_thickness(u: f64, t_h: f64, e_r: f64) -> f64 {
        if t_h > 0.0 {
            let delta_u =
                (t_h / PI) * (1.0 + (4.0 * E) * (6.517 * u).sqrt().tanh().powf(2.0) / t_h).ln();
            0.5 * delta_u * (1.0 + 1.0 / (e_r - 1.0).sqrt().cosh())
        } else {
            0.0
        }
    }

    fn e_r_dispersion(u: f64, e_r: f64, f_n: f64) -> f64 {
        let p_1 = 0.27488
            + u * (0.6315 + 0.525 / (1.0 + 0.0157 * f_n).powf(20.0))
            - 0.065683 * (-8.7513 * u).exp();
        let p_2 = 0.33622 * (1.0 - (-0.03442 * e_r).exp());
        let p_3 = 0.0363 * (-4.6 * u).exp() * (1.0 - (-(f_n / 38.7).powf(4.97)).exp());
        let p_4 = 1.0 + 2.751 * (1.0 - (-(e_r / 15.916).powf(8.0)).exp());

        p_1 * p_2 * ((p_3 * p_4 + 0.1844) * f_n).powf(1.5763)
    }

    fn conductor_losses(&self) -> f64 {
        let e_r_eff_0 = self.er_eff_0;
        let delta = self.skin_depth;

        if self.frequency_hz > 0.0 {
            let k = (-1.2 * (self.z0_h_1 / ZF0).powf(0.7)).exp();
            let mut r_s = 1.0 / (self.sigma * delta);

            r_s *= 1.0 + ((2.0 / PI) * (1.40 * (self.rough / delta).powf(2.0)).atan());
            let q_c = (PI * self.z0_h_1 * self.width * self.frequency_hz) / (r_s * C0 * k);
            (20.0 * PI / 10f64.ln()) * self.frequency_hz * e_r_eff_0.sqrt() / (C0 * q_c)
        } else {
            0.0
        }
    }

    fn dielectric_losses(&self) -> f64 {
        let e_r = self.epsilon_r;
        let e_r_eff_0 = self.er_eff_0;

        (20.0 * PI / 10f64.ln())
            * (self.frequency_hz / C0)
            * (e_r / e_r_eff_0.sqrt())
            * ((e_r_eff_0 - 1.0) / (e_r - 1.0))
            * self.tan_delta
    }

    pub(crate) fn microstrip_z0(&mut self) {
        let e_r = self.epsilon_r;
        let h2 = self.h_t;
        let h2h = h2 / self.h;
        let mut u = self.width / self.h;
        let t_h = self.t / self.h;

        let delta_u_1 = Self::delta_u_thickness(u, t_h, 1.0);
        self.z0_h_1 = Self::z0_homogeneous(u + delta_u_1);
        let delta_u_r = Self::delta_u_thickness(u, t_h, e_r);
        u += delta_u_r;
        let z0_h_r = Self::z0_homogeneous(u);

        let q_inf = Self::filling_factor(u, e_r);
        let q_c = Self::delta_q_cover(h2h);
        let q_t = Self::delta_q_thickness(u, t_h);
        let q = (q_inf - q_t) * q_c;

        let e_r_eff_t = Self::e_r_effective(e_r, q);

        let e_r_eff = e_r_eff_t * (self.z0_h_1 / z0_h_r).powf(2.0);

        self.z0 = z0_h_r / e_r_eff_t.sqrt();

        self.w_eff = u * self.h;
        self.er_eff_0 = e_r_eff;
        self.z0_0 = self.z0;
    }

    pub(crate) fn dispersion(&mut self) {
        let e_r = self.epsilon_r;
        let e_r_eff_0 = self.er_eff_0;
        let u = self.width / self.h;

        let f_n = self.frequency_hz * self.h / 1e06;

        let p = Self::e_r_dispersion(u, e_r, f_n);
        let e_r_eff_f = e_r - (e_r - e_r_eff_0) / (1.0 + p);

        let d = Self::z0_dispersion(u, e_r, e_r_eff_0, e_r_eff_f, f_n);
        let z0_f = self.z0_0 * d;

        self.unit_prop_delay = unit_propagation_delay_ps_per_cm(e_r_eff_f);
        self.epsilon_eff = e_r_eff_f;
        self.z0 = z0_f;
    }

    fn attenuation(&mut self) {
        self.skin_depth = skin_depth_m(self.frequency_hz, self.murc, self.sigma);
        self.atten_cond = self.conductor_losses() * self.length;
        self.atten_dielectric = self.dielectric_losses() * self.length;
    }

    fn mur_eff_ms(&mut self) {
        let mur = self.mur;
        let h = self.h;
        let w = self.width;
        self.mur_eff =
            (2.0 * mur) / ((1.0 + mur) + ((1.0 - mur) * (1.0 + (10.0 * h / w)).powf(-0.5)));
    }

    fn line_angle(&mut self) {
        let e_r_eff = self.epsilon_eff;
        let v = C0 / (e_r_eff * self.mur_eff).sqrt();
        let lambda_g = v / self.frequency_hz;
        self.ang_l = 2.0 * PI * self.length / lambda_g;
    }

    fn synthesize(&mut self) -> bool {
        let z0_dest = self.z0;
        let angl_dest = self.ang_l;

        self.width = self.synthesize_width();

        if !minimise_z0_error_1d(self, |l| &mut l.width, |l| &mut l.z0, 250) {
            return false;
        }

        self.z0 = z0_dest;
        self.ang_l = angl_dest;
        let er_eff = self.epsilon_eff;
        self.length = C0 / self.frequency_hz / (er_eff * self.mur_eff).sqrt() * self.ang_l / 2.0
            / PI;
        self.analyse();

        self.z0 = z0_dest;
        self.ang_l = angl_dest;
        self.length = C0 / self.frequency_hz / (er_eff * self.mur_eff).sqrt() * self.ang_l / 2.0
            / PI;

        true
    }
}

impl Analyse for Microstrip {
    fn analyse(&mut self) {
        self.mur_eff_ms();
        self.microstrip_z0();
        self.dispersion();
        self.line_angle();
        self.attenuation();
    }
}

pub fn analyse(input: &MicrostripInput) -> MicrostripOutput {
    let mut line = Microstrip::new(input);
    line.analyse();
    line.output(false)
}

pub fn synthesize(input: &MicrostripInput) -> Synthesis<MicrostripOutput> {
    let mut line = Microstrip::new(input);
    let converged = line.synthesize();
    Synthesis {
        converged,
        result: line.output(true),
    }
}
