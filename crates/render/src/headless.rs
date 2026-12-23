use crate::camera::Camera;
use crate::renderer::{CompositeTarget, Renderer};
use crate::scene::Scene;

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub const MAX_PICTURE_SIDE: u32 = 8192;

pub fn render_png(scene: &Scene, camera: &Camera, size: (u32, u32)) -> Vec<u8> {
    png_of(&render_rgba(scene, camera, size), size, png::Compression::default())
}

pub type Edit<'a> = &'a mut dyn FnMut(usize, &mut Scene);

pub fn render_png_moves(scene: &mut Scene, cameras: &[Camera], size: (u32, u32), redraw_all: bool, split_ms: Option<f32>, rest: bool, edit: Edit) -> Vec<u8> {
    png_of(&render_rgba_cameras(Frames::Edited(scene, edit), cameras, size, redraw_all, split_ms.map(|ms| (1, ms)), rest), size, png::Compression::default())
}

enum Frames<'a> {
    Shared(&'a Scene),
    Edited(&'a mut Scene, Edit<'a>),
}

fn png_of(rgba: &[u8], size: (u32, u32), compression: png::Compression) -> Vec<u8> {
    let size = (size.0.max(1), size.1.max(1));
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.0, size.1);
    encoder.set_compression(compression);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header().expect("PNG header into memory");
    writer.write_image_data(rgba).expect("PNG data into memory");
    writer.finish().expect("PNG end into memory");
    png
}

pub fn render_rgba(scene: &Scene, camera: &Camera, size: (u32, u32)) -> Vec<u8> {
    render_rgba_frames(scene, camera, size, 1)
}

fn render_rgba_frames(scene: &Scene, camera: &Camera, size: (u32, u32), frames: usize) -> Vec<u8> {
    render_rgba_cameras(Frames::Shared(scene), &vec![*camera; frames], size, false, None, false)
}

const REST_FRAMES: usize = 64;

fn render_rgba_cameras(mut frames: Frames, cameras: &[Camera], size: (u32, u32), redraw_all: bool, split_ms: Option<(usize, f32)>, rest: bool) -> Vec<u8> {
    let (device, queue) = headless_device();
    let mut renderer = Renderer::new(&device);
    if split_ms.is_none() {
        renderer.set_full_draw_ms(0.0);
    }
    match &mut frames {
        Frames::Shared(scene) => renderer.upload(&device, &queue, scene),
        Frames::Edited(scene, _) => renderer.sync(&device, &queue, scene),
    }
    draw_frames(&device, &queue, &mut renderer, frames, cameras, size, redraw_all, split_ms, rest)
}

pub struct Headless {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderers: Vec<(u64, Renderer)>,
}

const KEPT_RENDERERS: usize = 3;

impl Headless {
    pub fn new() -> Result<Headless, String> {
        let (device, queue) = request_headless_device()?;
        Ok(Headless { device, queue, renderers: Vec::new() })
    }

    pub fn png(&mut self, scene: &mut Scene, camera: &Camera, size: (u32, u32)) -> Vec<u8> {
        png_of(&self.rgba(scene, camera, size, false), size, png::Compression::Fast)
    }

