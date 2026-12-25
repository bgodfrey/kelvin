// Port of KiCad 10.0.8 libs/kimath/src/geometry/arc_chord_params.cpp.

use std::f64::consts::PI;

use super::eda_angle::EdaAngle;
use super::vector2d::{V2, V2D};

#[derive(Clone, Copy, Debug, Default)]
pub struct ArcChordParams {
    chord_len: f64,
    half_chord: f64,
    ux: f64,
    uy: f64,
    nx: f64,
    ny: f64,
    sagitta: f64,
    radius: f64,
    center_offset: f64,
    midx: f64,
    midy: f64,
    valid: bool,
}

impl ArcChordParams {
    pub fn compute(&mut self, start: V2, mid: V2, end: V2) -> bool {
        self.valid = false;
        let dx = f64::from(end.x) - f64::from(start.x);
        let dy = f64::from(end.y) - f64::from(start.y);
        self.chord_len = (dx * dx + dy * dy).sqrt();
        if self.chord_len <= 0.0 {
            return false;
        }
        let mx = f64::from(mid.x) - f64::from(start.x);
        let my = f64::from(mid.y) - f64::from(start.y);
        let cross = mx * dy - my * dx;
        if cross == 0.0 {
            return false;
        }
        self.sagitta = cross.abs() / self.chord_len;
        if self.sagitta <= 0.0 {
            return false;
        }
        self.half_chord = self.chord_len / 2.0;
        self.radius = (self.half_chord * self.half_chord + self.sagitta * self.sagitta) / (2.0 * self.sagitta);
        if self.radius <= 0.0 {
            return false;
        }
        self.ux = dx / self.chord_len;
        self.uy = dy / self.chord_len;
        self.nx = -self.uy;
        self.ny = self.ux;
        if cross < 0.0 {
            self.nx = -self.nx;
            self.ny = -self.ny;
        }
        self.center_offset = self.radius - self.sagitta;
        self.midx = (f64::from(start.x) + f64::from(end.x)) * 0.5;
        self.midy = (f64::from(start.y) + f64::from(end.y)) * 0.5;
        self.valid = true;
        true
    }

    pub fn is_valid(&self) -> bool {
        self.valid
    }

    pub fn chord_length(&self) -> f64 {
        self.chord_len
    }

    pub fn half_chord(&self) -> f64 {
        self.half_chord
    }

    pub fn normal_unit_vec(&self) -> V2D {
        V2D::new(self.nx, self.ny)
    }

    pub fn sagitta(&self) -> f64 {
        self.sagitta
    }

    pub fn radius(&self) -> f64 {
        self.radius
    }

    pub fn center_offset(&self) -> f64 {
        self.center_offset
    }

    pub fn ux(&self) -> f64 {
        self.ux
    }

    pub fn uy(&self) -> f64 {
        self.uy
    }

    pub fn nx(&self) -> f64 {
        self.nx
    }

    pub fn ny(&self) -> f64 {
        self.ny
    }

    pub fn mid_x(&self) -> f64 {
        self.midx
    }

    pub fn mid_y(&self) -> f64 {
        self.midy
    }

    pub fn center_point(&self) -> V2D {
        V2D::new(self.midx + self.nx * self.center_offset, self.midy + self.ny * self.center_offset)
    }

    pub fn start_angle(&self) -> EdaAngle {
        let sin_half = self.half_chord / self.radius;
        let cos_half = self.center_offset / self.radius;
        EdaAngle::from_vector_d(V2D::new(
            -sin_half * self.ux - cos_half * self.nx,
            -sin_half * self.uy - cos_half * self.ny,
        ))
    }

    pub fn end_angle(&self) -> EdaAngle {
        let sin_half = self.half_chord / self.radius;
        let cos_half = self.center_offset / self.radius;
        EdaAngle::from_vector_d(V2D::new(
            sin_half * self.ux - cos_half * self.nx,
            sin_half * self.uy - cos_half * self.ny,
        ))
    }

    pub fn arc_angle(&self) -> f64 {
        let ratio = (self.half_chord / self.radius).clamp(0.0, 1.0);
        let base_angle = 2.0 * ratio.asin();
        if self.sagitta > self.radius {
            return 2.0 * PI - base_angle;
        }
        base_angle
    }
}
