// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_fusing_current.cpp.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

const ABS_ZERO: f64 = -273.15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FusingSolveFor {
    Width,
    Thickness,
    Current,
    Time,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FusingCurrentInput {
    pub solve_for: FusingSolveFor,
    pub melting_temperature_c: f64,
    pub ambient_temperature_c: f64,
    pub width_m: f64,
    pub thickness_m: f64,
    pub current_a: f64,
    pub time_s: f64,
}

impl Default for FusingCurrentInput {
    fn default() -> Self {
        Self {
            solve_for: FusingSolveFor::Current,
            melting_temperature_c: 1084.0,
            ambient_temperature_c: 25.0,
            width_m: 0.1e-3,
            thickness_m: 0.035e-3,
            current_a: 10.0,
            time_s: 0.01,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FusingCurrentOutput {
    pub width_m: f64,
    pub thickness_m: f64,
    pub current_a: f64,
    pub time_s: f64,
    pub underestimated_for_long_fusing_time: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FusingCurrentError;

impl std::fmt::Display for FusingCurrentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("fusing current input is not finite or not positive")
    }
}

impl std::error::Error for FusingCurrentError {}

pub fn calculate(input: &FusingCurrentInput) -> Result<FusingCurrentOutput, FusingCurrentError> {
    let tm = input.melting_temperature_c;
    let ta = input.ambient_temperature_c;
    let mut i = input.current_a;
    let mut w = input.width_m;
    let mut t = input.thickness_m;
    let mut time = input.time_s;

    let valid_temperatures = tm.is_finite() && ta.is_finite() && tm > ta && ta > ABS_ZERO;
    let valid = valid_temperatures
        && i.is_finite()
        && i > 0.0
        && w.is_finite()
        && w > 0.0
        && t.is_finite()
        && t > 0.0
        && time.is_finite()
        && time > 0.0;

    let mut a = w * t;

    let latent_heat = 205350.0;
    let cp = 385.0;
    let delta_enthalpy = (tm - ta) * cp;
    let density = 8940.0;
    let volumic_energy = density * (delta_enthalpy + latent_heat);

    let ra = ((ta - ABS_ZERO - 293.0) * 0.00393 + 1.0) * 1.72e-8;
    let rm = ((tm - ABS_ZERO - 293.0) * 0.00393 + 1.0) * 1.72e-8;

    let r = (rm + ra) / 2.0;
    let coeff = volumic_energy / r;

    if !valid {
        return Err(FusingCurrentError);
    }

    match input.solve_for {
        FusingSolveFor::Width => {
            a = i / (coeff / time).sqrt();
            w = a / t;
        }
        FusingSolveFor::Thickness => {
            a = i / (coeff / time).sqrt();
            t = a / w;
        }
        FusingSolveFor::Current => {
            i = a * (coeff / time).sqrt();
        }
        FusingSolveFor::Time => {
            time = coeff * a * a / i / i;
        }
    }

    let r = (a / PI).sqrt();
    let epsilon = 5.67e-8;
    let sigma = 0.5;

    let tm_kelvin = tm - ABS_ZERO;
    let frad = 0.5 * (tm_kelvin + 293.0) * (tm_kelvin + 293.0) * (tm_kelvin + 293.0);

    let tau = cp * density * r / (epsilon * sigma * frad * 2.0);

    Ok(FusingCurrentOutput {
        width_m: w,
        thickness_m: t,
        current_a: i,
        time_s: time,
        underestimated_for_long_fusing_time: 2.0 * time >= tau,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusing_current_calc_cases() {
        let cases: [(&str, fn()); 5] = [("adiabatic_copper_wire_equation_9b_from_adam_research_white_paper_10", || {
                    let input = FusingCurrentInput::default();
                    let out = calculate(&input).unwrap();
                    let volumic_energy = 8940.0 * ((1084.0 - 25.0) * 385.0 + 205350.0);
                    let mean_resistivity = (((25.0 + 273.15 - 293.0) * 0.00393 + 1.0)
                        + ((1084.0 + 273.15 - 293.0) * 0.00393 + 1.0))
                        / 2.0
                        * 1.72e-8;
                    let area = 0.1e-3 * 0.035e-3;
                    let expected = area * (volumic_energy / mean_resistivity / 0.01f64).sqrt();
                    assert!((out.current_a - expected).abs() / expected < 1e-12);
                    assert!((out.current_a - 11.2192).abs() < 1e-3, "{}", out.current_a);
                                        }),
            ("solving_each_variable_in_turn_returns_the_others_unchanged", || {
                    let base = FusingCurrentInput::default();
                    let current = calculate(&base).unwrap().current_a;
                    let width = calculate(&FusingCurrentInput {
                        solve_for: FusingSolveFor::Width,
                        current_a: current,
                        width_m: 1.0,
                        ..base
                    })
                    .unwrap();
                    assert!((width.width_m - base.width_m).abs() < 1e-15);
                    let thickness = calculate(&FusingCurrentInput {
                        solve_for: FusingSolveFor::Thickness,
                        current_a: current,
                        thickness_m: 1.0,
                        ..base
                    })
                    .unwrap();
                    assert!((thickness.thickness_m - base.thickness_m).abs() < 1e-15);
                    let time = calculate(&FusingCurrentInput {
                        solve_for: FusingSolveFor::Time,
                        current_a: current,
                        time_s: 1.0,
                        ..base
                    })
                    .unwrap();
                    assert!((time.time_s - base.time_s).abs() < 1e-12);
                                        }),
            ("fusing_time_scales_with_the_inverse_square_of_current", || {
                    let at = |current_a| {
                        calculate(&FusingCurrentInput {
                            solve_for: FusingSolveFor::Time,
                            current_a,
                            ..Default::default()
                        })
                        .unwrap()
                        .time_s
                    };
                    assert!((at(10.0) / at(20.0) - 4.0).abs() < 1e-12);
                                        }),
            ("melting_point_below_ambient_is_rejected", || {
                    let result = calculate(&FusingCurrentInput {
                        ambient_temperature_c: 1100.0,
                        ..Default::default()
                    });
                    assert_eq!(result, Err(FusingCurrentError));
                                        }),
            ("long_fusing_time_is_flagged_as_underestimated", || {
                    let short = calculate(&FusingCurrentInput::default()).unwrap();
                    assert!(!short.underestimated_for_long_fusing_time);
                    let long = calculate(&FusingCurrentInput {
                        solve_for: FusingSolveFor::Time,
                        current_a: 1.0,
                        ..Default::default()
                    })
                    .unwrap();
                    assert!(long.underestimated_for_long_fusing_time);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
