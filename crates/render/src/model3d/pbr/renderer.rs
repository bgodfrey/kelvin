use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::layer::{B_CU, B_MASK, B_SILKS, F_CU, F_MASK, F_SILKS};
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, FOLLOW_PLOT_SETTINGS};

use super::super::camera::{ProjectionType, TrackBall};
use super::super::glm::{self, Mat4, Vec3};
use super::super::model_3d::ModelVertex;
use std::sync::{Arc, Mutex};

use super::bake::{bake_slope, bake_surface, slope_texture, BlurUniform, Mipper};
use super::env::{brdf_lut, Environment, SPECULAR_MIPS};
use super::instances::{Instance, Instances};
use kelvin_engine::pcb::export::step::component::srgb_to_linear;

use super::presets::{Lighting, Preset};
use super::scene::{Finish, StudioScene, SurfaceVertex};
use super::util::{
    bind_group, bind_layout, data_buffer, float_texture, linear_sampler, pipeline, sampler_entry, shader, texture, texture_entry, uniform_buffer, uniform_entry, PipelineSpec,
    TextureSpec,
};

pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const AO: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 2048;
const GROUND_SIZE: u32 = 512;
const PART_STRIDE: u64 = 256;
const DEPTH_ZERO_TO_ONE: Mat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.0], [0.0, 0.0, 0.5, 1.0]];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct FrameUniform {
    view_proj: Mat4,
    light_view_proj: Mat4,
    light_view_proj_below: Mat4,
    camera: [f32; 4],
    toward_eye: [f32; 4],
    key_dir: [f32; 4],
    key_color: [f32; 4],
    surface_origin: [f32; 4],
    surface_size: [f32; 4],
    surface_z: [f32; 4],
    mask_top: [f32; 4],
    mask_bot: [f32; 4],
    silk_top: [f32; 4],
    silk_bot: [f32; 4],
    fr4: [f32; 4],
    core: [f32; 4],
    finish: [f32; 4],
    selection: [f32; 4],
    env: [f32; 4],
    look: [f32; 4],
    shown_top: [f32; 4],
    shown_bot: [f32; 4],
    output: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct PostUniform {
    inv_proj: Mat4,
    proj: Mat4,
    inv_view_proj: Mat4,
    backdrop_top: [f32; 4],
    backdrop_bottom: [f32; 4],
    ground_rect: [f32; 4],
    ground: [f32; 4],
    params: [f32; 4],
    size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct OccludeUniform {
    matrix: Mat4,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaceKey {
    pub highlighted: Vec<usize>,
    pub footprints: [bool; 6],
    pub layers: [[f32; 4]; 2],
}

pub fn place_key(adapter: &BoardAdapter, scene: &StudioScene, highlighted: &[usize]) -> PlaceKey {
    let cfg = &adapter.cfg;
    let flags = adapter.visible_layers();
    let as_made = scene.manufactured && cfg.current_layer_preset == FOLLOW_PLOT_SETTINGS;
    let shown = |layer| if adapter.is_3d_layer_enabled(layer, &flags) || (as_made && matches!(layer, F_MASK | B_MASK | F_SILKS | B_SILKS)) { 1.0 } else { 0.0 };
    let layers = [[shown(F_CU), shown(F_MASK), shown(F_SILKS), 0.0], [shown(B_CU), shown(B_MASK), shown(B_SILKS), 0.0]];
    let footprints = [
        cfg.render_show_footprints_normal,
        cfg.render_show_footprints_insert,
        cfg.render_show_footprints_virtual,
        cfg.render_show_footprints_not_in_posfile,
        cfg.render_show_footprints_dnp,
        adapter.is_board_view,
    ];
    PlaceKey { highlighted: highlighted.to_vec(), footprints, layers }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    Studio,
    Window,
    Clear,
}

pub struct View<'a> {
    pub effects: super::Effects,
    pub camera: &'a TrackBall,
    pub preset: Preset,
    pub key: PlaceKey,
    pub backdrop: Backdrop,
    pub selection: [f32; 3],
}

#[derive(Clone)]
struct Pipelines {
    frame_layout: wgpu::BindGroupLayout,
    part_layout: wgpu::BindGroupLayout,
    occlude_layout: wgpu::BindGroupLayout,
    ssao_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    far: wgpu::RenderPipeline,
    board: wgpu::RenderPipeline,
    metal: wgpu::RenderPipeline,
    model: wgpu::RenderPipeline,
    model_transparent: wgpu::RenderPipeline,
    shadow_surface: wgpu::RenderPipeline,
    shadow_model: wgpu::RenderPipeline,
    cover_surface: wgpu::RenderPipeline,
    cover_model: wgpu::RenderPipeline,
    ssao: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    accumulate: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
}

fn surface_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRIBUTES: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
    wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<SurfaceVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &ATTRIBUTES }
}

