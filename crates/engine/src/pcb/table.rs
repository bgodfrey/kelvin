// Port of KiCad 10.0.8 pcbnew/pcb_table.cpp and pcbnew/pcb_tablecell.cpp, with parsePCB_TABLE and parsePCB_TABLECELL from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_TABLE* ) of pcb_io_kicad_sexpr.cpp.

use crate::core::pcb_item::move_text_box;
use crate::core::pcb_transform::rotate_text_box;
use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::{PcbLayerId, F_CU};
use super::lexer::{Result, Tok};
use super::out::{iu, Out};
use super::parser::{FpFrame, Parser};
use super::shape::{LineStyle, Stroke};
use super::textbox::TextBox;

#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    pub textbox: TextBox,
    pub col_span: i32,
    pub row_span: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub col_count: i32,
    pub col_widths: Vec<i32>,
    pub row_heights: Vec<i32>,
    pub cells: Vec<TableCell>,
    pub stroke_external: bool,
    pub stroke_header_separator: bool,
    pub border_stroke: Stroke,
    pub stroke_rows: bool,
    pub stroke_columns: bool,
    pub separators_stroke: Stroke,
    pub layer: PcbLayerId,
    pub locked: bool,
    pub uuid: Kiid,
}

impl Table {
    pub fn row_count(&self) -> usize {
        usize::try_from(self.col_count).ok().filter(|&count| count > 0).map_or(0, |count| self.cells.len() / count)
    }

    fn columns(&self) -> usize {
        usize::try_from(self.col_count).unwrap_or(0)
    }

    pub fn col_width(&self, col: usize) -> i32 {
        self.col_widths.get(col).copied().unwrap_or(0)
    }

    pub fn row_height(&self, row: usize) -> i32 {
        self.row_heights.get(row).copied().unwrap_or(0)
    }

    pub fn set_col_width(&mut self, col: usize, width: i32) {
        set_at(&mut self.col_widths, col, width);
    }

    pub fn set_row_height(&mut self, row: usize, height: i32) {
        set_at(&mut self.row_heights, row, height);
    }

    pub fn normalize(&mut self) {
        let Some(first) = self.cells.first() else { return };
        let cell_angle = first.textbox.text.angle;
        let stable_center = first.textbox.shape.bounding_box(0).centre();
        let (column_span, row_span) = (first.col_span, first.row_span);
        let first_width: i32 = (0..column_span.max(1) as usize).map(|column| self.col_width(column)).sum();
        let first_height: i32 = (0..row_span.max(1) as usize).map(|row| self.row_height(row)).sum();
        let origin = V2::new(stable_center.x - first_width / 2, stable_center.y - first_height / 2);
        if cell_angle.0 != 0.0 {
            for cell in &mut self.cells {
                rotate_text_box(&mut cell.textbox, stable_center, -cell_angle, 0);
            }
        }
        let columns = self.columns();
        let mut y = origin.y;
        for row in 0..self.row_count() {
            let mut x = origin.x;
            let row_height = self.row_height(row);
            for column in 0..columns {
                let column_width = self.col_width(column);
                let Some(cell) = self.cells.get(row * columns + column) else { continue };
                let mut cell_width = column_width;
                let mut cell_height = row_height;
                if cell.col_span > 1 || cell.row_span > 1 {
                    cell_width += (column + 1..column + cell.col_span.max(1) as usize).map(|c| self.col_width(c)).sum::<i32>();
                    cell_height += (row + 1..row + cell.row_span.max(1) as usize).map(|r| self.row_height(r)).sum::<i32>();
                }
                let cell = &mut self.cells[row * columns + column].textbox;
                if cell.shape.start != V2::new(x, y) || cell.shape.end != V2::new(x + cell_width, y + cell_height) {
                    cell.shape.start = V2::new(x, y);
                    cell.shape.end = V2::new(x + cell_width, y + cell_height);
                    cell.text.render_cache = None;
                }
                x += column_width;
            }
            y += row_height;
        }
        if cell_angle.0 != 0.0 {
            for cell in &mut self.cells {
                rotate_text_box(&mut cell.textbox, stable_center, cell_angle, 0);
            }
        }
        let new_center = self.cells[0].textbox.shape.bounding_box(0).centre();
        if new_center != stable_center {
            let correction = stable_center - new_center;
            for cell in &mut self.cells {
                move_text_box(&mut cell.textbox, correction);
            }
        }
    }

