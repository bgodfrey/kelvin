use crate::sch::common::Color;

use super::layout::NetKind;

const LOW: (u8, u8, u8) = (150, 104, 20);
const LOGIC: (u8, u8, u8) = (196, 56, 48);
const FIVE: (u8, u8, u8) = (204, 104, 16);
const HIGH: (u8, u8, u8) = (164, 44, 120);
const BUSES: [(&str, (u8, u8, u8), &[&str]); 5] = [
    ("USB", (32, 96, 160), &["USB", "D+", "D-", "DP", "DM"]),
    ("I2C", (112, 64, 160), &["SDA", "SCL", "I2C"]),
    ("SPI", (0, 116, 124), &["SCK", "SCLK", "MOSI", "MISO", "QSPI", "SPI", "SDI", "SDO"]),
    ("Serial", (72, 84, 148), &["TX", "RX", "TXD", "RXD", "UART"]),
    ("CAN", (0, 104, 80), &["CAN", "CANH", "CANL"]),
];

pub(super) fn color((r, g, b): (u8, u8, u8)) -> Color {
    Color { r: f64::from(r) / 255.0, g: f64::from(g) / 255.0, b: f64::from(b) / 255.0, a: 1.0 }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Hue {
    pub group: Option<&'static str>,
    pub color: Color,
}

pub(super) fn volts(name: &str) -> Option<f64> {
    let digits = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    let whole: String = digits.chars().take_while(char::is_ascii_digit).collect();
    let rest = &digits[whole.len()..];
    let part: String = rest.strip_prefix(['V', '.', 'v'])?.chars().take_while(char::is_ascii_digit).collect();
    format!("{whole}.{part}0").parse().ok()
}

pub(super) fn hue(net: &str, kind: NetKind) -> Option<Hue> {
    let bare = net.rsplit('/').next().unwrap_or(net).to_ascii_uppercase();
    match kind {
        NetKind::Ground => None,
        NetKind::Supply => {
            let level = volts(&bare).unwrap_or(if matches!(bare.as_str(), "VBUS" | "+VBUS") { 5.0 } else if matches!(bare.as_str(), "VCC" | "VDD") { 3.3 } else { 12.0 });
            let tone = if level < 3.0 { LOW } else if level < 4.5 { LOGIC } else if level < 6.0 { FIVE } else { HIGH };
            Some(Hue { group: None, color: color(tone) })
        }
        NetKind::Signal => {
            let words: Vec<&str> = bare.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-'))).collect();
            BUSES.iter().find(|(_, _, names)| words.iter().any(|word| names.contains(word))).map(|(group, tone, _)| Hue { group: Some(group), color: color(*tone) })
        }
    }
}
