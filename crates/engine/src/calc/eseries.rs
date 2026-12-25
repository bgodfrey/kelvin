// Port of KiCad 10.0.8 pcb_calculator/eseries.cpp.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ESeries {
    E1,
    E3,
    E6,
    E12,
    E24,
    E48,
    E96,
    E192,
}

const E24_TABLE: [u16; 24] = [
    100, 110, 120, 130, 150, 160, 180, 200, 220, 240, 270, 300, 330, 360, 390, 430, 470, 510, 560,
    620, 680, 750, 820, 910,
];

const E192_TABLE: [u16; 192] = [
    100, 101, 102, 104, 105, 106, 107, 109, 110, 111, 113, 114, 115, 117, 118, 120, 121, 123, 124,
    126, 127, 129, 130, 132, 133, 135, 137, 138, 140, 142, 143, 145, 147, 149, 150, 152, 154, 156,
    158, 160, 162, 164, 165, 167, 169, 172, 174, 176, 178, 180, 182, 184, 187, 189, 191, 193, 196,
    198, 200, 203, 205, 208, 210, 213, 215, 218, 221, 223, 226, 229, 232, 234, 237, 240, 243, 246,
    249, 252, 255, 258, 261, 264, 267, 271, 274, 277, 280, 284, 287, 291, 294, 298, 301, 305, 309,
    312, 316, 320, 324, 328, 332, 336, 340, 344, 348, 352, 357, 361, 365, 370, 374, 379, 383, 388,
    392, 397, 402, 407, 412, 417, 422, 427, 432, 437, 442, 448, 453, 459, 464, 470, 475, 481, 487,
    493, 499, 505, 511, 517, 523, 530, 536, 542, 549, 556, 562, 569, 576, 583, 590, 597, 604, 612,
    619, 626, 634, 642, 649, 657, 665, 673, 681, 690, 698, 706, 715, 723, 732, 741, 750, 759, 768,
    777, 787, 796, 806, 816, 825, 835, 845, 856, 866, 876, 887, 898, 909, 920, 931, 942, 953, 965,
    976, 988,
];

pub fn eseries_values(series: ESeries) -> Vec<u16> {
    let (table, skip): (&[u16], usize) = match series {
        ESeries::E1 => (&E24_TABLE, 24),
        ESeries::E3 => (&E24_TABLE, 8),
        ESeries::E6 => (&E24_TABLE, 4),
        ESeries::E12 => (&E24_TABLE, 2),
        ESeries::E24 => (&E24_TABLE, 1),
        ESeries::E48 => (&E192_TABLE, 4),
        ESeries::E96 => (&E192_TABLE, 2),
        ESeries::E192 => (&E192_TABLE, 1),
    };
    table.iter().step_by(skip).copied().collect()
}

pub fn eseries_in_decade(series: ESeries, decade_exponent: i32) -> Vec<f64> {
    let values = eseries_values(series);
    let decade_base = values[0];
    let decade_multiplier = 10f64.powi(decade_exponent);
    values
        .iter()
        .map(|&v| decade_multiplier * f64::from(v) / f64::from(decade_base))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eseries_values_cases() {
        let cases: [(&str, fn()); 4] = [("e12_values_match_iec_60063", || {
                    assert_eq!(
                        eseries_values(ESeries::E12),
                        [100, 120, 150, 180, 220, 270, 330, 390, 470, 560, 680, 820]
                    );
                                        }),
            ("e6_and_e3_values_match_iec_60063", || {
                    assert_eq!(eseries_values(ESeries::E6), [100, 150, 220, 330, 470, 680]);
                    assert_eq!(eseries_values(ESeries::E3), [100, 220, 470]);
                                        }),
            ("e96_is_every_second_e192_value_and_ends_at_976", || {
                    let e96 = eseries_values(ESeries::E96);
                    assert_eq!(&e96[..4], [100, 102, 105, 107]);
                    assert_eq!(e96[95], 976);
                                        }),
            ("decade_one_is_normalised_to_1_through_10", || {
                    let d = eseries_in_decade(ESeries::E12, 0);
                    assert_eq!(d[0], 1.0);
                    assert!((d[11] - 8.2).abs() < 1e-12);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