    pub fn compare(&self, other: &Table) -> i32 {
        let mut diff = (self.cells.len() as i32).wrapping_sub(other.cells.len() as i32);
        if diff != 0 {
            return diff;
        }
        diff = self.col_count.wrapping_sub(other.col_count);
        if diff != 0 {
            return diff;
        }
        for col in 0..self.columns() {
            diff = self.col_width(col).wrapping_sub(other.col_width(col));
            if diff != 0 {
                return diff;
            }
        }
        for row in 0..self.row_count() {
            diff = self.row_height(row).wrapping_sub(other.row_height(row));
            if diff != 0 {
                return diff;
            }
        }
        for index in 0..self.row_count() * self.columns() {
            let (cell, other) = (&self.cells[index].textbox, &other.cells[index].textbox);
            diff = cell.shape.compare(&other.shape);
            if diff != 0 {
                return diff;
            }
            diff = cell.text.compare(&other.text);
            if diff != 0 {
                return diff;
            }
        }
        0
    }
}

fn set_at(values: &mut Vec<i32>, index: usize, value: i32) {
    if index < values.len() {
        values[index] = value;
    } else {
        values.push(value);
    }
}

impl Parser<'_> {
    pub fn parse_table(&mut self, frame: Option<&FpFrame>) -> Result<Table> {
        let mut table = Table {
            col_count: 0,
            col_widths: Vec::new(),
            row_heights: Vec::new(),
            cells: Vec::new(),
            stroke_external: true,
            stroke_header_separator: true,
            border_stroke: Stroke::new(-1, LineStyle::Default),
            stroke_rows: true,
            stroke_columns: true,
            separators_stroke: Stroke::new(-1, LineStyle::Default),
            layer: F_CU,
            locked: false,
            uuid: Kiid::random(),
        };
        while self.next_list()? {
            match self.lx.text() {
                "column_count" => table.col_count = self.closing(|p| p.parse_int("column count"))?,
                "uuid" => table.uuid = self.parse_uuid()?,
                "locked" => table.locked = self.closing(Self::parse_bool)?,
                "angle" => self.need_right()?,
                "layer" => {
                    table.layer = self.parse_board_item_layer()?;
                    for cell in &mut table.cells {
                        cell.textbox.layer = table.layer;
                    }
                    self.need_right()?;
                }
                "column_widths" => {
                    let mut col = 0;
                    while self.next()? != Tok::Right {
                        let width = self.parse_board_units_cur()?;
                        set_at(&mut table.col_widths, col, width);
                        col += 1;
                    }
                }
                "row_heights" => {
                    let mut row = 0;
                    while self.next()? != Tok::Right {
                        let height = self.parse_board_units_cur()?;
                        set_at(&mut table.row_heights, row, height);
                        row += 1;
                    }
                }
                "cells" => {
                    while self.next_list()? {
                        if !self.is("table_cell") {
                            return Err(self.lx.expecting("table_cell"));
                        }
                        let cell = self.parse_table_cell(table.layer, frame)?;
                        table.cells.push(cell);
                    }
                }
                "border" => {
                    while self.next_list()? {
                        match self.lx.text() {
                            "external" => table.stroke_external = self.closing(Self::parse_bool)?,
                            "header" => table.stroke_header_separator = self.closing(Self::parse_bool)?,
                            "stroke" => {
                                let mut stroke = Stroke::new(-1, LineStyle::Solid);
                                self.parse_stroke(&mut stroke)?;
                                table.border_stroke = stroke;
                            }
                            _ => return Err(self.lx.expecting("external, header or stroke")),
                        }
                    }
                }
                "separators" => {
                    while self.next_list()? {
                        match self.lx.text() {
                            "rows" => table.stroke_rows = self.closing(Self::parse_bool)?,
                            "cols" => table.stroke_columns = self.closing(Self::parse_bool)?,
                            "stroke" => {
                                let mut stroke = Stroke::new(-1, LineStyle::Solid);
                                self.parse_stroke(&mut stroke)?;
                                table.separators_stroke = stroke;
                            }
                            _ => return Err(self.lx.expecting("rows, cols, or stroke")),
                        }
                    }
                }
                _ => return Err(self.lx.expecting("columns, layer, col_widths, row_heights, border, separators, header or cells")),
            }
        }
        Ok(table)
    }

    fn parse_table_cell(&mut self, table_layer: PcbLayerId, frame: Option<&FpFrame>) -> Result<TableCell> {
        let mut textbox = TextBox::default();
        textbox.text.mirrored = table_layer.is_back();
        textbox.shape.end = V2 { x: i32::MAX / 2, y: i32::MAX / 2 };
        let mut span = (1, 1);
        self.parse_text_box_content(&mut textbox, Some(&mut span), frame)?;
        textbox.layer = table_layer;
        Ok(TableCell { textbox, col_span: span.0, row_span: span.1 })
    }
}

