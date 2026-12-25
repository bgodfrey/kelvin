use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use kelvin_engine::geom::V2;

use crate::camera::{Camera, View};
use crate::encode::{GpuPrim, GpuTri, KIND_EDGE, KIND_SEGMENT};
use crate::scene::{Look, PlacedImage, Scene};

mod buffers;
#[cfg(test)]
mod channels_truth;
mod chunks;
mod frame;
mod in_place;
mod memory;
mod passes;
mod staged;
mod stamps;
mod upload;

use buffers::*;
use chunks::*;
use in_place::*;
pub use memory::Memory;
pub use staged::{Staged, Stager};
pub use stamps::{PassStamps, stamp_span};

pub const VIS_PRED_LIMIT: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct VisPred {
    pub layers: [u32; 4],
    pub any_a: [u32; 4],
    pub any_b: [u32; 4],
    pub elements: u32,
    pub pad: [u32; 3],
}

const COVERAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const PAINT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const PLACEMENT_STRIDE: u64 = 256;
const PLACEMENTS: u32 = 16;
const HIGHLIGHT_LIFT: f32 = 0.55;
const HIGHLIGHT_SINK: f32 = 0.32;

const TARGET_STEP: u32 = 256;
const CULL_GROUP: u32 = 64;
const PRIM_VERTICES: u32 = 3;
const CULL_WHEN_SEEN_BELOW: f64 = 0.85;
const DRAW_STRIDE: u64 = 256;
const SHRINK_SLACK: u32 = 3 * TARGET_STEP;
const VIEW_STRIDE: u64 = 256;
const VIEW_SLOTS: u64 = 1 + MAX_REGIONS as u64;
const MAX_REGIONS: usize = 4;
const DAMAGE_MARGIN_PX: f64 = 4.0;
const POINTS_PER_VIEW_SCALE: f64 = 3.583e-6;
const CROSS_ARM: f64 = 5.0;
const PAN_REBASE_PX: f64 = 2048.0;
const PART_BUDGET_MS: f32 = 12.0;
const MIN_PART_MS: f32 = 4.0;
const FRAME_MS: f32 = 16.0;
const FRAME_MS_DISCRETE: f32 = 8.33;
const GUESS_MS_PER_UNIT: f64 = 8.6e-6;
const GUESS_MS_PER_UNIT_DISCRETE: f64 = 4.2e-7;
const CLEAR_UNITS: f64 = 15_000.0;
const LAYER_PIXELS_PER_UNIT: f64 = 110.0;
const MEASURED_SHARE: f32 = 0.15;
const REST_FRAMES: u32 = 3;
const SPARE_SLICES: u32 = 2;