    pub(crate) fn rgba(&mut self, scene: &mut Scene, camera: &Camera, size: (u32, u32), redraw_all: bool) -> Vec<u8> {
        let mut renderer = match self.renderers.iter().position(|(id, _)| *id == scene.id) {
            Some(k) => self.renderers.remove(k).1,
            None => {
                let mut renderer = Renderer::new(&self.device);
                renderer.set_full_draw_ms(0.0);
                renderer
            }
        };
        renderer.sync(&self.device, &self.queue, scene);
        let rgba = draw_frames(&self.device, &self.queue, &mut renderer, Frames::Shared(scene), &[*camera], size, redraw_all, None, true);
        self.renderers.push((scene.id, renderer));
        if self.renderers.len() > KEPT_RENDERERS {
            self.renderers.remove(0);
        }
        rgba
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_frames(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer, mut frames: Frames, cameras: &[Camera], size: (u32, u32), redraw_all: bool, split_ms: Option<(usize, f32)>, rest: bool) -> Vec<u8> {
    let size = (size.0.max(1), size.1.max(1));
    let mut cameras = cameras.to_vec();
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kelvin png"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let row = (size.0 * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kelvin png readback"),
        size: u64::from(row) * u64::from(size.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut frame = 0;
    let mut extra = 0;
    while frame < cameras.len() {
        let camera = cameras[frame];
        let camera = &camera;
        if let Frames::Edited(scene, edit) = &mut frames {
            edit(frame, scene);
            renderer.sync(device, queue, scene);
        }
        let scene: &Scene = match &frames {
            Frames::Shared(scene) => scene,
            Frames::Edited(scene, _) => scene,
        };
        if redraw_all {
            renderer.redraw_all();
        }
        if let Some((_, ms)) = split_ms.filter(|s| s.0 == frame) {
            renderer.set_full_draw_ms(ms);
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kelvin png") });
        renderer.render_layers(device, queue, &mut encoder, scene, camera, size);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("kelvin png"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let placed = CompositeTarget { format: TARGET_FORMAT, linear: false, size: [size.0, size.1] };
        renderer.composite(device, queue, &mut pass, placed, [0.0, 0.0, size.0 as f32, size.1 as f32]);
        drop(pass);
        if rest && frame + 1 == cameras.len() && renderer.pending() && extra < REST_FRAMES {
            extra += 1;
            cameras.push(*camera);
        }
        if frame + 1 == cameras.len() {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
                wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            );
        }
        queue.submit([encoder.finish()]);
        frame += 1;
    }
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.expect("map the PNG readback"));
    device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("GPU finishes the PNG frame");
    let mapped = slice.get_mapped_range().expect("read the mapped PNG readback");
    let mut rgba = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for y in 0..size.1 as usize {
        let start = y * row as usize;
        rgba.extend_from_slice(&mapped[start..start + size.0 as usize * 4]);
    }
    rgba
}

#[derive(Clone, Copy, Debug)]
pub struct FrameTiming {
    pub encoded: f64,
    pub wall: f64,
    pub gpu: Option<f64>,
    pub submitted: f64,
    pub scene: Option<f64>,
    pub pending: bool,
}

pub fn render_timings(scene: &mut Scene, frames: &[(Camera, (u32, u32))], split: bool, edit: Edit) -> Vec<FrameTiming> {
    let (device, queue) = headless_device();
    let mut renderer = Renderer::new(&device);
    if !split {
        renderer.set_full_draw_ms(0.0);
    }
    renderer.sync(&device, &queue, scene);
    let widest = frames.iter().fold((1, 1), |m, f| (m.0.max(f.1.0), m.1.max(f.1.1)));
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kelvin timing"),
        size: wgpu::Extent3d { width: widest.0, height: widest.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let stamps = device.features().contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    let queries = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("kelvin timing"), ty: wgpu::QueryType::Timestamp, count: 3 });
    let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: Some("kelvin timing"), size: 24, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("kelvin timing"), size: 24, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let period = f64::from(queue.get_timestamp_period());
    frames
        .iter()
        .enumerate()
        .map(|(frame, &(camera, size))| {
            let camera = &camera;
            edit(frame, scene);
            let started = std::time::Instant::now();
            renderer.sync(&device, &queue, scene);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kelvin timing") });
            if stamps {
                encoder.write_timestamp(&queries, 0);
            }
            renderer.render_layers(&device, &queue, &mut encoder, scene, camera, size);
            if stamps {
                encoder.write_timestamp(&queries, 2);
            }
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("kelvin timing"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let target = CompositeTarget { format: TARGET_FORMAT, linear: false, size: [size.0, size.1] };
                renderer.composite(&device, &queue, &mut pass, target, [0.0, 0.0, size.0 as f32, size.1 as f32]);
            }
            if stamps {
                encoder.write_timestamp(&queries, 1);
                encoder.resolve_query_set(&queries, 0..3, &resolve, 0);
                encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, 24);
            }
            let encoded = started.elapsed().as_secs_f64() * 1e3;
            queue.submit([encoder.finish()]);
            let submitted = started.elapsed().as_secs_f64() * 1e3;
            device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("GPU finishes the timed frame");
            let wall = started.elapsed().as_secs_f64() * 1e3;
            let ticks = stamps.then(|| {
                let slice = read.slice(..);
                slice.map_async(wgpu::MapMode::Read, |result| result.expect("map the timestamps"));
                device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("timestamps map");
                let ticks: [u64; 3] = {
                    let mapped = slice.get_mapped_range().expect("read the timestamps");
                    let tick = |k: usize| u64::from_le_bytes(mapped[k * 8..k * 8 + 8].try_into().expect("tick"));
                    [tick(0), tick(1), tick(2)]
                };
                read.unmap();
                ticks
            });
            let ms = |from: u64, to: u64| to.saturating_sub(from) as f64 * period / 1e6;
            let gpu = ticks.map(|k| ms(k[0], k[1]));
            let scene_ms = ticks.map(|k| ms(k[0], k[2]));
            if let Some(ms) = scene_ms.filter(|_| split) {
                renderer.measured(ms as f32, renderer.share());
            }
            FrameTiming { encoded, wall, gpu, submitted, scene: scene_ms, pending: renderer.pending() }
        })
        .collect()
}

