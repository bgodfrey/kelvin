use std::time::Instant;

use kelvin_render::{CompositeTarget, Renderer};
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectHook, Instance, KIND_EFFECT};

use super::timer::Timer;
use super::{CANVAS_MARK, Canvas, GpuParts};

#[derive(Default)]
struct FrameStats {
    scene_gpu_ms: Vec<f32>,
    ui_gpu_ms: Vec<f32>,
    encode_cpu_ms: Vec<f32>,
}

pub struct CanvasCompositor<S> {
    access: fn(&mut S) -> &mut [Canvas],
    kept: fn(&S) -> Vec<u64>,
    gpu: Option<Gpu>,
    moving: bool,
    snapshot: bool,
    stats: FrameStats,
}

const PARKED_MAX: usize = 6;

struct Gpu {
    key: DeviceKey,
    renderers: Vec<Option<Renderer>>,
    parked: Vec<Renderer>,
    timer: Option<Timer>,
    drawn: Option<(wgpu::TextureFormat, bool)>,
}

impl<S: 'static> CanvasCompositor<S> {
    pub fn new(access: fn(&mut S) -> &mut [Canvas], kept: fn(&S) -> Vec<u64>) -> CanvasCompositor<S> {
        let snapshot = std::env::args_os().any(|arg| arg == "--snap");
        CanvasCompositor { access, kept, gpu: None, moving: false, snapshot, stats: FrameStats::default() }
    }
}

fn park(parked: &mut Vec<Renderer>, renderer: Option<Renderer>) {
    let Some(mut renderer) = renderer else { return };
    renderer.release_targets();
    parked.retain(|kept| kept.scene_id() != renderer.scene_id());
    parked.push(renderer);
    if parked.len() > PARKED_MAX {
        parked.remove(0);
    }
}

fn memory_lines<'a>(name: &str, renderers: impl Iterator<Item = &'a Renderer>) -> String {
    renderers
        .map(Renderer::memory)
        .enumerate()
        .map(|(k, m)| {
            let [width, height, slices] = m.coverage;
            format!("\ncanvas: gpu memory: {name} renderer {k}: coverage {width}x{height}x{slices} = {} bytes, other targets {} bytes, buffers {} bytes", m.coverage_bytes(), m.targets, m.buffers)
        })
        .collect()
}

fn mark_of(instance: &Instance) -> u32 {
    (instance.border[0] as u32 & 0xFFFF) | ((instance.border[1] as u32 & 0xFFFF) << 16)
}

pub fn slot_rect(instances: &[Instance], mark: u32) -> Option<[f32; 4]> {
    instances.iter().find(|i| i.params[1] == KIND_EFFECT && mark_of(i) == mark).map(|i| i.rect)
}

fn summarize(name: &str, samples: &[f32]) -> String {
    if samples.is_empty() {
        return format!("{name}: no samples");
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q).round() as usize];
    let mean = sorted.iter().sum::<f32>() / sorted.len() as f32;
    format!("{name}: n={} mean={mean:.3} p50={:.3} p95={:.3} max={:.3} ms", sorted.len(), at(0.5), at(0.95), at(1.0))
}

impl<S: 'static> Compositor<S> for CanvasCompositor<S> {
    fn features(&self) -> wgpu::Features {
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
    }

    fn animating(&self) -> bool {
        self.moving
    }

    fn summary(&mut self, _device: &wgpu::Device) -> Option<String> {
        let s = &self.stats;
        let memory = self.gpu.as_ref().map_or_else(String::new, |gpu| memory_lines("canvas", gpu.renderers.iter().flatten()) + &memory_lines("parked", gpu.parked.iter()));
        Some(format!(
            "canvas: {}\ncanvas: {}\ncanvas: {}{memory}",
            summarize("scene gpu", &s.scene_gpu_ms),
            summarize("ui+composite gpu", &s.ui_gpu_ms),
            summarize("canvas encode cpu", &s.encode_cpu_ms)
        ))
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        self.render_with(f, &mut |_, _| {});
    }
}

