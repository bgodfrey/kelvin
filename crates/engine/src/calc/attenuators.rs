// Port of KiCad 10.0.8 pcb_calculator/attenuators/attenuator_classes.cpp.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttenuatorTopology {
    Pi,
    Tee,
    Bridge,
    Splitter,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AttenuatorInput {
    pub topology: AttenuatorTopology,
    pub attenuation_db: f64,
    pub z_in_ohm: f64,
    pub z_out_ohm: f64,
}

impl Default for AttenuatorInput {
    fn default() -> Self {
        Self {
            topology: AttenuatorTopology::Pi,
            attenuation_db: 6.0,
            z_in_ohm: 50.0,
            z_out_ohm: 50.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AttenuatorOutput {
    pub error: bool,
    pub attenuation_db: f64,
    pub z_in_ohm: f64,
    pub minimum_attenuation_db: f64,
    pub r1_ohm: Option<f64>,
    pub r2_ohm: Option<f64>,
    pub r3_ohm: Option<f64>,
}

pub fn calculate(input: &AttenuatorInput) -> AttenuatorOutput {
    let mut attenuation = input.attenuation_db;
    let mut z_in = input.z_in_ohm;
    let z_out = input.z_out_ohm;

    if input.topology == AttenuatorTopology::Splitter {
        attenuation = 6.0;
        z_in = z_out;
        let r = z_out / 3.0;
        return AttenuatorOutput {
            error: false,
            attenuation_db: attenuation,
            z_in_ohm: z_in,
            minimum_attenuation_db: 6.0,
            r1_ohm: Some(r),
            r2_ohm: Some(r),
            r3_ohm: Some(r),
        };
    }

    if input.topology == AttenuatorTopology::Bridge {
        z_in = z_out;
    }

    let mut l = 10f64.powf(attenuation / 10.0);
    let a = (l + 1.0) / (l - 1.0);
    let l_min = if z_in > z_out {
        (2.0 * z_in / z_out) - 1.0 + 2.0 * (z_in / z_out * (z_in / z_out - 1.0)).sqrt()
    } else {
        (2.0 * z_out / z_in) - 1.0 + 2.0 * (z_out / z_in * (z_out / z_in - 1.0)).sqrt()
    };
    let minimum_attenuation_db = 10.0 * l_min.log10();

    let mut output = AttenuatorOutput {
        error: minimum_attenuation_db > attenuation,
        attenuation_db: attenuation,
        z_in_ohm: z_in,
        minimum_attenuation_db,
        r1_ohm: None,
        r2_ohm: None,
        r3_ohm: None,
    };
    if output.error {
        return output;
    }

    match input.topology {
        AttenuatorTopology::Pi => {
            let r2 = ((l - 1.0) / 2.0) * (z_in * z_out / l).sqrt();
            output.r1_ohm = Some(1.0 / ((a / z_in) - (1.0 / r2)));
            output.r2_ohm = Some(r2);
            output.r3_ohm = Some(1.0 / ((a / z_out) - (1.0 / r2)));
        }
        AttenuatorTopology::Tee => {
            let r2 = (2.0 * (l * z_in * z_out).sqrt()) / (l - 1.0);
            output.r1_ohm = Some(z_in * a - r2);
            output.r2_ohm = Some(r2);
            output.r3_ohm = Some(z_out * a - r2);
        }
        AttenuatorTopology::Bridge => {
            l = 10f64.powf(attenuation / 20.0);
            output.r1_ohm = Some(z_in * (l - 1.0));
            output.r2_ohm = Some(z_in / (l - 1.0));
        }
        AttenuatorTopology::Splitter => unreachable!(),
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Option<f64>, b: f64, tolerance: f64) {
        let a = a.unwrap();
        assert!((a - b).abs() < tolerance, "{a} vs {b}");
    }

    #[test]
    fn attenuator_calc_cases() {
        let cases: [(&str, fn()); 5] = [("pi_6db_50ohm_matches_published_design_table", || {
                    let out = calculate(&AttenuatorInput::default());
                    near(out.r1_ohm, 150.48, 0.01);
                    near(out.r2_ohm, 37.35, 0.01);
                    near(out.r3_ohm, 150.48, 0.01);
                                        }),
            ("tee_6db_50ohm_matches_published_design_table", || {
                    let out = calculate(&AttenuatorInput {
                        topology: AttenuatorTopology::Tee,
                        ..Default::default()
                    });
                    near(out.r1_ohm, 16.61, 0.01);
                    near(out.r2_ohm, 66.93, 0.01);
                    near(out.r3_ohm, 16.61, 0.01);
                                        }),
            ("bridged_tee_6db_50ohm_from_formula_in_attenuator_help", || {
                    let out = calculate(&AttenuatorInput {
                        topology: AttenuatorTopology::Bridge,
                        ..Default::default()
                    });
                    let l = 10f64.powf(6.0 / 20.0);
                    near(out.r1_ohm, 50.0 * (l - 1.0), 1e-9);
                    near(out.r2_ohm, 50.0 / (l - 1.0), 1e-9);
                    assert_eq!(out.r3_ohm, None);
                                        }),
            ("resistive_splitter_is_one_third_of_z0", || {
                    let out = calculate(&AttenuatorInput {
                        topology: AttenuatorTopology::Splitter,
                        z_out_ohm: 75.0,
                        ..Default::default()
                    });
                    assert_eq!(out.r1_ohm, Some(25.0));
                    assert_eq!(out.z_in_ohm, 75.0);
                                        }),
            ("attenuation_below_minimum_for_impedance_ratio_is_an_error", || {
                    let out = calculate(&AttenuatorInput {
                        attenuation_db: 1.0,
                        z_in_ohm: 50.0,
                        z_out_ohm: 200.0,
                        ..Default::default()
                    });
                    assert!(out.error);
                    assert!(out.minimum_attenuation_db > 1.0);
                    assert_eq!(out.r1_ohm, None);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
