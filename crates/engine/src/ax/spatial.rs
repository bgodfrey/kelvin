use std::collections::BTreeMap;

use serde::Serialize;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::pcb::board::Board;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::layer::B_CU;

use super::error::AxError;
use super::find::Place;
use super::summary::outline;
use super::{Ax, mm, nm};

const FOCUS_MARGIN_MM: f64 = 8.0;
const MAX_PARTS: usize = 24;
const MAX_PADS_PER_SIDE: usize = 8;
const MAX_CELLS: f64 = 80.0;
const MIN_CELL_MM: f64 = 0.5;
const MIN_OPEN_MM: f64 = 3.0;
const MAX_OPEN: usize = 5;
const UNCONNECTED: &str = "unconnected-(";

#[derive(Debug, Clone, Serialize)]
pub struct Spatial {
    pub window_mm: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_mm: Option<[f64; 4]>,
    pub parts: Vec<PartBox>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub parts_more: bool,
    pub open_mm: Vec<[f64; 4]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PartBox {
    #[serde(rename = "ref")]
    pub reference: String,
    pub at_mm: [f64; 2],
    pub rot: i64,
    pub side: &'static str,
    pub box_mm: [f64; 4],
    pub pads: BTreeMap<&'static str, Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct SpatialArgs {
    pub area: Option<[f64; 4]>,
    pub focus: Option<Place>,
}

pub(super) fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub(super) fn rect_mm(rect: &Box2I) -> [f64; 4] {
    [tenth(mm(rect.left().into())), tenth(mm(rect.top().into())), tenth(mm(rect.right().into())), tenth(mm(rect.bottom().into()))]
}

fn box_of(area: [f64; 4]) -> Box2I {
    Box2I::by_corners(V2::new(nm(area[0].min(area[2])), nm(area[1].min(area[3]))), V2::new(nm(area[0].max(area[2])), nm(area[1].max(area[3]))))
}

fn side_of(part: &Box2I, at: V2) -> &'static str {
    let (dx, dy) = (i64::from(at.x) - i64::from(part.center().x), i64::from(at.y) - i64::from(part.center().y));
    if dx.abs() * part.height().max(1) >= dy.abs() * part.width().max(1) {
        if dx < 0 { "W" } else { "E" }
    } else if dy < 0 {
        "N"
    } else {
        "S"
    }
}

fn gap(part: &Box2I, at: V2) -> i64 {
    let across = |low: i32, high: i32, point: i32| (i64::from(low) - i64::from(point)).max(i64::from(point) - i64::from(high)).max(0);
    let (dx, dy) = (across(part.left(), part.right(), at.x), across(part.top(), part.bottom(), at.y));
    dx * dx + dy * dy
}

fn pads_by_side(board: &Board, footprint: &crate::pcb::footprint::Footprint, bounds: &Box2I) -> BTreeMap<&'static str, Vec<String>> {
    let mut sides: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for pad in &footprint.pads {
        let net = board.net_name(pad.net);
        if pad.number.is_empty() && net.is_empty() {
            continue;
        }
        let row = sides.entry(side_of(bounds, pad.pos)).or_default();
        if row.len() < MAX_PADS_PER_SIDE {
            row.push(match net {
                "" => pad.number.clone(),
                net if net.starts_with(UNCONNECTED) => format!("{}:nc", pad.number),
                net => format!("{}:{net}", pad.number),
            });
        } else if row.len() == MAX_PADS_PER_SIDE {
            row.push("…".to_owned());
        }
    }
    sides
}

pub fn open_rectangles(window: &Box2I, outline: Option<&Box2I>, taken: &[Box2I]) -> Vec<Box2I> {
    let cell = nm(MIN_CELL_MM).max((window.width().max(window.height()) as f64 / MAX_CELLS).ceil() as i32).max(1);
    let (columns, rows) = ((window.width() / i64::from(cell)) as usize, (window.height() / i64::from(cell)) as usize);
    if columns == 0 || rows == 0 {
        return Vec::new();
    }
    let at = |column: usize, row: usize| Box2I::new(V2::new(window.left() + cell * column as i32, window.top() + cell * row as i32), crate::geom::vector2d::V2L::new(i64::from(cell), i64::from(cell)));
    let mut free = vec![vec![true; columns]; rows];
    for (row, cells) in free.iter_mut().enumerate() {
        for (column, free) in cells.iter_mut().enumerate() {
            let here = at(column, row);
            *free = outline.is_none_or(|outline| outline.contains_box(&here)) && !taken.iter().any(|part| part.intersects(&here));
        }
    }
    let minimum = (nm(MIN_OPEN_MM) / cell).max(1) as usize;
    let mut found = Vec::new();
    while found.len() < MAX_OPEN {
        let Some((area, column, row, width, height)) = largest(&free) else { break };
        if width < minimum || height < minimum || area == 0 {
            break;
        }
        for cells in &mut free[row..row + height] {
            cells[column..column + width].fill(false);
        }
        let origin = V2::new(window.left() + cell * column as i32, window.top() + cell * row as i32);
        found.push(Box2I::by_corners(origin, V2::new(origin.x + cell * width as i32, origin.y + cell * height as i32)));
    }
    found
}

