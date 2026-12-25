// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.cpp: readDouble, readInt, Read, detectType,
// processScaleFactor, getColFromName, getLayer and Process.

use std::path::Path;

use crate::io_error::IoError;
use crate::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};

use super::model::{wx, Bytes, Fabmaster, SectionType, SingleRow};

pub type IoResult<T> = Result<T, IoError>;

const IU_PER_MM: f64 = 1e6;
const IU_PER_MILS: f64 = IU_PER_MM * 0.0254;

use crate::ctext::is_c_space;

fn skip_space(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|&b| !is_c_space(b)).unwrap_or(text.len());
    &text[start..]
}

fn digits(text: &[u8]) -> usize {
    text.iter().take_while(|b| b.is_ascii_digit()).count()
}

pub fn read_double(text: &[u8]) -> f64 {
    let text = skip_space(text);
    let mut end = usize::from(matches!(text.first(), Some(b'+' | b'-')));
    let whole = digits(&text[end..]);
    end += whole;
    let mut fraction = 0;
    if text.get(end) == Some(&b'.') {
        fraction = digits(&text[end + 1..]);
        end += 1 + fraction;
    }
    if whole + fraction == 0 {
        return 0.0;
    }
    if matches!(text.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        exponent += usize::from(matches!(text.get(exponent), Some(b'+' | b'-')));
        let count = digits(&text[exponent..]);
        if count == 0 {
            return 0.0;
        }
        end = exponent + count;
    }
    std::str::from_utf8(&text[..end]).ok().and_then(|number| number.parse().ok()).unwrap_or(0.0)
}

fn leading_int(text: &[u8]) -> Option<(i64, usize)> {
    let start = text.len() - skip_space(text).len();
    let mut at = start;
    let negative = text.get(at) == Some(&b'-');
    at += usize::from(matches!(text.get(at), Some(b'+' | b'-')));
    let count = digits(&text[at..]);
    if count == 0 {
        return None;
    }
    let mut value: i64 = 0;
    for &digit in &text[at..at + count] {
        value = value.saturating_mul(10).saturating_add(i64::from(digit - b'0'));
    }
    Some((if negative { -value } else { value }, at + count))
}

