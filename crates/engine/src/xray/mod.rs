mod copper;
mod emc;
mod grid;
mod guess;
mod mesh;
mod network;
mod report;
mod schematic;
mod session;
mod setup;
mod setup_file;
mod source;
mod thermal;
#[cfg(test)]
mod tests;

pub use network::{DcResult, LayerField, Narrow, Piece, PieceKind, PinResult, PinRole, ViaResult, solve_dc};
pub use thermal::{HotSpot, ThermalLayer, ThermalOptions, ThermalResult, solve_thermal};
pub use guess::{guess_setup, guess_setup_with};
pub use schematic::Schematic;
pub use source::Power;
pub use report::{Densest, Guess, Path, Peak, Report, Seconds, Through};
pub use session::{Stop, Xray, analyze};
pub use setup_file::{from_file, to_file};
pub use emc::{Emc, EmcFinding, EmcKind, return_paths};
pub use setup::{Cooling, PartThermal, Copper, Link, Load, MeshOptions, PinRef, LimitPercent, Question, Setup, Supply};

#[derive(Debug, Clone, PartialEq)]
pub enum XrayError {
    UnknownPin(PinRef),
    NotOnCopper(PinRef),
    NoSupply,
    NewPin(PinRef),
    Stopped,
    Mesh { net: String, layer: String, reason: String },
    Solve(String),
    Setup(String),
}

impl std::fmt::Display for XrayError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            XrayError::UnknownPin(pin) => write!(out, "the board has no pin {pin}"),
            XrayError::NotOnCopper(pin) => write!(out, "pin {pin} touches no copper"),
            XrayError::NoSupply => write!(out, "no supply pin is set, so there is nothing to solve"),
            XrayError::NewPin(pin) => write!(out, "pin {pin} was not part of this build, so build again"),
            XrayError::Stopped => write!(out, "stopped"),
            XrayError::Mesh { net, layer, reason } => write!(out, "cannot mesh net {net} on {layer}: {reason}"),
            XrayError::Solve(reason) => write!(out, "the solver failed: {reason}"),
            XrayError::Setup(reason) => write!(out, "{reason}"),
        }
    }
}

impl std::error::Error for XrayError {}
