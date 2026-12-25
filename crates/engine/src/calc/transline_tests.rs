use super::coax::{self, CoaxInput, CoaxSolveFor};
use super::coplanar::{self, CoplanarInput, CoplanarSolveFor};
use super::coupled_microstrip::{self, CoupledMicrostripInput, SynthesisTarget};
use super::coupled_stripline::{self, CoupledStriplineInput};
use super::microstrip::{self, MicrostripInput};
use super::rect_waveguide::{self, RectWaveguideInput};
use super::stripline::{self, StriplineInput};
use super::twisted_pair::{self, TwistedPairInput, TwistedPairSolveFor};
use super::transline::Status;

const Z0_TOLERANCE_OHM: f64 = 1e-5;
const COUPLED_TOLERANCE_OHM: f64 = 1e-3;

#[test]
fn microstrip_synthesis_then_analysis_returns_the_target_impedance() {
    for target in [25.0, 50.0, 75.0, 100.0] {
        let input = MicrostripInput { z0_ohm: target, ..Default::default() };
        let synthesis = microstrip::synthesize(&input);
        assert!(synthesis.converged, "{target}");
        let back = microstrip::analyse(&MicrostripInput {
            width_m: synthesis.result.width_m,
            ..input
        });
        assert!((back.z0_ohm - target).abs() < Z0_TOLERANCE_OHM, "{target}: {}", back.z0_ohm);
    }
}

#[test]
fn microstrip_synthesis_with_a_cover_and_roughness_round_trips() {
    let input = MicrostripInput {
        cover_height_m: 2e-3,
        roughness_m: 1e-6,
        z0_ohm: 60.0,
        ..Default::default()
    };
    let synthesis = microstrip::synthesize(&input);
    assert!(synthesis.converged);
    let back = microstrip::analyse(&MicrostripInput { width_m: synthesis.result.width_m, ..input });
    assert!((back.z0_ohm - 60.0).abs() < Z0_TOLERANCE_OHM);
}

fn centred_stripline() -> StriplineInput {
    StriplineInput {
        substrate_height_m: 0.435e-3,
        distance_to_top_plane_m: 0.2e-3,
        ..Default::default()
    }
}

#[test]
fn kicad_default_stripline_stack_is_flagged_invalid_because_a_plus_t_reaches_h() {
    let out = stripline::analyse(&StriplineInput::default());
    assert!(out.z0_ohm.is_nan());
    let z0 = out.statuses.iter().find(|s| s.param == "z0").unwrap();
    assert_ne!(z0.status, Status::Ok);
    let a = out.statuses.iter().find(|s| s.param == "distance_to_top_plane").unwrap();
    assert_eq!(a.status, Status::Warning);
}

#[test]
fn stripline_synthesis_then_analysis_returns_the_target_impedance() {
    for target in [30.0, 50.0, 70.0] {
        let input = StriplineInput { z0_ohm: target, ..centred_stripline() };
        let synthesis = stripline::synthesize(&input);
        assert!(synthesis.converged, "{target}");
        let back = stripline::analyse(&StriplineInput { width_m: synthesis.result.width_m, ..input });
        assert!((back.z0_ohm - target).abs() < Z0_TOLERANCE_OHM, "{target}: {}", back.z0_ohm);
    }
}

#[test]
fn coplanar_synthesis_then_analysis_returns_the_target_impedance() {
    for back_metal in [false, true] {
        for (solve_for, target) in [(CoplanarSolveFor::Width, 50.0), (CoplanarSolveFor::Gap, 70.0)] {
            let input = CoplanarInput { back_metal, z0_ohm: target, ..Default::default() };
            let synthesis = coplanar::synthesize(&input, solve_for);
            assert!(synthesis.converged, "{back_metal} {solve_for:?}");
            let back = coplanar::analyse(&CoplanarInput {
                width_m: synthesis.result.width_m,
                gap_m: synthesis.result.gap_m,
                ..input
            });
            assert!(
                (back.z0_ohm - target).abs() < Z0_TOLERANCE_OHM,
                "{back_metal} {solve_for:?}: {}",
                back.z0_ohm
            );
        }
    }
}

