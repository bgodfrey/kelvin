// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_board_class.cpp.

use serde::Serialize;

const UNIT_MM: f64 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BoardClassMinimums {
    pub class: u8,
    pub min_line_width_m: f64,
    pub min_clearance_m: f64,
    pub min_via_diameter_over_hole_m: Option<f64>,
    pub min_plated_pad_diameter_over_hole_m: Option<f64>,
    pub min_unplated_pad_diameter_over_hole_m: Option<f64>,
}

fn class(
    class: u8,
    lines: f64,
    clearance: f64,
    via_diff: f64,
    pad_diff_plated: f64,
    pad_diff_not_plated: f64,
) -> BoardClassMinimums {
    let present = |v: f64| (v > -1.0).then_some(v);
    BoardClassMinimums {
        class,
        min_line_width_m: lines,
        min_clearance_m: clearance,
        min_via_diameter_over_hole_m: present(via_diff),
        min_plated_pad_diameter_over_hole_m: present(pad_diff_plated),
        min_unplated_pad_diameter_over_hole_m: present(pad_diff_not_plated),
    }
}

pub fn board_classes() -> [BoardClassMinimums; 6] {
    [
        class(1, 0.80 * UNIT_MM, 0.68 * UNIT_MM, -1.0, 1.19 * UNIT_MM, 1.57 * UNIT_MM),
        class(2, 0.50 * UNIT_MM, 0.50 * UNIT_MM, -1.0, 0.78 * UNIT_MM, 1.13 * UNIT_MM),
        class(3, 0.31 * UNIT_MM, 0.31 * UNIT_MM, 0.45 * UNIT_MM, 0.6 * UNIT_MM, 0.90 * UNIT_MM),
        class(4, 0.21 * UNIT_MM, 0.21 * UNIT_MM, 0.34 * UNIT_MM, 0.49 * UNIT_MM, -1.0),
        class(5, 0.15 * UNIT_MM, 0.15 * UNIT_MM, 0.24 * UNIT_MM, 0.39 * UNIT_MM, -1.0),
        class(6, 0.12 * UNIT_MM, 0.12 * UNIT_MM, 0.20 * UNIT_MM, 0.35 * UNIT_MM, -1.0),
    ]
}
