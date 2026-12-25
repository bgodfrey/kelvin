// Port of KiCad 10.0.8 pcbnew/autorouter/ar_autoplacer.cpp. The overlay and the free-area polygons of the overlay are left out: they only draw into a view.

use std::sync::Arc;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::util::ki_round;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::layer::{B_CU, EDGE_CUTS, F_CU, Lset};
use crate::pcb::units::mm_to_iu;
use crate::progress_reporter::ProgressReporter;

use super::ar_matrix::{ArMatrix, AR_SIDE_BOTTOM, AR_SIDE_TOP, CellOp};
use super::pcb_item::move_footprint;

const AR_GAIN: i32 = 16;
const AR_KEEPOUT_MARGIN: i32 = 500;
const AR_OUT_OF_BOARD: i32 = -2;
const AR_OCCUPIED_BY_MODULE: i32 = -1;
const AR_FREE_CELL: i32 = 0;

const CELL_IS_HOLE: u8 = 0x01;
const CELL_IS_MODULE: u8 = 0x02;
const CELL_IS_EDGE: u8 = 0x20;
const CELL_IS_ZONE: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArResult {
    Completed,
    Failure,
    Cancelled,
}

pub struct ArAutoplacer {
    board: Board,
    matrix: ArMatrix,
    connectivity: ConnectivityData,
    pad_clearances: Vec<Vec<i32>>,
    needs_placed: Vec<bool>,
    flags: Vec<usize>,
    cur_position: V2,
    grid_size: i32,
    hooks: AutoplaceHooks,
}

pub struct Placement {
    pub footprint: Kiid,
    pub position: V2,
}

pub type RefreshCallback = Arc<dyn Fn(Option<&Placement>) + Send + Sync>;

#[derive(Clone, Default)]
pub struct AutoplaceHooks {
    pub progress: Option<Arc<ProgressReporter>>,
    pub refresh: Option<RefreshCallback>,
}

impl std::fmt::Debug for AutoplaceHooks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AutoplaceHooks").field("progress", &self.progress).field("refresh", &self.refresh.is_some()).finish()
    }
}

fn pad_refs(board: &Board, footprint: usize) -> impl Iterator<Item = ItemRef> + use<> {
    let count = board.footprints[footprint].pads.len();
    (0..count).map(move |pad| ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 })
}

impl ArAutoplacer {
    pub fn new(board: &Board, pad_clearances: Vec<Vec<i32>>) -> ArAutoplacer {
        let mut board = board.clone();
        let refs: Vec<ItemRef> = (0..board.footprints.len()).flat_map(|footprint| pad_refs(&board, footprint)).collect();
        let connectivity = ConnectivityData::local_build(&mut board, &refs);
        let count = board.footprints.len();
        ArAutoplacer {
            board,
            matrix: ArMatrix::new(),
            connectivity,
            pad_clearances,
            needs_placed: vec![false; count],
            flags: vec![0; count],
            cur_position: V2::default(),
            grid_size: mm_to_iu(1.0),
            hooks: AutoplaceHooks::default(),
        }
    }

    pub fn set_hooks(&mut self, hooks: AutoplaceHooks) {
        self.hooks = hooks;
    }

    fn update_connectivity(&mut self, footprint: usize) {
        for item in pad_refs(&self.board, footprint) {
            self.connectivity.update(&self.board, item);
        }
    }

    fn place_footprint(&mut self, footprint: usize, position: V2) {
        let delta = position - self.board.footprints[footprint].pos;
        move_footprint(&mut self.board.footprints[footprint], delta);
        self.update_connectivity(footprint);
    }

    fn footprint_box(&self, footprint: usize) -> Box2I {
        footprint_bbox(&self.board, &self.board.footprints[footprint], false).unwrap_or_default()
    }

    fn gen_placement_routing_matrix(&mut self) -> bool {
        self.matrix.un_init_routing_matrix();
        let bbox = board_edges_bbox(&self.board);
        if bbox.width() == 0 || bbox.height() == 0 {
            return false;
        }
        let (_, board_shape) = board_polygon_outlines(&self.board, true);
        self.matrix.compute_matrix_size(&bbox);
        let cells = (self.matrix.ncols * self.matrix.nrows) as usize;
        self.matrix.routing_layers_count = 2;
        self.matrix.init_routing_matrix();
        self.fill_matrix(&board_shape);
        let grid = self.matrix.grid_routing;
        for drawing in &self.board.drawings {
            if let Drawing::Shape(shape) = drawing
                && shape.layer != EDGE_CUTS
            {
                self.matrix.trace_pcb_shape(&shape.base, CELL_IS_HOLE | CELL_IS_EDGE, grid, CellOp::Write);
            }
        }
        if !self.matrix.board_side[AR_SIDE_TOP].is_empty() {
            let bottom: Vec<u8> = self.matrix.board_side[AR_SIDE_BOTTOM][..cells].to_vec();
            self.matrix.board_side[AR_SIDE_TOP][..cells].copy_from_slice(&bottom);
        }
        true
    }

