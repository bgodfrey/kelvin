// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_regulator.cpp.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegulatorType {
    FourTerminal,
    ThreeTerminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegulatorSolveFor {
    R1,
    R2,
    Vout,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RegulatorInput {
    pub regulator_type: RegulatorType,
    pub solve_for: RegulatorSolveFor,
    pub resistor_tolerance_percent: f64,
    pub r1_ohm: f64,
    pub r2_ohm: f64,
    pub vref_min_v: f64,
    pub vref_typ_v: f64,
    pub vref_max_v: f64,
    pub vout_typ_v: f64,
    pub iadj_typ_ua: f64,
    pub iadj_max_ua: f64,
}

impl Default for RegulatorInput {
    fn default() -> Self {
        Self {
            regulator_type: RegulatorType::ThreeTerminal,
            solve_for: RegulatorSolveFor::Vout,
            resistor_tolerance_percent: 1.0,
            r1_ohm: 240.0,
            r2_ohm: 720.0,
            vref_min_v: 1.20,
            vref_typ_v: 1.25,
            vref_max_v: 1.30,
            vout_typ_v: 5.0,
            iadj_typ_ua: 50.0,
            iadj_max_ua: 100.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RegulatorOutput {
    pub r1_min_ohm: f64,
    pub r1_typ_ohm: f64,
    pub r1_max_ohm: f64,
    pub r2_min_ohm: f64,
    pub r2_typ_ohm: f64,
    pub r2_max_ohm: f64,
    pub vout_min_v: f64,
    pub vout_typ_v: f64,
    pub vout_max_v: f64,
    pub tolerance_total_min_percent: f64,
    pub tolerance_total_max_percent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegulatorError {
    VoutNotGreaterThanVref,
    VrefIsZero,
    VrefNotOrdered,
    IncorrectResistorValue,
    IadjNotOrdered,
}

impl std::fmt::Display for RegulatorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::VoutNotGreaterThanVref => "Vout must be greater than Vref",
            Self::VrefIsZero => "Vref set to 0 !",
            Self::VrefNotOrdered => "Vref must VrefMin < VrefTyp < VrefMax",
            Self::IncorrectResistorValue => "Incorrect value for R1 R2",
            Self::IadjNotOrdered => "Iadj must IadjTyp < IadjMax",
        })
    }
}

impl std::error::Error for RegulatorError {}

pub fn round_to(value: f64, precision: f64) -> f64 {
    (value / precision).round() * precision
}

pub fn calculate(input: &RegulatorInput) -> Result<RegulatorOutput, RegulatorError> {
    let restol = input.resistor_tolerance_percent / 100.0;
    let mut r1typ = input.r1_ohm;
    let mut r2typ = input.r2_ohm;
    let vrefmin = input.vref_min_v;
    let vreftyp = input.vref_typ_v;
    let vrefmax = input.vref_max_v;
    let mut vouttyp = input.vout_typ_v;
    let solve_vout = input.solve_for == RegulatorSolveFor::Vout;
    let solve_r1 = input.solve_for == RegulatorSolveFor::R1;
    let solve_r2 = input.solve_for == RegulatorSolveFor::R2;

    if (vouttyp < vrefmin || vouttyp < vreftyp || vouttyp < vrefmax) && !solve_vout {
        return Err(RegulatorError::VoutNotGreaterThanVref);
    }

    if vrefmin == 0.0 || vreftyp == 0.0 || vrefmax == 0.0 {
        return Err(RegulatorError::VrefIsZero);
    }

    if vrefmin > vreftyp || vreftyp > vrefmax {
        return Err(RegulatorError::VrefNotOrdered);
    }

    if (r1typ < 0.0 && !solve_r1) || (r2typ <= 0.0 && !solve_r2) {
        return Err(RegulatorError::IncorrectResistorValue);
    }

    let (r1min, r1max, r2min, r2max, voutmin, voutmax);

    match input.regulator_type {
        RegulatorType::ThreeTerminal => {
            let mut iadjtyp = input.iadj_typ_ua;
            let mut iadjmax = input.iadj_max_ua;

            if iadjtyp > iadjmax {
                return Err(RegulatorError::IadjNotOrdered);
            }

            iadjtyp /= 1000000.0;
            iadjmax /= 1000000.0;

            match input.solve_for {
                RegulatorSolveFor::R1 => {
                    r1typ = vreftyp * r2typ / (vouttyp - vreftyp - (r2typ * iadjtyp));
                }
                RegulatorSolveFor::R2 => {
                    r2typ = (vouttyp - vreftyp) / (iadjtyp + (vreftyp / r1typ));
                }
                RegulatorSolveFor::Vout => {
                    vouttyp = vreftyp * (r1typ + r2typ) / r1typ;
                    vouttyp += r2typ * iadjtyp;
                }
            }

            r1min = r1typ - r1typ * restol;
            r1max = r1typ + r1typ * restol;

            r2min = r2typ - r2typ * restol;
            r2max = r2typ + r2typ * restol;

            let mut vmin = vrefmin * (r1max + r2min) / r1max;
            vmin += r2min * iadjtyp;
            voutmin = vmin;

            let mut vmax = vrefmax * (r1min + r2max) / r1min;
            vmax += r2max * iadjmax;
            voutmax = vmax;
        }
        RegulatorType::FourTerminal => {
            match input.solve_for {
                RegulatorSolveFor::R1 => {
                    r1typ = (vouttyp / vreftyp - 1.0) * r2typ;
                }
                RegulatorSolveFor::R2 => {
                    r2typ = r1typ / (vouttyp / vreftyp - 1.0);
                }
                RegulatorSolveFor::Vout => {
                    vouttyp = vreftyp * (r1typ + r2typ) / r2typ;
                }
            }

            r1min = r1typ - r1typ * restol;
            r1max = r1typ + r1typ * restol;

            r2min = r2typ - r2typ * restol;
            r2max = r2typ + r2typ * restol;

            voutmin = vrefmin * (r1min + r2max) / r2max;
            voutmax = vrefmax * (r1max + r2min) / r2min;
        }
    }

    Ok(RegulatorOutput {
        r1_min_ohm: r1min,
        r1_typ_ohm: r1typ,
        r1_max_ohm: r1max,
        r2_min_ohm: r2min,
        r2_typ_ohm: r2typ,
        r2_max_ohm: r2max,
        vout_min_v: voutmin,
        vout_typ_v: vouttyp,
        vout_max_v: voutmax,
        tolerance_total_min_percent: (voutmin - vouttyp) / vouttyp * 100.0,
        tolerance_total_max_percent: (voutmax - vouttyp) / voutmax * 100.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regulator_calc_cases() {
        let cases: [(&str, fn()); 5] = [("lm317_datasheet_formula_for_240_and_720_ohm_gives_5_v", || {
                    let out = calculate(&RegulatorInput {
                        iadj_typ_ua: 0.0,
                        iadj_max_ua: 0.0,
                        ..Default::default()
                    })
                    .unwrap();
                    assert!((out.vout_typ_v - 1.25 * (1.0 + 720.0 / 240.0)).abs() < 1e-12);
                                        }),
            ("adjust_pin_current_adds_r2_times_iadj", || {
                    let out = calculate(&RegulatorInput::default()).unwrap();
                    let expected = 1.25 * (240.0 + 720.0) / 240.0 + 720.0 * 50e-6;
                    assert!((out.vout_typ_v - expected).abs() < 1e-12);
                                        }),
            ("four_terminal_divider_matches_the_textbook_formula", || {
                    let out = calculate(&RegulatorInput {
                        regulator_type: RegulatorType::FourTerminal,
                        r1_ohm: 3000.0,
                        r2_ohm: 1000.0,
                        ..Default::default()
                    })
                    .unwrap();
                    assert!((out.vout_typ_v - 5.0).abs() < 1e-12);
                    assert!((out.vout_min_v - 1.2 * (2970.0 + 1010.0) / 1010.0).abs() < 1e-12);
                    assert!((out.vout_max_v - 1.3 * (3030.0 + 990.0) / 990.0).abs() < 1e-12);
                                        }),
            ("solving_r1_then_vout_round_trips_for_both_regulator_types", || {
                    for regulator_type in [RegulatorType::FourTerminal, RegulatorType::ThreeTerminal] {
                        let base = RegulatorInput {
                            regulator_type,
                            vout_typ_v: 3.3,
                            ..Default::default()
                        };
                        let solved = calculate(&RegulatorInput { solve_for: RegulatorSolveFor::R1, ..base }).unwrap();
                        let back = calculate(&RegulatorInput {
                            solve_for: RegulatorSolveFor::Vout,
                            r1_ohm: solved.r1_typ_ohm,
                            ..base
                        })
                        .unwrap();
                        assert!((back.vout_typ_v - 3.3).abs() < 1e-9, "{regulator_type:?}");
                        let solved_r2 = calculate(&RegulatorInput { solve_for: RegulatorSolveFor::R2, ..base }).unwrap();
                        let back = calculate(&RegulatorInput {
                            solve_for: RegulatorSolveFor::Vout,
                            r2_ohm: solved_r2.r2_typ_ohm,
                            ..base
                        })
                        .unwrap();
                        assert!((back.vout_typ_v - 3.3).abs() < 1e-9, "{regulator_type:?}");
                    }
                                        }),
            ("invalid_vref_and_vout_are_reported_with_the_panel_messages", || {
                    let zero_vref = calculate(&RegulatorInput { vref_min_v: 0.0, ..Default::default() });
                    assert_eq!(zero_vref, Err(RegulatorError::VrefIsZero));
                    let unordered = calculate(&RegulatorInput { vref_min_v: 1.4, ..Default::default() });
                    assert_eq!(unordered, Err(RegulatorError::VrefNotOrdered));
                    let low_vout = calculate(&RegulatorInput {
                        solve_for: RegulatorSolveFor::R1,
                        vout_typ_v: 1.0,
                        ..Default::default()
                    });
                    assert_eq!(low_vout, Err(RegulatorError::VoutNotGreaterThanVref));
                    assert_eq!(RegulatorError::VrefIsZero.to_string(), "Vref set to 0 !");
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn round_to_rounds_half_away_from_zero_at_the_precision() {
        assert!((round_to(3.14159, 0.01) - 3.14).abs() < 1e-12);
        assert!((round_to(-2.5, 1.0) + 3.0).abs() < 1e-12);
    }
}
