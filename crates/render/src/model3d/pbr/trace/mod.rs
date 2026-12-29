mod bvh;
mod film;

use std::sync::{Mutex, Once, PoisonError};

use bytemuck::{Pod, Zeroable};
use wgpu::BufferUsages as Usage;

use super::super::camera::ProjectionType;
use super::super::glm::{self, Mat4, Vec3, Vec4, add, cross, normalize, scale, sub};
use super::renderer::finish_params;
use super::util::{bind_group, data_buffer, linear_sampler, shader, uniform_buffer};
use super::{Backdrop, Instances, ModelArrays, Preset, StudioHeadless, StudioScene, View};
use film::Pixel;
use crate::export::Composition;

pub const PHOTO_SAMPLES: u32 = 96;
const TILE: u32 = 128;
const BYTES: u64 = (TILE * TILE) as u64 * std::mem::size_of::<Pixel>() as u64;

#[derive(Clone, Copy, Zeroable, Pod)]
#[repr(C)]
struct Panel {
    center: Vec4,
    u: Vec4,
    v: Vec4,
    emission: Vec4,
}

static COMPILING: Mutex<()> = Mutex::new(());

fn transport(device: &wgpu::Device, queries: bool) -> wgpu::ComputePipeline {
    let _one_at_a_time = COMPILING.lock().unwrap_or_else(PoisonError::into_inner);
    let source = if queries {
        concat!(include_str!("query.wgsl"), include_str!("geometry.wgsl"), include_str!("transport.wgsl"))
    } else {
        concat!(include_str!("compute.wgsl"), include_str!("geometry.wgsl"), include_str!("transport.wgsl"))
    };
    let module = shader(device, "Studio transport", source);
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("Studio transport"), layout: None, module: &module, entry_point: Some("trace"), compilation_options: Default::default(), cache: None,
    })
}

pub fn compile_early() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            let (device, _) = crate::headless::studio_device();
            transport(&device, device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY));
        });
    });
}

fn vec4([x, y, z]: Vec3, w: f32) -> Vec4 {
    [x, y, z, w]
}

#[derive(Clone, Copy, Zeroable, Pod)]
#[repr(C)]
struct Frame {
    eye: Mat4,
    lens: Vec4,
    plane: Vec4,
    board: Vec4,
    mask: [Vec4; 2],
    silk: [Vec4; 2],
    layers: [Vec4; 2],
    finish: Vec4,
    body: Vec4,
    boardz: Vec4,
    stage: Vec4,
    floor: Vec4,
    sky: Vec4,
    lights: [Panel; 5],
    edge: Vec4,
    base: Vec4,
    tree: [u32; 4],
    tile: [u32; 4],
}

struct Package {
    top: Vec3,
    edge: Vec4,
    bottom: bool,
}

fn packages(scene: &StudioScene, placed: &Instances, bodies: &[Option<[Vec3; 2]>]) -> Vec<Package> {
    let mut result = Vec::new();
    for draw in &placed.draws {
        let mesh = &scene.meshes[draw.mesh];
        let mid = scale(add(mesh.bbox_min, mesh.bbox_max), 0.5);
        let [lo, hi] = bodies[draw.mesh].unwrap_or([mesh.bbox_min, mesh.bbox_max]);
        let mut half = scale(sub(hi, lo), 0.5);
        half[2] = (mesh.bbox_max[2] - mesh.bbox_min[2]) * 0.5;
        if half.iter().any(|&h| h <= 0.0) { continue; }
        for id in draw.instances.clone() {
            let inst = &placed.data[id as usize];
            let owner = inst.params[2] as usize;
            if scene.hero_pins(owner) == 0 { continue; }
            let bottom = scene.design.footprints[owner].is_flipped();
            let [x, y, z, _] = glm::mul_vec4(&inst.world, vec4(mid, 1.0));
            let [ux, uy, _, _] = inst.world[0];
            let length = ux.hypot(uy);
            if length < 1e-8 { continue; }
            let (u, v) = (ux / length, uy / length);
            let span = |a: Vec3| (0..3).map(|i| {
                let [x, y, z, _] = inst.world[i];
                glm::dot([x, y, z], a).abs() * half[i]
            }).sum::<f32>();
            let top = [x, y, z + span([0.0, 0.0, 1.0]) * if bottom { -1.0 } else { 1.0 }];
            result.push(Package { top, edge: [u, v, span([u, v, 0.0]), span([-v, u, 0.0])], bottom });
        }
    }
    result
}