    fn fill_matrix(&mut self, board_shape: &crate::geom::shape_poly_set::ShapePolySet) -> bool {
        let step = self.matrix.grid_routing;
        let origin = self.matrix.brd_coord_origin();
        let mut brd_shape = board_shape.clone_drop_triangulation();
        brd_shape.fracture(true);
        let outline = brd_shape.coutline(0);
        let rect = outline.bbox(0);
        let mut success = true;
        let mut refy = rect.y();
        let endy = rect.bottom();
        while refy < endy {
            let idy = (refy - origin.y) / step;
            if idy >= self.matrix.nrows {
                break;
            }
            if idy <= 0 {
                refy += step;
                continue;
            }
            let mut x_coordinates: Vec<i32> = Vec::new();
            for v in 0..outline.point_count() {
                let seg_start_x = outline.cpoint(v).x;
                let seg_start_y = outline.cpoint(v).y;
                let mut seg_end_x = outline.cpoint(v + 1).x;
                let mut seg_end_y = outline.cpoint(v + 1).y;
                if seg_start_y > refy && seg_end_y > refy {
                    continue;
                }
                if seg_start_y <= refy && seg_end_y <= refy {
                    continue;
                }
                seg_end_x -= seg_start_x;
                seg_end_y -= seg_start_y;
                let newrefy = f64::from(refy - seg_start_y);
                if seg_end_y == 0 {
                    continue;
                }
                let inv_slope = f64::from(seg_end_x) / f64::from(seg_end_y);
                let intersec_x = newrefy * inv_slope;
                x_coordinates.push(intersec_x as i32 + seg_start_x);
            }
            x_coordinates.sort_unstable();
            if x_coordinates.len() & 1 != 0 {
                success = false;
                break;
            }
            let mut ii = 0;
            while ii + 1 < x_coordinates.len() {
                let seg_start_x = x_coordinates[ii] - origin.x;
                let seg_end_x = x_coordinates[ii + 1] - origin.x;
                let mut idx = seg_start_x / step;
                while idx < self.matrix.ncols {
                    if idx * step > seg_end_x {
                        break;
                    }
                    if idx * step >= seg_start_x {
                        self.matrix.set_cell(idy, idx, AR_SIDE_BOTTOM, CELL_IS_ZONE);
                    }
                    idx += 1;
                }
                ii += 2;
            }
            refy += step;
        }
        success
    }

    fn layer_mask(&self, footprint: usize) -> Lset {
        let layer = self.board.footprints[footprint].layer;
        let mut mask = Lset::EMPTY;
        if layer == F_CU {
            mask.set(F_CU);
        }
        if layer == B_CU {
            mask.set(B_CU);
        }
        mask
    }

    fn gen_module_on_routing_matrix(&mut self, footprint: usize) {
        let grid = self.matrix.grid_routing;
        let mut bbox = self.footprint_box(footprint);
        bbox.inflate_by(grid / 2);
        let brd = self.matrix.brd_box;
        let clamp_x = |value: i32| brd.x().max(value.min(brd.right()));
        let clamp_y = |value: i32| brd.y().max(value.min(brd.bottom()));
        let (ox, fx) = (clamp_x(bbox.x()), clamp_x(bbox.right()));
        let (oy, fy) = (clamp_y(bbox.y()), clamp_y(bbox.bottom()));
        let mask = self.layer_mask(footprint);
        self.matrix.trace_filled_rectangle(ox, oy, fx, fy, mask, CELL_IS_MODULE, CellOp::Or);
        for (index, pad) in self.board.footprints[footprint].pads.iter().enumerate() {
            let margin = grid / 2 + self.pad_clearances[footprint][index];
            self.matrix.place_pad(pad, CELL_IS_MODULE, margin, CellOp::Or);
        }
        let margin = ki_round(f64::from((grid * self.board.footprints[footprint].pads.len() as i32) / AR_GAIN));
        self.matrix.create_keep_out_rectangle(ox, oy, fx, fy, margin, AR_KEEPOUT_MARGIN, mask);
    }

