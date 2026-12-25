use bytemuck::{Pod, Zeroable};
use kelvin_engine::geom::V2;

use crate::scene::Scene;

pub fn fit_margin_px([width, height]: [f64; 2]) -> f64 {
    (0.06 * width.min(height)).max(12.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub center: [f64; 2],
    pub pixels_per_nm: f64,
}

impl Camera {
    pub fn fit(min: V2, max: V2, size: (u32, u32), margin_px: f64) -> Camera {
        let [span_x, span_y] = [f64::from(max.x) - f64::from(min.x), f64::from(max.y) - f64::from(min.y)];
        let [room_x, room_y] = [(f64::from(size.0) - 2.0 * margin_px).max(1.0), (f64::from(size.1) - 2.0 * margin_px).max(1.0)];
        Camera {
            center: [(f64::from(min.x) + f64::from(max.x)) / 2.0, (f64::from(min.y) + f64::from(max.y)) / 2.0],
            pixels_per_nm: (room_x / span_x.max(1.0)).min(room_y / span_y.max(1.0)),
        }
    }

    pub fn world_at(&self, pixel: [f64; 2], size: (u32, u32)) -> [f64; 2] {
        [
            self.center[0] + (pixel[0] - f64::from(size.0) / 2.0) / self.pixels_per_nm,
            self.center[1] + (pixel[1] - f64::from(size.1) / 2.0) / self.pixels_per_nm,
        ]
    }

    pub fn zoom_about(&mut self, pixel: [f64; 2], size: (u32, u32), factor: f64) {
        let [fixed_x, fixed_y] = self.world_at(pixel, size);
        self.pixels_per_nm *= factor;
        let [moved_x, moved_y] = self.world_at(pixel, size);
        self.center = [self.center[0] + fixed_x - moved_x, self.center[1] + fixed_y - moved_y];
    }

    pub(crate) fn view(&self, size: (u32, u32), scene: &Scene) -> View {
        let limit = |v: f64| v.floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX));
        let [whole_x, whole_y] = [limit(self.center[0]), limit(self.center[1])];
        let [frac_x, frac_y] = [self.center[0] - whole_x, self.center[1] - whole_y];
        View {
            center: [whole_x as i32, whole_y as i32],
            anchor: [
                (f64::from(size.0) / 2.0 - frac_x * self.pixels_per_nm) as f32,
                (f64::from(size.1) / 2.0 - frac_y * self.pixels_per_nm) as f32,
            ],
            size: [size.0 as f32, size.1 as f32],
            scale: self.pixels_per_nm as f32,
            dim_normal: u32::from(scene.dim_normal || scene.dim_preview),
            lod_scale: scene.lod_scale,
            faint_alpha: scene.faint_alpha,
            min_line_px: scene.min_line_px,
            dim: scene.dim_override.unwrap_or(crate::scene::DIM_STRENGTH),
            clip: [0.0, 0.0, size.0 as f32, size.1 as f32],
            also: [0.0, 0.0, size.0 as f32, size.1 as f32],
            visible_layers: [u32::MAX; 4],
            elements: u32::MAX,
            pad: [0; 3],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct View {
    pub center: [i32; 2],
    pub anchor: [f32; 2],
    pub size: [f32; 2],
    pub scale: f32,
    pub dim_normal: u32,
    pub lod_scale: f32,
    pub faint_alpha: f32,
    pub min_line_px: f32,
    pub dim: f32,
    pub clip: [f32; 4],
    pub also: [f32; 4],
    pub visible_layers: [u32; 4],
    pub elements: u32,
    pub pad: [u32; 3],
}