pub struct Photographer {
    queries: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: (u32, u32),
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    pixels: wgpu::Buffer,
    read: wgpu::Buffer,
    frame: Frame,
    bounds: [Vec3; 2],
    packages: Vec<Package>,
    mask: [Vec4; 2],
    product: bool,
}

impl StudioHeadless {
    pub fn photographer(&mut self, scene: &StudioScene, arrays: ModelArrays, placed: &Instances, layers: [Vec4; 2], dress_parts: bool) -> Result<Photographer, String> {
        let tree = bvh::Bvh::new(scene, arrays, placed, dress_parts);
        let device = &self.device;
        let queue = &self.queue;
        let storage = |name: &str, data: &[u8]| {
            let limit = device.limits().max_storage_buffer_binding_size;
            if data.len() > limit as usize {
                return Err(format!("{name} needs {} bytes, the GPU limit is {limit}", data.len()));
            }
            Ok(data_buffer(device, queue, name, data, Usage::STORAGE))
        };
        let triangles = storage("Studio triangles", bytemuck::cast_slice(&tree.triangles))?;
        let objects = storage("Studio instances", bytemuck::cast_slice(&tree.objects))?;
        let frame = Frame {
            board: [scene.origin[0], scene.origin[1], scene.extent[0], scene.extent[1]],
            mask: scene.mask_color,
            silk: scene.silk_color,
            layers,
            finish: match scene.finish {
                super::scene::Finish::Gold => [1.0, 0.62, 0.145, 0.205],
                finish => finish_params(finish),
            },
            body: scene.body_color,
            boardz: [scene.surface_z[0], scene.surface_z[1], u8::from(dress_parts) as f32, 0.0],
            plane: [0.0, 0.0, scene.units_per_mm, 0.0],
            tree: [tree.root, tree.nodes.len() as u32, self.size.0, self.size.1],
            ..Frame::zeroed()
        };
        let uniform = uniform_buffer(device, queue, "Photo frame", &frame);
        let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some("Photo tile"), size: BYTES, usage, mapped_at_creation: false });
        let pixels = buffer(Usage::STORAGE | Usage::COPY_SRC);
        let read = buffer(Usage::COPY_DST | Usage::MAP_READ);
        let acceleration = tree.acceleration(device, queue);
        let nodes;
        let traversal = if let Some(tlas) = acceleration.as_ref() {
            tlas.as_binding()
        } else {
            nodes = storage("Studio nodes", bytemuck::cast_slice(&tree.nodes))?;
            nodes.as_entire_binding()
        };
        let pipeline = transport(device, acceleration.is_some());
        let (surface, slope) = self.studio.photo_maps(device, queue, scene, layers);
        let group = bind_group(device, "Studio photo", &pipeline.get_bind_group_layout(0), &[
            uniform.as_entire_binding(), traversal, triangles.as_entire_binding(), objects.as_entire_binding(), pixels.as_entire_binding(),
            wgpu::BindingResource::TextureView(surface), wgpu::BindingResource::TextureView(slope), wgpu::BindingResource::Sampler(&linear_sampler(device, 1)),
        ]);
        Ok(Photographer {
            queries: acceleration.is_some(),
            device: device.clone(), queue: queue.clone(), size: self.size, pipeline, group, uniform, pixels, read, frame,
            bounds: [placed.bounds_min, placed.bounds_max],
            packages: packages(scene, placed, &tree.bodies), mask: scene.mask_color,
            product: scene.meshes.iter().any(|mesh| mesh.made.is_some()),
        })
    }
}

