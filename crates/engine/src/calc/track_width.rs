// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_track_width.cpp.

use super::transline::UNIT_MIL_M;
use serde::{Deserialize, Serialize};

pub const COPPER_RESISTIVITY_OHM_M: f64 = 1.72e-8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackWidthMaster {
    Current,
    ExternalWidth,
    InternalWidth,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackWidthInput {
    pub master: TrackWidthMaster,
    pub current_a: f64,
    pub external_width_m: f64,
    pub internal_width_m: f64,
    pub external_thickness_m: f64,
    pub internal_thickness_m: f64,
    pub temperature_rise_c: f64,
    pub length_m: f64,
    pub resistivity_ohm_m: f64,
}

impl Default for TrackWidthInput {
    fn default() -> Self {
        Self {
            master: TrackWidthMaster::Current,
            current_a: 1.0,
            external_width_m: 0.2e-3,
            internal_width_m: 0.2e-3,
            external_thickness_m: 35e-6,
            internal_thickness_m: 35e-6,
            temperature_rise_c: 10.0,
            length_m: 20e-3,
            resistivity_ohm_m: COPPER_RESISTIVITY_OHM_M,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TrackLayerResult {
    pub width_m: f64,
    pub area_m2: f64,
    pub resistance_ohm: f64,
    pub voltage_drop_v: f64,
    pub power_loss_w: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TrackWidthOutput {
    pub current_a: f64,
    pub external: TrackLayerResult,
    pub internal: TrackLayerResult,
}

pub fn calculate_width_m(current_a: f64, thickness_m: f64, delta_t_c: f64, internal_layer: bool) -> f64 {
    let scale: f64 = if internal_layer { 0.024 } else { 0.048 };

    let thickness_mil = thickness_m / UNIT_MIL_M;

    let mut dtmp = current_a.ln() - scale.ln() - 0.44 * delta_t_c.ln() - 0.725 * thickness_mil.ln();
    dtmp /= 0.725;
    let track_width = dtmp.exp();
    track_width * UNIT_MIL_M
}

pub fn calculate_current_a(width_m: f64, thickness_m: f64, delta_t_c: f64, internal_layer: bool) -> f64 {
    let scale = if internal_layer { 0.024 } else { 0.048 };

    let thickness_mil = thickness_m / UNIT_MIL_M;
    let width_mil = width_m / UNIT_MIL_M;

    let area = thickness_mil * width_mil;
    scale * delta_t_c.powf(0.44) * area.powf(0.725)
}

pub fn calculate(input: &TrackWidthInput) -> TrackWidthOutput {
    let ext_thickness = input.external_thickness_m.abs();
    let int_thickness = input.internal_thickness_m.abs();
    let delta_t = input.temperature_rise_c.abs();

    let (current, ext_width, int_width) = match input.master {
        TrackWidthMaster::Current => {
            let current = input.current_a.abs();
            (
                current,
                calculate_width_m(current, ext_thickness, delta_t, false),
                calculate_width_m(current, int_thickness, delta_t, true),
            )
        }
        TrackWidthMaster::ExternalWidth => {
            let ext_width = input.external_width_m.abs();
            let current = calculate_current_a(ext_width, ext_thickness, delta_t, false);
            (current, ext_width, calculate_width_m(current, int_thickness, delta_t, true))
        }
        TrackWidthMaster::InternalWidth => {
            let int_width = input.internal_width_m.abs();
            let current = calculate_current_a(int_width, int_thickness, delta_t, true);
            (current, calculate_width_m(current, ext_thickness, delta_t, false), int_width)
        }
    };

    let rho = input.resistivity_ohm_m.abs();
    let length = input.length_m.abs();
    let layer = |width: f64, thickness: f64| {
        let resistance = (rho * length) / (width * thickness);
        let voltage_drop = resistance * current;
        TrackLayerResult {
            width_m: width,
            area_m2: width * thickness,
            resistance_ohm: resistance,
            voltage_drop_v: voltage_drop,
            power_loss_w: voltage_drop * current,
        }
    };

    TrackWidthOutput {
        current_a: current,
        external: layer(ext_width, ext_thickness),
        internal: layer(int_width, int_thickness),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_width_calc_cases() {
        let cases: [(&str, fn()); 4] = [("ipc_2221_one_amp_ten_degrees_one_ounce_external_is_about_0_3_mm", || {
                    let out = calculate(&TrackWidthInput::default());
                    let mil = out.external.width_m / UNIT_MIL_M;
                    assert!((mil - 11.82).abs() < 0.05, "{mil} mil");
                    assert!((out.external.width_m * 1e3 - 0.300).abs() < 0.002);
                                        }),
            ("internal_layer_needs_a_wider_track_for_the_same_current", || {
                    let out = calculate(&TrackWidthInput::default());
                    let ratio = out.internal.width_m / out.external.width_m;
                    assert!((ratio - 2f64.powf(1.0 / 0.725)).abs() < 1e-9);
                                        }),
            ("width_to_current_and_back_round_trips", || {
                    let from_width = calculate(&TrackWidthInput {
                        master: TrackWidthMaster::ExternalWidth,
                        external_width_m: 0.5e-3,
                        ..Default::default()
                    });
                    let back = calculate(&TrackWidthInput {
                        current_a: from_width.current_a,
                        ..Default::default()
                    });
                    assert!((back.external.width_m - 0.5e-3).abs() < 1e-12);
                                        }),
            ("resistance_of_20_mm_35_um_track_from_resistivity_formula", || {
                    let out = calculate(&TrackWidthInput::default());
                    let expected = 1.72e-8 * 20e-3 / (out.external.width_m * 35e-6);
                    assert!((out.external.resistance_ohm - expected).abs() < 1e-12);
                    assert!((out.external.power_loss_w - expected).abs() < 1e-12);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
