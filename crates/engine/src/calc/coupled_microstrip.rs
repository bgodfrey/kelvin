// Port of KiCad 10.0.8 common/transline_calculations/coupled_microstrip.cpp.

use super::microstrip::Microstrip;
use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SynthesisTarget {
    EvenAndOdd,
    FixWidth,
    FixSpacing,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoupledMicrostripInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub substrate_height_m: f64,
    pub cover_height_m: f64,
    pub conductor_thickness_m: f64,
    pub roughness_m: f64,
    pub mur_conductor: f64,
    pub width_m: f64,
    pub spacing_m: f64,
    pub length_m: f64,
    pub z0_even_ohm: f64,
    pub z0_odd_ohm: f64,
    pub angle_rad: f64,
}

impl Default for CoupledMicrostripInput {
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
            mur_conductor: 1.0,
            width_m: 0.2e-3,
            spacing_m: 0.2e-3,
            length_m: 50e-3,
            z0_even_ohm: 50.0,
            z0_odd_ohm: 50.0,
            angle_rad: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoupledMicrostripOutput {
    pub z0_even_ohm: f64,
    pub z0_odd_ohm: f64,
    pub z_diff_ohm: f64,
    pub angle_rad: f64,
    pub width_m: f64,
    pub spacing_m: f64,
    pub length_m: f64,
    pub epsilon_eff_even: f64,
    pub epsilon_eff_odd: f64,
    pub unit_prop_delay_even_ps_per_cm: f64,
    pub unit_prop_delay_odd_ps_per_cm: f64,
    pub conductor_loss_even_db: f64,
    pub conductor_loss_odd_db: f64,
    pub dielectric_loss_even_db: f64,
    pub dielectric_loss_odd_db: f64,
    pub skin_depth_m: f64,
    pub statuses: Vec<ParamStatus>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CoupledMicrostrip {
    epsilon_r: f64,
    tan_delta: f64,
    sigma: f64,
    frequency_hz: f64,
    h: f64,
    t: f64,
    h_t: f64,
    rough: f64,
    murc: f64,
    width: f64,
    spacing: f64,
    length: f64,
    z0_e: f64,
    z0_o: f64,
    ang_l: f64,
    skin_depth: f64,
    aux: Microstrip,
    w_t_e: f64,
    w_t_o: f64,
    er_eff_e_0: f64,
    er_eff_o_0: f64,
    z0_e_0: f64,
    z0_o_0: f64,
    er_eff_e: f64,
    er_eff_o: f64,
    prop_delay_e: f64,
    prop_delay_o: f64,
    atten_cond_e: f64,
    atten_cond_o: f64,
    atten_dielectric_e: f64,
    atten_dielectric_o: f64,
    ang_l_e: f64,
    ang_l_o: f64,
    zdiff: f64,
}

const SYNTHESIS_ITERATION_LIMIT: u32 = 10_000;

impl CoupledMicrostrip {
    fn new(i: &CoupledMicrostripInput) -> Self {
        let sigma = 1.0 / i.rho_ohm_m;
        Self {
            epsilon_r: i.epsilon_r,
            tan_delta: i.tan_delta,
            sigma,
            frequency_hz: i.frequency_hz,
            h: i.substrate_height_m,
            t: i.conductor_thickness_m,
            h_t: i.cover_height_m,
            rough: i.roughness_m,
            murc: i.mur_conductor,
            width: i.width_m,
            spacing: i.spacing_m,
            length: i.length_m,
            z0_e: i.z0_even_ohm,
            z0_o: i.z0_odd_ohm,
            ang_l: i.angle_rad,
            skin_depth: skin_depth_m(i.frequency_hz, i.mur_conductor, sigma),
            ..Default::default()
        }
    }

    fn output(&self, synthesis: bool) -> CoupledMicrostripOutput {
        let (hi, lo) = output_input_levels(synthesis);
        let angle = (self.ang_l_e * self.ang_l_o).sqrt();
        CoupledMicrostripOutput {
            z0_even_ohm: self.z0_e,
            z0_odd_ohm: self.z0_o,
            z_diff_ohm: self.zdiff,
            angle_rad: angle,
            width_m: self.width,
            spacing_m: self.spacing,
            length_m: self.length,
            epsilon_eff_even: self.er_eff_e,
            epsilon_eff_odd: self.er_eff_o,
            unit_prop_delay_even_ps_per_cm: self.prop_delay_e,
            unit_prop_delay_odd_ps_per_cm: self.prop_delay_o,
            conductor_loss_even_db: self.atten_cond_e,
            conductor_loss_odd_db: self.atten_cond_o,
            dielectric_loss_even_db: self.atten_dielectric_e,
            dielectric_loss_odd_db: self.atten_dielectric_o,
            skin_depth_m: self.skin_depth,
            statuses: vec![
                param("z0_even", bad_non_positive(self.z0_e), hi),
                param("z0_odd", bad_non_positive(self.z0_o), hi),
                param("angle", bad_negative(angle), hi),
                param("width", bad_non_positive(self.width), lo),
                param("length", bad_negative(self.length), lo),
                param("spacing", bad_non_positive(self.spacing), lo),
            ],
        }
    }

    fn delta_u_thickness_single(u: f64, t_h: f64) -> f64 {
        if t_h > 0.0 {
            (1.25 * t_h / PI)
                * (1.0
                    + ((2.0
                        + (4.0 * PI * u - 2.0)
                            / (1.0 + (-100.0 * (u - 1.0 / (2.0 * PI))).exp()))
                        / t_h)
                        .ln())
        } else {
            0.0
        }
    }

    fn delta_u_thickness(&mut self) {
        let e_r = self.epsilon_r;
        let u = self.width / self.h;
        let g = self.spacing / self.h;
        let t_h = self.t / self.h;

        let (delta_u_e, delta_u_o);
        if t_h > 0.0 {
            let delta_u = Self::delta_u_thickness_single(u, t_h);
            let delta_t = t_h / (g * e_r);
            delta_u_e = delta_u * (1.0 - 0.5 * (-0.69 * delta_u / delta_t).exp());
            delta_u_o = delta_u_e + delta_t;
        } else {
            delta_u_e = 0.0;
            delta_u_o = 0.0;
        }

        self.w_t_e = self.width + delta_u_e * self.h;
        self.w_t_o = self.width + delta_u_o * self.h;
    }

    fn compute_single_line(&mut self) {
        self.aux.epsilon_r = self.epsilon_r;
        self.aux.width = self.width;
        self.aux.h = self.h;
        self.aux.t = 0.0;
        self.aux.h_t = 1e12;
        self.aux.frequency_hz = self.frequency_hz;
        self.aux.murc = self.murc;
        self.aux.microstrip_z0();
        self.aux.dispersion();
    }

    fn filling_factor_even(u: f64, g: f64, e_r: f64) -> f64 {
        let v = u * (20.0 + g * g) / (10.0 + g * g) + g * (-g).exp();
        let v3 = v * v * v;
        let v4 = v3 * v;
        let a_e = 1.0
            + ((v4 + v * v / 2704.0) / (v4 + 0.432)).ln() / 49.0
            + (1.0 + v3 / 5929.741).ln() / 18.7;
        let b_e = 0.564 * ((e_r - 0.9) / (e_r + 3.0)).powf(0.053);

        (1.0 + 10.0 / v).powf(-a_e * b_e)
    }

    fn filling_factor_odd(u: f64, g: f64, e_r: f64) -> f64 {
        let b_odd = 0.747 * e_r / (0.15 + e_r);
        let c_odd = b_odd - (b_odd - 0.207) * (-0.414 * u).exp();
        let d_odd = 0.593 + 0.694 * (-0.562 * u).exp();

        (-c_odd * g.powf(d_odd)).exp()
    }

    fn delta_q_cover_even(h2h: f64) -> f64 {
        if h2h <= 39.0 {
            (1.626 + 0.107 * h2h - 1.733 / h2h.sqrt()).tanh()
        } else {
            1.0
        }
    }

    fn delta_q_cover_odd(h2h: f64) -> f64 {
        if h2h <= 7.0 {
            (9.575 / (7.0 - h2h) - 2.965 + 1.68 * h2h - 0.311 * h2h * h2h).tanh()
        } else {
            1.0
        }
    }

    fn er_eff_static(&mut self) {
        let er = self.epsilon_r;

        self.compute_single_line();
        let er_eff_single = self.aux.er_eff_0;

        let h2 = self.h_t;
        let u_t_e = self.w_t_e / self.h;
        let u_t_o = self.w_t_o / self.h;
        let g = self.spacing / self.h;
        let h2h = h2 / self.h;
        let t_h = self.t / self.h;

        let q_inf = Self::filling_factor_even(u_t_e, g, er);
        let q_c = Self::delta_q_cover_even(h2h);
        let q_t = Microstrip::delta_q_thickness(u_t_e, t_h);
        let q = (q_inf - q_t) * q_c;
        self.er_eff_e_0 = 0.5 * (er + 1.0) + 0.5 * (er - 1.0) * q;

        let q_inf = Self::filling_factor_odd(u_t_o, g, er);
        let q_c = Self::delta_q_cover_odd(h2h);
        let q_t = Microstrip::delta_q_thickness(u_t_o, t_h);
        let q = (q_inf - q_t) * q_c;

        let a_o = 0.7287 * (er_eff_single - 0.5 * (er + 1.0)) * (1.0 - (-0.179 * u_t_o).exp());

        self.er_eff_o_0 = (0.5 * (er + 1.0) + a_o - er_eff_single) * q + er_eff_single;
    }

    fn delta_z0_even_cover(g: f64, u: f64, h2h: f64) -> f64 {
        let a = -4.351 / (1.0 + h2h).powf(1.842);
        let b = 6.639 / (1.0 + h2h).powf(1.861);
        let c = -2.291 / (1.0 + h2h).powf(1.90);
        let f_e = 1.0 - (a + (b + c * u) * u).atanh();

        let x = 10f64.powf(0.103 * g - 0.159);
        let y = 10f64.powf(0.0492 * g - 0.073);
        let d = 0.747 / (0.5 * PI * x).sin();
        let e = 0.725 * (0.5 * PI * y).sin();
        let f = 10f64.powf(0.11 - 0.0947 * g);
        let g_e = 270.0 * (1.0 - (d + e * (1.0 + h2h).sqrt() - f / (1.0 + h2h)).tanh());

        f_e * g_e
    }

    fn delta_z0_odd_cover(g: f64, u: f64, h2h: f64) -> f64 {
        let j = ((1.0 + h2h).powf(1.585) / 6.0).tanh();
        let f_o = u.powf(j);

        let gg = 2.178 - 0.796 * g;

        let k = if g > 0.858 {
            (20.492 * g.powf(0.174)).log10()
        } else {
            1.30
        };

        let l = if g > 0.873 {
            2.51 * g.powf(-0.462)
        } else {
            2.674
        };

        let g_o = 270.0 * (1.0 - (gg + k * (1.0 + h2h).sqrt() - l / (1.0 + h2h)).tanh());

        f_o * g_o
    }

    fn z0_even_odd(&mut self) {
        let h2 = self.h_t;
        let u_t_e = self.w_t_e / self.h;
        let u_t_o = self.w_t_o / self.h;
        let g = self.spacing / self.h;
        let h2h = h2 / self.h;

        let z0_single = self.aux.z0_0;
        let er_eff_single = self.aux.er_eff_0;

        let er_eff = self.er_eff_e_0;
        let q_1 = 0.8695 * u_t_e.powf(0.194);
        let q_2 = 1.0 + 0.7519 * g + 0.189 * g.powf(2.31);
        let q_3 = 0.1975
            + (16.6 + (8.4 / g).powf(6.0)).powf(-0.387)
            + (g.powf(10.0) / (1.0 + (g / 3.4).powf(10.0))).ln() / 241.0;
        let q_4 = 2.0 * q_1 / (q_2 * ((-g).exp() * u_t_e.powf(q_3) + (2.0 - (-g).exp()) * u_t_e.powf(-q_3)));
        self.z0_e_0 = z0_single * (er_eff_single / er_eff).sqrt()
            / (1.0 - er_eff_single.sqrt() * q_4 * z0_single / ZF0);
        let delta_z0_e_0 = Self::delta_z0_even_cover(g, u_t_e, h2h) / er_eff.sqrt();

        self.z0_e_0 -= delta_z0_e_0;

        let er_eff = self.er_eff_o_0;
        let q_5 = 1.794 + 1.14 * (1.0 + 0.638 / (g + 0.517 * g.powf(2.43))).ln();
        let q_6 = 0.2305
            + (g.powf(10.0) / (1.0 + (g / 5.8).powf(10.0))).ln() / 281.3
            + (1.0 + 0.598 * g.powf(1.154)).ln() / 5.1;
        let q_7 = (10.0 + 190.0 * g * g) / (1.0 + 82.3 * g * g * g);
        let q_8 = (-6.5 - 0.95 * g.ln() - (g / 0.15).powf(5.0)).exp();
        let q_9 = q_7.ln() * (q_8 + 1.0 / 16.5);
        let q_10 = (q_2 * q_4 - q_5 * (u_t_o.ln() * q_6 * u_t_o.powf(-q_9)).exp()) / q_2;

        self.z0_o_0 = z0_single * (er_eff_single / er_eff).sqrt()
            / (1.0 - er_eff_single.sqrt() * q_10 * z0_single / ZF0);
        let delta_z0_o_0 = Self::delta_z0_odd_cover(g, u_t_o, h2h) / er_eff.sqrt();

        self.z0_o_0 -= delta_z0_o_0;
    }

    fn er_eff_freq(&mut self) {
        let u = self.width / self.h;
        let g = self.spacing / self.h;
        let er = self.epsilon_r;

        let f_n = self.frequency_hz * self.h / 1e06;

        let er_eff = self.er_eff_e_0;
        let p_1 = 0.27488 + (0.6315 + 0.525 / (1.0 + 0.0157 * f_n).powf(20.0)) * u
            - 0.065683 * (-8.7513 * u).exp();
        let p_2 = 0.33622 * (1.0 - (-0.03442 * er).exp());
        let p_3 = 0.0363 * (-4.6 * u).exp() * (1.0 - (-(f_n / 38.7).powf(4.97)).exp());
        let p_4 = 1.0 + 2.751 * (1.0 - (-(er / 15.916).powf(8.0)).exp());
        let p_5 = 0.334 * (-3.3 * (er / 15.0).powf(3.0)).exp() + 0.746;
        let p_6 = p_5 * (-(f_n / 18.0).powf(0.368)).exp();
        let p_7 = 1.0
            + 4.069 * p_6 * g.powf(0.479) * (-1.347 * g.powf(0.595) - 0.17 * g.powf(2.5)).exp();

        let f_e = p_1 * p_2 * ((p_3 * p_4 + 0.1844 * p_7) * f_n).powf(1.5763);
        self.er_eff_e = er - (er - er_eff) / (1.0 + f_e);
        self.prop_delay_e = unit_propagation_delay_ps_per_cm(self.er_eff_e);

        let er_eff = self.er_eff_o_0;
        let p_8 = 0.7168 * (1.0 + 1.076 / (1.0 + 0.0576 * (er - 1.0)));
        let p_9 = p_8
            - 0.7913 * (1.0 - (-(f_n / 20.0).powf(1.424)).exp()) * (2.481 * (er / 8.0).powf(0.946)).atan();
        let p_10 = 0.242 * (er - 1.0).powf(0.55);
        let p_11 = 0.6366 * ((-0.3401 * f_n).exp() - 1.0) * (1.263 * (u / 3.0).powf(1.629)).atan();
        let p_12 = p_9 + (1.0 - p_9) / (1.0 + 1.183 * u.powf(1.376));
        let p_13 = 1.695 * p_10 / (0.414 + 1.605 * p_10);
        let p_14 = 0.8928 + 0.1072 * (1.0 - (-0.42 * (f_n / 20.0).powf(3.215)).exp());
        let p_15 = (1.0 - 0.8928 * (1.0 + p_11) * p_12 * (-p_13 * g.powf(1.092)).exp() / p_14).abs();

        let f_o = p_1 * p_2 * ((p_3 * p_4 + 0.1844) * f_n * p_15).powf(1.5763);
        self.er_eff_o = er - (er - er_eff) / (1.0 + f_o);
        self.prop_delay_o = unit_propagation_delay_ps_per_cm(self.er_eff_o);
    }

    fn conductor_losses(&mut self) {
        let e_r_eff_e_0 = self.er_eff_e_0;
        let e_r_eff_o_0 = self.er_eff_o_0;
        let z0_h_e = self.z0_e_0 * e_r_eff_e_0.sqrt();
        let z0_h_o = self.z0_o_0 * e_r_eff_o_0.sqrt();
        let delta = self.skin_depth;

        let (alpha_c_e, alpha_c_o);
        if self.frequency_hz > 0.0 {
            let k = (-1.2 * ((z0_h_e + z0_h_o) / (2.0 * ZF0)).powf(0.7)).exp();
            let mut r_s = 1.0 / (self.sigma * delta);
            r_s *= 1.0 + ((2.0 / PI) * (1.40 * (self.rough / delta).powf(2.0)).atan());

            let q_c_e = (PI * z0_h_e * self.width * self.frequency_hz) / (r_s * C0 * k);
            alpha_c_e = (20.0 * PI / 10f64.ln()) * self.frequency_hz * e_r_eff_e_0.sqrt() / (C0 * q_c_e);

            let q_c_o = (PI * z0_h_o * self.width * self.frequency_hz) / (r_s * C0 * k);
            alpha_c_o = (20.0 * PI / 10f64.ln()) * self.frequency_hz * e_r_eff_o_0.sqrt() / (C0 * q_c_o);
        } else {
            alpha_c_e = 0.0;
            alpha_c_o = 0.0;
        }

        self.atten_cond_e = alpha_c_e * self.length;
        self.atten_cond_o = alpha_c_o * self.length;
    }

    fn dielectric_losses(&mut self) {
        let e_r = self.epsilon_r;
        let e_r_eff_e_0 = self.er_eff_e_0;
        let e_r_eff_o_0 = self.er_eff_o_0;

        let alpha_d_e = (20.0 * PI / 10f64.ln())
            * (self.frequency_hz / C0)
            * (e_r / e_r_eff_e_0.sqrt())
            * ((e_r_eff_e_0 - 1.0) / (e_r - 1.0))
            * self.tan_delta;
        let alpha_d_o = (20.0 * PI / 10f64.ln())
            * (self.frequency_hz / C0)
            * (e_r / e_r_eff_o_0.sqrt())
            * ((e_r_eff_o_0 - 1.0) / (e_r - 1.0))
            * self.tan_delta;

        self.atten_dielectric_e = alpha_d_e * self.length;
        self.atten_dielectric_o = alpha_d_o * self.length;
    }

    fn attenuation(&mut self) {
        self.skin_depth = skin_depth_m(self.frequency_hz, self.murc, self.sigma);
        self.conductor_losses();
        self.dielectric_losses();
    }

    fn line_angle(&mut self) {
        let v_e = C0 / self.er_eff_e.sqrt();
        let v_o = C0 / self.er_eff_o.sqrt();
        let lambda_g_e = v_e / self.frequency_hz;
        let lambda_g_o = v_o / self.frequency_hz;
        self.ang_l_e = 2.0 * PI * self.length / lambda_g_e;
        self.ang_l_o = 2.0 * PI * self.length / lambda_g_o;
    }

    fn diff_impedance(&mut self) {
        self.zdiff = 2.0 * self.z0_o_0;
    }

    fn z0_dispersion(&mut self) {
        let e_r = self.epsilon_r;

        let u = self.width / self.h;
        let g = self.spacing / self.h;

        let f_n = self.frequency_hz * self.h / 1e06;

        let e_r_eff_single_f = self.aux.epsilon_eff;
        let e_r_eff_single_0 = self.aux.er_eff_0;
        let z0_single_f = self.aux.z0;

        let e_r_eff_o_f = self.er_eff_o;
        let e_r_eff_o_0 = self.er_eff_o_0;

        let q_11 = 0.893 * (1.0 - 0.3 / (1.0 + 0.7 * (e_r - 1.0)));
        let q_12 = 2.121
            * ((f_n / 20.0).powf(4.91) / (1.0 + q_11 * (f_n / 20.0).powf(4.91)))
            * (-2.87 * g).exp()
            * g.powf(0.902);
        let q_13 = 1.0 + 0.038 * (e_r / 8.0).powf(5.1);
        let q_14 = 1.0 + 1.203 * (e_r / 15.0).powf(4.0) / (1.0 + (e_r / 15.0).powf(4.0));
        let q_15 = 1.887 * (-1.5 * g.powf(0.84)).exp() * g.powf(q_14)
            / (1.0
                + 0.41 * (f_n / 15.0).powf(3.0) * u.powf(2.0 / q_13)
                    / (0.125 + u.powf(1.626 / q_13)));
        let q_16 = (1.0 + 9.0 / (1.0 + 0.403 * (e_r - 1.0).powf(2.0))) * q_15;
        let q_17 = 0.394
            * (1.0 - (-1.47 * (u / 7.0).powf(0.672)).exp())
            * (1.0 - (-4.25 * (f_n / 20.0).powf(1.87)).exp());
        let q_18 = 0.61 * (1.0 - (-2.13 * (u / 8.0).powf(1.593)).exp()) / (1.0 + 6.544 * g.powf(4.17));
        let q_19 = 0.21 * g * g * g * g
            / ((1.0 + 0.18 * g.powf(4.9)) * (1.0 + 0.1 * u * u) * (1.0 + (f_n / 24.0).powf(3.0)));
        let q_20 = (0.09 + 1.0 / (1.0 + 0.1 * (e_r - 1.0).powf(2.7))) * q_19;
        let q_21 = (1.0
            - 42.54 * g.powf(0.133) * (-0.812 * g).exp() * u.powf(2.5) / (1.0 + 0.033 * u.powf(2.5)))
        .abs();

        let r_e = (f_n / 28.843).powf(12.0);
        let q_e = 0.016 + (0.0514 * e_r * q_21).powf(4.524);
        let p_e = 4.766 * (-3.228 * u.powf(0.641)).exp();
        let d_e = 5.086
            * q_e
            * (r_e / (0.3838 + 0.386 * q_e))
            * ((-22.2 * u.powf(1.92)).exp() / (1.0 + 1.2992 * r_e))
            * ((e_r - 1.0).powf(6.0) / (1.0 + 10.0 * (e_r - 1.0).powf(6.0)));
        let c_e = 1.0
            + 1.275 * (1.0 - (-0.004625 * p_e * e_r.powf(1.674) * (f_n / 18.365).powf(2.745)).exp())
            - q_12
            + q_16
            - q_17
            + q_18
            + q_20;

        let r_1 = 0.03891 * e_r.powf(1.4);
        let r_2 = 0.267 * u.powf(7.0);
        let r_7 = 1.206 - 0.3144 * (-r_1).exp() * (1.0 - (-r_2).exp());
        let r_10 = 0.00044 * e_r.powf(2.136) + 0.0184;
        let mut tmpf = (f_n / 19.47).powf(6.0);
        let r_11 = tmpf / (1.0 + 0.0962 * tmpf);
        let r_12 = 1.0 / (1.0 + 0.00245 * u * u);
        let r_15 = 0.707 * r_10 * (f_n / 12.3).powf(1.097);
        let r_16 = 1.0 + 0.0503 * e_r * e_r * r_11 * (1.0 - (-(u / 15.0).powf(6.0)).exp());
        let q_0 = r_7 * (1.0 - 1.1241 * (r_12 / r_16) * (-0.026 * f_n.powf(1.15656) - r_15).exp());

        self.z0_e = self.z0_e_0 * (0.9408 * e_r_eff_single_f.powf(c_e) - 0.9603).powf(q_0)
            / ((0.9408 - d_e) * e_r_eff_single_0.powf(c_e) - 0.9603).powf(q_0);

        let q_29 = 15.16 / (1.0 + 0.196 * (e_r - 1.0).powf(2.0));
        tmpf = (e_r - 1.0).powf(3.0);
        let q_28 = 0.149 * tmpf / (94.5 + 0.038 * tmpf);
        tmpf = (e_r - 1.0).powf(1.5);
        let q_27 = 0.4 * g.powf(0.84) * (1.0 + 2.5 * tmpf / (5.0 + tmpf));
        tmpf = ((e_r - 1.0) / 13.0).powf(12.0);
        let q_26 = 30.0 - 22.2 * (tmpf / (1.0 + 3.0 * tmpf)) - q_29;
        tmpf = (e_r - 1.0) * (e_r - 1.0);
        let q_25 = (0.3 * f_n * f_n / (10.0 + f_n * f_n)) * (1.0 + 2.333 * tmpf / (5.0 + tmpf));
        let q_24 = 2.506 * q_28 * u.powf(0.894) * ((1.0 + 1.3 * u) * f_n / 99.25).powf(4.29)
            / (3.575 + u.powf(0.894));
        let q_23 = 1.0
            + 0.005 * f_n * q_27 / ((1.0 + 0.812 * (f_n / 15.0).powf(1.9)) * (1.0 + 0.025 * u * u));
        let q_22 = 0.925 * (f_n / q_26).powf(1.536) / (1.0 + 0.3 * (f_n / 30.0).powf(1.536));

        self.z0_o = z0_single_f
            + (self.z0_o_0 * (e_r_eff_o_f / e_r_eff_o_0).powf(q_22) - z0_single_f * q_23)
                / (1.0 + q_24 + (0.46 * g).powf(2.2) * q_25);
    }

    fn syn_err_fun(s_h: f64, w_h: f64, e_r: f64, w_h_se: f64, w_h_so: f64) -> (f64, f64) {
        let g = (0.5 * PI * s_h).cosh();
        let he = (PI * w_h + 0.5 * PI * s_h).cosh();

        let mut f1 = (2.0 / PI) * ((2.0 * he - g + 1.0) / (g + 1.0)).acosh();
        let mut f2 = (2.0 / PI) * ((2.0 * he - g - 1.0) / (g - 1.0)).acosh();

        if e_r <= 6.0 {
            f2 += (4.0 / (PI * (1.0 + e_r / 2.0))) * (1.0 + 2.0 * w_h / s_h).acosh();
        } else {
            f2 += (1.0 / PI) * (1.0 + 2.0 * w_h / s_h).acosh();
        }

        f1 -= w_h_se;
        f2 -= w_h_so;
        (f1, f2)
    }

    fn synth_width(&mut self) {
        let eps = 1e-04;
        let e_r = self.epsilon_r;

        let z0 = self.z0_e / 2.0;
        let a = (z0 * (e_r + 1.0).sqrt() / 42.4).exp() - 1.0;
        let w_h_se = 8.0 * (a * ((7.0 + 4.0 / e_r) / 11.0) + ((1.0 + 1.0 / e_r) / 0.81)).sqrt() / a;

        let z0 = self.z0_o / 2.0;
        let a = (z0 * (e_r + 1.0).sqrt() / 42.4).exp() - 1.0;
        let w_h_so = 8.0 * (a * ((7.0 + 4.0 / e_r) / 11.0) + ((1.0 + 1.0 / e_r) / 0.81)).sqrt() / a;

        let ce = (0.5 * PI * w_h_se).cosh();
        let co = (0.5 * PI * w_h_so).cosh();
        let mut s_h = (2.0 / PI) * ((ce + co - 2.0) / (co - ce)).acosh();
        let mut w_h = ((ce * co - 1.0) / (co - ce)).acosh() / PI - s_h / 2.0;

        self.spacing = s_h * self.h;
        self.width = w_h * self.h;

        let (mut f1, mut f2) = Self::syn_err_fun(s_h, w_h, e_r, w_h_se, w_h_so);

        let mut iterations = 0;
        loop {
            iterations += 1;
            let (ft1, ft2) = Self::syn_err_fun(s_h + eps, w_h, e_r, w_h_se, w_h_so);
            let j11 = (ft1 - f1) / eps;
            let j21 = (ft2 - f2) / eps;
            let (ft1, ft2) = Self::syn_err_fun(s_h, w_h + eps, e_r, w_h_se, w_h_so);
            let j12 = (ft1 - f1) / eps;
            let j22 = (ft2 - f2) / eps;

            let d_s_h = (-f1 * j22 + f2 * j12) / (j11 * j22 - j21 * j12);
            let d_w_h = (-f2 * j11 + f1 * j21) / (j11 * j22 - j21 * j12);

            s_h += d_s_h;
            w_h += d_w_h;

            (f1, f2) = Self::syn_err_fun(s_h, w_h, e_r, w_h_se, w_h_so);

            let err = (f1 * f1 + f2 * f2).sqrt();
            if !(err > 1e-04) || iterations >= SYNTHESIS_ITERATION_LIMIT {
                break;
            }
        }

        self.spacing = s_h * self.h;
        self.width = w_h * self.h;
    }

    fn syn_fun(&mut self, s_h: f64, w_h: f64, z0_e: f64, z0_o: f64) -> (f64, f64) {
        self.spacing = s_h * self.h;
        self.width = w_h * self.h;

        self.analyse();

        (self.z0_e - z0_e, self.z0_o - z0_o)
    }

    fn synthesize(&mut self, target: SynthesisTarget) -> bool {
        match target {
            SynthesisTarget::FixWidth => {
                return minimise_z0_error_1d(self, |l| &mut l.spacing, |l| &mut l.z0_o, 250)
            }
            SynthesisTarget::FixSpacing => {
                return minimise_z0_error_1d(self, |l| &mut l.width, |l| &mut l.z0_o, 250)
            }
            SynthesisTarget::EvenAndOdd => {}
        }

        let eps = 1e-04;

        let z0_e = self.z0_e;
        let z0_o = self.z0_o;

        self.ang_l_e = self.ang_l;
        self.ang_l_o = self.ang_l;
        let ang_l_dest = self.ang_l;

        self.synth_width();
        let mut w_h = self.width / self.h;
        let mut s_h = self.spacing / self.h;
        let (mut f1, mut f2) = (0.0, 0.0);

        let mut iters = 0;
        let mut err;

        loop {
            iters += 1;

            let (ft1, ft2) = self.syn_fun(s_h + eps, w_h, z0_e, z0_o);
            let j11 = (ft1 - f1) / eps;
            let j21 = (ft2 - f2) / eps;
            let (ft1, ft2) = self.syn_fun(s_h, w_h + eps, z0_e, z0_o);
            let j12 = (ft1 - f1) / eps;
            let j22 = (ft2 - f2) / eps;

            let d_s_h = (-f1 * j22 + f2 * j12) / (j11 * j22 - j21 * j12);
            let d_w_h = (-f2 * j11 + f1 * j21) / (j11 * j22 - j21 * j12);

            s_h += d_s_h;
            w_h += d_w_h;

            (f1, f2) = self.syn_fun(s_h, w_h, z0_e, z0_o);
            err = (f1 * f1 + f2 * f2).sqrt();

            if !(err > 1e-04 && iters < 250) {
                break;
            }
        }

        if err > 1e-04 {
            return false;
        }

        self.spacing = s_h * self.h;
        self.width = w_h * self.h;

        let le = C0 / self.frequency_hz / self.er_eff_e.sqrt() * ang_l_dest / 2.0 / PI;
        let lo = C0 / self.frequency_hz / self.er_eff_o.sqrt() * ang_l_dest / 2.0 / PI;
        self.length = (le * lo).sqrt();

        self.analyse();

        self.ang_l = ang_l_dest;
        self.z0_e = z0_e;
        self.z0_o = z0_o;

        true
    }
}

impl Analyse for CoupledMicrostrip {
    fn analyse(&mut self) {
        self.delta_u_thickness();
        self.er_eff_static();
        self.z0_even_odd();
        self.er_eff_freq();
        self.z0_dispersion();
        self.attenuation();
        self.line_angle();
        self.diff_impedance();
    }
}

pub fn analyse(input: &CoupledMicrostripInput) -> CoupledMicrostripOutput {
    let mut line = CoupledMicrostrip::new(input);
    line.analyse();
    line.output(false)
}

pub fn synthesize(
    input: &CoupledMicrostripInput,
    target: SynthesisTarget,
) -> Synthesis<CoupledMicrostripOutput> {
    let mut line = CoupledMicrostrip::new(input);
    let converged = line.synthesize(target);
    Synthesis {
        converged,
        result: line.output(true),
    }
}