impl Photographer {
    pub fn ray_queries(&self) -> bool {
        self.queries
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
        self.frame.tree[2..].copy_from_slice(&[size.0, size.1]);
    }

    fn compose(&mut self, view: &View, shot: Option<Composition>) {
        let shot = if shot == Some(Composition::Hero) && self.packages.is_empty() { Some(Composition::Product) } else { shot };
        let close = shot.is_some_and(Composition::close);
        let f = &mut self.frame;
        let camera = view.camera;
        f.eye = glm::inverse(&camera.view_matrix);
        let p = camera.projection_matrix;
        let focus = camera.camera_pos[2].abs().max(0.01);
        let ortho = camera.projection_type == ProjectionType::Ortho;
        let aperture = if shot == Some(Composition::Hero) {
            (f.plane[2] * 4.2).min(focus * 0.019)
        } else if close {
            (f.plane[2] * 3.2).min(focus * 0.016)
        } else if view.preset == Preset::Porcelain {
            (f.plane[2] * 1.0).min(focus * 0.0016)
        } else {
            (f.plane[2] * 2.8).min(focus * 0.0045)
        };
        f.lens = [1.0 / p[0][0], 1.0 / p[1][1], focus, if ortho { -1.0 } else { aperture }];
        let up = [0.0, 0.0, if f.eye[2][2] < 0.0 { -1.0 } else { 1.0 }];
        let right = normalize([f.eye[0][0], f.eye[0][1], 0.0]);
        let back = cross(up, right);
        let [lo, hi] = self.bounds;
        let center = scale(add(lo, hi), 0.5);
        let extent = sub(hi, lo);
        let span = extent[0].max(extent[1]).max(extent[2]).max(0.1);
        f.plane[0] = if up[2] > 0.0 { lo[2] } else { hi[2] };
        f.plane[1] = up[2];
        f.plane[3] = if view.backdrop == Backdrop::Clear { 1.0 } else { 0.0 };
        let mask = self.mask[usize::from(up[2] < 0.0)];
        f.mask = self.mask.map(|color| view.effects.mask(color));
        let [r, g, b, _] = mask;
        let preset = view.preset.resolve(mask);
        f.stage = [match preset {
            Preset::BlackGlass => 1.0,
            Preset::Stone => 2.0,
            Preset::Sun => 3.0,
            Preset::Colour => 4.0,
            _ => 0.0,
        }, span, extent[2], if close && !ortho { focus * f.lens[1] } else { 0.0 }];
        (f.floor, f.sky) = match preset {
            Preset::Auto => unreachable!(),
            Preset::BlackGlass => ([0.016, 0.029, 0.047, 1.0], [0.041, 0.057, 0.088, 0.0]),
            Preset::Stone => ([0.059, 0.054, 0.051, 1.0], [0.076, 0.090, 0.12, 0.0]),
            Preset::Sun => ([0.91, 0.80, 0.62, 1.0], [0.24, 0.29, 0.39, 0.0]),
            Preset::Colour => (vec4(preset.ground(mask), 1.0), [0.11, 0.12, 0.16, 0.0]),
            Preset::DarkLab => ([0.0035, 0.004, 0.005, 0.86], [0.065, 0.075, 0.096, 0.0]),
            Preset::Porcelain => ([0.27, 0.28, 0.30, 1.0], [0.11, 0.12, 0.135, 0.0]),
            Preset::Diagonal => ([0.043, 0.058, 0.077, 0.69], [0.24, 0.27, 0.32, 0.0]),
            Preset::WarmDesk => ([0.21, 0.19, 0.17, 0.59], [0.36, 0.34, 0.32, 0.0]),
        };
        if self.product {
            (f.floor, f.sky) = ([0.60, 0.61, 0.63, 1.0], [0.46, 0.48, 0.52, 0.0]);
        }
        let edge = 0.2126 * r.powf(2.2) + 0.7152 * g.powf(2.2) + 0.0722 * b.powf(2.2);
        let separation = ((edge - f.floor[1]).abs() / (edge + f.floor[1] + 0.08)).min(1.0);
        let overlap = (1.0 - separation).powi(2);
        f.boardz[3] = 0.0;
        if preset == Preset::DarkLab {
            f.boardz[3] = 0.25 * span;
            f.floor = [0.018 + 0.032 * overlap, 0.029 + 0.039 * overlap, 0.042 + 0.05 * overlap, 1.0];
        } else if preset == Preset::Porcelain && !self.product {
            for channel in &mut f.floor[..3] {
                *channel *= 0.39 - 0.26 * overlap;
            }
        }
        f.sky[3] = match preset {
            Preset::DarkLab => 0.225,
            Preset::BlackGlass => 0.22,
            Preset::Stone => 0.27,
            Preset::Sun => 0.31,
            Preset::Colour => 0.26,
            _ => preset.lighting().mask_gloss * 0.8,
        };
        let center = if f.stage[3] > 0.0 {
            std::array::from_fn(|i| f.eye[3][i] - focus * f.eye[2][i])
        } else { center };
        f.edge = [0.0; 4];
        f.base = [0.0; 4];
        let bottom = up[2] < 0.0;
        if shot == Some(Composition::Hero) && !ortho {
            let distance = |part: &Package| glm::length(sub(part.top, camera.lookat_pos));
            if let Some(part) = self.packages.iter().filter(|p| p.bottom == bottom)
                .min_by(|a, b| distance(a).total_cmp(&distance(b))).filter(|p| distance(p) < f.plane[2] * 0.2) {
                f.edge = part.edge;
                let board = f.boardz[usize::from(bottom)];
                let height = ((part.top[2] - board) * up[2]).max(f.plane[2] * 0.15);
                let glow = view.effects.glow.unwrap_or_else(|| preset.hero_glow(mask));
                f.base = [part.top[0], part.top[1], board, if glow { height } else { -height }];
            }
        }
        let panel = |x, y, z, width, height, emission| {
            let offset = add(add(scale(right, x), scale(back, y)), scale(up, z));
            let u = normalize(cross(up, offset));
            let v = normalize(cross(offset, u));
            Panel {
                center: vec4(add(center, scale(offset, span)), 0.0),
                u: vec4(scale(u, span * width), 0.0),
                v: vec4(scale(v, span * height), 0.0),
                emission: vec4(emission, 4.0 * width * height * span * span),
            }
        };
        let rise = (extent[2] / span).clamp(0.0, 0.5);
        let aspect = (extent[0].min(extent[1]) / span).clamp(0.2, 1.0);
        let elevation = f.eye[2][2].abs().clamp(0.32, 0.96);
        let depth = (1.0 - elevation * elevation).sqrt();
        let strip_z = (0.32 + rise).max(0.48 - 0.5 * rise);
        let lights = match preset {
            Preset::Auto => unreachable!(),
            Preset::BlackGlass => [
                panel(0.74, depth * 0.85, elevation * 0.85 + rise, 0.26, 0.065, [39.0, 51.0, 68.0]),
                panel(-0.63, -0.32, 0.78 + rise, 0.165, 0.32, [8.3, 9.6, 12.0]),
                panel(-0.82, 0.57, strip_z, 0.23, 0.045, [32.0, 17.4, 6.8]),
            ],
            Preset::Stone => [
                panel(-0.93, 0.20, 0.59 + rise, 0.17, 0.14, [87.0, 75.0, 62.0]),
                panel(0.72, 0.65, strip_z, 0.40, 0.105, [13.0, 17.0, 22.0]),
                panel(0.31, -0.84, 0.61, 0.32, 0.43, [1.7, 1.9, 2.4]),
            ],
            Preset::Sun => [
                panel(-3.7, 1.95, 2.25, 0.16, 0.16, [3200.0, 2690.0, 2010.0]),
                panel(0.60, -0.81, 0.73, 0.50, 0.37, [2.25, 2.65, 3.1]),
                panel(0.48, 0.71, strip_z, 0.22, 0.26, [3.4, 3.0, 2.7]),
            ],
            Preset::Colour => [
                panel(-0.61, -0.34, 0.81 + rise, 0.32, 0.43, [10.5, 10.4, 10.8]),
                panel(0.93, 0.48, 0.67, 0.17, 0.32, [10.0, 13.0, 16.0]),
                panel(-0.88, 0.44, strip_z, 0.20, 0.082, [20.8, 14.2, 9.3]),
            ],
            Preset::DarkLab => [
                panel(-0.46, 0.64, 0.49 + rise, 0.30, 0.45, [10.4, 13.4, 18.9]),
                panel(0.58, 0.24, elevation * 0.72, 0.085, 0.35, [14.4, 9.6, 5.8]),
                panel(0.13, -0.82, 0.54, 0.41, 0.22, [6.0, 6.4, 7.2]),
            ],
            Preset::Porcelain => [
                panel(-0.72, 0.48, 0.67 + rise, 0.47, 0.46, [10.75, 10.5, 10.0]),
                panel(0.61, depth * 1.02, elevation * 1.02 + 0.15, 0.43, 0.09, [7.6, 8.3, 9.4]),
                panel(-0.14, -0.94, 0.39, 0.48, 0.29, [3.95, 4.35, 5.1]),
            ],
            Preset::Diagonal => [
                panel(-0.70, -0.24, 0.82 + rise, 0.62, 0.40, [5.9, 6.35, 7.2]),
                panel(0.47, depth * 1.10, elevation * 1.10 + 0.14, 0.51, 0.19, [9.7, 8.5, 6.85]),
                panel(0.69, -0.64, strip_z, 0.12, 0.54, [6.8, 7.3, 8.0]),
            ],
            Preset::WarmDesk => [
                panel(-0.65, -0.45, 0.75 + rise * 0.45, 0.64, 0.43 + 0.08 * aspect, [5.4, 5.12, 4.72]),
                panel(-0.52, depth * 1.26, elevation * 1.26 + 0.26, 0.56, 0.34, [6.6, 6.4, 6.2]),
                panel(0.75, -0.48, strip_z, 0.25, 0.48, [3.4, 3.6, 3.8]),
            ],
        };
        f.lights[..3].copy_from_slice(&lights);
        if self.product {
            f.lights[0] = panel(-1.05, 0.30, 1.25 + rise, 0.95, 0.85, [5.2, 5.1, 4.95]);
            f.lights[1] = panel(0.35, depth * 1.7, elevation * 1.7 + 0.2, 1.15, 0.60, [3.9, 4.0, 4.2]);
            f.lights[2] = panel(0.75, -1.35, 0.75, 0.80, 0.50, [2.5, 2.6, 2.75]);
        }
        if close && matches!(preset, Preset::BlackGlass | Preset::Stone | Preset::Colour | Preset::Sun) {
            for channel in &mut f.sky[..3] { *channel *= 0.38; }
            if preset == Preset::BlackGlass {
                f.lights[0] = panel(0.50, depth, elevation + 0.10, 0.205, 0.05, [72.0, 89.0, 105.0]);
                f.lights[1] = panel(0.7, -0.24, 0.5, 0.095, 0.55, [5.0, 6.8, 10.0]);
            } else if preset == Preset::Stone {
                f.lights[1] = panel(0.37, depth, elevation + 0.12, 0.18, 0.044, [61.0, 74.0, 90.0]);
            }
            f.lights[2] = panel(-0.68, 0.28, 0.26, 0.16, 0.080, [285.0, 104.0, 23.0]);
        }
        if f.base[3] != 0.0 {
            let [x, y, _, _] = f.edge;
            let side = [x, y, 0.0];
            let along = cross(up, side);
            let eye = [f.eye[2][0], f.eye[2][1], f.eye[2][2]];
            let strip = |normal: Vec3| {
                let direction = normalize(add(scale(up, 0.93), scale(normal, 0.36)));
                let light = sub(scale(direction, 2.0 * glm::dot(direction, eye)), eye);
                panel(glm::dot(light, right), glm::dot(light, back), glm::dot(light, up).max(0.10), 0.39, 0.029, [91.0, 99.0, 112.0])
            };
            f.lights[1] = strip(scale(side, -1.0));
            f.lights[2] = strip(side);
            f.lights[3] = strip(along);
            f.lights[4] = strip(scale(along, -1.0));
            if preset != Preset::Sun && preset != Preset::Colour {
                f.lights[0] = panel(0.37, depth, elevation + 0.07, 0.385, 0.18, [15.0, 17.0, 20.0]);
            }
        }
        if f.base[3] == 0.0 && !self.product {
            for channel in &mut f.lights[2].emission[..3] { *channel *= 1.0 + 0.54 * overlap; }
        }
    }