#[test]
fn coupled_microstrip_synthesis_then_analysis_returns_the_even_and_odd_impedances() {
    let input = CoupledMicrostripInput {
        z0_even_ohm: 60.0,
        z0_odd_ohm: 40.0,
        ..Default::default()
    };
    let synthesis = coupled_microstrip::synthesize(&input, SynthesisTarget::EvenAndOdd);
    assert!(synthesis.converged);
    let back = coupled_microstrip::analyse(&CoupledMicrostripInput {
        width_m: synthesis.result.width_m,
        spacing_m: synthesis.result.spacing_m,
        ..input
    });
    assert!((back.z0_even_ohm - 60.0).abs() < COUPLED_TOLERANCE_OHM, "{}", back.z0_even_ohm);
    assert!((back.z0_odd_ohm - 40.0).abs() < COUPLED_TOLERANCE_OHM, "{}", back.z0_odd_ohm);
}

#[test]
fn coupled_microstrip_fixed_width_and_fixed_spacing_hit_the_differential_target() {
    for target in [SynthesisTarget::FixWidth, SynthesisTarget::FixSpacing] {
        let input = CoupledMicrostripInput {
            z0_even_ohm: 55.0,
            z0_odd_ohm: 45.0,
            ..Default::default()
        };
        let synthesis = coupled_microstrip::synthesize(&input, target);
        assert!(synthesis.converged, "{target:?}");
        let back = coupled_microstrip::analyse(&CoupledMicrostripInput {
            width_m: synthesis.result.width_m,
            spacing_m: synthesis.result.spacing_m,
            ..input
        });
        assert!(
            (back.z_diff_ohm - 2.0 * 45.0).abs() < 0.5,
            "{target:?}: {}",
            back.z_diff_ohm
        );
    }
}

#[test]
fn coupled_stripline_synthesis_then_analysis_returns_the_even_and_odd_impedances() {
    let input = CoupledStriplineInput {
        z0_even_ohm: 60.0,
        z0_odd_ohm: 40.0,
        ..Default::default()
    };
    let synthesis = coupled_stripline::synthesize(&input, SynthesisTarget::EvenAndOdd);
    assert!(synthesis.converged);
    let back = coupled_stripline::analyse(&CoupledStriplineInput {
        width_m: synthesis.result.width_m,
        spacing_m: synthesis.result.spacing_m,
        ..input
    });
    assert!((back.z0_even_ohm - 60.0).abs() < COUPLED_TOLERANCE_OHM, "{}", back.z0_even_ohm);
    assert!((back.z0_odd_ohm - 40.0).abs() < COUPLED_TOLERANCE_OHM, "{}", back.z0_odd_ohm);
}

#[test]
fn twisted_pair_synthesis_then_analysis_returns_the_target_impedance() {
    for (solve_for, target) in [
        (TwistedPairSolveFor::InnerDiameter, 100.0),
        (TwistedPairSolveFor::OuterDiameter, 200.0),
    ] {
        let input = TwistedPairInput { z0_ohm: target, ..Default::default() };
        let synthesis = twisted_pair::synthesize(&input, solve_for);
        assert!(synthesis.converged, "{solve_for:?}");
        let back = twisted_pair::analyse(&TwistedPairInput {
            inner_diameter_m: synthesis.result.inner_diameter_m,
            outer_diameter_m: synthesis.result.outer_diameter_m,
            ..input
        });
        assert!((back.z0_ohm - target).abs() < Z0_TOLERANCE_OHM, "{solve_for:?}: {}", back.z0_ohm);
    }
}

#[test]
fn coax_synthesis_then_analysis_returns_the_target_impedance() {
    for solve_for in [CoaxSolveFor::InnerDiameter, CoaxSolveFor::OuterDiameter] {
        let input = CoaxInput { z0_ohm: 75.0, ..Default::default() };
        let synthesized = coax::synthesize(&input, solve_for);
        let back = coax::analyse(&CoaxInput {
            inner_diameter_m: synthesized.inner_diameter_m,
            outer_diameter_m: synthesized.outer_diameter_m,
            ..input
        });
        assert!((back.z0_ohm - 75.0).abs() < 1e-9, "{solve_for:?}: {}", back.z0_ohm);
    }
}

