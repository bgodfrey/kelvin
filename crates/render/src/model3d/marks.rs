use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;

use super::camera::TrackBall;
use super::glm::{self, Mat4};
use super::post_machining::layer_z_pos;
use crate::CompositeTarget;

pub struct Sheet {
    pub layer: PcbLayerId,
    pub triangles: Vec<([[i32; 2]; 3], [f32; 4])>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    at: [f32; 3],
    colour: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Place {
    mvp: [[f32; 4]; 4],
    rect: [f32; 4],
    target_size: [f32; 2],
    linear_out: u32,
    pad: u32,
}

pub(super) struct Marks {
    vertices: Option<wgpu::Buffer>,
    sheets: Vec<(f32, Range<u32>)>,
    mvp: Mat4,
    camera_z: f32,
    place: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    bind: wgpu::BindGroup,
    shader: wgpu::ShaderModule,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Marks {
    pub(super) fn new(device: &wgpu::Device) -> Marks {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model3d marks"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let place = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model3d marks placement"),
            size: std::mem::size_of::<Place>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("model3d marks"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: place.as_entire_binding() }] });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("model3d marks"), source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/model3d_marks.wgsl").into()) });
        Marks { vertices: None, sheets: Vec::new(), mvp: glm::IDENTITY, camera_z: 1.0, place, layout, bind, shader, pipelines: Vec::new() }
    }

    pub(super) fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, adapter: &BoardAdapter, sheets: &[Sheet]) {
        let unit = adapter.biu_to_3d_units;
        let mut vertices: Vec<Vertex> = Vec::new();
        self.sheets.clear();
        for sheet in sheets.iter().filter(|sheet| !sheet.triangles.is_empty()) {
            let (high, low) = layer_z_pos(adapter, sheet.layer);
            let z = if high + low >= 0.0 { high } else { low };
            let from = vertices.len() as u32;
            for (corners, colour) in &sheet.triangles {
                vertices.extend(corners.iter().map(|&[x, y]| Vertex { at: [(f64::from(x) * unit) as f32, (f64::from(-y) * unit) as f32, z], colour: *colour }));
            }
            self.sheets.push((z, from..vertices.len() as u32));
        }
        self.vertices = (!vertices.is_empty()).then(|| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("model3d marks"),
                size: std::mem::size_of_val(vertices.as_slice()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&vertices));
            buffer
        });
    }

    pub(super) fn aim(&mut self, camera: &TrackBall) {
        self.mvp = glm::mul(&camera.projection_matrix, &camera.view_matrix);
        self.camera_z = camera.pos[2];
    }

    pub(super) fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, target: CompositeTarget, rect: [f32; 4]) {
        if self.vertices.is_none() {
            return;
        }
        if !self.pipelines.iter().any(|(format, _)| *format == target.format) {
            let pipeline = pipeline(device, &self.layout, &self.shader, target.format);
            self.pipelines.push((target.format, pipeline));
        }
        let place = Place { mvp: self.mvp, rect, target_size: [target.size[0] as f32, target.size[1] as f32], linear_out: u32::from(target.linear), pad: 0 };
        queue.write_buffer(&self.place, 0, bytemuck::bytes_of(&place));
        let (Some(vertices), Some((_, pipeline))) = (&self.vertices, self.pipelines.iter().find(|(format, _)| *format == target.format)) else { return };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        let mut far_first: Vec<&(f32, Range<u32>)> = self.sheets.iter().collect();
        far_first.sort_by(|a, b| if self.camera_z >= 0.0 { a.0.total_cmp(&b.0) } else { b.0.total_cmp(&a.0) });
        for (_, range) in far_first {
            pass.draw(range.clone(), 0..1);
        }
    }
}

fn pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, shader: &wgpu::ShaderModule, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("model3d marks"), bind_group_layouts: &[Some(layout)], immediate_size: 0 });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("model3d marks"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("marks_vertex"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4] })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("marks_fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
