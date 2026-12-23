// Port of KiCad 10.0.8 3d-viewer/3d_canvas/eda_3d_canvas.cpp (DoRePaint): the 3D board renderer of a window, which
// draws into a texture of its own and composites it into the window's pass.

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;

use super::camera::TrackBall;
use super::marks::{Marks, Sheet};
use super::gpu::{sample_count, Renderer3d, DEPTH_STENCIL_FORMAT, SAMPLE_COUNT};
use super::render_3d_opengl::{redraw, Frame, GlState, SceneLists};
use super::spheres_gizmo::SpheresGizmo;
use super::TARGET_FORMAT;
use crate::CompositeTarget;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Placement {
    rect: [f32; 4],
    target_size: [f32; 2],
    linear_out: u32,
    pad: u32,
}

struct Targets {
    size: (u32, u32),
    samples: u32,
    multisampled: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    resolved_texture: wgpu::Texture,
    resolved: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

pub struct Canvas3d {
    supported: Vec<(u32, bool)>,
    renderers: Vec<(u32, Renderer3d)>,
    state: GlState,
    targets: Option<Targets>,
    placement: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    marks: Marks,
}

pub(super) fn texture(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, sample_count: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub(super) fn encode_frame(renderer: &Renderer3d, frame: &Frame, encoder: &mut wgpu::CommandEncoder, multisampled: Option<&wgpu::TextureView>, depth: &wgpu::TextureView, resolve: &wgpu::TextureView) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("model3d"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: multisampled.unwrap_or(resolve),
            depth_slice: None,
            resolve_target: multisampled.map(|_| resolve),
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: if multisampled.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
            stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Discard }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    renderer.draw(&mut pass, frame);
}

impl Canvas3d {
    pub fn new(device: &wgpu::Device) -> Canvas3d {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model3d composite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("model3d composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/model3d_composite.wgsl").into()),
        });
        let placement = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model3d placement"),
            size: std::mem::size_of::<Placement>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Canvas3d {
            supported: Vec::new(),
            renderers: Vec::new(),
            state: GlState::default(),
            targets: None,
            placement,
            layout,
            shader,
            pipelines: Vec::new(), marks: Marks::new(device),
        }
    }

    fn supported_samples(&mut self, device: &wgpu::Device, wanted: u32) -> u32 {
        let mut count = wanted;
        while count > 1 {
            let known = self.supported.iter().find(|(candidate, _)| *candidate == count).map(|(_, supported)| *supported);
            let supported = known.unwrap_or_else(|| {
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
                let _color = texture(device, "model3d probe color", (1, 1), TARGET_FORMAT, count, attachment);
                let _depth = texture(device, "model3d probe depth", (1, 1), DEPTH_STENCIL_FORMAT, count, attachment);
                let supported = pollster::block_on(scope.pop()).is_none();
                self.supported.push((count, supported));
                supported
            });
            if supported {
                return count;
            }
            count /= 2;
        }
        1
    }

    pub fn reset_scene(&mut self) {
        self.renderers.clear();
        self.state = GlState::default();
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32), samples: u32) {
        let size = (size.0.max(1), size.1.max(1));
        if self.targets.as_ref().is_some_and(|targets| targets.size == size && targets.samples == samples) {
            return;
        }
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let resolved_texture = texture(device, "model3d window", size, TARGET_FORMAT, 1, attachment | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let resolved = resolved_texture.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model3d composite"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.placement.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&resolved) },
            ],
        });
        self.targets = Some(Targets {
            size,
            samples,
            multisampled: (samples > 1).then(|| texture(device, "model3d color", size, TARGET_FORMAT, samples, attachment).create_view(&Default::default())),
            depth: texture(device, "model3d depth", size, DEPTH_STENCIL_FORMAT, samples, attachment).create_view(&Default::default()),
            resolved_texture,
            resolved,
            bind,
        });
    }

    pub fn show_picture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, rgba: &[u8], size: (u32, u32)) {
        self.ensure_targets(device, size, SAMPLE_COUNT);
        let targets = self.targets.as_ref().expect("made above");
        queue.write_texture(
            targets.resolved_texture.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
            wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        );
    }

    pub fn studio_target(&mut self, device: &wgpu::Device, size: (u32, u32)) -> &wgpu::TextureView {
        self.ensure_targets(device, size, 1);
        &self.targets.as_ref().expect("made above").resolved
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        adapter: &BoardAdapter,
        lists: &SceneLists,
        camera: &TrackBall,
        navigator: &SpheresGizmo,
        highlighted: &[usize],
        size: (u32, u32),
        is_moving: bool,
    ) {
        let samples = self.supported_samples(device, sample_count(&adapter.cfg, is_moving));
        self.ensure_targets(device, size, samples);
        let targets = self.targets.as_ref().expect("made above");
        let at = match self.renderers.iter().position(|(count, _)| *count == samples) {
            Some(at) => at,
            None => {
                let mut renderer = Renderer3d::new(device, queue, TARGET_FORMAT, samples);
                renderer.upload(device, queue, lists);
                self.renderers.push((samples, renderer));
                self.renderers.len() - 1
            }
        };
        let renderer = &mut self.renderers[at].1;
        let frame = redraw(adapter, lists, &mut self.state, camera, Some(navigator), highlighted, is_moving);
        renderer.prepare(device, queue, &frame);
        encode_frame(renderer, &frame, encoder, targets.multisampled.as_ref(), &targets.depth, &targets.resolved);
    }

    pub fn set_marks(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, adapter: &BoardAdapter, sheets: &[Sheet]) {
        self.marks.set(device, queue, adapter, sheets);
    }

    pub fn aim_marks(&mut self, camera: &TrackBall) {
        self.marks.aim(camera);
    }

    pub fn composite(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, target: CompositeTarget, rect: [f32; 4]) {
        let Some(targets) = &self.targets else { return };
        if !self.pipelines.iter().any(|(format, _)| *format == target.format) {
            let pipeline = composite_pipeline(device, &self.layout, &self.shader, target.format);
            self.pipelines.push((target.format, pipeline));
        }
        let placement = Placement { rect, target_size: [target.size[0] as f32, target.size[1] as f32], linear_out: u32::from(target.linear), pad: 0 };
        queue.write_buffer(&self.placement, 0, bytemuck::bytes_of(&placement));
        let pipeline = &self.pipelines.iter().find(|(format, _)| *format == target.format).expect("made above").1;
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &targets.bind, &[]);
        pass.draw(0..4, 0..1);
        self.marks.draw(device, queue, pass, target, rect);
    }
}

fn composite_pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, shader: &wgpu::ShaderModule, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("model3d composite"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("model3d composite"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: shader, entry_point: Some("composite_vertex"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("composite_fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