fn draw_slot(layer: usize, kind: usize) -> u64 {
    (layer as u64 * 2 + kind as u64) * DRAW_STRIDE
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompositeTarget {
    pub format: wgpu::TextureFormat,
    pub linear: bool,
    pub size: [u32; 2],
}

pub struct Renderer {
    serial: u64,
    shared_layout: wgpu::BindGroupLayout,
    layer_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    image_pipeline: wgpu::RenderPipeline,
    paint: Option<Coverage>,
    painted: Vec<usize>,
    max_binding: u64,
    empty: wgpu::Buffer,
    pub overflow: Option<Overflow>,
    clear_pipeline: wgpu::RenderPipeline,
    clear_masked: Vec<Option<wgpu::RenderPipeline>>,
    clear_layout: wgpu::PipelineLayout,
    coverage_shader: wgpu::ShaderModule,
    listed_pipelines: [wgpu::RenderPipeline; 4],
    listed_tri_pipelines: [wgpu::RenderPipeline; 4],
    lit_pipelines: [[wgpu::RenderPipeline; 4]; 4],
    lean_pipelines: [wgpu::RenderPipeline; 4],
    cull_pipeline: wgpu::ComputePipeline,
    cull_tri_pipeline: wgpu::ComputePipeline,
    list_layout: wgpu::BindGroupLayout,
    cull_layout: wgpu::BindGroupLayout,
    culls: Option<Culls>,
    copy_cull_draws: bool,
    tri_pipelines: [wgpu::RenderPipeline; 4],
    tint_pipelines: [wgpu::RenderPipeline; 2],
    composite_shader: wgpu::ShaderModule,
    composite_pipelines: Vec<(wgpu::TextureFormat, [wgpu::RenderPipeline; 2])>,
    view: wgpu::Buffer,
    moved: wgpu::Buffer,
    moved_by: [i32; 2],
    emphasis: Grown,
    looks: Grown,
    look_of: Grown,
    shared: Option<wgpu::BindGroup>,
    layers: Vec<LayerBuffers>,
    tones: Grown,
    placements: wgpu::Buffer,
    placement_cursor: u32,
    cull_allocations: u32,
    vis_preds: wgpu::Buffer,
    visible_layers: [u32; 4],
    visible_elements: u32,
    coverage: Option<Coverage>,
    more_coverage: Option<Coverage>,
    lit: Option<Coverage>,
    lit_slots: Vec<Option<usize>>,
    lit_whole: bool,
    composite_bind: Option<wgpu::BindGroup>,
    visible: u32,
    used: (u32, u32),
    background: [f32; 3],
    mirror: bool,
    changed: bool,
    key: Vec<u8>,
    target: Option<(wgpu::TextureFormat, bool)>,
    board: Option<Board>,
    board_layout: wgpu::BindGroupLayout,
    board_shader: wgpu::ShaderModule,
    board_pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    spare: Option<Board>,
    base: Option<Base>,
    pending: Option<Pending>,
    camera: Option<Camera>,
    full_ms: Option<f32>,
    guess_ms_per_unit: f64,
    frame_ms: f32,
    ui_ms: [f32; 4],
    ui_at: usize,
    share: f32,
    exact_due: bool,
    still_frames: u32,
    damage: Option<Vec<(u32, (V2, V2))>>,
    slices_key: Option<Vec<u8>>,
    channels: Vec<usize>,
    #[cfg(test)]
    keep_all: bool,
    overview: Option<Board>,
    overview_rest: Vec<u8>,
    overview_colours: Vec<u8>,
    overview_outdated: bool,
    scene_id: u64,
    stamps: Option<Arc<PassStamps>>,
}

struct Lit {
    layer: usize,
    slot: u32,
    ranges: [Vec<Range<u32>>; 2],
}

struct Pending {
    key: Vec<u8>,
    view: View,
    camera: Camera,
    channels: Vec<usize>,
    culled: Vec<bool>,
    damage: Vec<(u32, (V2, V2))>,
    left: f64,
    total: f64,
    bands: u32,
    slices_done: u32,
    bands_done: u32,
}

struct Base {
    camera: Camera,
    view: View,
    shift: [i32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow {
    pub layer: usize,
    pub primitives: usize,
    pub room: usize,
}

struct LayerBuffers {
    prims: Grown,
    tris: Grown,
    palette: Grown,
    pages: Grown,
    chunks: Chunks,
    tinted: bool,
    bind: wgpu::BindGroup,
    prim_count: u32,
    tri_count: u32,
    images: Vec<GpuImage>,
    lod_floor: f32,
    extent: Extent,
    scanned: bool,
    lean: Lists,
}

struct GpuImage {
    quad: wgpu::Buffer,
    bind: wgpu::BindGroup,
    min: [f64; 2],
    max: [f64; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Quad {
    rect: [f32; 4],
    target_size: [f32; 2],
    pad: [f32; 2],
}

struct Culls {
    counts: Vec<[u32; 2]>,
    caps: Vec<[u32; 2]>,
    start: wgpu::Buffer,
    draws: wgpu::Buffer,
    copied: Option<wgpu::Buffer>,
    near: wgpu::Buffer,
    windows: Vec<[u64; 2]>,
    slot_bytes: u64,
    binds: Vec<[(wgpu::BindGroup, wgpu::BindGroup); 2]>,
}

impl Culls {
    fn arguments(&self) -> &wgpu::Buffer {
        self.copied.as_ref().unwrap_or(&self.draws)
    }
}

// Forced by the Intel D3D12 driver: an indirect draw after a plain draw in one pass can read the arguments from before the compute pass that wrote them, so the draw reads a copy.
fn reads_stale_indirect_arguments(adapter: &wgpu::AdapterInfo) -> bool {
    adapter.backend == wgpu::Backend::Dx12 && adapter.vendor == 0x8086
}

struct Board {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    format: wgpu::TextureFormat,
    linear: bool,
    size: (u32, u32),
    fresh: bool,
    camera: Camera,
    used: (u32, u32),
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Tone {
    head: [i32; 4],
    run: [i32; 4],
    color: [f32; 4],
    bright: [f32; 4],
    paint: [i32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Placement {
    rect: [f32; 4],
    target_size: [f32; 2],
    linear_out: u32,
    layer_count: u32,
    background: [f32; 4],
    mirror: u32,
    pad: u32,
    used: [u32; 2],
    warp: [f32; 4],
    overview_warp: [f32; 4],
    overview_used: [u32; 2],
    overview: u32,
    pad2: u32,
}

pub(crate) fn color_pass<'a>(encoder: &'a mut wgpu::CommandEncoder, label: &str, view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>, stamps: Option<wgpu::RenderPassTimestampWrites<'_>>) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
        depth_stencil_attachment: None,
        timestamp_writes: stamps,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl Renderer {
    pub fn new(device: &wgpu::Device) -> Renderer {
        let limit = u64::from(device.limits().max_storage_buffer_binding_size).min(device.limits().max_buffer_size);
        Renderer::with_limit(device, limit)
    }

    pub fn with_limit(device: &wgpu::Device, max_binding: u64) -> Renderer {
        let discrete = device.adapter_info().device_type == wgpu::DeviceType::DiscreteGpu;
        let storage = |binding| layout_entry(binding, buffer_type(wgpu::BufferBindingType::Storage { read_only: true }, false));
        let shared_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kelvin shared"),
            entries: &[layout_entry(0, buffer_type(wgpu::BufferBindingType::Uniform, true)), storage(1), storage(2), storage(3), layout_entry(4, buffer_type(wgpu::BufferBindingType::Uniform, false)), layout_entry(5, buffer_type(wgpu::BufferBindingType::Uniform, false))],
        });
        let layer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kelvin layer"),
            entries: &[
                storage(0),
                storage(1),
                wgpu::BindGroupLayoutEntry { visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT, ..storage(2) },
                wgpu::BindGroupLayoutEntry { visibility: wgpu::ShaderStages::VERTEX, ..storage(3) },
            ],
        });
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kelvin composite"),
            entries: &[
                layout_entry(0, buffer_type(wgpu::BufferBindingType::Uniform, true)),
                storage(1),
                layout_entry(2, texture_type(wgpu::TextureViewDimension::D2Array)),
                layout_entry(3, texture_type(wgpu::TextureViewDimension::D2Array)),
                layout_entry(4, texture_type(wgpu::TextureViewDimension::D2Array)),
                layout_entry(5, texture_type(wgpu::TextureViewDimension::D2Array)),
            ],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kelvin image"),
            entries: &[layout_entry(0, buffer_type(wgpu::BufferBindingType::Uniform, false)), layout_entry(1, texture_type(wgpu::TextureViewDimension::D2))],
        });
        let board_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kelvin board"),
            entries: &[
                layout_entry(0, buffer_type(wgpu::BufferBindingType::Uniform, true)),
                layout_entry(1, texture_type(wgpu::TextureViewDimension::D2)),
                layout_entry(2, texture_type(wgpu::TextureViewDimension::D2)),
            ],
        });
        let board_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kelvin board"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/board.wgsl").into()),
        });
        let image_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kelvin image"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/image.wgsl").into()),
        });
        let image_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kelvin image"),
            bind_group_layouts: &[Some(&image_layout)],
            immediate_size: 0,
        });
        let make_image = || device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kelvin image"),
            layout: Some(&image_pipeline_layout),
            vertex: wgpu::VertexState { module: &image_shader, entry_point: Some("image_vertex"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &image_shader,
                entry_point: Some("image_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: PAINT_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let coverage_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kelvin coverage"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/coverage.wgsl").into()),
        });
        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kelvin composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/composite.wgsl").into()),
        });
        let coverage_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kelvin coverage"),
            bind_group_layouts: &[Some(&shared_layout), Some(&layer_layout)],
            immediate_size: 0,
        });
        let list_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("kelvin list"), entries: &[storage(0)] });
        let writable = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: buffer_type(wgpu::BufferBindingType::Storage { read_only: false }, false), count: None };
        let near = wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::COMPUTE, ty: buffer_type(wgpu::BufferBindingType::Storage { read_only: true }, true), count: None };
        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("kelvin cull"), entries: &[writable(1), writable(2), near] });
        let listed_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kelvin listed"),
            bind_group_layouts: &[Some(&shared_layout), Some(&layer_layout), Some(&list_layout)],
            immediate_size: 0,
        });
        let cull_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kelvin cull"),
            bind_group_layouts: &[Some(&shared_layout), Some(&layer_layout), Some(&cull_layout)],
            immediate_size: 0,
        });
        let single = [wgpu::ColorWrites::RED, wgpu::ColorWrites::GREEN, wgpu::ColorWrites::BLUE, wgpu::ColorWrites::ALPHA];
        let coverage_pipeline = |layout: &wgpu::PipelineLayout, vertex: &str, fragment: &str, topology, mask| {
            let max = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &coverage_shader, entry_point: Some(vertex), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &coverage_shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COVERAGE_FORMAT,
                        blend: Some(wgpu::BlendState { color: max, alpha: max }),
                        write_mask: mask,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let tint_pipeline = |vertex: &str, fragment: &str, topology| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&coverage_pipeline_layout),
                vertex: wgpu::VertexState { module: &coverage_shader, entry_point: Some(vertex), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &coverage_shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: PAINT_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let list = wgpu::PrimitiveTopology::TriangleList;
        let pipelines = |layout: &wgpu::PipelineLayout, vertex: &str, fragment: &str| single.map(|m| coverage_pipeline(layout, vertex, fragment, list, m));
        let make_lean = || single.map(|m| {
            let max = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("kelvin lean"),
                layout: Some(&listed_pipeline_layout),
                vertex: wgpu::VertexState { module: &coverage_shader, entry_point: Some("lean_vertex"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology: list, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &coverage_shader,
                    entry_point: Some("lean_fragment"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: COVERAGE_FORMAT, blend: Some(wgpu::BlendState { color: max, alpha: max }), write_mask: m })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let clear_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("kelvin clear"), bind_group_layouts: &[], immediate_size: 0 });
        let make_clear = || device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kelvin clear"),
            layout: Some(&clear_layout),
            vertex: wgpu::VertexState { module: &coverage_shader, entry_point: Some("clear_vertex"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &coverage_shader,
                entry_point: Some("clear_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COVERAGE_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let cull_pipeline_for = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&cull_pipeline_layout),
                module: &coverage_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (image_pipeline, listed_pipelines, tri_pipelines, listed_tri_pipelines, lit_pipelines, lean_pipelines, clear_pipeline, cull_pipeline, cull_tri_pipeline, tint_pipelines) = std::thread::scope(|s| {
            let image = s.spawn(make_image);
            let listed = s.spawn(|| pipelines(&listed_pipeline_layout, "prim_listed_vertex", "prim_cover_fragment"));
            let tri = s.spawn(|| pipelines(&coverage_pipeline_layout, "tri_vertex", "tri_cover_fragment"));
            let listed_tri = s.spawn(|| pipelines(&listed_pipeline_layout, "tri_listed_vertex", "tri_cover_fragment"));
            let lit = [
                s.spawn(|| pipelines(&coverage_pipeline_layout, "prim_lit_vertex", "prim_lit_fragment")),
                s.spawn(|| pipelines(&listed_pipeline_layout, "prim_lit_listed_vertex", "prim_lit_fragment")),
                s.spawn(|| pipelines(&coverage_pipeline_layout, "tri_lit_vertex", "tri_lit_fragment")),
                s.spawn(|| pipelines(&listed_pipeline_layout, "tri_lit_listed_vertex", "tri_lit_fragment")),
            ];
            let lean = s.spawn(make_lean);
            let clear = s.spawn(make_clear);
            let cull = s.spawn(|| cull_pipeline_for("cull_prims"));
            let cull_tri = s.spawn(|| cull_pipeline_for("cull_tris"));
            let tint = [s.spawn(|| tint_pipeline("prim_vertex", "prim_tint_fragment", list)), s.spawn(|| tint_pipeline("tri_vertex", "tri_tint_fragment", list))];
            (joined(image), joined(listed), joined(tri), joined(listed_tri), lit.map(joined), joined(lean), joined(clear), joined(cull), joined(cull_tri), tint.map(joined))
        });
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kelvin view"),
            size: VIEW_STRIDE * VIEW_SLOTS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let moved = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kelvin moved"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let placements = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kelvin placements"),
            size: PLACEMENT_STRIDE * u64::from(PLACEMENTS),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Renderer {
            serial: staged::next_serial(),
            max_binding,
            empty: storage_buffer(device, "kelvin empty", 64),
            overflow: None,
            moved,
            moved_by: [0; 2],
            emphasis: Grown::new(device, "kelvin emphasis", 4096, max_binding),
            looks: Grown::new(device, "kelvin looks", 4096, max_binding),
            look_of: Grown::new(device, "kelvin look ids", 4096, max_binding),
            tones: Grown::new(device, "kelvin tones", 64 * std::mem::size_of::<Tone>() as u64, max_binding),
            shared_layout,
            layer_layout,
            composite_layout,
            image_layout,
            image_pipeline,
            paint: None,
            painted: Vec::new(),
            clear_pipeline,
            clear_masked: (0..16).map(|_| None).collect(),
            clear_layout,
            coverage_shader,
            listed_pipelines,
            listed_tri_pipelines,
            lit_pipelines,
            lean_pipelines,
            cull_pipeline,
            cull_tri_pipeline,
            list_layout,
            cull_layout,
            culls: None,
            copy_cull_draws: reads_stale_indirect_arguments(&device.adapter_info()),
            tri_pipelines,
            tint_pipelines,
            composite_shader,
            composite_pipelines: Vec::new(),
            view,
            shared: None,
            layers: Vec::new(),
            placements,
            placement_cursor: 0,
            cull_allocations: 0,
            vis_preds: device.create_buffer(&wgpu::BufferDescriptor { label: Some("kelvin visibility predicates"), size: (VIS_PRED_LIMIT * std::mem::size_of::<VisPred>()) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
            visible_layers: [u32::MAX; 4],
            visible_elements: u32::MAX,
            coverage: None,
            more_coverage: None,
            lit: None,
            lit_slots: Vec::new(),
            lit_whole: false,
            composite_bind: None,
            visible: 0,
            used: (1, 1),
            background: [0.0; 3],
            mirror: false,
            changed: true,
            key: Vec::new(),
            target: None,
            board: None,
            board_layout,
            board_shader,
            board_pipelines: Vec::new(),
            spare: None,
            base: None,
            pending: None,
            camera: None,
            full_ms: None,
            guess_ms_per_unit: if discrete { GUESS_MS_PER_UNIT_DISCRETE } else { GUESS_MS_PER_UNIT },
            frame_ms: if discrete { FRAME_MS_DISCRETE } else { FRAME_MS },
            ui_ms: [0.0; 4],
            ui_at: 0,
            share: 0.0,
            exact_due: false,
            still_frames: 0,
            damage: None,
            slices_key: None,
            channels: Vec::new(),
            #[cfg(test)]
            keep_all: false,
            overview: None,
            overview_rest: Vec::new(),
            overview_colours: Vec::new(),
            overview_outdated: false,
            scene_id: 0,
            stamps: None,
        }
    }

    pub fn scene_id(&self) -> u64 {
        self.scene_id
    }

    pub fn frame_overhead(&mut self, ui_ms: f32) {
        self.ui_ms[self.ui_at % self.ui_ms.len()] = ui_ms;
        self.ui_at += 1;
    }

    fn part_budget_ms(&self) -> f32 {
        let ui = self.ui_ms.iter().copied().fold(0.0, f32::max);
        (self.frame_ms - ui).clamp(MIN_PART_MS, PART_BUDGET_MS)
    }

    pub fn set_vis_preds(&mut self, queue: &wgpu::Queue, preds: &[VisPred]) {
        assert!(preds.len() <= VIS_PRED_LIMIT, "at most {VIS_PRED_LIMIT} visibility predicates");
        if !preds.is_empty() {
            queue.write_buffer(&self.vis_preds, 0, bytemuck::cast_slice(preds));
        }
        self.changed = true;
    }

    pub fn set_visible_sets(&mut self, layers: [u32; 4], elements: u32) {
        if (self.visible_layers, self.visible_elements) != (layers, elements) {
            self.visible_layers = layers;
            self.visible_elements = elements;
            self.changed = true;
        }
    }

    pub fn set_page_table(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layer: usize, table: &[u32]) {
        self.grow_layers(device, layer + 1);
        let words: Vec<u32> = std::iter::once(table.len() as u32).chain(table.iter().copied()).collect();
        let target = &mut self.layers[layer];
        if target.pages.write(device, queue, &words, None) {
            target.bind = layer_bind(device, &self.layer_layout, [&target.prims, &target.tris, &target.palette, &target.pages]);
        }
        self.changed = true;
    }

    pub fn set_full_draw_ms(&mut self, ms: f32) {
        self.full_ms = Some(ms);
    }

    pub fn share(&self) -> f32 {
        self.share
    }

    pub fn measured(&mut self, gpu_ms: f32, share: f32) {
        if share >= MEASURED_SHARE {
            self.full_ms = Some(gpu_ms / share);
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some() || self.exact_due || self.changed
    }

    pub(crate) fn redraw_all(&mut self) {
        self.changed = true;
    }

    pub fn prepare_targets(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.composite_pipelines.iter().any(|(f, _)| *f == format) {
            return;
        }
        let (composite, board) = std::thread::scope(|s| {
            let one = s.spawn(|| self.composite_pipeline(device, format, false));
            let two = s.spawn(|| self.composite_pipeline(device, format, true));
            let board = s.spawn(|| self.board_pipeline(device, format));
            ([joined(one), joined(two)], joined(board))
        });
        self.composite_pipelines.push((format, composite));
        if !self.board_pipelines.iter().any(|(f, _)| *f == format) {
            self.board_pipelines.push((format, board));
        }
    }

    pub fn composite(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, target: CompositeTarget, rect: [f32; 4]) {
        self.target = (!target.format.is_srgb()).then_some((target.format, target.linear));
        let fits = rect[2] as u32 == self.used.0 && rect[3] as u32 == self.used.1;
        let ready = self.board.as_ref().is_some_and(|b| fits && b.fresh && b.format == target.format && b.linear == target.linear);
        if !ready {
            let layers = if self.pending.is_some() { 0 } else { self.visible };
            self.draw_composite(device, queue, pass, target, rect, layers);
            return;
        }
        if !self.board_pipelines.iter().any(|(f, _)| *f == target.format) {
            let pipeline = self.board_pipeline(device, target.format);
            self.board_pipelines.push((target.format, pipeline));
        }
        let board = self.board.as_ref().expect("checked above");
        let now = self.camera.filter(|now| *now != board.camera || self.used != board.used);
        let Some(now) = now else {
            let offset = self.place(queue, target, rect, 0);
            let pipeline = &self.board_pipelines.iter().find(|(f, _)| *f == target.format).expect("pipeline made above").1;
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.board.as_ref().expect("checked above").bind, &[offset]);
            pass.draw(0..4, 0..1);
            return;
        };
        let to_board = warp(board, &now, self.used, self.mirror);
        let used = board.used;
        let overview = self.overview.as_ref().filter(|o| o.fresh && o.format == board.format && o.linear == board.linear);
        let under = overview.map(|o| (warp(o, &now, self.used, self.mirror), o.used));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kelvin board preview"),
            layout: &self.board_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.placements, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<Placement>() as u64) }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&board.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&overview.unwrap_or(board).view) },
            ],
        });
        let offset = self.place_warped(queue, target, rect, to_board, used, under, 0);
        let pipeline = &self.board_pipelines.iter().find(|(f, _)| *f == target.format).expect("pipeline made above").1;
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[offset]);
        pass.draw(0..4, 0..1);
    }

    fn place(&mut self, queue: &wgpu::Queue, target: CompositeTarget, rect: [f32; 4], layers: u32) -> u32 {
        self.place_warped(queue, target, rect, [1.0, 0.0, 0.0, 1.0], self.used, None, layers)
    }

    fn place_warped(&mut self, queue: &wgpu::Queue, target: CompositeTarget, rect: [f32; 4], warp: [f32; 4], used: (u32, u32), under: Option<([f32; 4], (u32, u32))>, layers: u32) -> u32 {
        let [r, g, b] = self.background;
        let placement = Placement {
            rect,
            target_size: [target.size[0] as f32, target.size[1] as f32],
            linear_out: u32::from(target.linear),
            layer_count: layers,
            background: [r, g, b, 1.0],
            mirror: u32::from(self.mirror),
            pad: 0,
            used: [used.0, used.1],
            warp,
            overview_warp: under.map_or([0.0; 4], |u| u.0),
            overview_used: under.map_or([0; 2], |u| [u.1.0, u.1.1]),
            overview: u32::from(under.is_some()),
            pad2: 0,
        };
        let offset = u64::from(self.placement_cursor % PLACEMENTS) * PLACEMENT_STRIDE;
        self.placement_cursor += 1;
        queue.write_buffer(&self.placements, offset, bytemuck::bytes_of(&placement));
        offset as u32
    }

    fn draw_composite(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, target: CompositeTarget, rect: [f32; 4], layers: u32) {
        if !self.composite_pipelines.iter().any(|(f, _)| *f == target.format) {
            let pipelines = [false, true].map(|two| self.composite_pipeline(device, target.format, two));
            self.composite_pipelines.push((target.format, pipelines));
        }
        let (Some(coverage), Some(paint), Some(lit)) = (&self.coverage, &self.paint, &self.lit) else { return };
        if self.composite_bind.is_none() {
            self.composite_bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("kelvin composite"),
                layout: &self.composite_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.placements,
                            offset: 0,
                            size: wgpu::BufferSize::new(std::mem::size_of::<Placement>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry { binding: 1, resource: self.tones.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&coverage.sample) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&paint.sample) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&lit.sample) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.more_coverage.as_ref().unwrap_or(coverage).sample) },
                ],
            }));
        }
        let offset = u64::from(self.place(queue, target, rect, layers));
        let pipelines = &self.composite_pipelines.iter().find(|(f, _)| *f == target.format).expect("pipeline made above").1;
        pass.set_pipeline(&pipelines[usize::from(self.more_coverage.is_some())]);
        pass.set_bind_group(0, self.composite_bind.as_ref(), &[offset as u32]);
        pass.draw(0..4, 0..1);
    }

    fn board_pipeline(&self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kelvin board"),
            bind_group_layouts: &[Some(&self.board_layout)],
            immediate_size: 0,
        });
        target_pipeline(device, &layout, &self.board_shader, "board", format, &[])
    }

    fn composite_pipeline(&self, device: &wgpu::Device, format: wgpu::TextureFormat, two_arrays: bool) -> wgpu::RenderPipeline {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kelvin composite"),
            bind_group_layouts: &[Some(&self.composite_layout)],
            immediate_size: 0,
        });
        target_pipeline(device, &layout, &self.composite_shader, "composite", format, &[("TWO_ARRAYS", f64::from(u8::from(two_arrays)))])
    }
}