pub fn read_int(text: &[u8]) -> i32 {
    leading_int(text).map_or(0, |(value, _)| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

pub fn scan_ints(text: &[u8], values: &mut [i32]) -> usize {
    let mut rest = text;
    for (count, value) in values.iter_mut().enumerate() {
        let Some((number, used)) = leading_int(rest) else { return count };
        *value = number as i32;
        rest = &rest[used..];
    }
    values.len()
}

impl Fabmaster {
    pub fn read(&mut self, file: &Path) -> bool {
        let Ok(buffer) = std::fs::read(file) else { return false };
        self.filename = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let mut row: Vec<Bytes> = Vec::new();
        let mut cell: Bytes = Vec::new();
        let mut quoted = false;
        for &ch in &buffer {
            match ch {
                b'"' => {
                    if cell.first().is_none_or(|&first| first == b'"') {
                        quoted = !quoted;
                    }
                    cell.push(ch);
                }
                b'!' => {
                    if !quoted {
                        row.push(std::mem::take(&mut cell));
                    } else {
                        cell.push(ch);
                    }
                }
                b'\n' => {
                    if !cell.is_empty() {
                        row.push(std::mem::take(&mut cell));
                    }
                    cell.clear();
                    self.rows.push(std::mem::take(&mut row));
                    quoted = false;
                }
                b'\r' => {}
                _ => cell.push(ch.to_ascii_uppercase()),
            }
        }
        if !cell.is_empty() || !row.is_empty() {
            row.push(cell);
            self.rows.push(row);
        }
        true
    }

    fn detect_type(&mut self, row: &[Bytes], offset: usize) -> SectionType {
        let [tag, row1, row2, rest @ ..] = row else { return SectionType::UnknownExtract };
        if tag.last() != Some(&b'A') {
            return SectionType::UnknownExtract;
        }
        let strip = |cell: &Bytes| -> Bytes { cell.iter().copied().filter(|&c| c != b'_').collect() };
        let (row1, row2, row3) = (strip(row1), strip(row2), rest.first().map(strip).unwrap_or_default());
        let (r1, r2, r3) = (row1.as_slice(), row2.as_slice(), row3.as_slice());
        if r1 == b"REFDES" && r2 == b"COMPCLASS" {
            return SectionType::ExtractRefdes;
        }
        if r1 == b"NETNAME" && r2 == b"REFDES" {
            return SectionType::ExtractNets;
        }
        if r1 == b"CLASS" && r2 == b"SUBCLASS" && r3.is_empty() {
            return SectionType::ExtractBasicLayers;
        }
        if r1 == b"GRAPHICDATANAME" && r2 == b"GRAPHICDATANUMBER" {
            return SectionType::ExtractGraphics;
        }
        if r1 == b"CLASS" && r2 == b"SUBCLASS" && r3 == b"GRAPHICDATANAME" {
            return SectionType::ExtractTraces;
        }
        if r1 == b"SYMNAME" && r2 == b"PINNAME" {
            return SectionType::FabmasterExtractPins;
        }
        if r1 == b"SYMNAME" && r2 == b"SYMMIRROR" && r3 == b"PINNAME" {
            return SectionType::ExtractPins;
        }
        if r1 == b"VIAX" && r2 == b"VIAY" {
            return SectionType::ExtractVias;
        }
        if r1 == b"SUBCLASS" && r2 == b"PADSHAPENAME" {
            return SectionType::ExtractPadShapes;
        }
        if r1 == b"PADNAME" {
            return SectionType::ExtractPadstacks;
        }
        if r1 == b"LAYERSORT" {
            return SectionType::ExtractFullLayers;
        }
        let message = format!("Unknown FABMASTER section {}:{} at row {offset}.", wx(r1), wx(r2));
        self.log.error(&message);
        SectionType::UnknownExtract
    }

    pub fn process_scale_factor(&mut self, cells: &[Bytes], row: usize) -> f64 {
        if cells.len() < 11 {
            let message = format!("Invalid row size in J row {row}. Expecting 11 elements but found {}.", cells.len());
            self.log.error(&message);
            return -1.0;
        }
        let mut retval = 0.0;
        for units in &cells[7..10] {
            match units.to_ascii_uppercase().as_slice() {
                b"MILS" => retval = IU_PER_MILS,
                b"MILLIMETERS" => retval = IU_PER_MM,
                b"MICRONS" => retval = IU_PER_MM * 10.0,
                b"INCHES" => retval = IU_PER_MILS * 1000.0,
                _ => {}
            }
            if retval >= 1.0 {
                break;
            }
        }
        if retval < 1.0 {
            self.log.error("Could not find units value, defaulting to mils.");
            retval = IU_PER_MILS;
        }
        retval
    }

    pub fn get_layer(&self, name: &[u8]) -> PcbLayerId {
        self.layers.get(name).map_or(UNDEFINED_LAYER, |layer| PcbLayerId(layer.layerid))
    }

    pub fn row_fits(&mut self, section: &Section, rownum: usize, cells: &[Bytes]) -> bool {
        let (expected, found) = (section.header_len(), cells.len());
        if found != expected {
            self.log.error(&format!("Invalid row size in row {rownum}. Expecting {expected} elements but found {found}."));
        }
        found == expected
    }

    pub fn process(&mut self) -> IoResult<()> {
        let rows = std::mem::take(&mut self.rows);
        let mut i = 0;
        while let Some(rest) = rows.get(i..).filter(|rest| !rest.is_empty()) {
            let kind = self.detect_type(&rest[0], i);
            i += match Section::new(rest, i) {
                Some(section) => self.process_section(kind, &section)?,
                None => {
                    if kind == SectionType::ExtractPadstacks {
                        self.assign_layers();
                    }
                    1
                }
            };
        }
        Ok(())
    }

    fn process_section(&mut self, kind: SectionType, section: &Section) -> IoResult<usize> {
        if kind == SectionType::ExtractPadstacks {
            self.process_pad_stack_layers(section)?;
            self.assign_layers();
        }
        let process = match kind {
            SectionType::ExtractPadstacks => Self::process_pad_stacks,
            SectionType::ExtractFullLayers => Self::process_layers,
            SectionType::ExtractBasicLayers => Self::process_simple_layers,
            SectionType::ExtractVias => Self::process_vias,
            SectionType::ExtractTraces => Self::process_traces,
            SectionType::ExtractRefdes => Self::process_footprints,
            SectionType::ExtractNets => Self::process_nets,
            SectionType::ExtractGraphics => Self::process_geometry,
            SectionType::ExtractPins => Self::process_pins,
            SectionType::ExtractPadShapes => Self::process_custom_pads,
            SectionType::UnknownExtract | SectionType::FabmasterExtractPins => return Ok(1),
        };
        let scale_factor = self.process_scale_factor(section.units, section.row + 1);
        if scale_factor <= 0.0 {
            return Ok(1);
        }
        process(self, section, scale_factor)?;
        Ok(2 + section.rows().count())
    }
}

pub struct Section<'a> {
    row: usize,
    header: &'a [Bytes],
    units: &'a [Bytes],
    data: &'a [SingleRow],
}

impl<'a> Section<'a> {
    fn new(rows: &'a [SingleRow], row: usize) -> Option<Section<'a>> {
        match rows {
            [header, units, data @ ..] if !data.is_empty() => Some(Section { row, header, units, data }),
            _ => None,
        }
    }

    pub fn header_len(&self) -> usize {
        self.header.len()
    }

    pub fn columns<const N: usize>(&self, names: [&str; N]) -> IoResult<[usize; N]> {
        let mut columns = [0; N];
        for (column, name) in columns.iter_mut().zip(names) {
            *column = self
                .header
                .iter()
                .position(|cell| cell.iter().copied().filter(|&c| c != b'_').eq(name.bytes()))
                .ok_or_else(|| IoError::new(format!("Could not find column label {name}.")))?;
        }
        Ok(columns)
    }

    pub fn rows(&self) -> impl Iterator<Item = (usize, &'a [Bytes])> + use<'a> {
        let first = self.row + 2;
        let is_data = |cells: &&SingleRow| cells.first().is_some_and(|tag| tag == b"S");
        self.data.iter().take_while(is_data).enumerate().map(move |(at, cells)| (first + at, cells.as_slice()))
    }
}