fn largest(free: &[Vec<bool>]) -> Option<(usize, usize, usize, usize, usize)> {
    let columns = free.first()?.len();
    let mut heights = vec![0usize; columns];
    let mut best: Option<(usize, usize, usize, usize, usize)> = None;
    for (row, cells) in free.iter().enumerate() {
        for (height, free) in heights.iter_mut().zip(cells) {
            *height = if *free { *height + 1 } else { 0 };
        }
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for column in 0..=columns {
            let height = heights.get(column).copied().unwrap_or(0);
            let mut start = column;
            while let Some(&(left, held)) = stack.last() {
                if held <= height {
                    break;
                }
                stack.pop();
                let width = column - left;
                if width * held > best.map_or(0, |(area, ..)| area) {
                    best = Some((width * held, left, row + 1 - held, width, held));
                }
                start = left;
            }
            stack.push((start, height));
        }
    }
    best
}

impl Ax<'_> {
    pub(super) fn window(&self, board: &Board, outline: Option<&Box2I>, args: &SpatialArgs) -> Result<(Box2I, Option<V2>), AxError> {
        match (&args.area, &args.focus) {
            (Some(area), _) => Ok((box_of(*area), None)),
            (None, Some(place)) => {
                let target = self.place_box(place)?;
                Ok((target.inflated_by(nm(FOCUS_MARGIN_MM)), Some(target.center())))
            }
            (None, None) => {
                let mut all = outline.copied();
                for footprint in &board.footprints {
                    if let Some(bounds) = footprint_bbox(board, footprint, false) {
                        match all.as_mut() {
                            Some(all) => {
                                all.merge(&bounds);
                            }
                            None => all = Some(bounds),
                        }
                    }
                }
                Ok((all.unwrap_or_else(|| Box2I::by_corners(V2::new(0, 0), V2::new(nm(100.0), nm(100.0)))), None))
            }
        }
    }

    pub fn spatial(&self, args: &SpatialArgs) -> Result<Spatial, AxError> {
        let board = self.board()?;
        let outline = outline(board);
        let (window, focus) = self.window(board, outline.as_ref(), args)?;
        let centre = focus.unwrap_or_else(|| window.center());
        let mut in_window: Vec<(i64, usize, Box2I)> = board
            .footprints
            .iter()
            .enumerate()
            .filter_map(|(index, footprint)| footprint_bbox(board, footprint, false).map(|bounds| (index, bounds)))
            .filter(|(_, bounds)| bounds.intersects(&window))
            .map(|(index, bounds)| (gap(&bounds, centre), index, bounds))
            .collect();
        in_window.sort_by_key(|(distance, index, _)| (*distance, *index));
        let taken: Vec<Box2I> = in_window.iter().map(|(_, _, bounds)| *bounds).collect();
        let parts_more = in_window.len() > MAX_PARTS;
        let parts = in_window
            .into_iter()
            .take(MAX_PARTS)
            .map(|(_, index, bounds)| {
                let footprint = &board.footprints[index];
                PartBox {
                    reference: footprint.reference().to_owned(),
                    at_mm: [tenth(mm(footprint.pos.x.into())), tenth(mm(footprint.pos.y.into()))],
                    rot: footprint.orient.degrees().round() as i64,
                    side: if footprint.layer == B_CU { "B" } else { "F" },
                    box_mm: rect_mm(&bounds),
                    pads: pads_by_side(board, footprint, &bounds),
                }
            })
            .collect();
        let open_mm = open_rectangles(&window, outline.as_ref(), &taken).iter().map(rect_mm).collect();
        Ok(Spatial { window_mm: rect_mm(&window), outline_mm: outline.as_ref().map(rect_mm), parts, parts_more, open_mm })
    }
}