impl<S: 'static> CanvasCompositor<S> {
    pub fn render_with(&mut self, f: &mut Frame<'_, S>, effect: &mut EffectHook<'_>) {
        let started = Instant::now();
        let key = f.device_key();
        if self.gpu.as_ref().is_none_or(|g| g.key != key) {
            self.gpu = Some(Gpu { key, renderers: Vec::new(), parked: Vec::new(), timer: Timer::new(f.device, f.queue), drawn: None });
        }
        let _ = f.device.poll(wgpu::PollType::Poll);
        let gpu = self.gpu.as_mut().expect("made above");
        let reading = gpu.timer.as_mut().and_then(|t| t.begin(f.encoder));
        let (device, queue) = (f.device, f.queue);
        let scale = f64::from(f.rt.env.scale);
        let clock = f.rt.t;
        let format = f.format;
        let calm = f.rt.system_reduced_motion();
        let kept = (self.kept)(&f.rt.state);
        let canvases = (self.access)(&mut f.rt.state);
        let slots: Vec<Option<[f32; 4]>> = (0..canvases.len()).map(|i| slot_rect(&f.rt.instances, CANVAS_MARK + i as u32)).collect();
        gpu.renderers.resize_with(canvases.len().max(gpu.renderers.len()), || None);
        let shown: Vec<u64> = canvases.iter().map(|canvas| canvas.scene.id()).collect();
        gpu.parked.retain(|parked| kept.contains(&parked.scene_id()) || shown.contains(&parked.scene_id()));
        if let Some(reading) = reading {
            let mut scene_ms = None;
            for gpu_ms in reading.canvases.iter().filter_map(|measured| measured.gpu_ms) {
                *scene_ms.get_or_insert(0.0) += gpu_ms;
            }
            for renderer in gpu.renderers.iter_mut().flatten() {
                if let Some((gpu_ms, share)) = reading.of(renderer.scene_id()) {
                    renderer.measured(gpu_ms, share);
                }
            }
            if let Some(ui) = reading.ui {
                for renderer in gpu.renderers.iter_mut().flatten() {
                    renderer.frame_overhead(ui);
                }
                self.stats.ui_gpu_ms.push(ui);
                scene_ms.get_or_insert(0.0);
                for canvas in canvases.iter_mut() {
                    canvas.timing.ui_gpu_ms = ui;
                }
            }
            if let Some(scene) = scene_ms {
                self.stats.scene_gpu_ms.push(scene);
                for canvas in canvases.iter_mut() {
                    canvas.timing.scene_gpu_ms = scene;
                    canvas.timing.readings += 1;
                }
            }
        }
        self.moving = false;
        for ((canvas, slot), renderer) in canvases.iter_mut().zip(&slots).zip(&mut gpu.renderers) {
            if canvas.gpu.as_ref().is_none_or(|parts| parts.key != key) {
                canvas.gpu = Some(GpuParts { key, device: device.clone(), queue: queue.clone(), format });
            }
            if let Some(prepared) = canvas.prepared.take() {
                if renderer.as_ref().is_some_and(|held| kept.contains(&held.scene_id())) {
                    park(&mut gpu.parked, renderer.take());
                }
                *renderer = (prepared.key == key).then_some(prepared.renderer);
            }
            let wanted = canvas.scene.id();
            if renderer.as_ref().is_some_and(|held| held.scene_id() != wanted) {
                let found = gpu.parked.iter().position(|parked| parked.scene_id() == wanted).map(|at| gpu.parked.remove(at));
                if found.is_some() || renderer.as_ref().is_some_and(|held| kept.contains(&held.scene_id())) {
                    park(&mut gpu.parked, std::mem::replace(renderer, found));
                }
            }
            canvas.calm = calm;
            if canvas.pixels_per_point != scale { canvas.stop_momentum(); }
            let moved = canvas.step(clock);
            self.moving |= moved;
            let Some(rect) = slot else { continue };
            let renderer = renderer.get_or_insert_with(|| gpu.parked.last().map_or_else(|| Renderer::new(device), Renderer::fresh_on_same_device));
            if self.snapshot {
                renderer.set_full_draw_ms(0.0);
            }
            if canvas.stager.as_ref().is_none_or(|stager| !renderer.makes(stager)) {
                canvas.stager = Some(renderer.stager(device, queue));
            }
            let size = (rect[2].round().max(1.0) as u32, rect[3].round().max(1.0) as u32);
            canvas.pixels_per_point = scale;
            canvas.set_viewport([f64::from(size.0) / scale, f64::from(size.1) / scale]);
            let camera = canvas.camera(scale);
            if canvas.capture.as_mut().is_some_and(|capture| *capture.camera.get_or_insert(camera) != camera) {
                canvas.capture = None;
            }
            if let Some(target) = gpu.drawn
                && !moved
                && !renderer.pending()
                && renderer.scene_id() == canvas.scene.id()
                && canvas.capture.as_ref().is_some_and(|capture| capture.settled)
                && let Some(capture) = canvas.capture.take()
            {
                capture.take(device, queue, renderer, target, size, scale);
            }
            self.moving |= canvas.capture.is_some();
            let synced = Instant::now();
            renderer.sync(device, queue, &mut canvas.scene);
            canvas.timing.upload_cpu_ms = synced.elapsed().as_secs_f32() * 1000.0;
            if let Some(overflow) = renderer.overflow.take() {
                canvas.timing.clipped = Some(overflow);
            }
            let draw = |renderer: &mut Renderer, encoder: &mut wgpu::CommandEncoder| renderer.render_layers(device, queue, encoder, &canvas.scene, &camera, size);
            match &mut gpu.timer {
                Some(timer) => timer.canvas(f.encoder, renderer, draw),
                None => draw(renderer, f.encoder),
            }
            canvas.drawn_whole |= !renderer.pending() && renderer.scene_id() == canvas.scene.id();
            self.moving |= renderer.pending();
        }
        if let Some(t) = &mut gpu.timer {
            t.ui_starts(f.encoder);
        }
        let encode_ms = started.elapsed().as_secs_f32() * 1000.0;
        self.stats.encode_cpu_ms.push(encode_ms);
        for canvas in canvases.iter_mut() {
            canvas.timing.encode_cpu_ms = encode_ms;
        }
        let clear = f.rt.clear_color();
        f.ui.set_opaque_effects((0..gpu.renderers.len() as u32).map(|i| CANVAS_MARK + i));
        #[cfg(feature = "mem-probe")]
        let keep = std::env::var_os("KPROBE_NOKEEP").is_none();
        #[cfg(not(feature = "mem-probe"))]
        let keep = true;
        f.ui.keep_opaque_regions(keep);
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        let (renderers, drawn) = (&mut gpu.renderers, &mut gpu.drawn);
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            let Some(renderer) = site.mark.checked_sub(CANVAS_MARK).and_then(|i| renderers.get_mut(i as usize)).and_then(Option::as_mut) else {
                effect(pass, site);
                return;
            };
            let r = site.instance.rect;
            let rect = [r[0].round() - site.origin[0], r[1].round() - site.origin[1], r[2].round().max(1.0), r[3].round().max(1.0)];
            *drawn = Some((site.format, !site.srgb_blend));
            let target = CompositeTarget { format: site.format, linear: !site.srgb_blend, size: site.size };
            renderer.composite(device, queue, pass, target, rect);
        });
        if let Some(t) = &mut gpu.timer {
            t.ui_ends(f.encoder);
            t.end();
        }
    }
}
