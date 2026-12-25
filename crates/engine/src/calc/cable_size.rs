// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_cable_size.cpp.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

const VACCUM_PERMEABILITY: f64 = 1.256637e-6;
const RELATIVE_PERMEABILITY: f64 = 1.0;
const M2_TO_MM2: f64 = 1e6;
pub const AMP_DENSITY_BY_MM2: f64 = 3.0;

pub const AWG_SIZES: [(&str, f64); 34] = [
    ("AWG0000", 0.005842),
    ("AWG000", 0.00520192),
    ("AWG00", 0.00463296),
    ("AWG0", 0.00412623),
    ("AWG1", 0.00367411),
    ("AWG2", 0.00327152),
    ("AWG3", 0.00291338),
    ("AWG4", 0.00259461),
    ("AWG5", 0.00231013),
    ("AWG6", 0.00205740),
    ("AWG7", 0.00183261),
    ("AWG8", 0.00163195),
    ("AWG9", 0.00145288),
    ("AWG10", 0.00129413),
    ("AWG11", 0.00115189),
    ("AWG12", 0.00102616),
    ("AWG13", 0.0009144),
    ("AWG14", 0.00081407),
    ("AWG15", 0.00072517),
    ("AWG16", 0.00064516),
    ("AWG17", 0.00057531),
    ("AWG18", 0.00051181),
    ("AWG19", 0.00045593),
    ("AWG20", 0.0004046),
    ("AWG21", 0.00036195),
    ("AWG22", 0.00032258),
    ("AWG23", 0.00028702),
    ("AWG24", 0.00025527),
    ("AWG25", 0.00022773),
    ("AWG26", 0.00020193),
    ("AWG27", 0.00018034),
    ("AWG28", 0.00016002),
    ("AWG29", 0.00014351),
    ("AWG30", 0.000127),
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CableSizeDriver {
    StandardSizeRadiusM(f64),
    DiameterM(f64),
    AreaM2(f64),
    LinearResistanceOhmPerM(f64),
    MaxFrequencyHz(f64),
    AmpacityA(f64),
    ResistanceDcOhm(f64),
    VoltageDropV(f64),
    PowerW(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CableSizeInput {
    pub driver: CableSizeDriver,
    pub resistivity_at_20c_ohm_m: f64,
    pub thermal_coefficient_per_c: f64,
    pub conductor_temperature_c: f64,
    pub current_a: f64,
    pub length_m: f64,
    pub current_density_a_per_mm2: f64,
}

impl Default for CableSizeInput {
    fn default() -> Self {
        Self {
            driver: CableSizeDriver::DiameterM(0.001),
            resistivity_at_20c_ohm_m: 1.72e-8,
            thermal_coefficient_per_c: 3.93e-3,
            conductor_temperature_c: 20.0,
            current_a: 1.0,
            length_m: 1.0,
            current_density_a_per_mm2: AMP_DENSITY_BY_MM2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CableSizeOutput {
    pub diameter_m: f64,
    pub area_m2: f64,
    pub resistivity_at_temperature_ohm_m: f64,
    pub linear_resistance_ohm_per_m: f64,
    pub max_frequency_hz: f64,
    pub ampacity_a: f64,
    pub resistance_dc_ohm: f64,
    pub voltage_drop_v: f64,
    pub dissipated_power_w: f64,
}

pub fn calculate(input: &CableSizeInput) -> CableSizeOutput {
    let resistivity_ref = input.resistivity_at_20c_ohm_m.abs();
    let thermal_coef = input.thermal_coefficient_per_c.abs();
    let resistivity = resistivity_ref * (1.0 + thermal_coef * (input.conductor_temperature_c - 20.0));
    let m2_by_ampere = 1.0 / input.current_density_a_per_mm2 / M2_TO_MM2;
    let length = input.length_m;
    let current = input.current_a;

    let radius = match input.driver {
        CableSizeDriver::StandardSizeRadiusM(radius) => radius,
        CableSizeDriver::DiameterM(diameter) => diameter / 2.0,
        CableSizeDriver::AreaM2(area) => (area / PI).sqrt(),
        CableSizeDriver::LinearResistanceOhmPerM(value) => (resistivity / value / PI).sqrt(),
        CableSizeDriver::MaxFrequencyHz(value) => {
            (resistivity / value / PI / VACCUM_PERMEABILITY / RELATIVE_PERMEABILITY).sqrt()
        }
        CableSizeDriver::AmpacityA(value) => (value * m2_by_ampere / PI).sqrt(),
        CableSizeDriver::ResistanceDcOhm(value) => (resistivity / value * length / PI).sqrt(),
        CableSizeDriver::VoltageDropV(value) => (resistivity / value * length * current / PI).sqrt(),
        CableSizeDriver::PowerW(value) => {
            (resistivity / value * length * current * current / PI).sqrt()
        }
    };

    let diameter = radius * 2.0;
    let area = PI * radius * radius;
    let linear_resistance = resistivity / area;
    let max_frequency = resistivity / (PI * radius * radius * VACCUM_PERMEABILITY * RELATIVE_PERMEABILITY);
    let ampacity = area / m2_by_ampere;
    let resistance_dc = linear_resistance * length;
    let voltage_drop = resistance_dc * current;
    let dissipated_power = voltage_drop * current;

    CableSizeOutput {
        diameter_m: diameter,
        area_m2: area,
        resistivity_at_temperature_ohm_m: resistivity,
        linear_resistance_ohm_per_m: linear_resistance,
        max_frequency_hz: max_frequency,
        ampacity_a: ampacity,
        resistance_dc_ohm: resistance_dc,
        voltage_drop_v: voltage_drop,
        dissipated_power_w: dissipated_power,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_size_calc_cases() {
        let cases: [(&str, fn()); 6] = [("one_mm_copper_wire_resistance_per_metre_from_rho_over_area", || {
                    let out = calculate(&CableSizeInput::default());
                    let area = PI * 0.5e-3 * 0.5e-3;
                    assert!((out.area_m2 - area).abs() < 1e-18);
                    assert!((out.linear_resistance_ohm_per_m - 1.72e-8 / area).abs() < 1e-9);
                    assert!((out.linear_resistance_ohm_per_m - 0.021901).abs() < 1e-5);
                                        }),
            ("awg_wire_gauge_diameters_follow_astm_b258_formula", || {
                    for (index, (name, radius)) in AWG_SIZES[4..].iter().enumerate() {
                        let gauge = index as f64 + 1.0;
                        let diameter_mm = 0.127 * 92f64.powf((36.0 - gauge) / 39.0);
                        assert!((radius * 2000.0 / diameter_mm - 1.0).abs() < 5e-3, "{name}: {} vs {diameter_mm}", radius * 2000.0);
                    }
                                        }),
            ("skin_depth_equals_radius_at_the_reported_max_frequency", || {
                    let out = calculate(&CableSizeInput::default());
                    let delta = (out.resistivity_at_temperature_ohm_m
                        / (PI * out.max_frequency_hz * VACCUM_PERMEABILITY))
                        .sqrt();
                    assert!((delta - 0.5e-3).abs() < 1e-12);
                                        }),
            ("every_driver_reproduces_the_base_cable", || {
                    let base = calculate(&CableSizeInput::default());
                    let drivers = [
                        CableSizeDriver::AreaM2(base.area_m2),
                        CableSizeDriver::LinearResistanceOhmPerM(base.linear_resistance_ohm_per_m),
                        CableSizeDriver::MaxFrequencyHz(base.max_frequency_hz),
                        CableSizeDriver::AmpacityA(base.ampacity_a),
                        CableSizeDriver::ResistanceDcOhm(base.resistance_dc_ohm),
                        CableSizeDriver::VoltageDropV(base.voltage_drop_v),
                        CableSizeDriver::PowerW(base.dissipated_power_w),
                    ];
                    for driver in drivers {
                        let out = calculate(&CableSizeInput { driver, ..Default::default() });
                        assert!((out.diameter_m - 0.001).abs() < 1e-12, "{driver:?}: {}", out.diameter_m);
                    }
                                        }),
            ("copper_temperature_coefficient_raises_resistivity_by_39_percent_at_120c", || {
                    let out = calculate(&CableSizeInput {
                        conductor_temperature_c: 120.0,
                        ..Default::default()
                    });
                    assert!((out.resistivity_at_temperature_ohm_m / 1.72e-8 - 1.393).abs() < 1e-9);
                                        }),
            ("ampacity_at_3_a_per_mm2_for_one_mm_diameter_is_about_2_36_a", || {
                    let out = calculate(&CableSizeInput::default());
                    assert!((out.ampacity_a - 3.0 * PI * 0.25).abs() < 1e-12);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