pub fn adapter_names() -> Vec<String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::all(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let mut names: Vec<String> = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
        .into_iter()
        .map(|adapter| adapter.get_info())
        .filter(|info| info.device_type != wgpu::DeviceType::Cpu)
        .map(|info| info.name)
        .collect();
    names.sort();
    names.dedup();
    names
}

fn request_adapter(instance: &wgpu::Instance, power_preference: wgpu::PowerPreference) -> Option<wgpu::Adapter> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference, force_fallback_adapter: false, compatible_surface: None, apply_limit_buckets: false })).ok()
}

fn adapters(instance: &wgpu::Instance, backends: wgpu::Backends) -> Vec<wgpu::Adapter> {
    if let Some(name) = std::env::var("WGPU_ADAPTER_NAME").ok().map(|n| n.to_lowercase()) {
        let adapter = pollster::block_on(instance.enumerate_adapters(backends)).into_iter().find(|a| a.get_info().name.to_lowercase().contains(&name));
        return vec![adapter.unwrap_or_else(|| panic!("no GPU adapter matches WGPU_ADAPTER_NAME={name}"))];
    }
    let preferred = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
    let mut found: Vec<wgpu::Adapter> = Vec::new();
    for preference in [preferred, wgpu::PowerPreference::HighPerformance] {
        if let Some(adapter) = request_adapter(instance, preference) {
            if !found.iter().any(|a| a.get_info().name == adapter.get_info().name) {
                found.push(adapter);
            }
        }
    }
    found
}

pub(crate) fn headless_device() -> (wgpu::Device, wgpu::Queue) {
    request_headless_device().unwrap_or_else(|failure| panic!("a GPU device for headless rendering ({failure})"))
}

fn request_headless_device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    request_device_flagged(wgpu::InstanceDescriptor::new_without_display_handle().flags)
}

fn request_device_flagged(flags: wgpu::InstanceFlags) -> Result<(wgpu::Device, wgpu::Queue), String> {
    let backends = if cfg!(target_os = "windows") { wgpu::Backends::DX12 } else { wgpu::Backends::all() };
    // Forced by the Vulkan loader of Linux: naming an object reads its instance list without a lock and crashes while another thread makes or drops an instance.
    let used = if cfg!(target_os = "linux") { flags - wgpu::InstanceFlags::DEBUG } else { flags };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, flags: used, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let candidates = adapters(&instance, backends);
    if candidates.is_empty() {
        let noncompliant = flags | wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER;
        return if noncompliant == flags { Err("no GPU adapter".to_owned()) } else { request_device_flagged(noncompliant) };
    }
    let mut failure = String::new();
    for (index, adapter) in candidates.iter().enumerate() {
        let request = wgpu::DeviceDescriptor {
            label: Some("kelvin headless"),
            required_features: adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            experimental_features: Default::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: Default::default(),
        };
        match pollster::block_on(adapter.request_device(&request)) {
            Ok(pair) => return Ok(pair),
            Err(error) => {
                let name = adapter.get_info().name;
                failure = format!("{name}: {error:?}");
                if let Some(next) = candidates.get(index + 1) {
                    eprintln!("headless GPU: no device on {name} ({error:?}); trying {}", next.get_info().name);
                }
            }
        }
    }
    Err(failure)
}

#[cfg(test)]
mod tests;
