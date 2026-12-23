// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl: the board renderer of the 3D viewer on wgpu.

pub mod camera;
pub mod canvas;
mod circle_texture;
pub mod create_scene;
pub mod glm;
pub mod gpu;
pub mod grid;
pub mod layer_triangles;
pub mod marks;
pub mod model_3d;
pub mod pbr;
mod post_machining;
pub mod raytrace_buffer;
pub mod raytracing;
pub mod render_3d_opengl;
pub mod spheres_gizmo;
pub mod synth;
pub mod turntable;

use kelvin_engine::pcb::dimension::Dimension;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, DimensionShape};

use crate::pcb::paint::dimension::DimShape;

use camera::TrackBall;
use canvas::{encode_frame, texture};
use create_scene::OpenglScene;
use gpu::{Renderer3d, DEPTH_STENCIL_FORMAT, SAMPLE_COUNT};
use render_3d_opengl::{redraw, GlState, SceneLists};

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub fn dimension_shapes(dimension: &Dimension, shown_text: &str) -> Vec<DimensionShape> {
    crate::pcb::paint::dimension::dimension_shapes(dimension, shown_text)
        .into_iter()
        .map(|shape| match shape {
            DimShape::Segment(a, b) => DimensionShape::Segment(a, b),
            DimShape::Circle(center, radius) => DimensionShape::Circle(center, radius),
        })
        .collect()
}

pub fn encode_png(rgba: &[u8], size: (u32, u32)) -> Vec<u8> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("PNG header into memory");
    writer.write_image_data(rgba).expect("PNG data into memory");
    writer.finish().expect("PNG end into memory");
    png
}

pub fn encode_jpeg(rgba: &[u8], size: (u32, u32), quality: u8) -> Vec<u8> {
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode(&rgb, size.0, size.1, image::ExtendedColorType::Rgb8)
        .expect("JPEG into memory");
    jpeg
}

pub struct Headless3d {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer3d,
    lists: SceneLists,
    state: GlState,
    size: (u32, u32),
    multisampled: wgpu::TextureView,
    depth: wgpu::TextureView,
    target: wgpu::Texture,
}

impl Headless3d {
    pub fn new(scene: &OpenglScene, size: (u32, u32)) -> Headless3d {
        Headless3d::from_lists(SceneLists::new(scene), size)
    }

    pub fn from_lists(lists: SceneLists, size: (u32, u32)) -> Headless3d {
        let (device, queue) = crate::headless::headless_device();
        let mut renderer = Renderer3d::new(&device, &queue, TARGET_FORMAT, SAMPLE_COUNT);
        renderer.upload(&device, &queue, &lists);
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let multisampled = texture(&device, "model3d color", size, TARGET_FORMAT, SAMPLE_COUNT, attachment).create_view(&Default::default());
        let depth = texture(&device, "model3d depth", size, DEPTH_STENCIL_FORMAT, SAMPLE_COUNT, attachment).create_view(&Default::default());
        let target = texture(&device, "model3d target", size, TARGET_FORMAT, 1, attachment | wgpu::TextureUsages::COPY_SRC);
        Headless3d { device, queue, renderer, lists, state: GlState::default(), size, multisampled, depth, target }
    }

    pub fn draw_frame(&mut self, adapter: &BoardAdapter, camera: &TrackBall) {
        self.draw_frame_highlighted(adapter, camera, &[]);
    }

    pub fn draw_frame_highlighted(&mut self, adapter: &BoardAdapter, camera: &TrackBall, highlighted: &[usize]) {
        let frame = redraw(adapter, &self.lists, &mut self.state, camera, None, highlighted, false);
        self.renderer.prepare(&self.device, &self.queue, &frame);
        let target_view = self.target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("model3d") });
        encode_frame(&self.renderer, &frame, &mut encoder, Some(&self.multisampled), &self.depth, &target_view);
        self.queue.submit([encoder.finish()]);
        self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("GPU finishes the 3D frame");
    }

    pub fn vertex_count(&self) -> usize {
        self.lists.vertices.len()
    }

    pub fn rgba(&self) -> Vec<u8> {
        let (width, height) = self.size;
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model3d readback"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("model3d readback") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.expect("map the 3D readback"));
        self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("GPU copies the 3D frame");
        let mapped = slice.get_mapped_range().expect("read the mapped 3D readback");
        (0..height as usize).flat_map(|y| &mapped[y * row as usize..y * row as usize + width as usize * 4]).copied().collect()
    }
}

pub fn render_rgba(adapter: &BoardAdapter, scene: &OpenglScene, camera: &TrackBall, size: (u32, u32)) -> Vec<u8> {
    let mut headless = Headless3d::new(scene, size);
    headless.draw_frame(adapter, camera);
    headless.rgba()
}
