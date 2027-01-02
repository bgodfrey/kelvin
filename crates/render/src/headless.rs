use crate::camera::Camera;
use crate::renderer::{CompositeTarget, Renderer, color_pass};
use crate::scene::Scene;

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub const MAX_PICTURE_SIDE: u32 = 8192;

pub fn render_png(scene: &Scene, camera: &Camera, size: (u32, u32)) -> Vec<u8> {
    try_render_png(scene, camera, size).expect("render the PNG")
}

pub fn try_render_png(scene: &Scene, camera: &Camera, size: (u32, u32)) -> Result<Vec<u8>, String> {
    Ok(png_of(&try_render_rgba(scene, camera, size)?, size, png::Compression::default()))
}

pub type Edit<'a> = &'a mut dyn FnMut(usize, &mut Scene);

pub fn render_png_moves(scene: &mut Scene, cameras: &[Camera], size: (u32, u32), redraw_all: bool, split_ms: Option<f32>, rest: bool, edit: Edit) -> Vec<u8> {
    png_of(&render_rgba_cameras(Frames::Edited(scene, edit), cameras, size, redraw_all, split_ms.map(|ms| (1, ms)), rest).expect("render the replay"), size, png::Compression::default())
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
    try_render_rgba(scene, camera, size).expect("render the picture")
}

pub fn try_render_rgba(scene: &Scene, camera: &Camera, size: (u32, u32)) -> Result<Vec<u8>, String> {
    render_rgba_cameras(Frames::Shared(scene), &[*camera], size, false, None, false)
}

const REST_FRAMES: usize = 64;

fn render_rgba_cameras(mut frames: Frames, cameras: &[Camera], size: (u32, u32), redraw_all: bool, split_ms: Option<(usize, f32)>, rest: bool) -> Result<Vec<u8>, String> {
    let (device, queue) = request_headless_device()?;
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

    pub fn png(&mut self, scene: &mut Scene, camera: &Camera, size: (u32, u32)) -> Result<Vec<u8>, String> {
        Ok(png_of(&self.rgba(scene, camera, size, false)?, size, png::Compression::Fast))
    }

    pub(crate) fn rgba(&mut self, scene: &mut Scene, camera: &Camera, size: (u32, u32), redraw_all: bool) -> Result<Vec<u8>, String> {
        let mut renderer = match self.renderers.iter().position(|(id, _)| *id == scene.id) {
            Some(k) => self.renderers.remove(k).1,
            None => {
                let mut renderer = self.renderers.last().map_or_else(|| Renderer::new(&self.device), |(_, cached)| cached.fresh_on_same_device());
                renderer.set_full_draw_ms(0.0);
                renderer
            }
        };
        renderer.sync(&self.device, &self.queue, scene);
        let rgba = draw_frames(&self.device, &self.queue, &mut renderer, Frames::Shared(scene), &[*camera], size, redraw_all, None, true)?;
        self.renderers.push((scene.id, renderer));
        if self.renderers.len() > KEPT_RENDERERS {
            self.renderers.remove(0);
        }
        Ok(rgba)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_frames(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer, mut frames: Frames, cameras: &[Camera], size: (u32, u32), redraw_all: bool, split_ms: Option<(usize, f32)>, rest: bool) -> Result<Vec<u8>, String> {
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
        let mut pass = color_pass(&mut encoder, "kelvin png", &view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), None);
        let placed = CompositeTarget { format: TARGET_FORMAT, linear: false, size: [size.0, size.1] };
        renderer.composite(device, queue, &mut pass, placed, [0.0, 0.0, size.0 as f32, size.1 as f32]);
        drop(pass);
        if rest && frame + 1 == cameras.len() && renderer.pending() && extra < REST_FRAMES {
            extra += 1;
            cameras.push(*camera);
        }
        queue.submit([encoder.finish()]);
        frame += 1;
    }
    texture_rgba(device, queue, &target, size)
}

pub(crate) fn texture_rgba(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, (width, height): (u32, u32)) -> Result<Vec<u8>, String> {
    let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kelvin readback"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kelvin readback") });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (send, result) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |status| {
        let _ = send.send(status);
    });
    device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(60)) })
        .map_err(|error| format!("GPU did not finish copying the picture ({error})"))?;
    result.try_recv().map_err(|_| "GPU did not return a picture".to_owned())?
        .map_err(|error| format!("Could not read the picture from the GPU ({error})"))?;
    let mapped = slice.get_mapped_range().map_err(|error| format!("Could not access the GPU picture ({error})"))?;
    Ok((0..height as usize).flat_map(|y| &mapped[y * row as usize..y * row as usize + width as usize * 4]).copied().collect())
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
                let mut pass = color_pass(&mut encoder, "kelvin timing", &view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), None);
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
    let flags = wgpu::InstanceDescriptor::new_without_display_handle().flags;
    let found = with_instance(wgpu::Backends::all(), flags, |instance| pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all())));
    let mut names: Vec<String> = found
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
        return adapter.into_iter().collect();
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
    request_device_flagged(wgpu::InstanceDescriptor::new_without_display_handle().flags, false)
}

