// Port of KiCad 10.0.8 pcbnew/autorouter/ar_matrix.cpp.

use crate::geom::box2::Box2I;
use crate::geom::eda_angle::{ANGLE_90, ANGLE_270, ANGLE_360, EdaAngle};
use crate::geom::trigo::{rotate_point, rotate_point_around};
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::layer::{B_CU, F_CU, Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{EdaShape, ShapeType};

pub const AR_SIDE_TOP: usize = 0;
pub const AR_SIDE_BOTTOM: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellOp {
    Write,
    Or,
}

#[derive(Debug, Default)]
pub struct ArMatrix {
    pub board_side: [Vec<u8>; 2],
    pub dist_side: [Vec<i32>; 2],
    pub routing_layers_count: i32,
    pub grid_routing: i32,
    pub brd_box: Box2I,
    pub nrows: i32,
    pub ncols: i32,
    op: Option<CellOp>,
}

impl ArMatrix {
    pub fn new() -> ArMatrix {
        ArMatrix { routing_layers_count: 1, ..ArMatrix::default() }
    }

    pub fn brd_coord_origin(&self) -> V2 {
        self.brd_box.origin()
    }

    pub fn compute_matrix_size(&mut self, bounding_box: &Box2I) -> bool {
        let grid = self.grid_routing;
        self.brd_box = *bounding_box;
        self.brd_box.set_x(self.brd_box.x() - (self.brd_box.x() % grid));
        self.brd_box.set_y(self.brd_box.y() - (self.brd_box.y() % grid));
        let mut end = self.brd_box.end();
        end.x -= end.x % grid;
        end.x += grid;
        end.y -= end.y % grid;
        end.y += grid;
        self.brd_box.set_end(end);
        self.nrows = ki_round((self.brd_box.height() / i64::from(grid)) as f64);
        self.ncols = ki_round((self.brd_box.width() / i64::from(grid)) as f64);
        self.ncols += 1;
        self.nrows += 1;
        true
    }

    pub fn init_routing_matrix(&mut self) -> i32 {
        if self.nrows <= 0 || self.ncols <= 0 {
            return 0;
        }
        let cells = ((self.nrows + 1) * (self.ncols + 1)) as usize;
        let mut side = AR_SIDE_BOTTOM;
        for _ in 0..self.routing_layers_count {
            self.board_side[side] = vec![0; cells];
            self.dist_side[side] = vec![0; cells];
            side = AR_SIDE_TOP;
        }
        0
    }

    pub fn un_init_routing_matrix(&mut self) {
        for side in 0..2 {
            self.board_side[side] = Vec::new();
            self.dist_side[side] = Vec::new();
        }
        self.nrows = 0;
        self.ncols = 0;
    }

    pub fn set_cell_operation(&mut self, op: CellOp) {
        self.op = Some(op);
    }

    fn index(&self, row: i32, col: i32) -> usize {
        (row * self.ncols + col) as usize
    }

    pub fn get_cell(&self, row: i32, col: i32, side: usize) -> u8 {
        self.board_side[side][self.index(row, col)]
    }

    pub fn set_cell(&mut self, row: i32, col: i32, side: usize, cell: u8) {
        let index = self.index(row, col);
        self.board_side[side][index] = cell;
    }

    pub fn write_cell(&mut self, row: i32, col: i32, side: usize, cell: u8) {
        let index = self.index(row, col);
        let slot = &mut self.board_side[side][index];
        match self.op.unwrap_or(CellOp::Write) {
            CellOp::Write => *slot = cell,
            CellOp::Or => *slot |= cell,
        }
    }

    pub fn get_dist(&self, row: i32, col: i32, side: usize) -> i32 {
        self.dist_side[side][self.index(row, col)]
    }

    pub fn set_dist(&mut self, row: i32, col: i32, side: usize, value: i32) {
        let index = self.index(row, col);
        self.dist_side[side][index] = value;
    }

    fn op_cell(&mut self, layer: PcbLayerId, row: i32, col: i32, color: u8) {
        if layer == UNDEFINED_LAYER || layer == B_CU {
            self.write_cell(row, col, AR_SIDE_BOTTOM, color);
        }
        if self.routing_layers_count > 1 && (layer == UNDEFINED_LAYER || layer == F_CU) {
            self.write_cell(row, col, AR_SIDE_TOP, color);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_segment_qcq(&mut self, mut ux0: i32, mut uy0: i32, mut ux1: i32, mut uy1: i32, lg: i32, layer: PcbLayerId, color: u8, op: CellOp) {
        self.set_cell_operation(op);
        if ux1 < ux0 {
            std::mem::swap(&mut ux1, &mut ux0);
            std::mem::swap(&mut uy1, &mut uy0);
        }
        let inc: i64 = if uy1 < uy0 { -1 } else { 1 };
        let grid = self.grid_routing;
        let demi_pas = i64::from(grid / 2);
        let mut col_min = (ux0 - lg) / grid;
        if col_min < 0 {
            col_min = 0;
        }
        let mut col_max = ((i64::from(ux1) + i64::from(lg) + demi_pas) / i64::from(grid)) as i32;
        if col_max > self.ncols - 1 {
            col_max = self.ncols - 1;
        }
        let mut row_min = ((if inc > 0 { uy0 } else { uy1 }) - lg) / grid;
        let mut row_max = ((i64::from(if inc > 0 { uy1 } else { uy0 }) + i64::from(lg) + demi_pas) / i64::from(grid)) as i32;
        row_min = 0.max(row_min.min(self.nrows - 1));
        row_max = 0.max(row_max.min(self.nrows - 1));
        let mut dx = ux1 - ux0;
        let dy = uy1 - uy0;
        let angle = EdaAngle::from_vector(V2::new(dx, dy));
        let mut rotated = V2::new(dx, dy);
        rotate_point(&mut rotated, angle);
        dx = rotated.x;
        for col in col_min..=col_max {
            let cxr = i64::from(col) * i64::from(grid) - i64::from(ux0);
            for row in row_min..=row_max {
                let cy = (i64::from(row) * i64::from(grid) - i64::from(uy0)) as i32;
                let cx = cxr as i32;
                let mut point = V2::new(cx, cy);
                rotate_point(&mut point, angle);
                let (cx, cy) = (point.x, point.y);
                if cy.abs() > lg {
                } else if cx >= 0 && cx <= dx {
                    self.op_cell(layer, row, col, color);
                } else if cx < 0 && cx >= -lg {
                    if i64::from(cx) * i64::from(cx) + i64::from(cy) * i64::from(cy) <= i64::from(lg) * i64::from(lg) {
                        self.op_cell(layer, row, col, color);
                    }
                } else if cx > dx && cx <= dx + lg && i64::from(cx - dx) * i64::from(cx - dx) + i64::from(cy) * i64::from(cy) <= i64::from(lg) * i64::from(lg) {
                    self.op_cell(layer, row, col, color);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_circle(&mut self, ux0: i32, uy0: i32, ux1: i32, uy1: i32, lg: i32, layer: PcbLayerId, color: u8, op: CellOp) {
        let radius = ki_round(V2::new(ux0, uy0).distance(V2::new(ux1, uy1)));
        let mut x0 = radius;
        let mut y0 = 0;
        let lg = lg.max(1);
        let mut nb_segm = (2 * radius) / lg;
        nb_segm = 5.max(nb_segm.min(100));
        for ii in 1..nb_segm {
            let angle = (ANGLE_360 * f64::from(ii)) / f64::from(nb_segm);
            let x1 = ki_round(f64::from(radius) * angle.cos());
            let y1 = ki_round(f64::from(radius) * angle.sin());
            self.draw_segment_qcq(x0 + ux0, y0 + uy0, x1 + ux0, y1 + uy0, lg, layer, color, op);
            x0 = x1;
            y0 = y1;
        }
        self.draw_segment_qcq(x0 + ux0, y0 + uy0, ux0 + radius, uy0, lg, layer, color, op);
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_filled_circle(&mut self, cx: i32, cy: i32, radius: i32, layers: Lset, color: u8, op: CellOp) {
        if !layers.contains(B_CU) && !(layers.contains(F_CU) && self.routing_layers_count > 1) {
            return;
        }
        self.set_cell_operation(op);
        let cx = cx - self.brd_coord_origin().x;
        let cy = cy - self.brd_coord_origin().y;
        let grid = self.grid_routing;
        let mut distmin = radius;
        let (ux0, uy0, ux1, uy1) = (cx - radius, cy - radius, cx + radius, cy + radius);
        let mut row_max = uy1 / grid;
        let mut col_max = ux1 / grid;
        let mut row_min = uy0 / grid;
        let mut col_min = ux0 / grid;
        row_min = row_min.max(0);
        row_max = row_max.min(self.nrows - 1);
        col_min = col_min.max(0);
        col_max = col_max.min(self.ncols - 1);
        if row_min > row_max {
            row_max = row_min;
        }
        if col_min > col_max {
            col_max = col_min;
        }
        let mut fdistmin = f64::from(distmin) * f64::from(distmin);
        let mut written = false;
        for pass in 0..2 {
            if pass == 1 {
                if written {
                    return;
                }
                distmin = grid / 2 + 1;
                fdistmin = (f64::from(distmin) * f64::from(distmin)) * 2.0;
            }
            for row in row_min..=row_max {
                let mut fdisty = f64::from(cy) - f64::from(row * grid);
                fdisty *= fdisty;
                for col in col_min..=col_max {
                    let mut fdistx = f64::from(cx) - f64::from(col * grid);
                    fdistx *= fdistx;
                    if fdistmin <= fdistx + fdisty {
                        continue;
                    }
                    self.write_layers(row, col, layers, color);
                    written = true;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_arc(&mut self, ux0: i32, uy0: i32, ux1: i32, uy1: i32, arc_angle: EdaAngle, lg: i32, layer: PcbLayerId, color: u8, op: CellOp) {
        let radius = ki_round(V2::new(ux0, uy0).distance(V2::new(ux1, uy1)));
        let mut x0 = ux1 - ux0;
        let mut y0 = uy1 - uy0;
        let start_angle = EdaAngle::from_vector(V2::new(ux1, uy1) - V2::new(ux0, uy0));
        let lg = lg.max(1);
        let mut nb_segm = (2 * radius) / lg;
        nb_segm = ki_round(f64::from(nb_segm) * arc_angle.as_degrees().abs() / 360.0);
        nb_segm = 5.max(nb_segm.min(100));
        for ii in 1..=nb_segm {
            let mut angle = arc_angle * f64::from(ii) / f64::from(nb_segm);
            angle += start_angle;
            angle.normalize();
            let x1 = ki_round(f64::from(radius) * angle.cos());
            let y1 = ki_round(f64::from(radius) * angle.cos());
            self.draw_segment_qcq(x0 + ux0, y0 + uy0, x1 + ux0, y1 + uy0, lg, layer, color, op);
            x0 = x1;
            y0 = y1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn trace_filled_rectangle_rotated(&mut self, ux0: i32, uy0: i32, ux1: i32, uy1: i32, angle: EdaAngle, layers: Lset, color: u8, op: CellOp) {
        if !layers.contains(B_CU) && !(layers.contains(F_CU) && self.routing_layers_count > 1) {
            return;
        }
        self.set_cell_operation(op);
        let origin = self.brd_coord_origin();
        let (ux0, uy0, ux1, uy1) = (ux0 - origin.x, uy0 - origin.y, ux1 - origin.x, uy1 - origin.y);
        let grid = self.grid_routing;
        let centre = V2::new((ux0 + ux1) / 2, (uy0 + uy1) / 2);
        let radius = ki_round(V2::new(ux0, uy0).distance(centre));
        let mut row_max = (centre.y + radius) / grid;
        let mut col_max = (centre.x + radius) / grid;
        let mut row_min = (centre.y - radius) / grid;
        if uy0 > row_min * grid {
            row_min += 1;
        }
        let mut col_min = (centre.x - radius) / grid;
        if ux0 > col_min * grid {
            col_min += 1;
        }
        row_min = row_min.max(0);
        row_max = row_max.min(self.nrows - 1);
        col_min = col_min.max(0);
        col_max = col_max.min(self.ncols - 1);
        for row in row_min..=row_max {
            for col in col_min..=col_max {
                let mut point = V2::new(col * grid, row * grid);
                rotate_point_around(&mut point, centre, -angle);
                let (rotcol, rotrow) = (point.x, point.y);
                if rotrow <= uy0 || rotrow >= uy1 || rotcol <= ux0 || rotcol >= ux1 {
                    continue;
                }
                self.write_layers(row, col, layers, color);
            }
        }
    }

    pub(super) fn cells_inside(&self, start: V2, end: V2) -> (i32, i32, i32, i32) {
        let grid = self.grid_routing;
        let first = |from: i32| if from > from / grid * grid { from / grid + 1 } else { from / grid };
        (first(start.y).max(0), (end.y / grid).min(self.nrows - 1), first(start.x).max(0), (end.x / grid).min(self.ncols - 1))
    }

    fn write_layers(&mut self, row: i32, col: i32, layers: Lset, color: u8) {
        if layers.contains(B_CU) {
            self.write_cell(row, col, AR_SIDE_BOTTOM, color);
        }
        if layers.contains(F_CU) && self.routing_layers_count > 1 {
            self.write_cell(row, col, AR_SIDE_TOP, color);
        }
    }

    pub fn trace_filled_rectangle(&mut self, ux0: i32, uy0: i32, ux1: i32, uy1: i32, layers: Lset, color: u8, op: CellOp) {
        if !layers.contains(B_CU) && !(layers.contains(F_CU) && self.routing_layers_count > 1) {
            return;
        }
        self.set_cell_operation(op);
        let origin = self.brd_coord_origin();
        let (ux0, uy0, ux1, uy1) = (ux0 - origin.x, uy0 - origin.y, ux1 - origin.x, uy1 - origin.y);
        let (row_min, row_max, col_min, col_max) = self.cells_inside(V2::new(ux0, uy0), V2::new(ux1, uy1));
        for row in row_min..=row_max {
            for col in col_min..=col_max {
                self.write_layers(row, col, layers, color);
            }
        }
    }

    pub fn trace_pcb_shape(&mut self, shape: &EdaShape, color: u8, margin: i32, op: CellOp) {
        let half_width = shape.width() / 2 + margin;
        let layer = UNDEFINED_LAYER;
        let origin = self.brd_coord_origin();
        match shape.shape {
            ShapeType::Circle | ShapeType::Segment => {
                let (ux0, uy0) = (shape.start.x - origin.x, shape.start.y - origin.y);
                let (ux1, uy1) = (shape.end.x - origin.x, shape.end.y - origin.y);
                if shape.shape == ShapeType::Circle {
                    self.trace_circle(ux0, uy0, ux1, uy1, half_width, layer, color, op);
                } else {
                    self.draw_segment_qcq(ux0, uy0, ux1, uy1, half_width, layer, color, op);
                }
            }
            ShapeType::Arc => {
                let (ux0, uy0) = (shape.arc_center.x - origin.x, shape.arc_center.y - origin.y);
                let (ux1, uy1) = (shape.start.x - origin.x, shape.start.y - origin.y);
                self.trace_arc(ux0, uy0, ux1, uy1, geom_angle(shape.arc_angle()), half_width, layer, color, op);
            }
            _ => {}
        }
    }

    pub fn create_keep_out_rectangle(&mut self, ux0: i32, uy0: i32, ux1: i32, uy1: i32, margin: i32, keep_out: i32, layers: Lset) {
        if !layers.contains(B_CU) && !(layers.contains(F_CU) && self.routing_layers_count > 1) {
            return;
        }
        let (bx, by) = (self.brd_box.x(), self.brd_box.y());
        let (mut ux0, mut uy0, mut ux1, mut uy1) = (ux0 - bx, uy0 - by, ux1 - bx, uy1 - by);
        ux0 -= margin;
        ux1 += margin;
        uy0 -= margin;
        uy1 += margin;
        let grid = self.grid_routing;
        let cell_margin = 1.max(margin / grid);
        let (row_min, row_max, col_min, col_max) = self.cells_inside(V2::new(ux0, uy0), V2::new(ux1, uy1));
        for row in row_min..=row_max {
            let mut lgain = 256;
            if row < cell_margin {
                lgain = (256 * row) / cell_margin;
            } else if row > row_max - cell_margin {
                lgain = (256 * (row_max - row)) / cell_margin;
            }
            for col in col_min..=col_max {
                let mut cgain = 256;
                let mut local_keep_out = keep_out;
                if col < cell_margin {
                    cgain = (256 * col) / cell_margin;
                } else if col > col_max - cell_margin {
                    cgain = (256 * (col_max - col)) / cell_margin;
                }
                cgain = (cgain * lgain) / 256;
                if cgain != 256 {
                    local_keep_out = (local_keep_out * cgain) / 256;
                }
                if layers.contains(B_CU) {
                    let data = self.get_dist(row, col, AR_SIDE_BOTTOM) + local_keep_out;
                    self.set_dist(row, col, AR_SIDE_BOTTOM, data);
                }
                if layers.contains(F_CU) && self.routing_layers_count > 1 {
                    let data = self.get_dist(row, col, AR_SIDE_TOP).max(local_keep_out);
                    self.set_dist(row, col, AR_SIDE_TOP, data);
                }
            }
        }
    }

    pub fn place_pad(&mut self, pad: &Pad, color: u8, margin: i32, op: CellOp) {
        if pad.padstack.layer_set.contains(B_CU) {
            self.trace_pad(pad, B_CU, color, margin, op);
        }
        if pad.padstack.layer_set.contains(F_CU) && self.routing_layers_count > 1 {
            self.trace_pad(pad, F_CU, color, margin, op);
        }
    }

    fn trace_pad(&mut self, pad: &Pad, output_layer: PcbLayerId, color: u8, margin: i32, op: CellOp) {
        let effective = pad.padstack.effective_layer_for(output_layer);
        let shape_pos = pad.shape_pos(effective);
        let size = pad.size(effective);
        let mut x = size.x / 2 + margin;
        let mut y = size.y / 2 + margin;
        let layers = Lset::of(&[output_layer]);
        if pad.shape(effective) == PadShape::Circle {
            self.trace_filled_circle(shape_pos.x, shape_pos.y, x, layers, color, op);
            return;
        }
        if pad.shape(effective) == PadShape::Trapezoid {
            let delta = pad.padstack.copper_layer(effective).shape.trapezoid_delta_size;
            x += delta.y.abs() / 2;
            y += delta.x.abs() / 2;
        }
        let orientation = geom_angle(pad.padstack.orientation);
        if orientation.is_cardinal() {
            if orientation == ANGLE_90 || orientation == ANGLE_270 {
                std::mem::swap(&mut x, &mut y);
            }
            self.trace_filled_rectangle(shape_pos.x - x, shape_pos.y - y, shape_pos.x + x, shape_pos.y + y, layers, color, op);
        } else {
            self.trace_filled_rectangle_rotated(shape_pos.x - x, shape_pos.y - y, shape_pos.x + x, shape_pos.y + y, orientation, layers, color, op);
        }
    }
}
