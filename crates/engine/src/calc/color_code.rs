// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_color_code.cpp.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Band {
    Black,
    Brown,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
    Grey,
    White,
    Gold,
    Silver,
    NoBand,
}

impl Band {
    fn digit(self) -> Option<u32> {
        match self {
            Self::Black => Some(0),
            Self::Brown => Some(1),
            Self::Red => Some(2),
            Self::Orange => Some(3),
            Self::Yellow => Some(4),
            Self::Green => Some(5),
            Self::Blue => Some(6),
            Self::Violet => Some(7),
            Self::Grey => Some(8),
            Self::White => Some(9),
            Self::Gold | Self::Silver | Self::NoBand => None,
        }
    }

    fn multiplier(self) -> Option<f64> {
        match self {
            Self::Gold => Some(0.1),
            Self::Silver => Some(0.01),
            Self::NoBand => None,
            digit => digit.digit().map(|d| 10f64.powi(d as i32)),
        }
    }

    fn tolerance_percent(self) -> Option<f64> {
        match self {
            Self::Brown => Some(1.0),
            Self::Red => Some(2.0),
            Self::Green => Some(0.5),
            Self::Blue => Some(0.25),
            Self::Violet => Some(0.1),
            Self::Grey => Some(0.05),
            Self::Gold => Some(5.0),
            Self::Silver => Some(10.0),
            Self::NoBand => Some(20.0),
            Self::Black | Self::Orange | Self::Yellow | Self::White => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ColorCodeResult {
    pub resistance_ohm: f64,
    pub tolerance_percent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorCodeError {
    BandCount,
    DigitBand,
    MultiplierBand,
    ToleranceBand,
}

impl std::fmt::Display for ColorCodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::BandCount => "a resistor colour code has 3, 4 or 5 bands",
            Self::DigitBand => "a digit band must be black to white",
            Self::MultiplierBand => "a multiplier band must be black to white, gold or silver",
            Self::ToleranceBand => "this colour is not a tolerance band",
        })
    }
}

impl std::error::Error for ColorCodeError {}

pub fn decode(bands: &[Band]) -> Result<ColorCodeResult, ColorCodeError> {
    let (digit_bands, multiplier, tolerance) = match bands {
        [d1, d2, multiplier] => (vec![*d1, *d2], *multiplier, Band::NoBand),
        [d1, d2, multiplier, tolerance] => (vec![*d1, *d2], *multiplier, *tolerance),
        [d1, d2, d3, multiplier, tolerance] => (vec![*d1, *d2, *d3], *multiplier, *tolerance),
        _ => return Err(ColorCodeError::BandCount),
    };

    let mut value = 0u32;
    for band in digit_bands {
        value = value * 10 + band.digit().ok_or(ColorCodeError::DigitBand)?;
    }

    let multiplier = multiplier.multiplier().ok_or(ColorCodeError::MultiplierBand)?;
    let tolerance_percent = tolerance.tolerance_percent().ok_or(ColorCodeError::ToleranceBand)?;

    Ok(ColorCodeResult {
        resistance_ohm: f64::from(value) * multiplier,
        tolerance_percent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Band::*;

    #[test]
    fn color_code_decode_cases() {
        let cases: [(&str, fn()); 5] = [("iec_60062_yellow_violet_red_gold_is_4k7_5_percent", || {
                    let out = decode(&[Yellow, Violet, Red, Gold]).unwrap();
                    assert_eq!(out.resistance_ohm, 4700.0);
                    assert_eq!(out.tolerance_percent, 5.0);
                                        }),
            ("iec_60062_five_band_brown_black_black_orange_brown_is_100k_1_percent", || {
                    let out = decode(&[Brown, Black, Black, Orange, Brown]).unwrap();
                    assert_eq!(out.resistance_ohm, 100_000.0);
                    assert_eq!(out.tolerance_percent, 1.0);
                                        }),
            ("gold_and_silver_multipliers_give_fractional_ohms", || {
                    let gold = decode(&[Brown, Black, Gold, Silver]).unwrap();
                    assert!((gold.resistance_ohm - 1.0).abs() < 1e-12);
                    let silver = decode(&[Brown, Black, Silver, Silver]).unwrap();
                    assert!((silver.resistance_ohm - 0.1).abs() < 1e-12);
                                        }),
            ("three_band_resistor_has_20_percent_tolerance", || {
                    let out = decode(&[Red, Red, Orange]).unwrap();
                    assert_eq!(out.resistance_ohm, 22_000.0);
                    assert_eq!(out.tolerance_percent, 20.0);
                                        }),
            ("invalid_band_sequences_are_rejected", || {
                    assert_eq!(decode(&[Red, Red]), Err(ColorCodeError::BandCount));
                    assert_eq!(decode(&[Gold, Red, Red, Gold]), Err(ColorCodeError::DigitBand));
                    assert_eq!(decode(&[Red, Red, NoBand, Gold]), Err(ColorCodeError::MultiplierBand));
                    assert_eq!(decode(&[Red, Red, Red, Orange]), Err(ColorCodeError::ToleranceBand));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