fn model_layouts() -> [wgpu::VertexBufferLayout<'static>; 2] {
    const VERTEX: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4];
    const INSTANCE: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4];
    [
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<ModelVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &VERTEX },
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Instance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &INSTANCE },
    ]
}

fn depth_state(write: bool, bias: wgpu::DepthBiasState) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH,
        depth_write_enabled: Some(write),
        depth_compare: Some(wgpu::CompareFunction::LessEqual),
        stencil: wgpu::StencilState::default(),
        bias,
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device) -> Pipelines {
        use wgpu::TextureViewDimension as D;
        let frame_layout = bind_layout(device, "studio frame", &[
            uniform_entry(0, false),
            float_texture(1, D::Cube),
            float_texture(2, D::Cube),
            float_texture(3, D::D2),
            sampler_entry(4, wgpu::SamplerBindingType::Filtering),
            float_texture(5, D::D2Array),
            sampler_entry(6, wgpu::SamplerBindingType::Filtering),
            texture_entry(7, D::D2, wgpu::TextureSampleType::Depth, false),
            sampler_entry(8, wgpu::SamplerBindingType::Comparison),
            texture_entry(9, D::D2, wgpu::TextureSampleType::Depth, false),
            float_texture(10, D::D2Array),
        ]);
        let part_layout = bind_layout(device, "studio part", &[uniform_entry(0, true)]);
        let occlude_layout = bind_layout(device, "studio occlude", &[uniform_entry(0, false)]);
        let ssao_layout = bind_layout(device, "studio ssao", &[uniform_entry(0, false), texture_entry(1, D::D2, wgpu::TextureSampleType::Depth, true)]);
        let composite_layout = bind_layout(device, "studio composite", &[
            uniform_entry(0, false),
            texture_entry(1, D::D2, wgpu::TextureSampleType::Depth, true),
            texture_entry(2, D::D2, wgpu::TextureSampleType::Float { filterable: false }, false),
            texture_entry(3, D::D2, wgpu::TextureSampleType::Float { filterable: false }, false),
            float_texture(4, D::D2),
            sampler_entry(5, wgpu::SamplerBindingType::Filtering),
        ]);
        let main = shader(device, "studio", include_str!("../../shaders/studio.wgsl"));
        let occlude = shader(device, "studio occlude", include_str!("../../shaders/studio_occlude.wgsl"));
        let post = shader(device, "studio post", include_str!("../../shaders/studio_post.wgsl"));
        let opaque = [Some(wgpu::ColorTargetState { format: HDR, blend: None, write_mask: wgpu::ColorWrites::ALL })];
        let blended = [Some(wgpu::ColorTargetState { format: HDR, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })];
        let models = model_layouts();
        let surface = [surface_layout()];
        let scene = |label, vertex, fragment, buffers: &[wgpu::VertexBufferLayout], targets: &[Option<wgpu::ColorTargetState>], write| {
            pipeline(device, PipelineSpec {
                label,
                layouts: &[&frame_layout, &part_layout],
                shader: &main,
                vertex,
                fragment: Some(fragment),
                buffers,
                targets,
                depth: Some(depth_state(write, wgpu::DepthBiasState::default())),
                samples: SAMPLES,
            })
        };
        let shadow_bias = wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 };
        let occluder = |label, vertex, buffers: &[wgpu::VertexBufferLayout], cover: bool| {
            let cover_target = [Some(wgpu::TextureFormat::Rgba8Unorm.into())];
            pipeline(device, PipelineSpec {
                label,
                layouts: &[&occlude_layout],
                shader: &occlude,
                vertex,
                fragment: cover.then_some("fs_cover"),
                buffers,
                targets: if cover { &cover_target } else { &[] },
                depth: (!cover).then(|| depth_state(true, shadow_bias)),
                samples: 1,
            })
        };
        let post_pipeline = |label, fragment, layout: &wgpu::BindGroupLayout, format: wgpu::TextureFormat| {
            let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
            let blend = (format == HDR).then_some(wgpu::BlendState { color: add, alpha: add });
            pipeline(device, PipelineSpec {
                label,
                layouts: &[layout],
                shader: &post,
                vertex: "vs_full",
                fragment: Some(fragment),
                buffers: &[],
                targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                depth: None,
                samples: 1,
            })
        };
        Pipelines {
            far: pipeline(device, PipelineSpec {
                label: "studio far",
                layouts: &[],
                shader: &main,
                vertex: "vs_far",
                fragment: Some("fs_far"),
                buffers: &[],
                targets: &opaque,
                depth: Some(wgpu::DepthStencilState { depth_compare: Some(wgpu::CompareFunction::Always), ..depth_state(true, wgpu::DepthBiasState::default()) }),
                samples: SAMPLES,
            }),
            board: scene("studio board", "vs_surface", "fs_board", &surface, &opaque, true),
            metal: scene("studio metal", "vs_surface", "fs_metal", &surface, &opaque, true),
            model: scene("studio model", "vs_model", "fs_model", &models, &opaque, true),
            model_transparent: scene("studio model transparent", "vs_model", "fs_model_transparent", &models, &blended, false),
            shadow_surface: occluder("studio shadow", "vs_surface", &surface, false),
            shadow_model: occluder("studio shadow model", "vs_model", &models, false),
            cover_surface: occluder("studio cover", "vs_surface", &surface, true),
            cover_model: occluder("studio cover model", "vs_model", &models, true),
            ssao: post_pipeline("studio ssao", "fs_ssao", &ssao_layout, AO),
            composite: post_pipeline("studio composite", "fs_composite", &composite_layout, OUTPUT_FORMAT),
            accumulate: post_pipeline("studio accumulate", "fs_accumulate", &composite_layout, HDR),
            resolve: post_pipeline("studio resolve", "fs_resolve", &composite_layout, OUTPUT_FORMAT),
            frame_layout,
            part_layout,
            occlude_layout,
            ssao_layout,
            composite_layout,
        }
    }
}

