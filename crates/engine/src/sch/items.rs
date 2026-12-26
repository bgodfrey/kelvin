// Port of KiCad 10.0.8 eeschema/sch_junction.cpp, sch_no_connect.cpp, sch_bus_entry.cpp, sch_line.cpp,
// sch_rule_area.cpp, sch_bitmap.cpp with common/bitmap_base.cpp (PPI), sch_table.cpp, sch_group.cpp and bus_alias.cpp
// (persisted state), and wxWidgets base64 as KiCad uses it.

use super::line_ending::LineEndings;
use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;

use super::common::{Color, LibId, Stroke};
use super::format::mils_to_iu;
use super::shape::Shape;
use super::text::TextBox;

#[derive(Debug, Clone, PartialEq)]
pub struct Junction {
    pub position: V2,
    pub diameter: i32,
    pub color: Color,
    pub uuid: Kiid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoConnect {
    pub position: V2,
    pub uuid: Kiid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BusEntry {
    pub position: V2,
    pub size: V2,
    pub stroke: Stroke,
    pub uuid: Kiid,
}

impl BusEntry {
    pub fn new() -> BusEntry {
        let size = mils_to_iu(100.0);
        BusEntry {
            position: V2::ZERO,
            size: V2::new(size, size),
            stroke: Stroke::new(0, super::common::LineStyle::Default),
            uuid: Kiid::random(),
        }
    }
}

impl Default for BusEntry {
    fn default() -> BusEntry {
        BusEntry::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineLayer {
    Wire,
    Bus,
    Notes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub layer: LineLayer,
    pub start: V2,
    pub end: V2,
    pub stroke: Stroke,
    pub uuid: Kiid,
    pub endings: LineEndings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleArea {
    pub polyline: Shape,
    pub excluded_from_sim: bool,
    pub excluded_from_bom: bool,
    pub excluded_from_board: bool,
    pub dnp: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bitmap {
    pub position: V2,
    pub scale: f64,
    pub uuid: Kiid,
    pub data: Vec<u8>,
    pub ppi: i32,
    pub transform_origin_offset: V2,
    pub rotation: f64,
    pub opacity: f64,
}

impl Bitmap {
    pub fn set_image_scale(&mut self, scale: f64) {
        if scale <= 0.0 {
            return;
        }
        let ratio = scale / self.scale;
        if ratio > 0.0 {
            self.scale *= ratio;
        }
    }
}

pub fn png_ppi(data: &[u8]) -> i32 {
    crate::drawing_sheet::PngHeader::read(data).map_or(300, |header| header.ppi as i32)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub column_count: i32,
    pub column_widths: BTreeMap<i32, i32>,
    pub row_heights: BTreeMap<i32, i32>,
    pub cells: Vec<TextBox>,
    pub stroke_external: bool,
    pub stroke_header_separator: bool,
    pub border_stroke: Stroke,
    pub stroke_rows: bool,
    pub stroke_columns: bool,
    pub separators_stroke: Stroke,
    pub uuid: Kiid,
}

impl Table {
    pub fn new(line_width: i32) -> Table {
        Table {
            column_count: 0,
            column_widths: BTreeMap::new(),
            row_heights: BTreeMap::new(),
            cells: Vec::new(),
            stroke_external: true,
            stroke_header_separator: true,
            border_stroke: Stroke::new(line_width, super::common::LineStyle::Default),
            stroke_rows: true,
            stroke_columns: true,
            separators_stroke: Stroke::new(line_width, super::common::LineStyle::Default),
            uuid: Kiid::random(),
        }
    }

    pub fn row_count(&self) -> i32 {
        if self.column_count == 0 { 0 } else { self.cells.len() as i32 / self.column_count }
    }

    pub fn column_width(&self, column: i32) -> i32 {
        self.column_widths.get(&column).copied().unwrap_or(0)
    }

    pub fn row_height(&self, row: i32) -> i32 {
        self.row_heights.get(&row).copied().unwrap_or(0)
    }

    pub fn normalize(&mut self) {
        let origin = self.cells.first().map_or(V2::new(0, 0), |cell| cell.start);
        let mut y = origin.y;
        for row in 0..self.row_count() {
            let mut x = origin.x;
            let row_height = self.row_height(row);
            for column in 0..self.column_count {
                let column_width = self.column_width(column);
                let index = (row * self.column_count + column) as usize;
                let Some(cell) = self.cells.get(index) else { continue };
                let angle = crate::geom::eda_angle::EdaAngle::degrees(cell.text.angle);
                let position = crate::geom::trigo::get_rotated_around(V2::new(x, y), origin, angle);
                let mut end = V2::new(x + column_width, y + row_height);
                if let Some((column_span, row_span)) = cell.span.filter(|(column_span, row_span)| *column_span > 1 || *row_span > 1) {
                    end.x += (column + 1..column + column_span).map(|c| self.column_width(c)).sum::<i32>();
                    end.y += (row + 1..row + row_span).map(|r| self.row_height(r)).sum::<i32>();
                }
                let end = crate::geom::trigo::get_rotated_around(end, origin, angle);
                let cell = &mut self.cells[index];
                cell.start = position;
                cell.end = end;
                x += column_width;
            }
            y += row_height;
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub uuid: Kiid,
    pub design_block: Option<LibId>,
    pub members: Vec<Kiid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BusAlias {
    pub name: String,
    pub members: Vec<String>,
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    crate::project::drawing_sheet::base64::encode(data)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let padding = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if padding > 2 || (padding > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - padding] {
            let value = BASE64.iter().position(|&b| b == c)? as u32;
            n = (n << 6) | value;
        }
        n <<= 6 * padding as u32;
        let decoded = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&decoded[..3 - padding]);
    }
    Some(out)
}
