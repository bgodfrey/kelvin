use super::super::camera::{ProjectionType, TrackBall};
use super::super::glm;
use super::util::{TextureSpec, texture};
use super::{Backdrop, PlaceKey, Preset, View};

pub const STILL_SAMPLES: u32 = 16;

fn exposure(camera: &TrackBall, index: u32) -> TrackBall {
    let mut result = camera.clone();
    let sample = [(index as f32 + 0.5) / STILL_SAMPLES as f32, (index.reverse_bits() as f32 / 4294967296.0) + 0.5 / STILL_SAMPLES as f32];
    for axis in 0..2 {
        let shift = (sample[axis] * 2.0 - 1.0) / camera.window_size[axis] as f32;
        if camera.projection_type == ProjectionType::Perspective {
            result.projection_matrix[2][axis] -= shift;
        } else {
            result.projection_matrix[3][axis] += shift;
        }
    }
    result
}

#[derive(PartialEq)]
pub(super) struct Pose {
    view: glm::Mat4,
    projection: glm::Mat4,
    preset: Preset,
    black_mask: bool,
    key: PlaceKey,
    backdrop: Backdrop,
    selection: [f32; 3],
    size: (u32, u32),
}

impl Pose {
    pub fn of(view: &View, size: (u32, u32)) -> Self {
        Pose {
            view: view.camera.view_matrix, projection: view.camera.projection_matrix,
            preset: view.preset, black_mask: view.effects.black_mask, key: view.key.clone(), backdrop: view.backdrop, selection: view.selection, size,
        }
    }
}

pub(super) struct Rest {
    pub pose: Pose,
    pub sum: Option<wgpu::TextureView>,
    pub count: u32,
}

impl Rest {
    pub fn next(&mut self, device: &wgpu::Device, camera: &TrackBall) -> TrackBall {
        self.sum.get_or_insert_with(|| texture(device, TextureSpec {
            label: "Studio resting exposure", size: self.pose.size, layers: 1, mips: 1, samples: 1,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        }).create_view(&Default::default()));
        let sample = exposure(camera, self.count);
        self.count += 1;
        sample
    }
}
