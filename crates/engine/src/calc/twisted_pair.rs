// Port of KiCad 10.0.8 pcb_calculator/transline/twistedpair.cpp.

use super::transline::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwistedPairSolveFor {
    InnerDiameter,
    OuterDiameter,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwistedPairInput {
    pub epsilon_r: f64,
    pub tan_delta: f64,
    pub rho_ohm_m: f64,
    pub frequency_hz: f64,
    pub twists_per_m: f64,
    pub mur_conductor: f64,
    pub epsilon_r_environment: f64,
    pub inner_diameter_m: f64,
    pub outer_diameter_m: f64,
    pub length_m: f64,
    pub z0_ohm: f64,
    pub angle_rad: f64,
}

impl Default for TwistedPairInput {
    fn default() -> Self {
        Self {
            epsilon_r: 4.5,
            tan_delta: 2e-2,
            rho_ohm_m: 1.72e-8,
            frequency_hz: 1e9,
            twists_per_m: 0.0,
            mur_conductor: 1.0,
            epsilon_r_environment: 1.0,
            inner_diameter_m: 1e-3,
            outer_diameter_m: 8e-3,
            length_m: 50e-3,
            z0_ohm: 50.0,
            angle_rad: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TwistedPairOutput {
    pub z0_ohm: f64,
    pub angle_rad: f64,
    pub inner_diameter_m: f64,
    pub outer_diameter_m: f64,
    pub length_m: f64,
    pub epsilon_eff: f64,
    pub conductor_loss_db: f64,
    pub dielectric_loss_db: f64,
    pub skin_depth_m: f64,
    pub statuses: Vec<ParamStatus>,
}

#[derive(Debug, Clone, Default)]
struct TwistedPair {
    epsilon_r: f64,
    tan_delta: f64,
    sigma: f64,
    frequency_hz: f64,
    twists: f64,
    epsilon_r_env: f64,
    d_in: f64,
    d_out: f64,
    length: f64,
    z0: f64,
    ang_l: f64,
    epsilon_eff: f64,
    skin_depth: f64,
    loss_conductor: f64,
    loss_dielectric: f64,
}

impl TwistedPair {
    fn new(i: &TwistedPairInput) -> Self {
        let sigma = 1.0 / i.rho_ohm_m;
        Self {
            epsilon_r: i.epsilon_r,
            tan_delta: i.tan_delta,
            sigma,
            frequency_hz: i.frequency_hz,
            twists: i.twists_per_m,
            epsilon_r_env: i.epsilon_r_environment,
            d_in: i.inner_diameter_m,
            d_out: i.outer_diameter_m,
            length: i.length_m,
            z0: i.z0_ohm,
            ang_l: i.angle_rad,
            epsilon_eff: 1.0,
            skin_depth: skin_depth_m(i.frequency_hz, i.mur_conductor, sigma),
            ..Default::default()
        }
    }

    fn output(&self, synthesis: Option<TwistedPairSolveFor>) -> TwistedPairOutput {
        let (hi, lo) = output_input_levels(synthesis.is_some());
        let crossed = self.d_in > self.d_out;
        let diameter = |name, bad: bool, selected: bool| match synthesis {
            None => param(name, bad || crossed, Status::Warning),
            Some(_) if selected && (bad || crossed) => param(name, true, Status::Error),
            Some(_) => param(name, bad, Status::Warning),
        };
        TwistedPairOutput {
            z0_ohm: self.z0,
            angle_rad: self.ang_l,
            inner_diameter_m: self.d_in,
            outer_diameter_m: self.d_out,
            length_m: self.length,
            epsilon_eff: self.epsilon_eff,
            conductor_loss_db: self.loss_conductor,
            dielectric_loss_db: self.loss_dielectric,
            skin_depth_m: self.skin_depth,
            statuses: vec![
                diameter(
                    "inner_diameter",
                    bad_non_positive(self.d_in),
                    synthesis == Some(TwistedPairSolveFor::InnerDiameter),
                ),
                diameter(
                    "outer_diameter",
                    bad_non_positive(self.d_out),
                    synthesis == Some(TwistedPairSolveFor::OuterDiameter),
                ),
                param("length", bad_negative(self.length), lo),
                param("z0", bad_negative(self.z0), hi),
                param("angle", bad_negative(self.ang_l), hi),
            ],
        }
    }

    fn synthesize(&mut self, solve_for: TwistedPairSolveFor) -> bool {
        let z0_dest = self.z0;
        let angl_l_dest = self.ang_l;

        let var: fn(&mut Self) -> &mut f64 = match solve_for {
            TwistedPairSolveFor::InnerDiameter => |l| &mut l.d_in,
            TwistedPairSolveFor::OuterDiameter => |l| &mut l.d_out,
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

impl Analyse for TwistedPair {
    fn analyse(&mut self) {
        let tw = (self.twists * PI * self.d_out).atan();

        self.epsilon_eff = self.epsilon_r_env
            + (0.25 + 0.0007 * tw * tw) * (self.epsilon_r - self.epsilon_r_env);

        self.z0 = ZF0 / PI / self.epsilon_eff.sqrt() * (self.d_out / self.d_in).acosh();

        self.loss_conductor = 10.0 / 10f64.ln() * self.length / self.skin_depth
            / self.sigma
            / PI
            / self.z0
            / (self.d_in - self.skin_depth);

        self.loss_dielectric = 20.0 / 10f64.ln() * self.length * PI / C0
            * self.frequency_hz
            * self.epsilon_eff.sqrt()
            * self.tan_delta;

        self.ang_l = 2.0 * PI * self.length * self.epsilon_eff.sqrt() * self.frequency_hz / C0;
    }
}

pub fn analyse(input: &TwistedPairInput) -> TwistedPairOutput {
    let mut line = TwistedPair::new(input);
    line.analyse();
    line.output(None)
}

pub fn synthesize(
    input: &TwistedPairInput,
    solve_for: TwistedPairSolveFor,
) -> Synthesis<TwistedPairOutput> {
    let mut line = TwistedPair::new(input);
    let converged = line.synthesize(solve_for);
    Synthesis {
        converged,
        result: line.output(Some(solve_for)),
    }
}