fn warp(board: &Board, now: &Camera, used: (u32, u32), mirror: bool) -> [f32; 4] {
    let k = board.camera.pixels_per_nm / now.pixels_per_nm;
    let side = if mirror { -1.0 } else { 1.0 };
    let offset = |axis: usize, sign: f64, have: u32, need: u32| {
        f64::from(have) / 2.0 - f64::from(need) / 2.0 * k + sign * (now.center[axis] - board.camera.center[axis]) * board.camera.pixels_per_nm
    };
    let t = [offset(0, side, board.used.0, used.0), offset(1, 1.0, board.used.1, used.1)];
    [k as f32, t[0] as f32, t[1] as f32, if k == 1.0 { 1.0 } else { 0.0 }]
}

fn target_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, name: &str, format: wgpu::TextureFormat, constants: &[(&str, f64)]) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(layout),
        vertex: wgpu::VertexState { module: shader, entry_point: Some(&format!("{name}_vertex")), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(&format!("{name}_fragment")),
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn joined<T>(handle: std::thread::ScopedJoinHandle<'_, T>) -> T {
    handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn texture_type(view_dimension: wgpu::TextureViewDimension) -> wgpu::BindingType {
    wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension, multisampled: false }
}

fn buffer_type(ty: wgpu::BufferBindingType, has_dynamic_offset: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer { ty, has_dynamic_offset, min_binding_size: None }
}

fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE, ty, count: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::frame::target_capacity;

    fn reallocations(path: impl Iterator<Item = (u32, u32)>) -> usize {
        let mut current = None;
        let mut count = 0;
        for size in path {
            let capacity = target_capacity(current, size);
            assert!(capacity.0 >= size.0 && capacity.1 >= size.1, "the texture holds the used size: {capacity:?} for {size:?}");
            if current != Some(capacity) {
                count += 1;
                current = Some(capacity);
            }
        }
        count
    }

    #[test]
    fn a_layer_over_the_binding_limit_draws_what_fits_and_reports_the_rest() {
        use crate::scene::{LayerStyle, Shape};
        use kelvin_engine::geom::V2;
        let (device, queue) = crate::headless::headless_device();
        let mut scene = Scene::new([0.0; 3]);
        let layer = scene.add_layer(LayerStyle { color: [1.0; 3], opacity: 1.0, visible: true });
        for k in 0..1500 {
            scene.insert(layer, &Shape::Circle { center: V2::new(k * 1000, 0), radius: 400 });
        }
        assert_eq!(scene.primitive_count(), 1500);
        let mut renderer = Renderer::with_limit(&device, 1000 * std::mem::size_of::<GpuPrim>() as u64);
        renderer.upload(&device, &queue, &scene);
        assert_eq!(renderer.overflow, Some(Overflow { layer: 0, primitives: 1500, room: 1000 }));
        let camera = Camera::fit(V2::new(0, -1000), V2::new(1_500_000, 1000), (400, 100), 4.0);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("limit test") });
        renderer.render_layers(&device, &queue, &mut encoder, &scene, &camera, (400, 100));
        queue.submit([encoder.finish()]);
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("the frame finishes without a validation error");
    }

    #[test]
    fn a_resize_drag_makes_the_textures_once_in_two_steps_and_a_shrink_keeps_them() {
        let grow = reallocations((1000..=1700).map(|w| (w, 800)));
        assert_eq!(grow, 3, "the first textures fit the first size; growing by 700 points makes them twice more, once for 512 points");
        let shrink = reallocations((1000..=1700).rev().map(|w| (w, 800)));
        assert_eq!(shrink, 1, "a shrink of 700 points keeps the first textures");
        assert_eq!(target_capacity(None, (1000, 800)), (1000, 800), "the first textures have the size of the canvas");
        let wiggle = reallocations((0..400).map(|k| (1400 + (k * 37) % 300, 900 + (k * 11) % 200)));
        assert!(wiggle <= 3, "a size that moves inside 300 points keeps one texture: {wiggle}");
    }
}
