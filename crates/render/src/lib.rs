mod camera;
pub mod diff;
mod encode;
pub mod export;
pub mod gerber;
mod headless;
mod hit;
pub mod library;
pub mod model3d;
pub mod pcb;
mod renderer;
mod scene;
pub mod sch;

pub use camera::{Camera, Turn, fit_margin_px};
pub use headless::{adapter_names, render_png, render_png_moves, render_rgba, try_render_png, try_render_rgba, render_timings, Edit, FrameTiming, Headless, MAX_PICTURE_SIDE};
pub use renderer::{CompositeTarget, Memory, Overflow, PassStamps, Renderer, Staged, Stager, stamp_span};
pub use scene::{Corners, Emphasis, Encoded, Handle, Image, Knockout, LayerId, LayerStyle, Rgb, Scene, Shape, SlotsStamp};

#[cfg(windows)]
pub fn keep_compiled_shaders_in(directory: std::path::PathBuf) {
    wgpu_hal::dx12::set_shader_cache_directory(directory);
}

#[cfg(windows)]
static KEEPS_SHADERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn keep_compiled_shaders() {
    #[cfg(windows)]
    if let Some(base) = kelvin_engine::project::pcm::user_cache_base() {
        keep_compiled_shaders_in(base.join("kelvin").join("10.0").join("shaders"));
        KEEPS_SHADERS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub fn compile_studio_early() {
    #[cfg(windows)]
    if KEEPS_SHADERS.load(std::sync::atomic::Ordering::Relaxed) {
        model3d::pbr::compile_early();
    }
}
