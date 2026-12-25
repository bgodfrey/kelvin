// Port of KiCad 10.0.8 pcbnew/pcb_table.cpp (DrawBorders, GetEffectiveShape).

use crate::geom::shape::Shape;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::V2;

use super::board::Board;
use super::shape::Stroke;
use super::table::Table;
use super::textbox_geom::corners_in_sequence;

fn cell_corners(board: &Board, table: &Table, row: usize, col: usize) -> [V2; 4] {
    let cell = &table.cells[row * table.col_count.max(0) as usize + col].textbox;
    corners_in_sequence(&cell.shape, board.design.max_error, table.cells[0].textbox.text.angle)
}

pub fn draw_borders(board: &Board, table: &Table) -> Vec<(V2, V2, Stroke)> {
    let (rows, cols) = (table.row_count(), table.col_count.max(0) as usize);
    let mut lines = Vec::new();
    if rows == 0 || cols == 0 {
        return lines;
    }
    let cell = |row: usize, col: usize| &table.cells[row * cols + col];
    let corners = |row: usize, col: usize| cell_corners(board, table, row, col);
    let [top_left, bottom_left, top_right, bottom_right] = [(0, 0), (rows - 1, 0), (0, cols - 1), (rows - 1, cols - 1)].map(|(row, col)| corners(row, col));
    for col in 0..cols - 1 {
        for row in 0..rows {
            let stroke = if row == 0 && table.stroke_header_separator {
                table.border_stroke
            } else if table.stroke_columns {
                table.separators_stroke
            } else {
                continue;
            };
            let span = cell(row, col).col_span;
            if span == 0 || col as i32 + span == cols as i32 {
                continue;
            }
            let c = corners(row, col);
            lines.push((c[1], c[2], stroke));
        }
    }
    for row in 0..rows - 1 {
        let stroke = if row == 0 && table.stroke_header_separator {
            table.border_stroke
        } else if table.stroke_rows {
            table.separators_stroke
        } else {
            continue;
        };
        for col in 0..cols {
            let span = cell(row, col).row_span;
            if span == 0 || row as i32 + span == rows as i32 {
                continue;
            }
            let c = corners(row, col);
            lines.push((c[2], c[3], stroke));
        }
    }
    if table.stroke_external && table.border_stroke.width >= 0 {
        let stroke = table.border_stroke;
        lines.push((top_left[0], top_right[1], stroke));
        lines.push((top_right[1], bottom_right[2], stroke));
        lines.push((bottom_right[2], bottom_left[3], stroke));
        lines.push((bottom_left[3], top_left[0], stroke));
    }
    lines
}

pub fn table_effective_shape(board: &Board, table: &Table) -> ShapeCompound {
    let mut compound = ShapeCompound::new();
    let (rows, cols) = (table.row_count(), table.col_count.max(0) as usize);
    if rows == 0 || cols == 0 {
        return compound;
    }
    let [top_left, bottom_left, top_right, bottom_right] =
        [(0, 0), (rows - 1, 0), (0, cols - 1), (rows - 1, cols - 1)].map(|(row, col)| cell_corners(board, table, row, col));
    let mut outline = ShapeSimple::new();
    for point in [top_left[3], top_right[2], bottom_right[2], bottom_left[3]] {
        outline.append(point);
    }
    compound.add_shape(Shape::Simple(Box::new(outline)));
    for (a, b, stroke) in draw_borders(board, table) {
        compound.add_shape(Shape::Segment(ShapeSegment::new(a, b, stroke.width)));
    }
    compound
}