    fn test_rectangle(&self, rect: &Box2I, side: usize) -> i32 {
        let mut rect = *rect;
        rect.inflate_by(self.matrix.grid_routing / 2);
        let origin = self.matrix.brd_box.origin();
        let (row_min, row_max, col_min, col_max) = self.matrix.cells_inside(rect.origin() - origin, rect.end() - origin);
        for row in row_min..=row_max {
            for col in col_min..=col_max {
                let data = self.matrix.get_cell(row, col, side);
                if data & CELL_IS_ZONE == 0 {
                    return AR_OUT_OF_BOARD;
                }
                if data & CELL_IS_MODULE != 0 {
                    return AR_OCCUPIED_BY_MODULE;
                }
            }
        }
        AR_FREE_CELL
    }

    fn calculate_keep_out_area(&self, rect: &Box2I, side: usize) -> u32 {
        let origin = self.matrix.brd_box.origin();
        let (row_min, row_max, col_min, col_max) = self.matrix.cells_inside(rect.origin() - origin, rect.end() - origin);
        let mut cost: u32 = 0;
        for row in row_min..=row_max {
            for col in col_min..=col_max {
                cost = cost.wrapping_add(self.matrix.get_dist(row, col, side) as u32);
            }
        }
        cost
    }

    fn test_footprint_on_board(&self, footprint: usize, bbox: &Box2I, test_other_side: bool, offset: V2) -> i32 {
        let (side, other_side) = if self.board.footprints[footprint].layer == B_CU { (AR_SIDE_BOTTOM, AR_SIDE_TOP) } else { (AR_SIDE_TOP, AR_SIDE_BOTTOM) };
        let mut moved = *bbox;
        moved.move_by(-offset);
        let diagnosis = self.test_rectangle(&moved, side);
        if diagnosis != AR_FREE_CELL {
            return diagnosis;
        }
        if test_other_side {
            let diagnosis = self.test_rectangle(&moved, other_side);
            if diagnosis != AR_FREE_CELL {
                return diagnosis;
            }
        }
        let margin = ki_round(f64::from((self.matrix.grid_routing * self.board.footprints[footprint].pads.len() as i32) / AR_GAIN));
        moved.inflate_by(margin);
        self.calculate_keep_out_area(&moved, side) as i32
    }

    fn get_optimal_fp_placement(&mut self, footprint: usize) -> bool {
        let grid = self.matrix.grid_routing;
        let mut error = true;
        let mut last_pos_ok = self.matrix.brd_box.origin();
        let fp_pos = self.board.footprints[footprint].pos;
        let mut fp_bbox = self.footprint_box(footprint);
        let current_bbox = fp_bbox;
        fp_bbox.move_by(-fp_pos);
        let fp_bbox_org = fp_bbox.origin();
        let xylimit = self.matrix.brd_box.end() - fp_bbox.end();
        let mut initial_pos = self.matrix.brd_box.origin() - fp_bbox_org;
        initial_pos.x -= initial_pos.x % grid;
        initial_pos.y -= initial_pos.y % grid;
        self.cur_position = initial_pos;
        let mut test_other_side = false;
        if self.matrix.routing_layers_count > 1 {
            let other = if self.board.footprints[footprint].layer == B_CU { F_CU } else { B_CU };
            test_other_side = self.board.footprints[footprint].pads.iter().any(|pad| pad.padstack.layer_set.contains(other));
        }
        let mut min_cost = -1.0_f64;
        while self.cur_position.x < xylimit.x {
            self.cur_position.y = initial_pos.y;
            while self.cur_position.y < xylimit.y {
                let fp_offset = fp_pos - self.cur_position;
                let keep_out_cost = self.test_footprint_on_board(footprint, &current_bbox, test_other_side, fp_offset);
                if keep_out_cost >= 0 {
                    error = false;
                    let curr_cost = self.compute_placement_ratsnest_cost(footprint, fp_offset);
                    let score = curr_cost + f64::from(keep_out_cost);
                    if min_cost >= score || min_cost < 0.0 {
                        last_pos_ok = self.cur_position;
                        min_cost = score;
                    }
                }
                self.cur_position.y += grid;
            }
            self.cur_position.x += grid;
        }
        self.cur_position = last_pos_ok;
        error
    }

    fn nearest_pad(&self, reference: usize, reference_pad: usize, offset: V2) -> Option<V2> {
        let pad = &self.board.footprints[reference].pads[reference_pad];
        let mut nearest: Option<V2> = None;
        let mut nearest_dist = i64::MAX;
        for (index, footprint) in self.board.footprints.iter().enumerate() {
            if index == reference || !self.matrix.brd_box.contains(footprint.pos) {
                continue;
            }
            for other in &footprint.pads {
                if other.net != pad.net || other.net <= 0 {
                    continue;
                }
                let dist = i64::from((pad.pos - offset - other.pos).euclidean_norm());
                if dist < nearest_dist {
                    nearest_dist = dist;
                    nearest = Some(other.pos);
                }
            }
        }
        nearest
    }