#[derive(Clone)]
struct Geometry {
    board: Option<(wgpu::Buffer, u32)>,
    faces: Option<(wgpu::Buffer, u32)>,
    metal: Option<(wgpu::Buffer, u32)>,
    model_vertices: wgpu::Buffer,
    model_indices: wgpu::Buffer,
    part_group: wgpu::BindGroup,
    part_offsets: Vec<Vec<u32>>,
}

fn surface_buffer(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, vertices: &[SurfaceVertex]) -> Option<(wgpu::Buffer, u32)> {
    (!vertices.is_empty()).then(|| (data_buffer(device, queue, label, bytemuck::cast_slice(vertices), wgpu::BufferUsages::VERTEX), vertices.len() as u32))
}

impl Geometry {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Pipelines, scene: &StudioScene, models: ModelArrays) -> Geometry {
        let mut part_bytes = Vec::new();
        let mut part_offsets = Vec::new();
        for mesh in &scene.meshes {
            let mut offsets = Vec::new();
            for part in &mesh.parts {
                offsets.push(part_bytes.len() as u32);
                let m = part.material;
                let params = [m.metallic, m.roughness, m.clearcoat, if m.transparent { 1.0 } else { 0.0 }];
                part_bytes.extend_from_slice(bytemuck::bytes_of(&params));
                part_bytes.resize(part_bytes.len() + PART_STRIDE as usize - 16, 0);
            }
            part_offsets.push(offsets);
        }
        part_bytes.resize(part_bytes.len().max(PART_STRIDE as usize), 0);
        let parts = data_buffer(device, queue, "studio parts", &part_bytes, wgpu::BufferUsages::UNIFORM);
        let part_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("studio part"),
            layout: &pipelines.part_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &parts, offset: 0, size: wgpu::BufferSize::new(16) }),
            }],
        });
        Geometry {
            board: surface_buffer(device, queue, "studio board", &scene.board),
            faces: surface_buffer(device, queue, "studio board faces", &scene.faces),
            metal: surface_buffer(device, queue, "studio metal", &scene.metal),
            model_vertices: data_buffer(device, queue, "studio model vertices", bytemuck::cast_slice(models.vertices), wgpu::BufferUsages::VERTEX),
            model_indices: data_buffer(device, queue, "studio model indices", bytemuck::cast_slice(models.indices), wgpu::BufferUsages::INDEX),
            part_group,
            part_offsets,
        }
    }
}

struct Placed {
    light: Vec3,
    key: PlaceKey,
    instances: Instances,
    buffer: wgpu::Buffer,
    shadows: [wgpu::TextureView; 2],
    light_view_proj: [Mat4; 2],
    shadow_texel: f32,
    ground: wgpu::TextureView,
    ground_rect: [f32; 4],
    ground_z: f32,
    preset: Preset,
}

struct Targets {
    size: (u32, u32),
    hdr_multisampled: wgpu::TextureView,
    hdr: wgpu::TextureView,
    depth: wgpu::TextureView,
    ao: wgpu::TextureView,
}

struct Groups {
    preset: Preset,
    frame: wgpu::BindGroup,
    ssao: wgpu::BindGroup,
    composite: wgpu::BindGroup,
}

#[derive(Clone)]
struct Core {
    pipelines: Pipelines,
    surface_sampler: wgpu::Sampler,
    linear: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
    lut: wgpu::TextureView,
    environments: Arc<Mutex<Vec<(Preset, Environment)>>>,
    mipper: Mipper,
}

#[derive(Clone)]
struct Board {
    geometry: Geometry,
    surface: wgpu::Texture,
    surface_view: wgpu::TextureView,
    slope: wgpu::Texture,
    slope_view: wgpu::TextureView,
    slope_for: Arc<Mutex<Option<[[f32; 4]; 2]>>>,
}