pub(crate) fn studio_device() -> (wgpu::Device, wgpu::Queue) {
    request_device_flagged(wgpu::InstanceDescriptor::new_without_display_handle().flags, true).unwrap_or_else(|_| headless_device())
}

// Forced by the Vulkan loader of Linux: it reads its instance list without a lock when a device is made or an object is named, and crashes while another thread makes or drops an instance.
#[cfg(target_os = "linux")]
fn with_instance<T>(backends: wgpu::Backends, flags: wgpu::InstanceFlags, work: impl FnOnce(&wgpu::Instance) -> T) -> T {
    static MADE: std::sync::Mutex<Vec<(wgpu::Backends, wgpu::InstanceFlags, wgpu::Instance)>> = std::sync::Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let flags = flags - wgpu::InstanceFlags::DEBUG;
    let at = made.iter().position(|(b, f, _)| (*b, *f) == (backends, flags)).unwrap_or_else(|| {
        made.push((backends, flags, new_instance(backends, flags)));
        made.len() - 1
    });
    work(&made[at].2)
}

#[cfg(not(target_os = "linux"))]
fn with_instance<T>(backends: wgpu::Backends, flags: wgpu::InstanceFlags, work: impl FnOnce(&wgpu::Instance) -> T) -> T {
    work(&new_instance(backends, flags))
}

fn new_instance(backends: wgpu::Backends, flags: wgpu::InstanceFlags) -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor { backends, flags, ..wgpu::InstanceDescriptor::new_without_display_handle() })
}

fn request_device_flagged(flags: wgpu::InstanceFlags, studio: bool) -> Result<(wgpu::Device, wgpu::Queue), String> {
    let default = if cfg!(target_os = "windows") { wgpu::Backends::DX12 } else { wgpu::Backends::all() };
    let backends = wgpu::Backends::from_env().unwrap_or(default) & wgpu::Instance::enabled_backend_features();
    if backends.is_empty() {
        return Err("The requested WGPU_BACKEND is unavailable on this platform".to_owned());
    }
    with_instance(backends, flags, |instance| {
        let candidates = adapters(instance, backends);
        (!candidates.is_empty()).then(|| first_device(&candidates, studio))
    })
    .unwrap_or_else(|| {
        let noncompliant = flags | wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER;
        if noncompliant == flags { Err("no GPU adapter".to_owned()) } else { request_device_flagged(noncompliant, studio) }
    })
}

const STUDIO_BUFFER: u64 = 1 << 30;

fn first_device(candidates: &[wgpu::Adapter], studio: bool) -> Result<(wgpu::Device, wgpu::Queue), String> {
    let mut failure = String::new();
    for (index, adapter) in candidates.iter().enumerate() {
        let mut request = wgpu::DeviceDescriptor {
            label: Some("kelvin headless"),
            required_features: adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            experimental_features: Default::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: Default::default(),
        };
        if studio && adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) && adapter.get_info().device_type != wgpu::DeviceType::Cpu {
            request.experimental_features = unsafe { wgpu::ExperimentalFeatures::enabled() };
            request.required_features |= wgpu::Features::EXPERIMENTAL_RAY_QUERY;
            request.required_limits = request.required_limits.using_acceleration_structure_values(adapter.limits());
        }
        if studio {
            let available = adapter.limits();
            request.required_limits.max_storage_buffer_binding_size = available.max_storage_buffer_binding_size.min(STUDIO_BUFFER);
            request.required_limits.max_buffer_size = available.max_buffer_size.min(STUDIO_BUFFER);
        }
        match pollster::block_on(adapter.request_device(&request)) {
            Ok(pair) => {
                let info = adapter.get_info();
                pair.0.set_device_lost_callback(move |reason, message| {
                    if reason != wgpu::DeviceLostReason::Destroyed {
                        eprintln!("Kelvin lost the graphics device {} ({:?}, {}): {reason:?} {message}", info.name, info.backend, info.driver_info);
                    }
                });
                return Ok(pair);
            }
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
