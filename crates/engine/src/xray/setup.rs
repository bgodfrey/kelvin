use serde::{Deserialize, Serialize};

use crate::pcb::board::Board;
use crate::pcb::pad::PadAttrib;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PinRef {
    pub reference: String,
    pub pad: String,
}

impl PinRef {
    pub fn new(reference: &str, pad: &str) -> PinRef {
        PinRef { reference: reference.to_string(), pad: pad.to_string() }
    }
}

impl TryFrom<String> for PinRef {
    type Error = String;

    fn try_from(text: String) -> Result<PinRef, String> {
        let (reference, pad) = text.split_once('.').ok_or_else(|| format!("a pin is written PART.PAD, not `{text}`"))?;
        Ok(PinRef::new(reference, pad))
    }
}

impl From<PinRef> for String {
    fn from(pin: PinRef) -> String {
        pin.to_string()
    }
}

impl std::fmt::Display for PinRef {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}.{}", self.reference, self.pad)
    }
}

mod guess_fields {
    use serde::ser::SerializeMap;
    use serde::{Deserialize, Deserializer, Serializer};

    #[derive(Deserialize)]
    struct Fields {
        #[serde(default)]
        guessed: bool,
        #[serde(default)]
        reason: String,
    }

    pub fn serialize<S: Serializer>(guess: &Option<String>, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some(reason) = guess {
            map.serialize_entry("guessed", &true)?;
            map.serialize_entry("reason", reason)?;
        }
        map.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
        Fields::deserialize(deserializer).map(|fields| fields.guessed.then_some(fields.reason))
    }
}

pub(super) fn is_connector(reference: &str) -> bool {
    let letters: String = reference.chars().take_while(|letter| letter.is_ascii_alphabetic()).collect();
    matches!(letters.as_str(), "J" | "P" | "CN" | "USB" | "BUS" | "BT" | "X")
}

pub(super) const VOLTS_UNSTATED: &str = "no name states the voltage";

impl Supply {
    pub(super) fn stated_volts(&self) -> Option<f64> {
        (!self.guessed.as_ref().is_some_and(|reason| reason.contains(VOLTS_UNSTATED))).then_some(self.volts)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Supply {
    pub pins: Vec<PinRef>,
    pub volts: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub return_pins: Vec<PinRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sense: Option<PinRef>,
    #[serde(flatten, with = "guess_fields")]
    pub guessed: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Load {
    pub pin: PinRef,
    pub amps: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_amps: Option<f64>,
    #[serde(flatten, with = "guess_fields")]
    pub guessed: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub part: String,
    pub a: Vec<PinRef>,
    pub b: Vec<PinRef>,
    pub ohms: f64,
    #[serde(flatten, with = "guess_fields")]
    pub guessed: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Copper {
    pub resistivity_20c: f64,
    pub per_kelvin: f64,
    pub temperature_c: f64,
    pub via_plating_mm: f64,
}

impl Default for Copper {
    fn default() -> Copper {
        Copper { resistivity_20c: 1.724e-8, per_kelvin: 0.00393, temperature_c: 25.0, via_plating_mm: 0.018 }
    }
}

impl Copper {
    pub fn resistivity(&self, celsius: f64) -> f64 {
        self.resistivity_20c * (1.0 + self.per_kelvin * (celsius - 20.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeshOptions {
    pub max_edge_mm: f64,
    pub min_angle_deg: f64,
    pub arc_error_mm: f64,
}

impl Default for MeshOptions {
    fn default() -> MeshOptions {
        MeshOptions { max_edge_mm: 1.0, min_angle_deg: 20.0, arc_error_mm: 0.005 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cooling {
    pub airflow_m_per_s: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PartThermal {
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watts: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heatsink_k_per_w: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub supplies: Vec<Supply>,
    pub loads: Vec<Load>,
    pub links: Vec<Link>,
    pub copper: Copper,
    pub mesh: MeshOptions,
    pub limit_percent: LimitPercent,
    pub cooling: Cooling,
    pub parts: Vec<PartThermal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
}

impl Setup {
    pub(super) fn check(&self, board: &Board) -> Result<(), String> {
        let airflow = self.cooling.airflow_m_per_s;
        if !(airflow.is_finite() && airflow >= 0.0) {
            return Err(format!("airflow_m_per_s is a speed of 0 or more, not {airflow}"));
        }
        for load in &self.loads {
            if let Some(peak) = load.peak_amps
                && !(peak.is_finite() && load.amps >= 0.0 && peak >= load.amps)
            {
                return Err(format!("peak_amps of {} is {peak} A, which is not at or above its steady {} A", load.pin, load.amps));
            }
        }
        for thermal in &self.parts {
            let part = &thermal.part;
            let footprint = board.footprints.iter().find(|footprint| footprint.reference() == part).ok_or_else(|| format!("parts: the board has no part {part}"))?;
            if footprint.pads.iter().all(|pad| pad.attribute == PadAttrib::Npth) {
                return Err(format!("parts: {part} has no copper pad to put heat into"));
            }
            if thermal.watts.is_some_and(|watts| !(watts.is_finite() && watts >= 0.0)) {
                return Err(format!("watts of {part} is 0 or more"));
            }
            if thermal.heatsink_k_per_w.is_some_and(|resistance| !(resistance.is_finite() && resistance > 0.0)) {
                return Err(format!("heatsink_k_per_w of {part} is above 0"));
            }
            if self.parts.iter().filter(|other| &other.part == part).count() > 1 {
                return Err(format!("parts: {part} is listed twice"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LimitPercent(pub f64);

impl Default for LimitPercent {
    fn default() -> LimitPercent {
        LimitPercent(5.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub net: String,
    pub text: String,
    pub candidates: Vec<String>,
}
