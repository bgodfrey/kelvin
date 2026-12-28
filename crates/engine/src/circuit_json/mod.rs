mod audit;
mod export;
mod export_items;
mod import;
mod import_art;
mod import_pads;
mod nets;
mod reader;
mod report;

use std::fmt;

use crate::geom::V2;

pub use export::export;
pub use import::import;
pub use report::{Category, Report};

const ORIGIN: V2 = V2 { x: 148_500_000, y: 105_000_000 };
const LIMIT_MM: f64 = 1000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Json(String),
    Shape(String),
    Board(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(why) => write!(f, "not valid JSON: {why}"),
            Error::Shape(why) => write!(f, "not Circuit JSON: {why}"),
            Error::Board(why) => write!(f, "cannot read the board: {why}"),
        }
    }
}

impl std::error::Error for Error {}