    pub fn picture(&mut self, view: &View, shot: Option<Composition>, samples: u32, mut progress: impl FnMut(f32) -> bool) -> Option<Vec<u8>> {
        self.compose(view, shot);
        let (width, height) = self.size;
        let mut image = vec![Pixel::zeroed(); (width * height) as usize];
        let count = width.div_ceil(TILE) * height.div_ceil(TILE);
        let mut done = 0;
        for y in (0..height).step_by(TILE as usize) {
            for x in (0..width).step_by(TILE as usize) {
                let w = TILE.min(width - x);
                let h = TILE.min(height - y);
                let mut sample = 0;
                while sample < samples {
                    if !progress((done as f32 + sample as f32 / samples as f32) / count as f32) {
                        return None;
                    }
                    let batch = (samples - sample).min(4);
                    self.frame.tile = [x, y, sample, batch];
                    self.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.frame));
                    let mut encoder = self.device.create_command_encoder(&Default::default());
                    {
                        let mut pass = encoder.begin_compute_pass(&Default::default());
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(0, &self.group, &[]);
                        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                    }
                    sample += batch;
                    if sample == samples {
                        encoder.copy_buffer_to_buffer(&self.pixels, 0, &self.read, 0, BYTES);
                    }
                    let submitted = self.queue.submit([encoder.finish()]);
                    if sample == samples {
                        self.read.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("map photo tile"));
                    }
                    self.device.poll(wgpu::PollType::Wait { submission_index: Some(submitted), timeout: None }).expect("photo tile finishes");
                }
                {
                    let mapped = self.read.slice(..).get_mapped_range().expect("read photo tile");
                    let pixels: &[Pixel] = bytemuck::cast_slice(&mapped);
                    for row in 0..h {
                        let start = ((y + row) * width + x) as usize;
                        let src = (row * TILE) as usize;
                        image[start..start + w as usize].copy_from_slice(&pixels[src..src + w as usize]);
                    }
                }
                self.read.unmap();
                done += 1;
            }
        }
        progress(1.0).then(|| film::develop(image, width as usize, samples, if self.product { 5 } else { self.frame.stage[0] as u8 }, (self.frame.base[3] != 0.0).then(|| {
            let [x, y, z] = view.camera.camera_pos;
            let [u, v, _, _] = self.frame.lens;
            [(0.5 - 0.5 * x / (z * u)) * width as f32, (0.5 + 0.5 * y / (z * v)) * height as f32]
        })))
    }
}