impl Out<'_> {
    pub fn format_table(&mut self, table: &Table, frame: Option<&FpFrame>) {
        self.print(&format!("(table (column_count {})", table.col_count));
        self.format_uuid(&table.uuid);
        if table.locked || self.group_locked.contains(&table.uuid) {
            self.format_bool("locked", true);
        }
        self.format_layer(table.layer, false);
        self.print("(border");
        self.format_bool("external", table.stroke_external);
        self.format_bool("header", table.stroke_header_separator);
        if table.stroke_external || table.stroke_header_separator {
            table.border_stroke.format(self);
        }
        self.print(")");
        self.print("(separators");
        self.format_bool("rows", table.stroke_rows);
        self.format_bool("cols", table.stroke_columns);
        if table.stroke_rows || table.stroke_columns {
            table.separators_stroke.format(self);
        }
        self.print(")");
        self.print("(column_widths");
        for col in 0..table.columns() {
            self.print(&format!(" {}", iu(table.col_width(col))));
        }
        self.print(")");
        self.print("(row_heights");
        for row in 0..table.row_count() {
            self.print(&format!(" {}", iu(table.row_height(row))));
        }
        self.print(")");
        self.print("(cells");
        for cell in &table.cells {
            self.format_text_box_item(&cell.textbox, frame, Some((cell.col_span, cell.row_span)));
        }
        self.print(")");
        self.print(")");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::item::Drawing;
    use crate::pcb::trigo::EdaAngle;

    fn cell(text: &str, start: (i32, i32), end: (i32, i32), uuid: u32) -> String {
        format!(
            "(table_cell \"{text}\" (start {} {}) (end {} {}) (margins 1 1 1 1) (span 1 1) (layer \"Dwgs.User\") (uuid \"00000000-0000-4000-8000-{uuid:012}\") (effects (font (size 1.27 1.27)) (justify left)))",
            start.0, start.1, end.0, end.1
        )
    }

    fn sample() -> Table {
        let cells = [
            cell("a", (20, 30), (36, 34), 1),
            cell("b", (36, 30), (52, 34), 2),
            cell("c", (20, 34), (36, 38), 3),
            cell("d", (36, 34), (52, 38), 4),
        ]
        .join(" ");
        let text = format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (table (column_count 2) (uuid \"00000000-0000-4000-8000-0000000000aa\") (layer \"Dwgs.User\") (border (external yes) (header yes) (stroke (width 0.15) (type dash))) (separators (rows no) (cols yes) (stroke (width 0.24) (type dash))) (column_widths 16 16) (row_heights 4 4) (cells {cells})))"
        );
        let board = crate::pcb::parse_board(&text).unwrap();
        board
            .drawings
            .into_inner()
            .into_iter()
            .find_map(|drawing| if let Drawing::Table(table) = drawing { Some(*table) } else { None })
            .unwrap()
    }

    fn rotated(angle: f64) -> Table {
        let mut table = sample();
        table.normalize();
        let centre = table.cells[0].textbox.shape.bounding_box(0).centre();
        for cell in &mut table.cells {
            rotate_text_box(&mut cell.textbox, centre, EdaAngle(angle), 0);
        }
        table
    }

    #[test]
    fn normalize_keeps_a_rotated_normalized_table() {
        for angle in [90.0, 180.0, 270.0] {
            let table = rotated(angle);
            let mut again = table.clone();
            again.normalize();
            assert_eq!(again, table, "angle {angle}");
        }
    }

    #[test]
    fn column_width_change_keeps_the_centre_of_the_first_cell() {
        for angle in [0.0, 90.0, 180.0] {
            let mut table = rotated(angle);
            let centre = table.cells[0].textbox.shape.bounding_box(0).centre();
            table.set_col_width(0, 20_000_000);
            table.normalize();
            assert_eq!(table.cells[0].textbox.shape.bounding_box(0).centre(), centre, "angle {angle}");
            assert_eq!(table.cells[0].textbox.text.angle, EdaAngle(angle).normalized(), "angle {angle}");
        }
    }
}
