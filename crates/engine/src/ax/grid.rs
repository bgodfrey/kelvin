use std::fmt::Write;

use serde::Serialize;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::vector2d::V2L;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::item_bbox::footprint_bbox;

use super::error::AxError;
use super::spatial::{SpatialArgs, open_rectangles, rect_mm};
use super::summary::outline;
use super::{Ax, nm};

const MAX_COLUMNS: i64 = 24;
const MAX_ROWS: i64 = 16;
const MAX_CELLS: i64 = 288;
const CELL_STEP_MM: f64 = 0.5;
const MAX_OPEN: usize = 4;
const MAX_KEEPOUTS: usize = 3;
const MAX_AIRWIRES_SHOWN: u8 = 9;

#[derive(Debug, Clone, Serialize)]
pub struct Grid {
    pub box_mm: [f64; 4],
    pub cell_mm: f64,
    pub rows: Vec<String>,
    pub airwires: usize,
    pub open_mm: Vec<[f64; 4]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keepout_mm: Vec<[f64; 4]>,
}

const KEY: &str = "# part, k keepout, 1-9 airwires crossing, . free";

fn cells_across(length: i64, cell: i64) -> i64 {
    (length + cell - 1) / cell
}

fn cell_size(window: &Box2I) -> i32 {
    let step = i64::from(nm(CELL_STEP_MM));
    let (width, height) = (window.width().max(1), window.height().max(1));
    let mut cell = cells_across(width, MAX_COLUMNS).max(cells_across(height, MAX_ROWS));
    cell = cells_across(cell, step) * step;
    while cells_across(width, cell) * cells_across(height, cell) > MAX_CELLS {
        cell += step;
    }
    cell as i32
}

impl Grid {
    pub fn text(&self) -> String {
        let [x1, y1, x2, y2] = self.box_mm;
        let mut text = format!("grid: box_mm [{x1},{y1},{x2},{y2}] cell_mm {} airwires {} ({KEY})\n", self.cell_mm, self.airwires);
        for row in &self.rows {
            text.push_str(row);
            text.push('\n');
        }
        for (name, boxes) in [("open_mm", &self.open_mm), ("keepout_mm", &self.keepout_mm)] {
            if !boxes.is_empty() {
                let list: Vec<String> = boxes.iter().map(|[a, b, c, d]| format!("[{a},{b},{c},{d}]")).collect();
                writeln!(text, "{name}: {}", list.join(",")).expect("writing to a String");
            }
        }
        text.truncate(text.trim_end().len());
        text
    }
}

impl Ax<'_> {
    pub fn grid(&self, args: &SpatialArgs) -> Result<Grid, AxError> {
        let board = self.board()?;
        let outline = outline(board);
        let (window, _) = self.window(board, outline.as_ref(), args)?;
        let cell = cell_size(&window);
        let (columns, rows) = (cells_across(window.width().max(1), i64::from(cell)) as usize, cells_across(window.height().max(1), i64::from(cell)) as usize);
        let cell_box = |column: usize, row: usize| Box2I::new(V2::new(window.left() + cell * column as i32, window.top() + cell * row as i32), V2L::new(i64::from(cell) - 1, i64::from(cell) - 1));
        let parts: Vec<Box2I> = board.footprints.iter().filter_map(|footprint| footprint_bbox(board, footprint, false)).filter(|bounds| bounds.intersects(&window)).collect();
        let keepouts: Vec<Box2I> = board
            .zones
            .iter()
            .filter(|zone| zone.is_rule_area && (zone.do_not_allow_tracks || zone.do_not_allow_footprints))
            .map(|zone| zone_bbox(zone))
            .filter(|bounds| bounds.intersects(&window))
            .collect();
        let wires: Vec<(V2, V2, Box2I)> = self.engine.design().connectivity().map(|connectivity| connectivity.unconnected_edges()).unwrap_or_default().into_iter().map(|edge| (edge.source_pos, edge.target_pos, Box2I::by_corners(edge.source_pos, edge.target_pos))).collect();
        let mut drawn = Vec::with_capacity(rows);
        for row in 0..rows {
            let mut line = String::with_capacity(columns);
            for column in 0..columns {
                let here = cell_box(column, row);
                line.push(if parts.iter().any(|part| part.intersects(&here)) {
                    '#'
                } else if keepouts.iter().any(|keepout| keepout.intersects(&here)) {
                    'k'
                } else {
                    match wires.iter().filter(|(from, to, span)| span.intersects(&here) && here.intersects_segment(*from, *to)).count().min(usize::from(MAX_AIRWIRES_SHOWN)) {
                        0 => '.',
                        crossing => char::from(b'0' + crossing as u8),
                    }
                });
            }
            drawn.push(line);
        }
        let taken: Vec<Box2I> = parts.iter().chain(&keepouts).copied().collect();
        let open_mm = open_rectangles(&window, outline.as_ref(), &taken).iter().take(MAX_OPEN).map(rect_mm).collect();
        let keepout_mm = keepouts.iter().take(MAX_KEEPOUTS).map(rect_mm).collect();
        Ok(Grid { box_mm: rect_mm(&window), cell_mm: super::spatial::tenth(super::mm(i64::from(cell))), rows: drawn, airwires: wires.len(), open_mm, keepout_mm })
    }
}