#[test]
fn rect_waveguide_synthesis_then_analysis_returns_the_target_impedance() {
    let input = RectWaveguideInput {
        epsilon_r: 1.0,
        frequency_hz: 20e9,
        z0_ohm: 500.0,
        ..Default::default()
    };
    let synthesized = rect_waveguide::synthesize(&input);
    let back = rect_waveguide::analyse(&RectWaveguideInput {
        width_a_m: synthesized.width_a_m,
        ..input
    });
    assert!((back.z0_ohm - 500.0).abs() < 1e-6, "{}", back.z0_ohm);
}

#[test]
fn pozar_coax_impedance_is_60_over_root_epsilon_r_times_ln_d_ratio() {
    let out = coax::analyse(&CoaxInput::default());
    let pozar = 60.0 / 4.5f64.sqrt() * 8f64.ln();
    assert!((out.z0_ohm - pozar).abs() / pozar < 1e-3, "{} vs {pozar}", out.z0_ohm);
}

#[test]
fn hammerstad_jensen_microstrip_w_over_h_1_on_fr4_is_about_70_ohm_in_the_zero_thickness_limit() {
    let out = microstrip::analyse(&MicrostripInput {
        conductor_thickness_m: 1e-9,
        frequency_hz: 1e3,
        ..Default::default()
    });
    let epsilon_eff = (4.5 + 1.0) / 2.0 + (4.5 - 1.0) / 2.0 / (1.0f64 + 12.0).sqrt();
    let z0 = 60.0 / epsilon_eff.sqrt() * (8.0 + 0.25f64).ln();
    assert!((out.epsilon_eff - epsilon_eff).abs() / epsilon_eff < 0.01, "{}", out.epsilon_eff);
    assert!((out.z0_ohm - z0).abs() / z0 < 0.02, "{} vs {z0}", out.z0_ohm);
}

#[test]
fn ipc_2141_stripline_formula_for_the_default_fr4_stack() {
    let out = stripline::analyse(&centred_stripline());
    let b = 0.435e-3;
    let w = 0.2e-3;
    let t = 0.035e-3;
    let z0 = 60.0 / 4.5f64.sqrt() * (4.0 * b / (0.67 * std::f64::consts::PI * (0.8 * w + t))).ln();
    assert!((out.z0_ohm - z0).abs() / z0 < 0.05, "{} vs {z0}", out.z0_ohm);
}

#[test]
fn pozar_rectangular_waveguide_te10_impedance_above_cutoff() {
    let input = RectWaveguideInput {
        epsilon_r: 1.0,
        frequency_hz: 20e9,
        ..Default::default()
    };
    let out = rect_waveguide::analyse(&input);
    let fc: f64 = 299792458.0 / (2.0 * 10e-3);
    let eta = 376.730313;
    let z_te = eta / (1.0 - (fc / 20e9).powi(2)).sqrt();
    assert!((out.z0_ohm - z_te).abs() / z_te < 1e-3, "{} vs {z_te}", out.z0_ohm);
    assert!(out.te_modes.contains("H(1,0)"));
}

#[test]
fn rect_waveguide_below_the_te10_cutoff_propagates_no_mode() {
    let out = rect_waveguide::analyse(&RectWaveguideInput {
        epsilon_r: 1.0,
        frequency_hz: 10e9,
        ..Default::default()
    });
    assert_eq!(out.z0_ohm, 0.0);
    assert_eq!(out.te_modes, "none");
}

#[test]
fn invalid_microstrip_dimensions_are_flagged_with_the_analysis_status_levels() {
    let out = microstrip::analyse(&MicrostripInput { width_m: -1e-3, ..Default::default() });
    let width = out.statuses.iter().find(|s| s.param == "width").unwrap();
    assert_eq!(width.status, Status::Warning);
}
