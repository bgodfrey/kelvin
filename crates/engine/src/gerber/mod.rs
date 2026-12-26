// Port of KiCad 10.0.8 gerbview/readgerb.cpp (TestFileIsRS274) and gerbview/excellon_read_drill_file.cpp (TestFileIsExcellon).

mod archive;
mod circuit;
mod copper;
mod cursor;
mod drill;
mod excellon;
mod export_to_pcbnew;
mod image;
mod job;
mod layer_map;
mod macros;
mod math;
mod parser;
mod raster;
mod rs274x;
mod to_board;
mod x2;

use std::fmt;
use std::path::Path;

use crate::io_error::IoError;

pub use archive::{ZipEntry, zip_entries};
pub use circuit::{Circuit, DrillHole, FabFile, Land, LandShape, Net, Pad, Side, is_drill_text, is_fabrication_set, read_circuit, read_circuit_with};
pub use to_board::board_text;
pub use drill::{Hole, HoleShape};
pub use excellon::ExcellonDefaults;
pub use export_to_pcbnew::{ExportLayer, UNDEFINED_LAYER, UNSELECTED_LAYER, export_pcb};
pub use image::{Aperture, ApertureKind, DrawItem, GerberImage, HoleKind, LayerParams, Shape};
pub use job::{JobFile, OUTDATED_JOB_FILE, read_job_entries, read_job_file};
pub use layer_map::{export_copper_layer_count, find_known_gerbers_loaded};
pub use macros::{Macro, MacroPart, Part};
pub use math::{IU_PER_MM, NM_PER_IU};
pub use raster::{BandIndex, Bitmap, Bounds, Geo, Scene, Viewport};
pub use x2::{Attribute, FileFunction, NET_COMPONENT, NET_NET, NET_PAD, NetAttributes};

#[derive(Debug)]
pub enum GerberError {
    Io(std::io::Error),
    Archive(String),
    Refused(IoError),
}

impl fmt::Display for GerberError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GerberError::Io(error) => write!(f, "{error}"),
            GerberError::Archive(message) => f.write_str(message),
            GerberError::Refused(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for GerberError {}

impl From<std::io::Error> for GerberError {
    fn from(error: std::io::Error) -> GerberError {
        GerberError::Io(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Gerber,
    Excellon,
}

fn finished(mut parser: parser::Parser) -> Result<GerberImage, GerberError> {
    if let Some(error) = parser.refused {
        return Err(GerberError::Refused(error));
    }
    parser.img.metric = parser.metric;
    Ok(parser.img)
}

pub fn read_gerber(bytes: &[u8]) -> Result<GerberImage, GerberError> {
    let mut parser = parser::Parser::new(bytes.to_vec());
    parser.load_gerber();
    finished(parser)
}

pub fn read_excellon(bytes: &[u8], defaults: ExcellonDefaults) -> Result<GerberImage, GerberError> {
    let mut parser = parser::Parser::new(bytes.to_vec());
    parser.load_excellon(defaults);
    finished(parser)
}

pub fn read_file(path: &Path) -> Result<(FileKind, GerberImage), GerberError> {
    let bytes = std::fs::read(path)?;
    Ok(match detect_file(path, &bytes) {
        FileKind::Excellon => (FileKind::Excellon, read_excellon(&bytes, ExcellonDefaults::default())?),
        FileKind::Gerber => (FileKind::Gerber, read_gerber(&bytes)?),
    })
}

pub fn detect_file(path: &Path, bytes: &[u8]) -> FileKind {
    let drill_extension = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| ["drl", "exc", "xln"].iter().any(|known| extension.eq_ignore_ascii_case(known)));
    if drill_extension { FileKind::Excellon } else { detect(bytes) }
}

pub fn detect(bytes: &[u8]) -> FileKind {
    if is_excellon(bytes) { FileKind::Excellon } else { FileKind::Gerber }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn number_follows(line: &[u8], letter: u8) -> bool {
    line.iter().position(|&b| b == letter).is_some_and(|index| line.get(index + 1).is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.')))
}

pub fn is_excellon(bytes: &[u8]) -> bool {
    let (mut found_m48, mut found_m30, mut found_percent, mut found_t, mut found_x, mut found_y) = (false, false, false, false, false, false);
    for raw in bytes.split(|&b| b == b'\n') {
        let line = raw.trim_ascii();
        if line.is_empty() {
            continue;
        }
        if !line.is_ascii() {
            return false;
        }
        let line = line.split(|&b| b == b';').next().unwrap_or(line);
        found_m48 |= contains(line, b"M48");
        found_m30 |= found_percent && contains(line, b"M30");
        if let Some(index) = line.iter().position(|&b| b == b'%')
            && matches!(line.get(index + 1), Some(b'\r' | b'\n'))
        {
            found_percent = true;
        }
        if line.contains(&b'T') {
            if !found_t && (found_x || found_y) {
                found_t = false;
            } else if number_follows(line, b'T') {
                found_t = true;
            }
        }
        found_x |= number_follows(line, b'X');
        found_y |= number_follows(line, b'Y');
    }
    ((found_x || found_y) && found_t && (found_m48 || (found_percent && found_m30))) || (found_m48 && found_t && found_percent && found_m30)
}

pub fn is_rs274(bytes: &[u8]) -> bool {
    let (mut command, mut star, mut coordinate) = (false, false, false);
    for raw in bytes.split(|&b| b == b'\n') {
        let line = raw.trim_ascii();
        if line.is_empty() {
            continue;
        }
        if !line.is_ascii() {
            return false;
        }
        command |= contains(line, b"D0") || contains(line, b"D2") || contains(line, b"M0") || contains(line, b"M2");
        star |= line.contains(&b'*');
        coordinate |= line.iter().position(|&b| b == b'X' || b == b'Y').is_some_and(|index| line.get(index + 1).is_some_and(u8::is_ascii_digit));
    }
    command && star && coordinate
}
