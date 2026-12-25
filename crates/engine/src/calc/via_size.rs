// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_via_size.cpp.

use super::transline::UNIT_MIL_M;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViaSizeInput {
    pub hole_diameter_m: f64,
    pub plating_thickness_m: f64,
    pub via_length_m: f64,
    pub pad_diameter_m: f64,
    pub clearance_diameter_m: f64,
    pub characteristic_impedance_ohm: f64,
    pub applied_current_a: f64,
    pub plating_resistivity_ohm_m: f64,
    pub relative_permittivity: f64,
    pub temperature_rise_c: f64,
    pub pulse_rise_time_ns: f64,
}

impl Default for ViaSizeInput {
    fn default() -> Self {
        Self {
            hole_diameter_m: 0.4e-3,
            plating_thickness_m: 0.035e-3,
            via_length_m: 1.6e-3,
            pad_diameter_m: 0.6e-3,
            clearance_diameter_m: 1.0e-3,
            characteristic_impedance_ohm: 50.0,
            applied_current_a: 1.0,
            plating_resistivity_ohm_m: 1.72e-8,
            relative_permittivity: 4.5,
            temperature_rise_c: 10.0,
            pulse_rise_time_ns: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ViaSizeOutput {
    pub resistance_ohm: f64,
    pub voltage_drop_v: f64,
    pub power_loss_w: f64,
    pub estimated_ampacity_a: f64,
    pub thermal_resistance_c_per_w: f64,
    pub capacitance_pf: f64,
    pub rise_time_degradation_ps: f64,
    pub inductance_nh: f64,
    pub reactance_ohm: f64,
    pub clearance_not_larger_than_pad: bool,
}

pub fn calculate(input: &ViaSizeInput) -> ViaSizeOutput {
    let finished_hole_dia = input.hole_diameter_m.abs();
    let plating_thickness = input.plating_thickness_m.abs();
    let via_length = input.via_length_m.abs();
    let pad_dia = input.pad_diameter_m.abs();
    let clearance_dia = input.clearance_diameter_m.abs();
    let char_impedance = input.characteristic_impedance_ohm.abs();
    let applied_current = input.applied_current_a.abs();
    let plating_resistivity = input.plating_resistivity_ohm_m.abs();
    let relative_permittivity = input.relative_permittivity.abs();
    let temperature_diff = input.temperature_rise_c.abs();
    let pulse_rise_time = input.pulse_rise_time_ns.abs();

    let mut area = PI * (finished_hole_dia + plating_thickness) * plating_thickness;
    let via_resistance = plating_resistivity * via_length / area;

    let thermal_resistivity = 2.49e-3;
    let thermal_resistance = thermal_resistivity * via_length / area;

    let voltage_drop = applied_current * via_resistance;
    let power_loss = applied_current * voltage_drop;

    area /= UNIT_MIL_M.powf(2.0);
    let k = 0.048;
    let b = 0.44;
    let c = 0.725;
    let estimated_ampacity = k * temperature_diff.powf(b) * area.powf(c);

    let mut capacitance = 55.51 * relative_permittivity * via_length * pad_dia;
    capacitance /= clearance_dia - pad_dia;

    let time_degradation = 2.2 * capacitance * char_impedance / 2.0;

    let mut inductance = 200.0 * via_length;
    inductance *= (4.0 * via_length / finished_hole_dia).ln() + 1.0;

    let reactance = PI * inductance / pulse_rise_time;

    ViaSizeOutput {
        resistance_ohm: via_resistance,
        voltage_drop_v: voltage_drop,
        power_loss_w: power_loss,
        estimated_ampacity_a: estimated_ampacity,
        thermal_resistance_c_per_w: thermal_resistance,
        capacitance_pf: capacitance,
        rise_time_degradation_ps: time_degradation,
        inductance_nh: inductance,
        reactance_ohm: reactance,
        clearance_not_larger_than_pad: clearance_dia <= pad_dia,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plated_barrel_resistance_by_hand_for_kicad_default_via() {
        let out = calculate(&ViaSizeInput::default());
        let area = PI * 0.435e-3 * 0.035e-3;
        assert!((area - 4.7833e-8).abs() < 1e-11);
        let expected = 1.72e-8 * 1.6e-3 / 4.7833e-8;
        assert!((out.resistance_ohm - expected).abs() / expected < 1e-3);
        assert!((out.resistance_ohm - 5.753e-4).abs() < 1e-6);
    }

    #[test]
    fn johnson_capacitance_and_inductance_for_default_via() {
        let out = calculate(&ViaSizeInput::default());
        let c = 55.51 * 4.5 * 1.6e-3 * 0.6e-3 / (1.0e-3 - 0.6e-3);
        assert!((out.capacitance_pf - c).abs() < 1e-12);
        assert!((out.capacitance_pf - 0.5995).abs() < 1e-3);
        let l = 200.0 * 1.6e-3 * ((4.0 * 1.6e-3 / 0.4e-3f64).ln() + 1.0);
        assert!((out.inductance_nh - l).abs() < 1e-12);
        assert!((out.inductance_nh - 1.2072).abs() < 1e-3);
    }

    #[test]
    fn clearance_not_larger_than_pad_is_flagged() {
        let out = calculate(&ViaSizeInput {
            clearance_diameter_m: 0.5e-3,
            ..Default::default()
        });
        assert!(out.clearance_not_larger_than_pad);
    }
}
