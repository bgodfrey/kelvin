use kelvin_engine::geom::V2;

use super::*;
use crate::headless::{headless_device, texture_rgba};
use crate::scene::{Emphasis, LayerStyle, Shape};

struct Side {
    renderer: Renderer,
    target: wgpu::Texture,
    size: (u32, u32),
}

impl Side {
    fn new(device: &wgpu::Device, size: (u32, u32), keep_all: bool) -> Side {
        let mut renderer = Renderer::new(device);
        renderer.keep_all = keep_all;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kelvin channels"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Side { renderer, target, size }
    }

    fn frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene, camera: &Camera) -> Vec<u8> {
        let size = self.size;
        let view = self.target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kelvin channels") });
        self.renderer.render_layers(device, queue, &mut encoder, scene, camera, size);
        {
            let mut pass = color_pass(&mut encoder, "kelvin channels", &view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), None);
            let target = CompositeTarget { format: wgpu::TextureFormat::Rgba8Unorm, linear: false, size: [size.0, size.1] };
            self.renderer.composite(device, queue, &mut pass, target, [0.0, 0.0, size.0 as f32, size.1 as f32]);
        }
        queue.submit([encoder.finish()]);
        texture_rgba(device, queue, &self.target, size).expect("read the rendered image")
    }

    fn slices(&self) -> u32 {
        self.renderer.coverage_slices()
    }

}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count()
}

fn panned(from: Camera, x: f64, y: f64) -> Camera {
    Camera { center: [from.center[0] + x / from.pixels_per_nm, from.center[1] + y / from.pixels_per_nm], ..from }
}

const CLUSTERS: i32 = 12;
const APART: i32 = 1_000_000;

fn spread_scene(mirror: bool) -> (Scene, Vec<crate::scene::Handle>) {
    let mut scene = Scene::new([0.1, 0.1, 0.1]);
    scene.mirror = mirror;
    let mut first = Vec::new();
    for k in 0..CLUSTERS {
        let layer = scene.add_layer(LayerStyle { color: [0.3 + 0.05 * k as f32, 0.8, 0.3], opacity: 0.7, visible: true });
        for n in 0..20 {
            let at = V2::new(k * APART + n * 21_000 - 200_000, n * 13_000 % 260_000 - 130_000);
            let handle = scene.insert(layer, &Shape::Segment { a: at, b: V2::new(at.x + 60_000, at.y + 40_000), width: 9_000 });
            if n == 0 {
                first.push(handle);
            }
            if n % 7 == 0 {
                scene.set_emphasis(handle, Emphasis::Highlight);
            }
        }
    }
    (scene, first)
}

#[test]
#[ignore = "release: Dropping empty channels equals keeping all over ~100 cameras x mirrors x split timings; GPU frames"]
fn frames_that_drop_the_channels_with_nothing_in_view_equal_frames_that_keep_every_channel() {
    let (device, queue) = headless_device();
    let size = (160, 96);
    for mirror in [false, true] {
        for split_ms in [0.0, 200.0] {
            let near = Camera { center: [0.0, 0.0], pixels_per_nm: 160.0 / 1_300_000.0, rotation_deg: 0.0 };
            let all = Camera { center: [f64::from(APART * CLUSTERS / 2), 0.0], pixels_per_nm: 160.0 / f64::from(APART * (CLUSTERS + 1)), rotation_deg: 0.0 };
            let mut cameras = vec![near; 4];
            for step in 1..90 {
                cameras.push(panned(near, f64::from(step * 23), f64::from(step % 3)));
            }
            cameras.extend([all; 6]);
            cameras.extend([near; 8]);
            let (mut shed_scene, shed_first) = spread_scene(mirror);
            let (mut kept_scene, kept_first) = spread_scene(mirror);
            let mut shed = Side::new(&device, size, false);
            let mut kept = Side::new(&device, size, true);
            shed.renderer.sync(&device, &queue, &mut shed_scene);
            kept.renderer.sync(&device, &queue, &mut kept_scene);
            let (mut fewest, mut compared, mut second) = (u32::MAX, 0, false);
            for (k, camera) in cameras.iter().enumerate() {
                shed.renderer.set_full_draw_ms(split_ms);
                kept.renderer.set_full_draw_ms(split_ms);
                let a = shed.frame(&device, &queue, &shed_scene, camera);
                let b = kept.frame(&device, &queue, &kept_scene, camera);
                fewest = fewest.min(shed.slices());
                second |= shed.renderer.more_coverage.is_some();
                if split_ms == 0.0 || (!shed.renderer.pending() && !kept.renderer.pending()) {
                    compared += 1;
                    assert_eq!(differing(&a, &b), 0, "frame {k}, mirror {mirror}, split {split_ms}");
                }
            }
            assert!(compared > 4, "{compared} frames compared");
            assert!(second, "a frame took its extra slices from the second array");
            assert!(fewest < kept.slices(), "{fewest} slices against {}", kept.slices());

            for step in 0..14 {
                let far = V2::new(-7 * APART, 0);
                for (scene, first) in [(&mut shed_scene, &shed_first), (&mut kept_scene, &kept_first)] {
                    match step {
                        1 => scene.translate(first[7], far),
                        3 => scene.translate(first[7], V2::new(-far.x, 0)),
                        5..=8 => scene.translate_all(&first[9..10], V2::new(-9 * APART / 4, 0)),
                        9 => scene.settle(),
                        11 => scene.set_emphasis(first[0], Emphasis::Highlight),
                        _ => {}
                    }
                }
                shed.renderer.sync(&device, &queue, &mut shed_scene);
                kept.renderer.sync(&device, &queue, &mut kept_scene);
                shed.renderer.set_full_draw_ms(split_ms);
                kept.renderer.set_full_draw_ms(split_ms);
                let a = shed.frame(&device, &queue, &shed_scene, &near);
                let b = kept.frame(&device, &queue, &kept_scene, &near);
                if split_ms == 0.0 || (!shed.renderer.pending() && !kept.renderer.pending()) {
                    assert_eq!(differing(&a, &b), 0, "edit step {step}, mirror {mirror}, split {split_ms}");
                }
            }
        }
    }
}
