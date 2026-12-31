use serde::{Deserialize, Serialize};

use super::model::{PartRef, PinRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Unchecked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    ReversedConnector,
    SwappedPair,
    SupplyConflict,
    SignalMismatch,
    DriveConflict,
    PinMissing,
    PinUnmapped,
    Overlap,
    HoleMisaligned,
    MateApart,
    OpeningBlocked,
    TooTall,
    ModelMissing,
    BoardMissing,
    ConnectionChanged,
    ClearanceChanged,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Board(String),
    Part(PartRef),
    Pin(PinRef),
    Thing(String),
    Link(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: Kind,
    pub severity: Severity,
    pub message: String,
    pub places: Vec<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub findings: Vec<Finding>,
}
