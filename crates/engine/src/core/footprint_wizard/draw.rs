// Port of KiCad 10.0.8 pcbnew/python/plugins/FootprintWizardBase.py FootprintWizardDrawingAids: the drawing context of
// a wizard with its transform stack and the drawing functions that the wizards use.

use crate::geom::V2;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{F_FAB, F_SILKS, PcbLayerId};
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::text::{FieldId, Text};
use crate::pcb::trigo::EdaAngle;

pub(super) type Matrix = [f64; 6];

pub(super) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
pub(super) const DEFAULT_LINE_THICKNESS: f64 = 150_000.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Flip {
    None,
    X,
    Y,
    Both,
}

pub struct Draw {
    pub(super) footprint: Footprint,
    layer: PcbLayerId,
    line_thickness: f64,
    transforms: Vec<Matrix>,
    transform: Matrix,
    pub(super) error: Option<String>,
}

fn compose(matrices: &[Matrix]) -> Matrix {
    let mut x = IDENTITY;
    for mat in matrices {
        x = [
            x[0] * mat[0] + x[1] * mat[3],
            x[0] * mat[1] + x[1] * mat[4],
            x[0] * mat[2] + x[1] * mat[5] + x[2],
            x[3] * mat[0] + x[4] * mat[3],
            x[3] * mat[1] + x[4] * mat[4],
            x[3] * mat[2] + x[4] * mat[5] + x[5],
        ];
    }
    x
}

impl Draw {
    pub(super) fn new(footprint: Footprint) -> Draw {
        Draw { footprint, layer: F_SILKS, line_thickness: DEFAULT_LINE_THICKNESS, transforms: Vec::new(), transform: IDENTITY, error: None }
    }

    fn push_transform(&mut self, mat: Matrix) {
        self.transforms.push(mat);
        self.transform = compose(&self.transforms);
    }

    pub(super) fn pop_transform(&mut self, count: usize) {
        for _ in 0..count {
            self.transforms.pop().expect("a pop follows a push");
        }
        self.transform = compose(&self.transforms);
    }

    pub(super) fn transform_translate(&mut self, x: f64, y: f64, push: bool) -> Matrix {
        let mat = [1.0, 0.0, x, 0.0, 1.0, y];
        if push {
            self.push_transform(mat);
        }
        mat
    }

    fn flip_origin_matrix(flip: Flip) -> Matrix {
        match flip {
            Flip::X => [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            Flip::Y => [1.0, 0.0, 0.0, 0.0, -1.0, 0.0],
            Flip::Both => [-1.0, 0.0, 0.0, 0.0, -1.0, 0.0],
            Flip::None => IDENTITY,
        }
    }

    pub(super) fn transform_flip_origin(&mut self, flip: Flip, push: bool) -> Matrix {
        let mat = Draw::flip_origin_matrix(flip);
        if push {
            self.push_transform(mat);
        }
        mat
    }

    pub(super) fn transform_flip(&mut self, x: f64, y: f64, flip: Flip, push: bool) -> Matrix {
        let mats = [self.transform_translate(x, y, false), self.transform_flip_origin(flip, false), self.transform_translate(-x, -y, false)];
        let mat = compose(&mats);
        if push {
            self.push_transform(mat);
        }
        mat
    }

    fn rotation_origin_matrix(rot: f64) -> Matrix {
        let rads = rot * std::f64::consts::PI / 180.0;
        [rads.cos(), -rads.sin(), 0.0, rads.sin(), rads.cos(), 0.0]
    }

    pub(super) fn transform_rotation(&mut self, x: f64, y: f64, rot: f64, push: bool) -> Matrix {
        let mats = [self.transform_translate(x, y, false), Draw::rotation_origin_matrix(rot), self.transform_translate(-x, -y, false)];
        let mat = compose(&mats);
        if push {
            self.push_transform(mat);
        }
        mat
    }

    pub(super) fn transform_point(&self, x: f64, y: f64) -> V2 {
        let mat = self.transform;
        V2::new((x * mat[0] + y * mat[1] + mat[2]) as i32, (x * mat[3] + y * mat[4] + mat[5]) as i32)
    }

    pub(super) fn set_line_thickness(&mut self, thickness: f64) {
        self.line_thickness = thickness;
    }

    pub(super) fn line_thickness(&self) -> f64 {
        self.line_thickness
    }

    pub(super) fn set_layer(&mut self, layer: PcbLayerId) {
        self.layer = layer;
    }

    fn add_shape(&mut self, shape: ShapeType, width: f64, start: V2, end: V2) {
        let mut item = Shape::new(shape);
        item.base.stroke.width = width as i32;
        item.set_layer(self.layer);
        item.base.start = start;
        item.base.end = end;
        self.footprint.drawings.push(Drawing::Shape(item));
    }

    pub(super) fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) {
        let (start, end) = (self.transform_point(x1, y1), self.transform_point(x2, y2));
        self.add_shape(ShapeType::Segment, self.line_thickness, start, end);
    }

    pub(super) fn circle(&mut self, x: f64, y: f64, r: f64, filled: bool) {
        let start = self.transform_point(x, y);
        let (width, end) = if filled { (r, self.transform_point(x, y + r / 2.0)) } else { (self.line_thickness, self.transform_point(x, y + r)) };
        self.add_shape(ShapeType::Circle, width, start, end);
    }

