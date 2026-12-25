// Port of KiCad 10.0.8 common/transline_calculations/coupled_stripline.cpp.

use super::coupled_microstrip::SynthesisTarget;
use super::stripline::Stripline;
use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoupledStriplineInput {
    pub epsilon_r: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub substrate_height_m: f64,
    pub conductor_thickness_m: f64,
    pub mur_conductor: f64,
    pub width_m: f64,
    pub spacing_m: f64,
    pub length_m: f64,
    pub z0_even_ohm: f64,
    pub z0_odd_ohm: f64,
}

impl Default for CoupledStriplineInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            substrate_height_m: 0.2e-3,
            conductor_thickness_m: 0.035e-3,
            mur_conductor: 1.0,
            width_m: 0.2e-3,
            spacing_m: 0.2e-3,
            length_m: 50e-3,
            z0_even_ohm: 50.0,
            z0_odd_ohm: 50.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoupledStriplineOutput {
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
    pub skin_depth_m: f64,
    pub statuses: Vec<ParamStatus>,
}

#[derive(Debug, Clone, Default)]
struct CoupledStripline {
    epsilon_r: f64,
    sigma: f64,
    frequency_hz: f64,
    h: f64,
    t: f64,
    murc: f64,
    width: f64,
    spacing: f64,
    length: f64,
    z0_e: f64,
    z0_o: f64,
    z_diff: f64,
    skin_depth: f64,
    c_f_0: f64,
    c_f_t_h: f64,
    z0_w_h_0: f64,
    z0_w_h_t_h: f64,
    z0_e_w_h_0_s_h: f64,
    z0_o_w_h_0_s_h: f64,
    e_eff_e: f64,
    e_eff_o: f64,
    ang_l: f64,
    unit_prop_delay_e: f64,
    unit_prop_delay_o: f64,
}

impl CoupledStripline {
    fn new(i: &CoupledStriplineInput) -> Self {
        let sigma = 1.0 / i.rho_ohm_m;
        Self {
            epsilon_r: i.epsilon_r,
            sigma,
            frequency_hz: i.frequency_hz,
            h: i.substrate_height_m,
            t: i.conductor_thickness_m,
            murc: i.mur_conductor,
            width: i.width_m,
            spacing: i.spacing_m,
            length: i.length_m,
            z0_e: i.z0_even_ohm,
            z0_o: i.z0_odd_ohm,
            skin_depth: skin_depth_m(i.frequency_hz, i.mur_conductor, sigma),
            ..Default::default()
        }
    }

    fn output(&self, synthesis: bool) -> CoupledStriplineOutput {
        let (hi, lo) = output_input_levels(synthesis);
        CoupledStriplineOutput {
            z0_even_ohm: self.z0_e,
            z0_odd_ohm: self.z0_o,
            z_diff_ohm: self.z_diff,
            angle_rad: self.ang_l,
            width_m: self.width,
            spacing_m: self.spacing,
            length_m: self.length,
            epsilon_eff_even: self.e_eff_e,
            epsilon_eff_odd: self.e_eff_o,
            unit_prop_delay_even_ps_per_cm: self.unit_prop_delay_e,
            unit_prop_delay_odd_ps_per_cm: self.unit_prop_delay_o,
            skin_depth_m: self.skin_depth,
            statuses: vec![
                param("z0_even", bad_non_positive(self.z0_e), hi),
                param("z0_odd", bad_non_positive(self.z0_o), hi),
                param("z_diff", bad_non_positive(self.z_diff), hi),
                param("angle", bad_negative(self.ang_l), hi),
                param("width", bad_non_positive(self.width), lo),
                param("length", bad_negative(self.length), lo),
                param("spacing", bad_non_positive(self.spacing), lo),
            ],
        }
    }

    fn calc_fringe_capacitances(&mut self, h: f64, t: f64, er: f64) {
        self.c_f_t_h = (E0 * er / PI)
            * ((2.0 / (1.0 - t / h)) * ((1.0 / (1.0 - t / h)) + 1.0).ln()
                - (1.0 / (1.0 - t / h) - 1.0) * ((1.0 / (1.0 - t / h).powf(2.0)) - 1.0).ln());

        self.c_f_0 = (E0 * er / PI) * 2.0 * 2f64.ln();
    }

