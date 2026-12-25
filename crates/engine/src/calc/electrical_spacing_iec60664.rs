// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/iec60664.cpp (IEC 60664-1:2020-05).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PollutionDegree {
    Pd1 = 1,
    Pd2,
    Pd3,
    Pd4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OvervoltageCategory {
    OvI,
    OvII,
    OvIII,
    OvIV,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterialGroup {
    MgI,
    MgII,
    MgIIIa,
    MgIIIb,
    NotInsulating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InsulationType {
    Functional,
    Basic,
    Reinforced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field {
    Inhomogeneous,
    Homogeneous,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Iec60664Input {
    pub pollution_degree: PollutionDegree,
    pub material_group: MaterialGroup,
    pub insulation_type: InsulationType,
    pub field: Field,
    pub altitude_m: f64,
    pub transient_overvoltage_kv: f64,
    pub peak_voltage_kv: f64,
    pub rms_voltage_v: f64,
    pub pcb_material: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Iec60664Output {
    pub clearance_mm: Option<f64>,
    pub creepage_mm: Option<f64>,
    pub min_groove_width_mm: Option<f64>,
}

type Table = &'static [(f64, f64)];

fn lookup(table: Table, voltage: f64) -> Option<f64> {
    table.iter().find(|&&(max, _)| voltage <= max).map(|&(_, v)| v)
}

fn first_match(blocks: &[(bool, Table)], voltage: f64) -> Option<f64> {
    blocks
        .iter()
        .filter(|(applies, _)| *applies)
        .find_map(|&(_, table)| lookup(table, voltage))
}

fn valid(v: Option<f64>) -> f64 {
    v.unwrap_or(-1.0)
}

fn optional(v: f64) -> Option<f64> {
    (v >= 0.0).then_some(v)
}

fn min_groove_width_mm(pd: PollutionDegree, dist_iso: f64) -> f64 {
    if dist_iso <= 0.0 {
        return -1.0;
    }

    if dist_iso.abs() < 3.0 {
        return dist_iso / 3.0;
    }

    match pd {
        PollutionDegree::Pd1 => 0.25,
        PollutionDegree::Pd2 => 1.0,
        PollutionDegree::Pd3 => 1.5,
        PollutionDegree::Pd4 => -1.0,
    }
}

fn clearance_altitude_correction_factor(altitude_m: f64) -> f64 {
    const TABLE: Table = &[
        (2000.0, 1.0),
        (3000.0, 1.14),
        (4000.0, 1.29),
        (5000.0, 1.48),
        (6000.0, 1.70),
        (7000.0, 1.95),
        (8000.0, 2.25),
        (9000.0, 2.62),
        (10000.0, 3.02),
        (15000.0, 6.67),
        (20000.0, 14.5),
    ];
    valid(lookup(TABLE, altitude_m))
}

const TRANSIENT_INHOMOGENEOUS_PD1: Table = &[
    (0.33, 0.01),
    (0.40, 0.02),
    (0.50, 0.04),
    (0.60, 0.06),
    (0.80, 0.10),
    (1.0, 0.15),
];
const TRANSIENT_INHOMOGENEOUS_PD2: Table = &[(1.0, 0.2), (1.2, 0.25), (1.5, 0.5)];
const TRANSIENT_INHOMOGENEOUS_PD3: Table = &[(1.5, 0.8), (2.0, 1.0), (2.5, 1.5)];
const TRANSIENT_INHOMOGENEOUS_PD4: Table = &[(2.5, 1.6)];
const TRANSIENT_INHOMOGENEOUS_GENERAL: Table = &[
    (3.0, 2.0),
    (4.0, 3.0),
    (5.0, 4.0),
    (6.0, 5.5),
    (8.0, 8.0),
    (10.0, 11.0),
    (12.0, 14.0),
    (15.0, 18.0),
    (20.0, 25.0),
    (25.0, 33.0),
    (30.0, 40.0),
    (40.0, 60.0),
    (50.0, 75.0),
    (60.0, 90.0),
    (80.0, 130.0),
    (100.0, 170.0),
];
const TRANSIENT_HOMOGENEOUS_PD1: Table = &[
    (0.33, 0.01),
    (0.40, 0.02),
    (0.50, 0.04),
    (0.60, 0.06),
    (0.80, 0.10),
    (1.0, 0.15),
    (1.2, 0.2),
];
const TRANSIENT_HOMOGENEOUS_PD2: Table =
    &[(1.2, 0.2), (1.5, 0.3), (2.0, 0.45), (2.5, 0.60), (3.0, 0.80)];
const TRANSIENT_HOMOGENEOUS_PD3: Table = &[(3.0, 0.80), (4.0, 1.2), (5.0, 1.5)];
const TRANSIENT_HOMOGENEOUS_PD4: Table = &[(5.0, 1.6)];
const TRANSIENT_HOMOGENEOUS_GENERAL: Table = &[
    (6.0, 2.0),
    (8.0, 3.0),
    (10.0, 3.5),
    (12.0, 4.5),
    (15.0, 5.5),
    (20.0, 8.0),
    (25.0, 10.0),
    (30.0, 12.5),
    (40.0, 17.0),
    (50.0, 22.0),
    (60.0, 27.0),
    (80.0, 35.0),
    (100.0, 45.0),
];

fn clearance_to_withstand_transient_voltage(voltage: f64, pd: PollutionDegree, field: Field) -> f64 {
    let blocks: [(bool, Table); 5] = match field {
        Field::Inhomogeneous => [
            (pd <= PollutionDegree::Pd1, TRANSIENT_INHOMOGENEOUS_PD1),
            (pd <= PollutionDegree::Pd2, TRANSIENT_INHOMOGENEOUS_PD2),
            (pd <= PollutionDegree::Pd3, TRANSIENT_INHOMOGENEOUS_PD3),
            (pd >= PollutionDegree::Pd4, TRANSIENT_INHOMOGENEOUS_PD4),
            (true, TRANSIENT_INHOMOGENEOUS_GENERAL),
        ],
        Field::Homogeneous => [
            (pd <= PollutionDegree::Pd1, TRANSIENT_HOMOGENEOUS_PD1),
            (pd <= PollutionDegree::Pd2, TRANSIENT_HOMOGENEOUS_PD2),
            (pd <= PollutionDegree::Pd3, TRANSIENT_HOMOGENEOUS_PD3),
            (pd >= PollutionDegree::Pd4, TRANSIENT_HOMOGENEOUS_PD4),
            (true, TRANSIENT_HOMOGENEOUS_GENERAL),
        ],
    };
    valid(first_match(&blocks, voltage))
}

fn clearance_to_withstand_peaks(voltage: f64, field: Field) -> f64 {
    const INHOMOGENEOUS: Table = &[
        (0.04, 0.001),
        (0.06, 0.002),
        (0.1, 0.003),
        (0.12, 0.004),
        (0.15, 0.005),
        (0.20, 0.006),
        (0.25, 0.008),
        (0.33, 0.01),
        (0.4, 0.02),
        (0.5, 0.04),
        (0.6, 0.06),
        (0.8, 0.13),
        (1.0, 0.26),
        (1.2, 0.42),
        (1.5, 0.76),
        (2.0, 1.27),
        (2.5, 1.8),
        (3.0, 2.4),
        (4.0, 3.8),
        (5.0, 5.7),
        (6.0, 7.9),
        (8.0, 11.0),
        (10.0, 15.2),
        (12.0, 19.0),
        (15.0, 25.0),
        (20.0, 34.0),
        (25.0, 44.0),
        (30.0, 55.0),
        (40.0, 77.0),
        (50.0, 100.0),
    ];
    const HOMOGENEOUS: Table = &[
        (0.04, 0.001),
        (0.06, 0.002),
        (0.1, 0.003),
        (0.12, 0.004),
        (0.15, 0.005),
        (0.20, 0.006),
        (0.25, 0.008),
        (0.33, 0.01),
        (0.4, 0.02),
        (0.5, 0.04),
        (0.6, 0.06),
        (0.8, 0.1),
        (1.0, 0.15),
        (1.2, 0.2),
        (1.5, 0.3),
        (2.0, 0.45),
        (2.5, 0.6),
        (3.0, 0.8),
        (4.0, 1.2),
        (5.0, 1.5),
        (6.0, 2.0),
        (8.0, 3.0),
        (10.0, 3.5),
        (12.0, 4.5),
        (15.0, 5.5),
        (20.0, 8.0),
        (25.0, 10.0),
        (30.0, 12.5),
        (40.0, 17.0),
        (50.0, 22.0),
        (60.0, 27.0),
        (80.0, 35.0),
        (100.0, 45.0),
    ];
    valid(lookup(
        match field {
            Field::Inhomogeneous => INHOMOGENEOUS,
            Field::Homogeneous => HOMOGENEOUS,
        },
        voltage,
    ))
}

pub fn rated_impulse_withstand_voltage_v(
    overvoltage_category: OvervoltageCategory,
    rated_voltage_v: f64,
) -> Option<f64> {
    const OV_I: Table = &[
        (50.0, 330.0),
        (100.0, 500.0),
        (150.0, 800.0),
        (300.0, 1500.0),
        (600.0, 2500.0),
        (1000.0, 4000.0),
        (1250.0, 4000.0),
        (1500.0, 6000.0),
    ];
    const OV_II: Table = &[
        (50.0, 500.0),
        (100.0, 800.0),
        (150.0, 1500.0),
        (300.0, 2500.0),
        (600.0, 4000.0),
        (1000.0, 6000.0),
        (1250.0, 6000.0),
        (1500.0, 8000.0),
    ];
    const OV_III: Table = &[
        (50.0, 800.0),
        (100.0, 1500.0),
        (150.0, 2500.0),
        (300.0, 4000.0),
        (600.0, 6000.0),
        (1000.0, 8000.0),
        (1250.0, 8000.0),
        (1500.0, 10000.0),
    ];
    const OV_IV: Table = &[
        (50.0, 1500.0),
        (100.0, 2500.0),
        (150.0, 4000.0),
        (300.0, 6000.0),
        (600.0, 8000.0),
        (1000.0, 12000.0),
        (1250.0, 12000.0),
        (1500.0, 15000.0),
    ];
    lookup(
        match overvoltage_category {
            OvervoltageCategory::OvI => OV_I,
            OvervoltageCategory::OvII => OV_II,
            OvervoltageCategory::OvIII => OV_III,
            OvervoltageCategory::OvIV => OV_IV,
        },
        rated_voltage_v,
    )
}

const CREEPAGE_VOLTAGES_V: [f64; 39] = [
    10.0, 12.5, 16.0, 20.0, 25.0, 32.0, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0,
    320.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3200.0, 4000.0,
    5000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0, 20000.0, 25000.0, 32000.0, 40000.0,
    50000.0, 63000.0,
];

fn creepage_lookup(first_voltage_index: usize, values: &[f64], voltage: f64) -> Option<f64> {
    CREEPAGE_VOLTAGES_V[first_voltage_index..]
        .iter()
        .zip(values)
        .find(|&(&max, _)| voltage <= max)
        .map(|(_, &v)| v)
}

fn basic_creepage_distance_mm(
    voltage: f64,
    pd: PollutionDegree,
    mg: MaterialGroup,
    pcb_material: bool,
) -> f64 {
    const PCB_PD1: [f64; 14] = [
        0.025, 0.040, 0.063, 0.100, 0.160, 0.250, 0.400, 0.560, 0.75, 1.0, 1.3, 1.8, 2.4, 3.2,
    ];
    const PCB_PD2: [f64; 14] = [
        0.040, 0.063, 0.100, 0.160, 0.250, 0.400, 0.630, 1.000, 1.60, 2.0, 2.5, 3.2, 4.0, 5.0,
    ];
    const PD1: [f64; 39] = [
        0.080, 0.090, 0.100, 0.110, 0.125, 0.14, 0.16, 0.18, 0.20, 0.22, 0.25, 0.28, 0.32, 0.42,
        0.56, 0.75, 1.0, 1.3, 1.8, 2.4, 3.2, 4.2, 5.6, 7.5, 10.0, 12.5, 16.0, 20.0, 25.0, 32.0,
        40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0,
    ];
    const PD2_MG_I: [f64; 39] = [
        0.400, 0.420, 0.450, 0.480, 0.500, 0.53, 0.56, 0.60, 0.63, 0.67, 0.71, 0.75, 0.80, 1.00,
        1.25, 1.60, 2.0, 2.5, 3.2, 4.0, 5.0, 6.3, 8.0, 10.0, 12.5, 16.0, 20.0, 25.0, 32.0, 40.0,
        50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 320.0,
    ];
    const PD2_MG_II: [f64; 39] = [
        0.400, 0.420, 0.450, 0.480, 0.500, 0.53, 0.80, 0.85, 0.90, 0.95, 1.00, 1.05, 1.10, 1.40,
        1.80, 2.20, 2.8, 3.6, 4.5, 5.6, 7.1, 9.0, 11.0, 14.0, 18.0, 22.0, 28.0, 36.0, 45.0, 56.0,
        71.0, 90.0, 110.0, 140.0, 180.0, 220.0, 280.0, 360.0, 450.0,
    ];
    const PD2_MG_III_LOW: [f64; 13] = [
        0.400, 0.420, 0.450, 0.480, 0.500, 0.53, 1.10, 1.20, 1.25, 1.30, 1.40, 1.50, 1.60,
    ];
    const PD3_MG_I: [f64; 31] = [
        1.000, 1.050, 1.100, 1.200, 1.250, 1.30, 1.40, 1.50, 1.60, 1.70, 1.80, 1.90, 2.00, 2.50,
        3.20, 4.00, 5.0, 6.3, 8.0, 10.0, 12.5, 16.0, 20.0, 25.0, 32.0, 40.0, 50.0, 63.0, 80.0,
        100.0, 125.0,
    ];
    const PD3_MG_II: [f64; 31] = [
        1.000, 1.050, 1.100, 1.200, 1.250, 1.30, 1.60, 1.70, 1.80, 1.90, 2.00, 2.10, 2.20, 2.80,
        3.60, 4.50, 5.6, 7.1, 9.0, 11.0, 14.0, 18.0, 22.0, 28.0, 36.0, 45.0, 56.0, 71.0, 90.0,
        110.0, 140.0,
    ];
    const PD3_MG_III: [f64; 31] = [
        1.000, 1.050, 1.100, 1.200, 1.250, 1.30, 1.80, 1.90, 2.00, 2.10, 2.20, 2.40, 2.50, 3.20,
        4.00, 5.00, 6.3, 8.0, 10.0, 12.5, 16.0, 20.0, 25.0, 32.0, 40.0, 50.0, 63.0, 80.0, 100.0,
        125.0, 160.0,
    ];

    let mut is_pcb_material = pcb_material;

    if voltage > 1000.0 {
        is_pcb_material = false;
    }
    if pd >= PollutionDegree::Pd3 {
        is_pcb_material = false;
    }
    if pd >= PollutionDegree::Pd2 && mg == MaterialGroup::MgIIIb {
        is_pcb_material = false;
    }

    let mg_iii = mg == MaterialGroup::MgIIIa || mg == MaterialGroup::MgIIIb;

    let pd1 = pd == PollutionDegree::Pd1;
    let pd2 = pd == PollutionDegree::Pd2;
    let pd3 = pd == PollutionDegree::Pd3;
    let candidates: [(bool, usize, &[f64]); 9] = [
        (is_pcb_material && pd1, 7, &PCB_PD1),
        (is_pcb_material && pd2, 7, &PCB_PD2),
        (pd1, 0, &PD1),
        (pd2 && mg == MaterialGroup::MgI, 0, &PD2_MG_I),
        (pd2 && mg == MaterialGroup::MgII, 0, &PD2_MG_II),
        (pd2 && mg_iii, 0, &PD2_MG_III_LOW),
        (pd3 && mg == MaterialGroup::MgI, 0, &PD3_MG_I),
        (pd3 && mg == MaterialGroup::MgII, 0, &PD3_MG_II),
        (pd3 && mg_iii, 0, &PD3_MG_III),
    ];
    let found = candidates
        .iter()
        .filter(|candidate| candidate.0)
        .find_map(|&(_, first, values)| creepage_lookup(first, values, voltage))
        .or_else(|| {
            if !(pd2 && mg_iii) {
                None
            } else if voltage <= 50000.0 {
                Some(voltage / 100.0)
            } else if voltage <= 63000.0 {
                Some(600.0)
            } else {
                None
            }
        });

    valid(found)
}

pub fn compute(input: &Iec60664Input) -> Iec60664Output {
    let pd = input.pollution_degree;
    let reinforced = input.insulation_type == InsulationType::Reinforced;

    let mut transient_voltage = input.transient_overvoltage_kv;

    if reinforced {
        transient_voltage = if transient_voltage == 0.33 {
            0.5
        } else if transient_voltage == 0.5 {
            0.8
        } else if transient_voltage == 0.8 {
            1.5
        } else if transient_voltage == 1.5 {
            2.5
        } else if transient_voltage == 2.5 {
            4.0
        } else if transient_voltage == 4.0 {
            6.0
        } else if transient_voltage == 6.0 {
            8.0
        } else if transient_voltage == 8.0 {
            12.0
        } else {
            transient_voltage * 1.6
        };
    }

    let mut clearance1 = clearance_to_withstand_transient_voltage(transient_voltage, pd, input.field);
    let mut clearance2 = clearance_to_withstand_peaks(
        if reinforced {
            input.peak_voltage_kv * 1.6
        } else {
            input.peak_voltage_kv
        },
        input.field,
    );

    if clearance1 == -1.0 || clearance2 == -1.0 {
        clearance1 = -1.0;
        clearance2 = -1.0;
    }

    let mut clearance = if clearance1 > clearance2 { clearance1 } else { clearance2 };
    clearance *= clearance_altitude_correction_factor(input.altitude_m);

    let mut creepage =
        basic_creepage_distance_mm(input.rms_voltage_v, pd, input.material_group, input.pcb_material);
    if reinforced {
        creepage *= 2.0;
    }

    if creepage < clearance || clearance <= 0.0 {
        creepage = clearance;
    }

    Iec60664Output {
        clearance_mm: optional(clearance),
        creepage_mm: optional(creepage),
        min_groove_width_mm: optional(min_groove_width_mm(pd, clearance)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Iec60664Input {
        Iec60664Input {
            pollution_degree: PollutionDegree::Pd2,
            material_group: MaterialGroup::MgIIIa,
            insulation_type: InsulationType::Basic,
            field: Field::Inhomogeneous,
            altitude_m: 2000.0,
            transient_overvoltage_kv: 2.5,
            peak_voltage_kv: 0.325,
            rms_voltage_v: 250.0,
            pcb_material: false,
        }
    }

    #[test]
    fn impulse_voltage_for_230v_mains_matches_iec_60664_1_table_f1() {
        let impulse = |c| rated_impulse_withstand_voltage_v(c, 230.0);
        assert_eq!(impulse(OvervoltageCategory::OvI), Some(1500.0));
        assert_eq!(impulse(OvervoltageCategory::OvII), Some(2500.0));
        assert_eq!(impulse(OvervoltageCategory::OvIII), Some(4000.0));
        assert_eq!(impulse(OvervoltageCategory::OvIV), Some(6000.0));
        assert_eq!(rated_impulse_withstand_voltage_v(OvervoltageCategory::OvI, 2000.0), None);
    }

    #[test]
    fn iec60664_compute_cases() {
        let cases: [(&str, fn()); 4] = [("basic_insulation_pd2_mg3a_250v_2_5kv_matches_table_f2_and_f5", || {
                    let out = compute(&base());
                    assert_eq!(out.clearance_mm, Some(1.5));
                    assert_eq!(out.creepage_mm, Some(2.5));
                    assert_eq!(out.min_groove_width_mm, Some(0.5));
                                        }),
            ("reinforced_insulation_steps_the_preferred_series_and_doubles_creepage", || {
                    let out = compute(&Iec60664Input {
                        insulation_type: InsulationType::Reinforced,
                        ..base()
                    });
                    assert_eq!(out.clearance_mm, Some(3.0));
                    assert_eq!(out.creepage_mm, Some(5.0));
                                        }),
            ("altitude_above_2000_m_scales_clearance_by_table_a2", || {
                    let out = compute(&Iec60664Input {
                        altitude_m: 3000.0,
                        ..base()
                    });
                    assert_eq!(out.clearance_mm, Some(1.5 * 1.14));
                                        }),
            ("printed_wiring_material_reduces_creepage_below_1000_v", || {
                    let low_voltage = Iec60664Input {
                        pollution_degree: PollutionDegree::Pd1,
                        material_group: MaterialGroup::MgI,
                        transient_overvoltage_kv: 0.5,
                        peak_voltage_kv: 0.1,
                        rms_voltage_v: 100.0,
                        ..base()
                    };
                    let normal = compute(&low_voltage);
                    let printed = compute(&Iec60664Input {
                        pcb_material: true,
                        ..low_voltage
                    });
                    assert_eq!(normal.clearance_mm, Some(0.04));
                    assert_eq!(normal.creepage_mm, Some(0.25));
                    assert_eq!(printed.creepage_mm, Some(0.1));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