    fn compute_placement_ratsnest_cost(&self, footprint: usize, offset: V2) -> f64 {
        let mut cost = 0.0;
        for (index, pad) in self.board.footprints[footprint].pads.iter().enumerate() {
            let Some(end) = self.nearest_pad(footprint, index, offset) else { continue };
            let start = pad.pos - offset;
            let mut dx = (end.x - start.x).abs();
            let mut dy = (end.y - start.y).abs();
            if dx < dy {
                std::mem::swap(&mut dx, &mut dy);
            }
            cost += f64::from(dx).hypot(f64::from(dy) * 2.0);
        }
        cost
    }

    fn area(&self, footprint: usize) -> f64 {
        let bbox = self.footprint_box(footprint);
        (bbox.width() as f64).abs() * (bbox.height() as f64).abs()
    }

    fn pick_footprint(&mut self) -> Option<usize> {
        let mut list: Vec<usize> = (0..self.board.footprints.len()).collect();
        let complexity: Vec<f64> = list.iter().map(|&footprint| self.area(footprint) * self.board.footprints[footprint].pads.len() as f64).collect();
        list.sort_by(|&a, &b| complexity[b].partial_cmp(&complexity[a]).unwrap_or(std::cmp::Ordering::Equal));
        for &footprint in &list {
            self.flags[footprint] = 0;
            if !self.needs_placed[footprint] {
                continue;
            }
            self.update_connectivity(footprint);
        }
        self.connectivity.recalculate_ratsnest(&mut self.board);
        for &footprint in &list {
            self.flags[footprint] = self.connectivity.ratsnest_for_component_external(&self.board, footprint).len();
        }
        let weight: Vec<f64> = (0..self.board.footprints.len()).map(|footprint| self.area(footprint) * self.flags[footprint] as f64).collect();
        list.sort_by(|&a, &b| weight[b].partial_cmp(&weight[a]).unwrap_or(std::cmp::Ordering::Equal));
        let mut best = None;
        let mut alternative = None;
        for &footprint in &list {
            if !self.needs_placed[footprint] {
                continue;
            }
            alternative = Some(footprint);
            if self.flags[footprint] == 0 {
                continue;
            }
            best = Some(footprint);
            break;
        }
        best.or(alternative)
    }

    pub fn autoplace_footprints(&mut self, footprints: &[Kiid]) -> (ArResult, Vec<Placement>) {
        self.matrix.grid_routing = self.grid_size;
        if self.matrix.grid_routing < mm_to_iu(0.25) {
            self.matrix.grid_routing = mm_to_iu(0.25);
        }
        if !self.gen_placement_routing_matrix() {
            return (ArResult::Failure, Vec::new());
        }
        self.needs_placed.iter_mut().for_each(|flag| *flag = false);
        for id in footprints {
            if let Some(index) = self.board.footprints.iter().position(|footprint| footprint.uuid == *id) {
                self.needs_placed[index] = true;
            }
        }
        for footprint in 0..self.board.footprints.len() {
            if !self.needs_placed[footprint] {
                self.gen_module_on_routing_matrix(footprint);
            }
        }
        let placed_count = self.needs_placed.iter().filter(|flag| **flag).count();
        if let Some(reporter) = &self.hooks.progress {
            reporter.report("Autoplacing components…");
        }
        let mut placements = Vec::new();
        let mut cancelled = false;
        if let Some(refresh) = &self.hooks.refresh {
            refresh(None);
        }
        while let Some(footprint) = self.pick_footprint() {
            if let Some(reporter) = &self.hooks.progress {
                reporter.report(&format!("Autoplacing {}", self.board.footprints[footprint].reference()));
            }
            self.get_optimal_fp_placement(footprint);
            let position = self.cur_position;
            self.place_footprint(footprint, position);
            self.gen_module_on_routing_matrix(footprint);
            self.needs_placed[footprint] = false;
            placements.push(Placement { footprint: self.board.footprints[footprint].uuid, position });
            if let Some(refresh) = &self.hooks.refresh {
                refresh(placements.last());
            }
            if let Some(reporter) = &self.hooks.progress {
                reporter.set_current_progress(placements.len() as f64 / placed_count as f64);
                if !reporter.keep_refreshing() {
                    cancelled = true;
                    break;
                }
            }
        }
        self.matrix.un_init_routing_matrix();
        (if cancelled { ArResult::Cancelled } else { ArResult::Completed }, placements)
    }
}