    fn calc_zero_thickness_coupled_impedances(&mut self, h: f64, w: f64, s: f64, er: f64) {
        let k_e = (PI * w / (2.0 * h)).tanh() * (PI * (w + s) / (2.0 * h)).tanh();
        let k_o = (PI * w / (2.0 * h)).tanh() * coth(PI * (w + s) / (2.0 * h));
        let k_e_p = (1.0 - k_e.powf(2.0)).sqrt();
        let k_o_p = (1.0 - k_o.powf(2.0)).sqrt();
        self.z0_e_w_h_0_s_h =
            (ZF0 / (4.0 * er.sqrt())) * (elliptic_integral(k_e_p).0 / elliptic_integral(k_e).0);
        self.z0_o_w_h_0_s_h =
            (ZF0 / (4.0 * er.sqrt())) * (elliptic_integral(k_o_p).0 / elliptic_integral(k_o).0);
    }

    fn calc_z0_symmetric_stripline(&self) -> f64 {
        let mut line = Stripline {
            epsilon_r: self.epsilon_r,
            t: self.t,
            a: self.h / 2.0,
            h: self.h,
            length: self.length,
            frequency_hz: self.frequency_hz,
            tan_delta: 0.0,
            width: self.width,
            ang_l: 0.0,
            sigma: self.sigma,
            murc: self.murc,
            ..Default::default()
        };
        line.analyse();
        line.z0
    }

    fn calc_single_strip_impedances(&mut self) {
        let er = self.epsilon_r;
        let h = self.h;
        let w = self.width;

        self.z0_w_h_t_h = self.calc_z0_symmetric_stripline();

        let k = sech(PI * w / (2.0 * h));
        let k_p = (PI * w / (2.0 * h)).tanh();
        self.z0_w_h_0 = (ZF0 / (4.0 * er.sqrt())) * (elliptic_integral(k).0 / elliptic_integral(k_p).0);
    }

    fn calc_z0_even_mode(&mut self) {
        let z_e = 1.0
            / ((1.0 / self.z0_w_h_t_h)
                - (self.c_f_t_h / self.c_f_0) * ((1.0 / self.z0_w_h_0) - (1.0 / self.z0_e_w_h_0_s_h)));
        self.z0_e = z_e;
    }

    fn calc_z0_odd_mode(&mut self, t: f64, s: f64) {
        let z_o_1 = 1.0
            / ((1.0 / self.z0_w_h_t_h)
                + (self.c_f_t_h / self.c_f_0) * ((1.0 / self.z0_o_w_h_0_s_h) - (1.0 / self.z0_w_h_0)));

        let z_o_2 = 1.0
            / ((1.0 / self.z0_o_w_h_0_s_h)
                + ((1.0 / self.z0_w_h_t_h) - (1.0 / self.z0_w_h_0))
                - (2.0 / ZF0) * (self.c_f_t_h / E0 - self.c_f_0 / E0)
                + (2.0 * t) / (ZF0 * s));

        let z_o = if s / t >= 5.0 { z_o_1 } else { z_o_2 };

        self.z0_o = z_o;
        self.z_diff = 2.0 * z_o;
    }

