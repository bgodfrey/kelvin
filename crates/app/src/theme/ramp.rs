use rune::{Color, oklch};

use super::Appearance;

impl Appearance {
    pub fn ramp(self) -> [Color; 4] {
        match self {
            Appearance::Porcelain => [oklch(0.87, 0.14, 92.0), oklch(0.70, 0.17, 55.0), oklch(0.52, 0.21, 18.0), oklch(0.29, 0.14, 318.0)],
            Appearance::Cold => [oklch(0.45, 0.14, 292.0), oklch(0.58, 0.19, 350.0), oklch(0.73, 0.18, 48.0), oklch(0.93, 0.16, 100.0)],
        }
    }
}
