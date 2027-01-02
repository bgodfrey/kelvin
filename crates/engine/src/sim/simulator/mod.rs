// Port of KiCad 10.0.8 eeschema/sim/sim_types.h and eeschema/sim/spice_simulator.cpp.

pub mod circuit_model;
pub mod command_dialog;
pub mod diagnose;
pub mod frame;
pub mod measure;
pub mod multi_run;
pub mod ngspice;
pub mod plot_tab;
pub mod press;
pub mod queries;
pub mod raw;
pub mod text_run;
pub mod workbook;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SimType {
    Unknown,
    Ac,
    Dc,
    Disto,
    Noise,
    Op,
    Pz,
    Sens,
    Tf,
    Tran,
    Sp,
    Fft,
}

pub mod trace {
    pub const VOLTAGE: u32 = 0x0001;
    pub const CURRENT: u32 = 0x0002;
    pub const AC_PHASE: u32 = 0x0004;
    pub const AC_GAIN: u32 = 0x0008;
    pub const POWER: u32 = 0x0010;
    pub const SP_AMP: u32 = 0x0020;
    pub const Y_AXIS_MASK: u32 = 0x00FF;
    pub const TIME: u32 = 0x0100;
    pub const LIN_FREQUENCY: u32 = 0x0200;
    pub const LOG_FREQUENCY: u32 = 0x0400;
    pub const SWEEP: u32 = 0x0800;
    pub const X_AXIS_MASK: u32 = 0xFF00;
    pub const UNKNOWN: u32 = 0x0000;
}

pub fn magnitude_to_db(magnitude: f64) -> f64 {
    if !(magnitude > 0.0) {
        return f64::NAN;
    }
    20.0 * magnitude.log10()
}

pub fn type_to_name(sim_type: SimType, short_name: bool) -> &'static str {
    let (short, long) = match sim_type {
        SimType::Op => ("OP", "DC Operating Point"),
        SimType::Ac => ("AC", "Small-Signal Analysis"),
        SimType::Dc => ("DC", "DC Sweep Analysis"),
        SimType::Tran => ("TRAN", "Transient Analysis"),
        SimType::Disto => ("DISTO", "Small-Signal Distortion Analysis"),
        SimType::Noise => ("NOISE", "Noise Analysis"),
        SimType::Pz => ("PZ", "Pole-Zero Analysis"),
        SimType::Sens => ("SENS", "Sensitivity Analysis"),
        SimType::Tf => ("TF", "Transfer Function Analysis"),
        SimType::Sp => ("SP", "S-Parameter Analysis"),
        SimType::Fft => ("FFT", "Frequency Content Analysis"),
        SimType::Unknown => ("Custom", "Custom"),
    };
    if short_name { short } else { long }
}

pub fn is_plottable(sim_type: SimType) -> bool {
    matches!(sim_type, SimType::Ac | SimType::Dc | SimType::Sp | SimType::Tran | SimType::Noise | SimType::Fft)
}