pub struct ModelArrays<'a> {
    pub vertices: &'a [ModelVertex],
    pub indices: &'a [u32],
}

pub struct Studio {
    core: Core,
    board: Option<Board>,
    placed: Option<Placed>,
    targets: Option<Targets>,
    groups: Option<Groups>,
    frame_buffer: wgpu::Buffer,
    post_buffer: wgpu::Buffer,
}

fn look_at(eye: Vec3, center: Vec3, up: Vec3) -> Mat4 {
    let f = glm::normalize(glm::sub(center, eye));
    let s = glm::normalize(glm::cross(f, up));
    let u = glm::cross(s, f);
    [[s[0], u[0], -f[0], 0.0], [s[1], u[1], -f[1], 0.0], [s[2], u[2], -f[2], 0.0], [-glm::dot(s, eye), -glm::dot(u, eye), glm::dot(f, eye), 1.0]]
}

fn ortho_zero_to_one(half: f32, near: f32, far: f32) -> Mat4 {
    [[1.0 / half, 0.0, 0.0, 0.0], [0.0, 1.0 / half, 0.0, 0.0], [0.0, 0.0, -1.0 / (far - near), 0.0], [0.0, 0.0, -near / (far - near), 1.0]]
}

pub(super) fn finish_params(finish: Finish) -> [f32; 4] {
    match finish {
        Finish::Gold => [1.0, 0.766, 0.306, 0.255],
        Finish::Nickel => [0.66, 0.61, 0.53, 0.32],
        Finish::Tin => [0.71, 0.71, 0.72, 0.36],
        Finish::Silver => [0.99, 0.985, 0.974, 0.22],
        Finish::Copper => [0.932, 0.623, 0.522, 0.35],
    }
}

fn frame_buffers(device: &wgpu::Device) -> (wgpu::Buffer, wgpu::Buffer) {
    let make = |label, size| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    (make("studio frame", std::mem::size_of::<FrameUniform>() as u64), make("studio post", std::mem::size_of::<PostUniform>() as u64))
}

impl Studio {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Studio {
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("studio shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let core = Core {
            pipelines: Pipelines::new(device),
            surface_sampler: linear_sampler(device, 16),
            linear: linear_sampler(device, 1),
            shadow_sampler,
            lut: brdf_lut(device, queue),
            environments: Arc::new(Mutex::new(Vec::new())),
            mipper: Mipper::new(device),
        };
        let (frame_buffer, post_buffer) = frame_buffers(device);
        Studio { core, board: None, placed: None, targets: None, groups: None, frame_buffer, post_buffer }
    }

    pub fn share(&self, device: &wgpu::Device) -> Studio {
        let (frame_buffer, post_buffer) = frame_buffers(device);
        Studio { core: self.core.clone(), board: self.board.clone(), placed: None, targets: None, groups: None, frame_buffer, post_buffer }
    }

    pub fn load(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &StudioScene, models: ModelArrays) {
        let geometry = Geometry::new(device, queue, &self.core.pipelines, scene, models);
        let surface = bake_surface(device, queue, &mut self.core.mipper, scene);
        let surface_view = surface.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let slope = slope_texture(device, scene);
        let slope_view = slope.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        self.board = Some(Board { geometry, surface, surface_view, slope, slope_view, slope_for: Arc::new(Mutex::new(None)) });
        self.placed = None;
        self.groups = None;
    }

    pub fn unload(&mut self) {
        self.board = None;
        self.placed = None;
        self.groups = None;
    }

    pub fn loaded(&self) -> bool {
        self.board.is_some()
    }

    pub fn release_targets(&mut self) {
        self.targets = None;
        self.groups = None;
    }

