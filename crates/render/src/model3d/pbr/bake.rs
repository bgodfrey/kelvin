use bytemuck::{Pod, Zeroable};

use super::scene::{BakeLayer, BakeShape, StudioScene};
use super::util::{bind_group, bind_layout, color_pass, data_buffer, float_texture, mip_count, pipeline, sampler_entry, shader, subview, texture, uniform_buffer, uniform_entry, PipelineSpec, TextureSpec};

const TILE: u32 = 2048;
const BAKE_SAMPLES: u32 = 4;
pub const SURFACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct TileUniform {
    world: [f32; 4],
    full: [f32; 4],
    tile: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct BlurUniform {
    pub direction: [i32; 2],
    pub sigma: [f32; 2],
    pub shown: [f32; 4],
    pub texel_mm: [f32; 4],
}

#[derive(Clone)]
pub struct Mipper {
    layout: wgpu::BindGroupLayout,
    pipelines: Vec<(wgpu::TextureFormat, &'static str, wgpu::RenderPipeline)>,
    shader: wgpu::ShaderModule,
    sampler: wgpu::Sampler,
}

impl Mipper {
    pub fn new(device: &wgpu::Device) -> Mipper {
        let layout = bind_layout(device, "studio mip", &[
            float_texture(0, wgpu::TextureViewDimension::D2),
            sampler_entry(1, wgpu::SamplerBindingType::Filtering),
            uniform_entry(2, false),
        ]);
        Mipper {
            layout,
            pipelines: Vec::new(),
            shader: shader(device, "studio mip", include_str!("../../shaders/studio_mip.wgsl")),
            sampler: super::util::linear_sampler(device, 1),
        }
    }

    fn pipeline_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, entry: &'static str) -> wgpu::RenderPipeline {
        if let Some((_, _, pipeline)) = self.pipelines.iter().find(|(known, known_entry, _)| *known == format && *known_entry == entry) {
            return pipeline.clone();
        }
        let made = pipeline(device, PipelineSpec {
            label: entry,
            layouts: &[&self.layout],
            shader: &self.shader,
            vertex: "vs_full",
            fragment: Some(entry),
            buffers: &[],
            targets: &[Some(format.into())],
            depth: None,
            samples: 1,
        });
        self.pipelines.push((format, entry, made.clone()));
        made
    }

    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, source: &wgpu::TextureView, target: &wgpu::TextureView, format: wgpu::TextureFormat, entry: &'static str, uniform: BlurUniform) {
        let pipeline = self.pipeline_for(device, format, entry);
        let uniform = uniform_buffer(device, queue, "studio pass", &uniform);
        let group = bind_group(device, "studio mip", &self.layout, &[
            wgpu::BindingResource::TextureView(source),
            wgpu::BindingResource::Sampler(&self.sampler),
            uniform.as_entire_binding(),
        ]);
        let mut pass = color_pass(encoder, entry, target, None);
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn mips(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, layers: u32) {
        for layer in 0..layers {
            for mip in 1..texture.mip_level_count() {
                let source = subview(texture, mip - 1, layer);
                let target = subview(texture, mip, layer);
                self.run(device, queue, encoder, &source, &target, texture.format(), "fs_downsample", BlurUniform::default());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn blur(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, source: &wgpu::TextureView, target: &wgpu::TextureView, format: wgpu::TextureFormat, blur: BlurUniform) {
        self.run(device, queue, encoder, source, target, format, "fs_blur", blur);
    }
}

pub const SLOPE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const HEIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const RELIEF_BLUR_MM: f32 = 0.04;

fn slope_size(scene: &StudioScene) -> (u32, u32) {
    (scene.surface_size[0].div_ceil(2), scene.surface_size[1].div_ceil(2))
}

pub fn slope_texture(device: &wgpu::Device, scene: &StudioScene) -> wgpu::Texture {
    let size = slope_size(scene);
    texture(device, TextureSpec {
        label: "studio slope",
        size,
        layers: 2,
        mips: mip_count(size),
        samples: 1,
        format: SLOPE_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
    })
}

pub fn bake_slope(device: &wgpu::Device, queue: &wgpu::Queue, mipper: &mut Mipper, surface: &wgpu::Texture, slope: &wgpu::Texture, scene: &StudioScene, shown: [[f32; 4]; 2]) {
    let size = (scene.surface_size[0], scene.surface_size[1]);
    let [mm_x, mm_y] = [scene.extent[0] / scene.units_per_mm, scene.extent[1] / scene.units_per_mm];
    let texel_mm = [mm_x / size.0 as f32, mm_y / size.1 as f32, 0.0, 0.0];
    let sigma = (RELIEF_BLUR_MM / texel_mm[0].max(texel_mm[1])).max(1.2);
    let spec = |label| TextureSpec { label, size, layers: 1, mips: 1, samples: 1, format: HEIGHT_FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING };
    let across = texture(device, spec("studio height across")).create_view(&Default::default());
    let height = texture(device, spec("studio height")).create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio slope") });
    for (side, shown) in shown.into_iter().enumerate() {
        let uniform = |direction| BlurUniform { direction, sigma: [sigma; 2], shown, texel_mm };
        mipper.run(device, queue, &mut encoder, &subview(surface, 0, side as u32), &across, HEIGHT_FORMAT, "fs_height", uniform([1, 0]));
        mipper.run(device, queue, &mut encoder, &across, &height, HEIGHT_FORMAT, "fs_blur", uniform([0, 1]));
        mipper.run(device, queue, &mut encoder, &height, &subview(slope, 0, side as u32), SLOPE_FORMAT, "fs_slope", uniform([0, 0]));
    }
    mipper.mips(device, queue, &mut encoder, slope, 2);
    queue.submit([encoder.finish()]);
}

fn max_target() -> wgpu::ColorTargetState {
    let max = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
    wgpu::ColorTargetState { format: SURFACE_FORMAT, blend: Some(wgpu::BlendState { color: max, alpha: max }), write_mask: wgpu::ColorWrites::ALL }
}

const TRIANGLE_FRAGMENTS: [&str; 4] = ["fs_triangle_0", "fs_triangle_1", "fs_triangle_2", "fs_triangle_3"];
const SHAPE_FRAGMENTS: [&str; 4] = ["fs_shape_0", "fs_shape_1", "fs_shape_2", "fs_shape_3"];

struct LayerBuffers {
    triangles: Option<(wgpu::Buffer, u32)>,
    shapes: Option<(wgpu::Buffer, u32)>,
}

fn layer_buffers(device: &wgpu::Device, queue: &wgpu::Queue, layer: &BakeLayer) -> LayerBuffers {
    let vertex = wgpu::BufferUsages::VERTEX;
    LayerBuffers {
        triangles: (!layer.triangles.is_empty())
            .then(|| (data_buffer(device, queue, "studio bake triangles", bytemuck::cast_slice(&layer.triangles), vertex), layer.triangles.len() as u32)),
        shapes: (!layer.shapes.is_empty()).then(|| (data_buffer(device, queue, "studio bake shapes", bytemuck::cast_slice(&layer.shapes), vertex), layer.shapes.len() as u32)),
    }
}

pub fn bake_surface(device: &wgpu::Device, queue: &wgpu::Queue, mipper: &mut Mipper, scene: &StudioScene) -> wgpu::Texture {
    let size = (scene.surface_size[0], scene.surface_size[1]);
    let surface = texture(device, TextureSpec {
        label: "studio surface",
        size,
        layers: 2,
        mips: mip_count(size),
        samples: 1,
        format: SURFACE_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
    });
    let tile_layout = bind_layout(device, "studio bake", &[uniform_entry(0, true)]);
    let module = shader(device, "studio bake", include_str!("../../shaders/studio_bake.wgsl"));
    let triangle_layout = wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x2] };
    let shape_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<BakeShape>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2],
    };
    let make = |channel: usize, shapes: bool| {
        pipeline(device, PipelineSpec {
            label: "studio bake",
            layouts: &[&tile_layout],
            shader: &module,
            vertex: if shapes { "vs_shape" } else { "vs_triangle" },
            fragment: Some(if shapes { SHAPE_FRAGMENTS[channel] } else { TRIANGLE_FRAGMENTS[channel] }),
            buffers: &[if shapes { shape_layout.clone() } else { triangle_layout.clone() }],
            targets: &[Some(max_target())],
            depth: None,
            samples: BAKE_SAMPLES,
        })
    };
    let pipelines: Vec<[wgpu::RenderPipeline; 2]> = (0..4).map(|channel| [make(channel, false), make(channel, true)]).collect();
    let tiles: Vec<(u32, u32, u32, u32)> = (0..size.1.div_ceil(TILE))
        .flat_map(|ty| (0..size.0.div_ceil(TILE)).map(move |tx| (tx * TILE, ty * TILE)))
        .map(|(x, y)| (x, y, TILE.min(size.0 - x), TILE.min(size.1 - y)))
        .collect();
    let stride = tile_uniform_stride(device.limits().min_uniform_buffer_offset_alignment);
    let mut uniform_bytes = vec![0u8; stride * tiles.len()];
    for (i, (x, y, w, h)) in tiles.iter().enumerate() {
        let uniform = TileUniform {
            world: [scene.origin[0], scene.origin[1], scene.extent[0], scene.extent[1]],
            full: [size.0 as f32, size.1 as f32, 0.0, 0.0],
            tile: [*x as f32, *y as f32, *w as f32, *h as f32],
        };
        uniform_bytes[i * stride..i * stride + 48].copy_from_slice(bytemuck::bytes_of(&uniform));
    }
    let uniforms = data_buffer(device, queue, "studio bake tiles", &uniform_bytes, wgpu::BufferUsages::UNIFORM);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("studio bake"),
        layout: &tile_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniforms, offset: 0, size: wgpu::BufferSize::new(48) }),
        }],
    });
    let tile_size = (TILE.min(size.0), TILE.min(size.1));
    let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
    let spec = |label, samples, usage| TextureSpec { label, size: tile_size, layers: 1, mips: 1, samples, format: SURFACE_FORMAT, usage };
    let multisampled = texture(device, spec("studio bake tile", BAKE_SAMPLES, attachment)).create_view(&Default::default());
    let resolved = texture(device, spec("studio bake resolve", 1, attachment | wgpu::TextureUsages::COPY_SRC));
    let resolved_view = resolved.create_view(&Default::default());
    for (side, layers) in scene.sides.iter().enumerate() {
        let buffers: Vec<LayerBuffers> = layers.iter().map(|layer| layer_buffers(device, queue, layer)).collect();
        for (i, (x, y, w, h)) in tiles.iter().enumerate() {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio bake") });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("studio bake"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &multisampled,
                        depth_slice: None,
                        resolve_target: Some(&resolved_view),
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, *w as f32, *h as f32, 0.0, 1.0);
                pass.set_bind_group(0, &group, &[(i * stride) as u32]);
                for (channel, layer) in buffers.iter().enumerate() {
                    if let Some((buffer, count)) = &layer.triangles {
                        pass.set_pipeline(&pipelines[channel][0]);
                        pass.set_vertex_buffer(0, buffer.slice(..));
                        pass.draw(0..*count, 0..1);
                    }
                    if let Some((buffer, count)) = &layer.shapes {
                        pass.set_pipeline(&pipelines[channel][1]);
                        pass.set_vertex_buffer(0, buffer.slice(..));
                        pass.draw(0..6, 0..*count);
                    }
                }
            }
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &resolved, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: &surface, mip_level: 0, origin: wgpu::Origin3d { x: *x, y: *y, z: side as u32 }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
            );
            queue.submit([encoder.finish()]);
        }
    }
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio surface mips") });
    mipper.mips(device, queue, &mut encoder, &surface, 2);
    queue.submit([encoder.finish()]);
    surface
}

fn tile_uniform_stride(alignment: u32) -> usize {
    48usize.next_multiple_of(alignment as usize)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_tile_offset_respects_the_uniform_offset_alignment_so_no_tile_after_the_first_is_rejected() {
        for alignment in [1u32, 4, 16, 32, 64, 128, 256] {
            let stride = super::tile_uniform_stride(alignment);
            assert!(stride >= 48, "alignment {alignment}: the 48-byte tile uniform fits in its slot");
            for tile in 0..9 {
                assert_eq!((tile * stride) % alignment as usize, 0, "alignment {alignment}: the offset of tile {tile} is a multiple of the alignment");
            }
        }
        assert_eq!(super::tile_uniform_stride(32), 64, "a 32-byte alignment, as on the GPU that showed the see-through board");
    }
}