    pub(super) fn arc(&mut self, cx: f64, cy: f64, sx: f64, sy: f64, angle_degrees: f64) {
        let mut item = Shape::new(ShapeType::Arc);
        item.base.stroke.width = self.line_thickness as i32;
        let center = self.transform_point(cx, cy);
        let start = self.transform_point(sx, sy);
        item.set_layer(self.layer);
        let cmp = |value: f64| value.partial_cmp(&0.0).map_or(0, |order| order as i32);
        let angle = if cmp(self.transform[0]) != cmp(self.transform[4]) { -angle_degrees } else { angle_degrees };
        item.base.arc_center = center;
        item.base.start = start;
        item.base.set_arc_angle_and_end(EdaAngle(angle), true);
        self.footprint.drawings.push(Drawing::Shape(item));
    }

    pub(super) fn vline(&mut self, x: f64, y: f64, length: f64) {
        self.line(x, y, x, y + length);
    }

    fn polyline_internal(&mut self, pts: &[[f64; 2]]) {
        for pair in pts.windows(2) {
            self.line(pair[0][0], pair[0][1], pair[1][0], pair[1][1]);
        }
    }

    pub(super) fn polyline(&mut self, pts: &[[f64; 2]], mirror_x: Option<f64>, mirror_y: Option<f64>) {
        match (mirror_x, mirror_y) {
            (None, None) => self.polyline_internal(pts),
            (Some(x), Some(y)) => {
                self.transform_flip(x, y, Flip::Both, true);
                self.polyline_internal(pts);
                self.pop_transform(1);
            }
            (Some(x), None) => {
                self.transform_flip(x, 0.0, Flip::X, true);
                self.polyline_internal(pts);
                self.pop_transform(1);
            }
            (None, Some(y)) => {
                self.transform_flip(0.0, y, Flip::Y, true);
                self.polyline_internal(pts);
                self.pop_transform(1);
            }
        }
    }

    pub(super) fn reference(&mut self, x: f64, y: f64, size: f64, orientation_degree: f64) {
        let pos = self.transform_point(x, y);
        let text = &mut self.footprint.fields.iter_mut().find(|field| field.id == FieldId::Reference).expect("mandatory fields exist").text;
        text.base.pos = pos;
        text.base.size = V2::new(size as i32, size as i32);
        text.base.set_text_angle(EdaAngle(orientation_degree));
    }

    pub(super) fn value(&mut self, x: f64, y: f64, size: f64, orientation_degree: f64) {
        let pos = self.transform_point(x, y);
        let text = &mut self.footprint.fields.iter_mut().find(|field| field.id == FieldId::Value).expect("mandatory fields exist").text;
        text.base.pos = pos;
        text.base.size = V2::new(size as i32, size as i32);
        text.layer = F_FAB;
        text.base.set_text_angle(EdaAngle(orientation_degree));
    }

    pub(super) fn add_text(&mut self, text: &str, layer: PcbLayerId, size: f64) {
        let mut item = Text::new_in_footprint(self.footprint.pos, self.footprint.layer);
        item.layer = layer;
        item.base.pos = V2::new(0, 0);
        item.base.size = V2::new(size as i32, size as i32);
        item.base.text = text.to_string();
        self.footprint.drawings.push(Drawing::Text(Box::new(item)));
    }

    pub(super) fn box_(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let pts = [[x - w / 2.0, y - h / 2.0], [x + w / 2.0, y - h / 2.0], [x + w / 2.0, y + h / 2.0], [x - w / 2.0, y + h / 2.0], [x - w / 2.0, y - h / 2.0]];
        self.polyline(&pts, None, None);
    }

    pub(super) fn notched_box(&mut self, x: f64, y: f64, w: f64, h: f64, notch_w: f64, notch_h: f64, rotate: f64) {
        self.transform_rotation(x, y, rotate, true);
        let notch_w = (x + w / 2.0).min(notch_w);
        let pts = [
            [x - w / 2.0, y - h / 2.0],
            [x - w / 2.0, y + h / 2.0],
            [x + w / 2.0, y + h / 2.0],
            [x + w / 2.0, y - h / 2.0],
            [notch_w / 2.0, y - h / 2.0],
            [notch_w / 2.0, y - h / 2.0 + notch_h],
            [-notch_w / 2.0, y - h / 2.0 + notch_h],
            [-notch_w / 2.0, y - h / 2.0],
            [x - w / 2.0, y - h / 2.0],
        ];
        self.polyline(&pts, None, None);
        self.pop_transform(1);
    }

    pub(super) fn box_with_diagonal_at_corner(&mut self, x: f64, y: f64, w: f64, h: f64, setback: f64, flip: Flip) {
        self.transform_flip(x, y, flip, true);
        let pts = [
            [x - w / 2.0 + setback, y - h / 2.0],
            [x - w / 2.0, y - h / 2.0 + setback],
            [x - w / 2.0, y + h / 2.0],
            [x + w / 2.0, y + h / 2.0],
            [x + w / 2.0, y - h / 2.0],
            [x - w / 2.0 + setback, y - h / 2.0],
        ];
        self.polyline(&pts, None, None);
        self.pop_transform(1);
    }
}