    fn environment(&self, device: &wgpu::Device, queue: &wgpu::Queue, preset: Preset) -> Environment {
        let mut environments = self.core.environments.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, known)) = environments.iter().find(|(known, _)| *known == preset) {
            return known.clone();
        }
        let made = Environment::new(device, queue, &preset.lighting().env);
        environments.push((preset, made.clone()));
        made
    }

    pub(super) fn photo_maps(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &StudioScene, shown: [[f32; 4]; 2]) -> (&wgpu::TextureView, &wgpu::TextureView) {
        self.ensure_slope(device, queue, scene, shown);
        let board = self.board.as_ref().expect("loaded before drawing");
        (&board.surface_view, &board.slope_view)
    }

    fn ensure_slope(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &StudioScene, shown: [[f32; 4]; 2]) {
        let board = self.board.as_ref().expect("loaded before drawing");
        let mut baked = board.slope_for.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *baked == Some(shown) {
            return;
        }
        bake_slope(device, queue, &mut self.core.mipper, &board.surface, &board.slope, scene, shown);
        *baked = Some(shown);
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|targets| targets.size == size) {
            return;
        }
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let binding = wgpu::TextureUsages::TEXTURE_BINDING;
        let make = |label, samples, format, usage| texture(device, TextureSpec { label, size, layers: 1, mips: 1, samples, format, usage }).create_view(&Default::default());
        self.targets = Some(Targets {
            size,
            hdr_multisampled: make("studio hdr multisampled", SAMPLES, HDR, attachment),
            hdr: make("studio hdr", 1, HDR, attachment | binding),
            depth: make("studio depth", SAMPLES, DEPTH, attachment | binding),
            ao: texture(device, TextureSpec { label: "studio ao", size: (size.0.div_ceil(2), size.1.div_ceil(2)), layers: 1, mips: 1, samples: 1, format: AO, usage: attachment | binding })
                .create_view(&Default::default()),
        });
        self.groups = None;
    }

    fn draw_occluders(&self, pass: &mut wgpu::RenderPass<'_>, scene: &StudioScene, placed_buffer: &wgpu::Buffer, instances: &Instances, cover: bool) {
        let p = &self.core.pipelines;
        let g = &self.board.as_ref().expect("loaded before drawing").geometry;
        pass.set_pipeline(if cover { &p.cover_surface } else { &p.shadow_surface });
        for (buffer, count) in [&g.board, &g.metal].into_iter().flatten() {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
        if instances.draws.is_empty() {
            return;
        }
        pass.set_pipeline(if cover { &p.cover_model } else { &p.shadow_model });
        pass.set_vertex_buffer(0, g.model_vertices.slice(..));
        pass.set_vertex_buffer(1, placed_buffer.slice(..));
        pass.set_index_buffer(g.model_indices.slice(..), wgpu::IndexFormat::Uint32);
        for draw in &instances.draws {
            let mesh = &scene.meshes[draw.mesh];
            for part in &mesh.parts {
                let start = mesh.first_index + part.first_index;
                pass.draw_indexed(start..start + part.index_count, 0, draw.instances.clone());
            }
        }
    }

    fn place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &StudioScene, view: &View, make: &dyn Fn() -> Instances, lighting: &Lighting) {
        let key = view.key.clone();
        if let Some(placed) = &mut self.placed
            && placed.key.footprints == key.footprints
            && placed.preset == view.preset
            && placed.light == lighting.key_dir
        {
            if placed.key.highlighted != key.highlighted {
                placed.instances = make();
                queue.write_buffer(&placed.buffer, 0, bytemuck::cast_slice(&placed.instances.data));
            }
            placed.key = key;
            return;
        }
        self.groups = None;
        let placed_instances = make();
        let buffer = data_buffer(device, queue, "studio instances", bytemuck::cast_slice(&placed_instances.data), wgpu::BufferUsages::VERTEX);
        let (min, max) = (placed_instances.bounds_min, placed_instances.bounds_max);
        let center = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, (min[2] + max[2]) * 0.5];
        let radius = glm::length(glm::sub(max, min)) * 0.5 + 1e-3;
        let light_view_proj = [lighting.key_dir, mirrored(lighting.key_dir)].map(|key| {
            let eye = glm::add(center, glm::scale(key, radius * 2.0));
            let up = if key[2].abs() > 0.95 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
            glm::mul(&ortho_zero_to_one(radius, radius * 0.9, radius * 3.1), &look_at(eye, center, up))
        });
        let shadows = [0, 1].map(|_| {
            texture(device, TextureSpec {
                label: "studio shadow",
                size: (SHADOW_SIZE, SHADOW_SIZE),
                layers: 1,
                mips: 1,
                samples: 1,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            })
            .create_view(&Default::default())
        });
        let [margin_x, margin_y] = [(max[0] - min[0]) * 0.35 + radius * 0.1, (max[1] - min[1]) * 0.35 + radius * 0.1];
        let ground_rect = [min[0] - margin_x, min[1] - margin_y, max[0] - min[0] + 2.0 * margin_x, max[1] - min[1] + 2.0 * margin_y];
        let ground_size = if ground_rect[2] >= ground_rect[3] {
            (GROUND_SIZE, ((GROUND_SIZE as f32 * ground_rect[3] / ground_rect[2]) as u32).max(16))
        } else {
            (((GROUND_SIZE as f32 * ground_rect[2] / ground_rect[3]) as u32).max(16), GROUND_SIZE)
        };
        let mut ground_matrix: Mat4 = [
            [2.0 / ground_rect[2], 0.0, 0.0, 0.0],
            [0.0, 2.0 / ground_rect[3], 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
            [-2.0 * ground_rect[0] / ground_rect[2] - 1.0, -2.0 * ground_rect[1] / ground_rect[3] - 1.0, 0.5, 1.0],
        ];
        for axis in 0..2 {
            let shear = -lighting.key_dir[axis] * 0.55 / lighting.key_dir[2].max(0.4);
            ground_matrix[2][axis] = shear * ground_matrix[axis][axis];
            ground_matrix[3][axis] -= min[2] * ground_matrix[2][axis];
        }
        let ground_spec = |label| TextureSpec {
            label,
            size: ground_size,
            layers: 1,
            mips: 1,
            samples: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        };
        let cover = texture(device, ground_spec("studio ground cover")).create_view(&Default::default());
        let across = texture(device, ground_spec("studio ground across")).create_view(&Default::default());
        let ground = texture(device, ground_spec("studio ground")).create_view(&Default::default());
        let top = uniform_buffer(device, queue, "studio ground", &OccludeUniform { matrix: ground_matrix });
        let top_group = bind_group(device, "studio ground", &self.core.pipelines.occlude_layout, &[top.as_entire_binding()]);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio place") });
        for (shadow, matrix) in shadows.iter().zip(&light_view_proj) {
            let light = uniform_buffer(device, queue, "studio light", &OccludeUniform { matrix: *matrix });
            let light_group = bind_group(device, "studio light", &self.core.pipelines.occlude_layout, &[light.as_entire_binding()]);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("studio shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: shadow,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &light_group, &[]);
            self.draw_occluders(&mut pass, scene, &buffer, &placed_instances, false);
        }
        {
            let mut pass = super::util::color_pass(&mut encoder, "studio ground cover", &cover, Some(wgpu::Color::TRANSPARENT));
            pass.set_bind_group(0, &top_group, &[]);
            self.draw_occluders(&mut pass, scene, &buffer, &placed_instances, true);
        }
        let texels_per_unit = ground_size.0 as f32 / ground_rect[2];
        let gap = (min[2] - scene.bounds_min[2]).abs();
        let tight = (radius * 0.014 + gap * 0.32) * texels_per_unit;
        let wide = (radius * 0.105 + gap * 0.6) * texels_per_unit;
        let sigma = [tight.clamp(1.0, 24.0), wide.clamp(3.0, 48.0)];
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let blur = |direction| BlurUniform { direction, sigma, ..BlurUniform::default() };
        self.core.mipper.blur(device, queue, &mut encoder, &cover, &across, format, blur([1, 0]));
        self.core.mipper.blur(device, queue, &mut encoder, &across, &ground, format, blur([0, 1]));
        queue.submit([encoder.finish()]);
        self.placed = Some(Placed {
            light: lighting.key_dir,
            key,
            instances: placed_instances,
            buffer,
            shadows,
            light_view_proj,
            shadow_texel: radius * 2.0 / SHADOW_SIZE as f32,
            ground,
            ground_rect,
            ground_z: min[2],
            preset: view.preset,
        });
    }

    fn ensure_groups(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, preset: Preset) {
        if self.groups.as_ref().is_some_and(|groups| groups.preset == preset) {
            return;
        }
        let environment = self.environment(device, queue, preset);
        let core = &self.core;
        let board = self.board.as_ref().expect("loaded before drawing");
        let placed = self.placed.as_ref().expect("placed before the groups");
        let targets = self.targets.as_ref().expect("targets before the groups");
        let frame = bind_group(device, "studio frame", &core.pipelines.frame_layout, &[
            self.frame_buffer.as_entire_binding(),
            wgpu::BindingResource::TextureView(&environment.specular),
            wgpu::BindingResource::TextureView(&environment.irradiance),
            wgpu::BindingResource::TextureView(&core.lut),
            wgpu::BindingResource::Sampler(&core.linear),
            wgpu::BindingResource::TextureView(&board.surface_view),
            wgpu::BindingResource::Sampler(&core.surface_sampler),
            wgpu::BindingResource::TextureView(&placed.shadows[0]),
            wgpu::BindingResource::Sampler(&core.shadow_sampler),
            wgpu::BindingResource::TextureView(&placed.shadows[1]),
            wgpu::BindingResource::TextureView(&board.slope_view),
        ]);
        let ssao = bind_group(device, "studio ssao", &core.pipelines.ssao_layout, &[self.post_buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&targets.depth)]);
        let composite = self.post_group(device, &targets.hdr);
        self.groups = Some(Groups { preset, frame, ssao, composite });
    }

    fn post_group(&self, device: &wgpu::Device, color: &wgpu::TextureView) -> wgpu::BindGroup {
        let targets = self.targets.as_ref().expect("targets before composite");
        let placed = self.placed.as_ref().expect("placed before composite");
        bind_group(device, "studio composite", &self.core.pipelines.composite_layout, &[
            self.post_buffer.as_entire_binding(),
            wgpu::BindingResource::TextureView(&targets.depth),
            wgpu::BindingResource::TextureView(color),
            wgpu::BindingResource::TextureView(&targets.ao),
            wgpu::BindingResource::TextureView(&placed.ground),
            wgpu::BindingResource::Sampler(&self.core.linear),
        ])
    }

    pub(super) fn resolve(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, sum: &wgpu::TextureView, output: &wgpu::TextureView) {
        let group = self.post_group(device, sum);
        let mut pass = super::util::color_pass(encoder, "studio resolve", output, Some(wgpu::Color::TRANSPARENT));
        pass.set_pipeline(&self.core.pipelines.resolve);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, scene: &StudioScene, view: &View, make: &dyn Fn() -> Instances, size: (u32, u32), output: &wgpu::TextureView) {
        self.render_sample(device, queue, encoder, scene, view, make, size, output, 0);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_sample(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, scene: &StudioScene, view: &View, make: &dyn Fn() -> Instances, size: (u32, u32), output: &wgpu::TextureView, sample: u32) {
        let size = (size.0.max(1), size.1.max(1));
        let mask = scene.mask_color[usize::from(view.camera.view_matrix[2][2] < 0.0)];
        let preset = view.preset.resolve(mask);
        let mut lighting = preset.lighting();
        if preset == Preset::Colour {
            lighting.backdrop_bottom = preset.ground(mask);
            lighting.backdrop_top = lighting.backdrop_bottom.map(|c| c * 2.0);
        }
        self.ensure_slope(device, queue, scene, view.key.layers);
        self.place(device, queue, scene, view, make, &lighting);
        self.ensure_targets(device, size);
        self.ensure_groups(device, queue, preset);
        let placed = self.placed.as_ref().expect("placed above");
        let targets = self.targets.as_ref().expect("made above");
        let groups = self.groups.as_ref().expect("made above");
        let camera = view.camera;
        let projection = scene_projection(camera, &placed.instances);
        let view_proj = glm::mul(&projection, &camera.view_matrix);
        let inverse_view = glm::inverse(&camera.view_matrix);
        let eye = [inverse_view[3][0], inverse_view[3][1], inverse_view[3][2]];
        let toward = glm::normalize([inverse_view[2][0], inverse_view[2][1], inverse_view[2][2]]);
        let ortho = camera.projection_type == ProjectionType::Ortho;
        let texels_per_mm = scene.surface_size[0] as f32 / (scene.extent[0] / scene.units_per_mm);
        let frame = frame_uniform(scene, &lighting, placed, view, FrameCamera { view_proj, eye, toward, ortho, texels_per_mm }, sample);
        queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame));
        let mode = match view.backdrop {
            Backdrop::Studio => 0.0,
            Backdrop::Window => 1.0,
            Backdrop::Clear => 2.0,
        };
        let inverse_projection = glm::inverse(&projection);
        let post = PostUniform {
            inv_proj: inverse_projection,
            proj: projection,
            inv_view_proj: glm::inverse(&view_proj),
            backdrop_top: [lighting.backdrop_top[0], lighting.backdrop_top[1], lighting.backdrop_top[2], 1.0],
            backdrop_bottom: [lighting.backdrop_bottom[0], lighting.backdrop_bottom[1], lighting.backdrop_bottom[2], 1.0],
            ground_rect: placed.ground_rect,
            ground: [placed.ground_z, lighting.contact_shadow, lighting.soft_shadow, lighting.vignette],
            params: [sample as f32, scene.units_per_mm * 2.6, 0.96, mode],
            size: [size.0 as f32, size.1 as f32, 1.0 / size.0 as f32, 1.0 / size.1 as f32],
        };
        queue.write_buffer(&self.post_buffer, 0, bytemuck::bytes_of(&post));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("studio main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.hdr_multisampled,
                    depth_slice: None,
                    resolve_target: Some(&targets.hdr),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let p = &self.core.pipelines;
            let g = &self.board.as_ref().expect("loaded before drawing").geometry;
            // Forced by Intel's DX12 driver: a cleared multisampled depth reads back as old memory in a shader. A drawn one seldom does, and `depth_at` of studio_post.wgsl takes what is no depth for the background.
            pass.set_pipeline(&p.far);
            pass.draw(0..3, 0..1);
            pass.set_bind_group(0, &groups.frame, &[]);
            for see_through_pass in [false, true] {
                if see_through_pass {
                    pass.set_bind_group(1, &g.part_group, &[0]);
                    for (pipeline, geometry) in [(&p.board, &g.faces), (&p.metal, &g.metal)] {
                        if let Some((buffer, count)) = geometry {
                            pass.set_pipeline(pipeline);
                            pass.set_vertex_buffer(0, buffer.slice(..));
                            pass.draw(0..*count, 0..1);
                        }
                    }
                }
                if placed.instances.draws.is_empty() {
                    continue;
                }
                pass.set_vertex_buffer(0, g.model_vertices.slice(..));
                pass.set_vertex_buffer(1, placed.buffer.slice(..));
                pass.set_index_buffer(g.model_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_pipeline(if see_through_pass { &p.model_transparent } else { &p.model });
                for draw in &placed.instances.draws {
                    let mesh = &scene.meshes[draw.mesh];
                    for (part, offset) in mesh.parts.iter().zip(&g.part_offsets[draw.mesh]) {
                        if (draw.see_through || part.material.transparent) != see_through_pass {
                            continue;
                        }
                        pass.set_bind_group(1, &g.part_group, &[*offset]);
                        let start = mesh.first_index + part.first_index;
                        pass.draw_indexed(start..start + part.index_count, 0, draw.instances.clone());
                    }
                }
            }
        }
        {
            let mut pass = super::util::color_pass(encoder, "studio ssao", &targets.ao, Some(wgpu::Color::WHITE));
            pass.set_pipeline(&self.core.pipelines.ssao);
            pass.set_bind_group(0, &groups.ssao, &[]);
            pass.draw(0..3, 0..1);
        }
        let mut pass = super::util::color_pass(encoder, "studio composite", output, (sample <= 1).then_some(wgpu::Color::TRANSPARENT));
        pass.set_pipeline(if sample == 0 { &self.core.pipelines.composite } else { &self.core.pipelines.accumulate });
        pass.set_bind_group(0, &groups.composite, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn scene_projection(camera: &TrackBall, instances: &Instances) -> Mat4 {
    let mut projection = glm::mul(&DEPTH_ZERO_TO_ONE, &camera.projection_matrix);
    if camera.projection_type == ProjectionType::Perspective {
        let view = &camera.view_matrix;
        let mut nearest = -view[3][2];
        for axis in 0..3 {
            let z = view[axis][2];
            nearest -= (z * instances.bounds_min[axis]).max(z * instances.bounds_max[axis]);
        }
        let near = nearest * 0.9;
        let far = camera.frustum.far_d;
        if near > camera.frustum.near_d && near < far {
            projection[2][2] = far / (near - far);
            projection[3][2] = near * projection[2][2];
        }
    }
    projection
}

struct FrameCamera {
    view_proj: Mat4,
    eye: Vec3,
    toward: Vec3,
    ortho: bool,
    texels_per_mm: f32,
}

fn mirrored([vx, vy, vz]: Vec3) -> Vec3 {
    [vx, vy, -vz]
}

const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];
const CORE_LUMINANCE: f32 = 0.4;

fn cut_core(body: [f32; 3]) -> [f32; 3] {
    let luminance = body.iter().zip(LUMINANCE).map(|(c, w)| c * w).sum::<f32>();
    let lift = (CORE_LUMINANCE / luminance.max(1e-3)).min(8.0);
    body.map(|c| ((c * lift).min(0.85) * 0.65 + CORE_LUMINANCE * 0.35).min(0.85))
}

fn frame_uniform(scene: &StudioScene, lighting: &Lighting, placed: &Placed, view: &View, camera: FrameCamera, sample: u32) -> FrameUniform {
    let fr4 = [scene.body_color[0], scene.body_color[1], scene.body_color[2]].map(srgb_to_linear);
    let [core_r, core_g, core_b] = cut_core(fr4);
    FrameUniform {
        view_proj: camera.view_proj,
        light_view_proj: placed.light_view_proj[0],
        light_view_proj_below: placed.light_view_proj[1],
        camera: [camera.eye[0], camera.eye[1], camera.eye[2], if camera.ortho { 1.0 } else { 0.0 }],
        toward_eye: [camera.toward[0], camera.toward[1], camera.toward[2], 0.0],
        key_dir: [lighting.key_dir[0], lighting.key_dir[1], lighting.key_dir[2], lighting.key_softness],
        key_color: [lighting.key_color[0], lighting.key_color[1], lighting.key_color[2], placed.shadow_texel],
        surface_origin: [scene.origin[0], scene.origin[1], scene.extent[0], scene.extent[1]],
        surface_size: [scene.surface_size[0] as f32, scene.surface_size[1] as f32, camera.texels_per_mm, scene.units_per_mm],
        surface_z: [scene.surface_z[0], scene.surface_z[1], placed.ground_z, 0.0],
        mask_top: view.effects.mask(scene.mask_color[0]),
        mask_bot: view.effects.mask(scene.mask_color[1]),
        silk_top: scene.silk_color[0],
        silk_bot: scene.silk_color[1],
        fr4: [fr4[0], fr4[1], fr4[2], 1.0],
        core: [core_r, core_g, core_b, 1.0],
        finish: finish_params(scene.finish),
        selection: [view.selection[0], view.selection[1], view.selection[2], 1.0],
        env: [(SPECULAR_MIPS - 1) as f32, lighting.diffuse_scale, lighting.specular_scale, lighting.key_shadow],
        look: [0.0, 1.0, lighting.mask_gain, lighting.mask_gloss],
        shown_top: view.key.layers[0],
        shown_bot: view.key.layers[1],
        output: [lighting.exposure, sample as f32, 0.0, 0.0],
    }
}