    fn calc_dielectrics(&mut self) {
        let e_r = self.epsilon_r;
        self.e_eff_e = e_r;
        self.e_eff_o = e_r;

        let unit_prop_delay = unit_propagation_delay_ps_per_cm(e_r);
        self.unit_prop_delay_e = unit_prop_delay;
        self.unit_prop_delay_o = unit_prop_delay;

        let v = C0 / e_r.sqrt();
        let lambda_g = v / self.frequency_hz;
        self.ang_l = 2.0 * PI * self.length / lambda_g;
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

        let h = self.h;
        let er = self.epsilon_r;

        let z0e_target = self.z0_e;
        let z0o_target = self.z0_o;
        let z0 = (z0e_target * z0o_target).sqrt();
        let k = (z0e_target - z0o_target) / (z0e_target + z0o_target);

        let maxiters = 50;

        const AI: [f64; 6] = [1.0, -0.301, 3.209, -27.282, 56.609, -37.746];
        const BI: [f64; 6] = [0.020, -0.623, 17.192, -68.946, 104.740, -16.148];
        const CI: [f64; 6] = [0.002, -0.347, 7.171, -36.910, 76.132, -51.616];

        let aw = (z0 * (er + 1.0).sqrt() / 42.4).exp() - 1.0;
        let f1 = 8.0 * (aw * (7.0 + 4.0 / er) / 11.0 + (1.0 + 1.0 / er) / 0.81).sqrt() / aw;

        let mut f2 = 0.0;
        let mut f3 = 0.0;

        for i in 0..=5 {
            f2 += AI[i] * k.powf(i as f64);
        }

        for i in 0..=5 {
            f3 += (BI[i] - CI[i] * (9.6 - er)) * (0.6 - k).powf(i as f64);
        }

        let mut w = h * (f1 * f2).abs();
        let mut s = h * (f1 * f3).abs();

        let mut iters = 0;
        let mut done = false;

        let delta = UNIT_MIL_M * 1e-5;

        let cval = 1e-12 * z0e_target * z0o_target;

        while !done && iters < maxiters {
            iters += 1;

            self.width = w;
            self.spacing = s;
            self.analyse();

            let ze0 = self.z0_e;
            let zo0 = self.z0_o;
            let err = (ze0 - z0e_target).powf(2.0) + (zo0 - z0o_target).powf(2.0);

            if err < cval {
                done = true;
            } else {
                self.width = w + delta;
                self.spacing = s;
                self.analyse();

                let ze1 = self.z0_e;
                let zo1 = self.z0_o;

                self.width = w;
                self.spacing = s + delta;
                self.analyse();

                let ze2 = self.z0_e;
                let zo2 = self.z0_o;

                let dedw = (ze1 - ze0) / delta;
                let dodw = (zo1 - zo0) / delta;
                let deds = (ze2 - ze0) / delta;
                let dods = (zo2 - zo0) / delta;

                let d = dedw * dods - deds * dodw;

                let mut dw = -1.0 * ((ze0 - z0e_target) * dods - (zo0 - z0o_target) * deds) / d;

                if dw.abs() > 0.1 * w {
                    dw = if dw > 0.0 { 0.1 * w } else { -0.1 * w };
                }

                w = (w + dw).abs();

                let mut ds = ((ze0 - z0e_target) * dodw - (zo0 - z0o_target) * dedw) / d;

                if ds.abs() > 0.1 * s {
                    ds = if ds > 0.0 { 0.1 * s } else { -0.1 * s };
                }

                s = (s + ds).abs();
            }
        }

        if !done {
            return false;
        }

        self.width = w;
        self.spacing = s;
        self.analyse();

        self.z0_e = z0e_target;
        self.z0_o = z0o_target;

        true
    }
}

impl Analyse for CoupledStripline {
    fn analyse(&mut self) {
        self.skin_depth = skin_depth_m(self.frequency_hz, self.murc, self.sigma);

        let w = self.width;
        let t = self.t;
        let s = self.spacing;
        let h = self.h;
        let er = self.epsilon_r;

        self.calc_zero_thickness_coupled_impedances(h, w, s, er);

        if t == 0.0 {
            self.z0_e = self.z0_e_w_h_0_s_h;
            self.z0_o = self.z0_o_w_h_0_s_h;
        } else {
            self.calc_single_strip_impedances();
            self.calc_fringe_capacitances(h, t, er);
            self.calc_z0_even_mode();
            self.calc_z0_odd_mode(t, s);
        }

        self.calc_dielectrics();
    }
}

pub fn analyse(input: &CoupledStriplineInput) -> CoupledStriplineOutput {
    let mut line = CoupledStripline::new(input);
    line.analyse();
    line.output(false)
}

pub fn synthesize(
    input: &CoupledStriplineInput,
    target: SynthesisTarget,
) -> Synthesis<CoupledStriplineOutput> {
    let mut line = CoupledStripline::new(input);
    let converged = line.synthesize(target);
    Synthesis {
        converged,
        result: line.output(true),
    }
}
