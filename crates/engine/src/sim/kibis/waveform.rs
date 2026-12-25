// Port of KiCad 10.0.8 eeschema/sim/kibis/kibis.cpp (KIBIS_WAVEFORM and its subclasses).

use crate::sim::{Reporter, Severity};

use super::ibis_types::{DvdtTypMinMax, IbisCorner, IbisWaveform};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KibisWaveformKind {
    Prbs { bitrate: f64, delay: f64, bits: i32 },
    Rectangular { ton: f64, toff: f64, delay: f64, cycles: i32 },
    StuckHigh,
    StuckLow,
    HighZ,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KibisWaveform {
    pub kind: KibisWaveformKind,
    pub inverted: bool,
}

fn last_t(waveform: &IbisWaveform) -> f64 {
    waveform.table.entries.last().map_or(f64::NAN, |entry| entry.t)
}

fn edge(ramp: &DvdtTypMinMax, corner: IbisCorner) -> f64 {
    ramp.get(corner).dt / 0.6
}

impl KibisWaveform {
    pub fn new(kind: KibisWaveformKind) -> KibisWaveform {
        KibisWaveform { kind, inverted: false }
    }

    pub fn get_duration(&self) -> f64 {
        match self.kind {
            KibisWaveformKind::Rectangular { ton, toff, cycles, .. } => (ton + toff) * f64::from(cycles),
            KibisWaveformKind::Prbs { bitrate, bits, .. } => f64::from(bits) / bitrate,
            _ => 1.0,
        }
    }

    pub fn generate_bit_sequence(&self) -> Vec<(i32, f64)> {
        let mut bits = Vec::new();
        match self.kind {
            KibisWaveformKind::Rectangular { ton, toff, delay, cycles } => {
                for i in 0..cycles {
                    let start = (ton + toff) * f64::from(i) + delay;
                    bits.push((i32::from(!self.inverted), start));
                    bits.push((i32::from(self.inverted), start + ton));
                }
            }
            KibisWaveformKind::Prbs { bitrate, bits: count, .. } => {
                let polynomial: u8 = 0b1100000;
                let mut lfsr: u8 = 0x12;
                if bitrate == 0.0 {
                    return bits;
                }
                let period = 1.0 / bitrate;
                let mut t = 0.0;
                let mut generated = 0;
                loop {
                    let lsb = lfsr & 0x01;
                    bits.push((i32::from((u8::from(self.inverted) ^ lsb) != 0), t));
                    lfsr >>= 1;
                    if lsb != 0 {
                        lfsr ^= polynomial;
                    }
                    t += period;
                    generated += 1;
                    if generated >= count {
                        break;
                    }
                }
            }
            KibisWaveformKind::StuckHigh | KibisWaveformKind::StuckLow | KibisWaveformKind::HighZ => {}
        }
        bits
    }

    pub fn check_waveforms(&self, rising: &IbisWaveform, falling: &IbisWaveform, reporter: &mut Reporter) -> bool {
        let mut status = true;
        let mut fail = |message: &str, severity: Severity| {
            status = false;
            reporter.report(message, severity);
        };
        match self.kind {
            KibisWaveformKind::Rectangular { ton, toff, cycles, .. } => {
                if cycles < 1 {
                    fail("Number of cycles should be greater than 0.", Severity::Error);
                }
                if ton <= 0.0 {
                    fail("ON time should be greater than 0.", Severity::Error);
                }
                if toff <= 0.0 {
                    fail("OFF time should be greater than 0.", Severity::Error);
                }
                if ton < last_t(rising) {
                    fail("Rising edge is longer than on time.", Severity::Warning);
                }
                if toff < last_t(falling) {
                    fail("Falling edge is longer than off time.", Severity::Warning);
                }
            }
            KibisWaveformKind::Prbs { bitrate, bits, .. } => {
                if bitrate <= 0.0 {
                    fail("Bitrate should be greater than 0.", Severity::Error);
                }
                if bits <= 0 {
                    fail("Number of bits should be greater than 0.", Severity::Error);
                }
                if bitrate != 0.0 && (1.0 / bitrate) < (last_t(rising) + last_t(falling)) {
                    fail("Bitrate could be too high for rising / falling edges", Severity::Warning);
                }
            }
            KibisWaveformKind::StuckHigh | KibisWaveformKind::StuckLow | KibisWaveformKind::HighZ => {}
        }
        status
    }

    pub fn check_ramp(&self, rising: &DvdtTypMinMax, falling: &DvdtTypMinMax, reporter: &mut Reporter) -> bool {
        let mut status = true;
        let mut fail = |message: &str| {
            status = false;
            reporter.report(message, Severity::Error);
        };
        let corners = [IbisCorner::Typ, IbisCorner::Min, IbisCorner::Max];
        match self.kind {
            KibisWaveformKind::Rectangular { ton, toff, cycles, .. } => {
                if cycles < 1 {
                    fail("Number of cycles should be greater than 0.");
                }
                if ton <= 0.0 {
                    fail("ON time should be greater than 0.");
                }
                if toff <= 0.0 {
                    fail("OFF time should be greater than 0.");
                }
                if corners.iter().any(|&corner| ton < edge(rising, corner)) {
                    fail("Rising edge is longer than ON time.");
                }
                if corners.iter().any(|&corner| toff < edge(falling, corner)) {
                    fail("Falling edge is longer than OFF time.");
                }
            }
            KibisWaveformKind::Prbs { bitrate, bits, .. } => {
                if bitrate <= 0.0 {
                    fail("Bitrate should be greater than 0.");
                }
                if bits <= 0 {
                    fail("Number of bits should be greater than 0.");
                }
                if bitrate != 0.0 && (1.0 / bitrate) < (edge(rising, IbisCorner::Typ) + edge(falling, IbisCorner::Typ)) {
                    fail("Bitrate is too high for rising / falling edges");
                }
            }
            KibisWaveformKind::StuckHigh | KibisWaveformKind::StuckLow | KibisWaveformKind::HighZ => {}
        }
        status
    }
}
