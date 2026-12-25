// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_wavelength.cpp.

use serde::{Deserialize, Serialize};

pub const SPEED_LIGHT_M_PER_S: f64 = 299792458.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum WavelengthDriver {
    FrequencyHz(f64),
    PeriodS(f64),
    WavelengthVacuumM(f64),
    WavelengthMediumM(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WavelengthInput {
    pub driver: WavelengthDriver,
    pub relative_permittivity: f64,
    pub relative_permeability: f64,
}

impl Default for WavelengthInput {
    fn default() -> Self {
        Self {
            driver: WavelengthDriver::FrequencyHz(1e9),
            relative_permittivity: 1.0,
            relative_permeability: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WavelengthOutput {
    pub frequency_hz: f64,
    pub period_s: f64,
    pub wavelength_vacuum_m: f64,
    pub wavelength_medium_m: f64,
    pub speed_medium_m_per_s: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavelengthError {
    DriverNotPositive,
    PermittivityBelowOne,
    PermeabilityBelowOne,
}

impl std::fmt::Display for WavelengthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::DriverNotPositive => "the driving quantity must be greater than zero",
            Self::PermittivityBelowOne => "relative permittivity must be at least 1",
            Self::PermeabilityBelowOne => "relative permeability must be at least 1",
        })
    }
}

impl std::error::Error for WavelengthError {}

pub fn calculate(input: &WavelengthInput) -> Result<WavelengthOutput, WavelengthError> {
    if !(input.relative_permittivity >= 1.0) {
        return Err(WavelengthError::PermittivityBelowOne);
    }
    if !(input.relative_permeability >= 1.0) {
        return Err(WavelengthError::PermeabilityBelowOne);
    }
    let medium = (input.relative_permittivity * input.relative_permeability).sqrt();

    let frequency = match input.driver {
        WavelengthDriver::FrequencyHz(value) if value > 0.0 => value,
        WavelengthDriver::PeriodS(value) if value > 0.0 => 1.0 / value,
        WavelengthDriver::WavelengthVacuumM(value) if value > 0.0 => SPEED_LIGHT_M_PER_S / value,
        WavelengthDriver::WavelengthMediumM(value) if value > 0.0 => {
            SPEED_LIGHT_M_PER_S / value / medium
        }
        _ => return Err(WavelengthError::DriverNotPositive),
    };

    Ok(WavelengthOutput {
        frequency_hz: frequency,
        period_s: 1.0 / frequency,
        wavelength_vacuum_m: SPEED_LIGHT_M_PER_S / frequency,
        wavelength_medium_m: SPEED_LIGHT_M_PER_S / frequency / medium,
        speed_medium_m_per_s: SPEED_LIGHT_M_PER_S / medium,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr4_medium_shortens_the_wavelength_by_root_of_epsilon_r() {
        let out = calculate(&WavelengthInput {
            relative_permittivity: 4.5,
            ..Default::default()
        })
        .unwrap();
        assert!((out.wavelength_medium_m - 0.299792458 / 4.5f64.sqrt()).abs() < 1e-12);
        assert!((out.wavelength_medium_m * 1000.0 - 141.32).abs() < 0.01);
    }

    #[test]
    fn every_driver_returns_the_same_frequency() {
        let base = WavelengthInput {
            relative_permittivity: 2.2,
            relative_permeability: 1.5,
            ..Default::default()
        };
        let reference = calculate(&base).unwrap();
        for driver in [
            WavelengthDriver::PeriodS(reference.period_s),
            WavelengthDriver::WavelengthVacuumM(reference.wavelength_vacuum_m),
            WavelengthDriver::WavelengthMediumM(reference.wavelength_medium_m),
        ] {
            let out = calculate(&WavelengthInput { driver, ..base }).unwrap();
            assert!((out.frequency_hz / 1e9 - 1.0).abs() < 1e-12, "{driver:?}");
        }
    }

}
