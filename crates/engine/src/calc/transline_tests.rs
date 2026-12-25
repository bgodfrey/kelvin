use super::coax::{self, CoaxInput, CoaxSolveFor};
use super::coupled_microstrip::{self, CoupledMicrostripInput, SynthesisTarget};
use super::coupled_stripline::{self, CoupledStriplineInput};
use super::microstrip::{self, MicrostripInput};
use super::rect_waveguide::{self, RectWaveguideInput};
use super::stripline::{self, StriplineInput};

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

fn centred_stripline() -> StriplineInput {
    StriplineInput {
        substrate_height_m: 0.435e-3,
        distance_to_top_plane_m: 0.2e-3,
        ..Default::default()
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
