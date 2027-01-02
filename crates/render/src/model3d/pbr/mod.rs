mod bake;
mod canvas;
mod env;
mod instances;
mod presets;
mod renderer;
mod still;
mod trace;
pub mod scene;
mod util;

pub use presets::Preset;
pub use canvas::StudioCanvas;
pub use instances::{Instances, instances, model_bounds};
pub use renderer::{place_key, Backdrop, ModelArrays, PlaceKey, Studio, View, OUTPUT_FORMAT};
pub use scene::StudioScene;
pub(crate) use trace::compile_early;
pub use trace::{Photographer, PHOTO_SAMPLES};

#[derive(Clone, Copy, Default)]
pub struct Effects {
    pub black_mask: bool,
    pub glow: Option<bool>,
}

impl Effects {
    fn mask(self, color: [f32; 4]) -> [f32; 4] {
        if self.black_mask { [0.062, 0.066, 0.075, color[3]] } else { color }
    }

    pub fn png(self, rgba: &[u8], size: (u32, u32)) -> Vec<u8> {
        super::png_with_mask(rgba, size, Some(if self.black_mask { "Black" } else { "As built" }))
    }
}

pub struct StudioHeadless {
    device: wgpu::Device,
    queue: wgpu::Queue,
    studio: Studio,
    size: (u32, u32),
    target: wgpu::Texture,
    bake_seconds: f64,
}

impl StudioHeadless {
    pub fn new(scene: &StudioScene, models: ModelArrays, size: (u32, u32)) -> StudioHeadless {
        let (device, queue) = crate::headless::studio_device();
        let started = std::time::Instant::now();
        let mut studio = Studio::new(&device, &queue);
        studio.load(&device, &queue, scene, models);
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("GPU finishes the studio bake");
        let bake_seconds = started.elapsed().as_secs_f64();
        StudioHeadless { bake_seconds, ..StudioHeadless::on(device, queue, studio, size) }
    }

    pub fn on(device: wgpu::Device, queue: wgpu::Queue, studio: Studio, size: (u32, u32)) -> StudioHeadless {
        let target = util::texture(&device, util::TextureSpec {
            label: "studio headless",
            size,
            layers: 1,
            mips: 1,
            samples: 1,
            format: OUTPUT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        });
        StudioHeadless { device, queue, studio, size, target, bake_seconds: 0.0 }
    }

    pub fn bake_seconds(&self) -> f64 {
        self.bake_seconds
    }

    pub fn draw(&mut self, scene: &StudioScene, view: &View, make: &dyn Fn() -> Instances) {
        let output = self.target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio headless") });
        self.studio.render(&self.device, &self.queue, &mut encoder, scene, view, make, self.size, &output);
        let submitted = self.queue.submit([encoder.finish()]);
        self.device.poll(wgpu::PollType::Wait { submission_index: Some(submitted), timeout: None }).expect("GPU finishes the studio frame");
    }

    pub fn bench(&mut self, scene: &StudioScene, view: &View, make: &dyn Fn() -> Instances, n: u32) -> f64 {
        self.draw(scene, view, make);
        let output = self.target.create_view(&Default::default());
        let started = std::time::Instant::now();
        for _ in 0..n {
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio bench") });
            self.studio.render(&self.device, &self.queue, &mut encoder, scene, view, make, self.size, &output);
            self.queue.submit([encoder.finish()]);
        }
        self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("GPU finishes the studio frames");
        started.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
    }

    pub fn rgba(&self) -> Vec<u8> {
        crate::headless::texture_rgba(&self.device, &self.queue, &self.target, self.size).expect("read the rendered image")
    }
}
