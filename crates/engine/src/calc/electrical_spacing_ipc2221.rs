// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp.

use serde::{Deserialize, Serialize};

const UNIT_MM: f64 = 1e-3;
const VALUE_COUNT: usize = 7;
const CLASS_COUNT: usize = 10;
const UPPER_VOLTAGE_LIMITS_V: [f64; CLASS_COUNT - 1] =
    [15.0, 30.0, 50.0, 100.0, 150.0, 170.0, 250.0, 300.0, 500.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ipc2221Case {
    B1InternalConductors,
    B2ExternalUncoatedBelow3050m,
    B3ExternalUncoatedAbove3050m,
    B4ExternalPermanentPolymerCoating,
    A5ExternalConformalCoating,
    A6ComponentLeadUncoated,
    A7ComponentLeadConformalCoating,
}

const CLIST: [[f64; VALUE_COUNT]; CLASS_COUNT] = [
    [0.05 * UNIT_MM, 0.1 * UNIT_MM, 0.1 * UNIT_MM, 0.05 * UNIT_MM, 0.13 * UNIT_MM, 0.13 * UNIT_MM, 0.13 * UNIT_MM],
    [0.05 * UNIT_MM, 0.1 * UNIT_MM, 0.1 * UNIT_MM, 0.05 * UNIT_MM, 0.13 * UNIT_MM, 0.25 * UNIT_MM, 0.13 * UNIT_MM],
    [0.1 * UNIT_MM, 0.6 * UNIT_MM, 0.6 * UNIT_MM, 0.13 * UNIT_MM, 0.13 * UNIT_MM, 0.4 * UNIT_MM, 0.13 * UNIT_MM],
    [0.1 * UNIT_MM, 0.6 * UNIT_MM, 1.5 * UNIT_MM, 0.13 * UNIT_MM, 0.13 * UNIT_MM, 0.5 * UNIT_MM, 0.13 * UNIT_MM],
    [0.2 * UNIT_MM, 0.6 * UNIT_MM, 3.2 * UNIT_MM, 0.4 * UNIT_MM, 0.4 * UNIT_MM, 0.8 * UNIT_MM, 0.4 * UNIT_MM],
    [0.2 * UNIT_MM, 1.25 * UNIT_MM, 3.2 * UNIT_MM, 0.4 * UNIT_MM, 0.4 * UNIT_MM, 0.8 * UNIT_MM, 0.4 * UNIT_MM],
    [0.2 * UNIT_MM, 1.25 * UNIT_MM, 6.4 * UNIT_MM, 0.4 * UNIT_MM, 0.4 * UNIT_MM, 0.8 * UNIT_MM, 0.4 * UNIT_MM],
    [0.2 * UNIT_MM, 1.25 * UNIT_MM, 12.5 * UNIT_MM, 0.4 * UNIT_MM, 0.4 * UNIT_MM, 0.8 * UNIT_MM, 0.8 * UNIT_MM],
    [0.25 * UNIT_MM, 2.5 * UNIT_MM, 12.5 * UNIT_MM, 0.8 * UNIT_MM, 0.8 * UNIT_MM, 1.5 * UNIT_MM, 0.8 * UNIT_MM],
    [0.0025 * UNIT_MM, 0.005 * UNIT_MM, 0.025 * UNIT_MM, 0.00305 * UNIT_MM, 0.00305 * UNIT_MM, 0.00305 * UNIT_MM, 0.00305 * UNIT_MM],
];

pub fn spacing_above_500v_m(voltage_v: f64) -> [f64; VALUE_COUNT] {
    let voltage = if voltage_v < 500.0 { 500.0 } else { voltage_v };
    let mut row = [0.0; VALUE_COUNT];
    for (jj, cell) in row.iter_mut().enumerate() {
        let spacing = CLIST[CLASS_COUNT - 2][jj];
        let spacing_extra = CLIST[CLASS_COUNT - 1][jj];
        *cell = spacing + spacing_extra * (voltage - 500.0);
    }
    row
}

pub fn minimum_spacing_m(voltage_v: f64, case: Ipc2221Case) -> f64 {
    let column = case as usize;
    match UPPER_VOLTAGE_LIMITS_V.iter().position(|&limit| voltage_v <= limit) {
        Some(class) => CLIST[class][column],
        None => spacing_above_500v_m(voltage_v)[column],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc2221_spacing_cases() {
        let cases: [(&str, fn()); 3] = [("ipc_2221_example_600v_type_b1_is_0_5_mm", || {
                    let spacing = minimum_spacing_m(600.0, Ipc2221Case::B1InternalConductors);
                    assert!((spacing - 0.5e-3).abs() < 1e-12, "{spacing}");
                                        }),
            ("table_6_1_first_row_and_boundary_voltages", || {
                    let b1 = Ipc2221Case::B1InternalConductors;
                    assert_eq!(minimum_spacing_m(12.0, b1), 0.05e-3);
                    assert_eq!(minimum_spacing_m(15.0, b1), 0.05e-3);
                    assert_eq!(minimum_spacing_m(16.0, Ipc2221Case::B2ExternalUncoatedBelow3050m), 0.1e-3);
                    assert_eq!(minimum_spacing_m(500.0, Ipc2221Case::A6ComponentLeadUncoated), 1.5e-3);
                                        }),
            ("above_500v_row_adds_the_per_volt_value_to_the_500v_row", || {
                    let row = spacing_above_500v_m(700.0);
                    assert!((row[2] - (12.5e-3 + 200.0 * 0.025e-3)).abs() < 1e-12);
                    assert_eq!(spacing_above_500v_m(100.0), spacing_above_500v_m(500.0));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
