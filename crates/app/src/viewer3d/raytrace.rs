// Port of KiCad 10.0.8 3d-viewer/3d_canvas/eda_3d_canvas.cpp (RenderEngineChanged, RenderRaytracingRequest, the
// engine branches of DoRePaint) and 3d_rendering/raytracing/render_3d_raytrace_gl.cpp (Redraw): the ray-traced picture
// of the 3D view. A preview at a quarter of the window size shows at once, the full picture follows when the camera
// stands still.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;

use kelvin_render::model3d::camera::TrackBall;
use kelvin_render::model3d::glm::{Mat4, Vec3};
use kelvin_render::model3d::raytracing::render::{TraceSettings, TracedPicture, render_picture};
use kelvin_render::model3d::raytracing::scene::RaytraceScene;
use rune::Waker;

const PREVIEW_DIVISOR: u32 = 4;

pub struct TraceInput {
    pub scene: Arc<RaytraceScene>,
    pub settings: TraceSettings,
    pub background: [[f32; 4]; 2],
}

#[derive(PartialEq)]
struct View {
    size: [u32; 2],
    view_matrix: Mat4,
    projection_matrix: Mat4,
    zoom: f32,
    position: Vec3,
}

impl View {
    fn of(camera: &TrackBall, size: [u32; 2]) -> View {
        View { size, view_matrix: camera.view_matrix, projection_matrix: camera.projection_matrix, zoom: camera.zoom, position: camera.camera_pos }
    }
}

pub struct Picture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
    view: View,
    generation: u64,
    full: bool,
}

struct Job {
    view: View,
    generation: u64,
    full: bool,
    size: [u32; 2],
    divisor: u32,
    cancel: Arc<AtomicBool>,
    result: Receiver<Option<TracedPicture>>,
}

#[derive(Default)]
pub struct Tracing {
    pub picture: Option<Picture>,
    failed: bool,
    job: Option<Job>,
}

fn compose(traced: &TracedPicture, divisor: u32, size: [u32; 2]) -> Vec<u8> {
    let top_left = [traced.offset[0] * divisor, traced.offset[1] * divisor];
    let extent = [traced.size[0] * divisor, traced.size[1] * divisor];
    let top_down = traced.top_down_rgba();
    let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    for y in 0..size[1] {
        let source_row = ((y.clamp(top_left[1], top_left[1] + extent[1] - 1) - top_left[1]) / divisor) as usize * traced.size[0] as usize;
        for x in 0..size[0] {
            let source = (source_row + ((x.clamp(top_left[0], top_left[0] + extent[0] - 1) - top_left[0]) / divisor) as usize) * 4;
            rgba.extend_from_slice(&top_down[source..source + 4]);
        }
    }
    rgba
}

impl Tracing {
    pub fn finished(&self) -> Option<(&[u8], [u32; 2])> {
        self.picture.as_ref().filter(|picture| picture.full && self.job.is_none()).map(|picture| (picture.rgba.as_slice(), picture.size))
    }

    pub fn invalidate(&mut self) {
        self.picture = None;
        self.failed = false;
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn advance(&mut self, input: &TraceInput, camera: &TrackBall, size: [u32; 2], generation: u64, waker: Option<Waker>) {
        let view = View::of(camera, size);
        let headless = rune::is_headless();
        loop {
            if let Some(job) = &self.job {
                let finished = if headless {
                    Some(job.result.recv().unwrap_or(None))
                } else {
                    match job.result.try_recv() {
                        Ok(traced) => Some(traced),
                        Err(TryRecvError::Empty) => None,
                        Err(TryRecvError::Disconnected) => Some(None),
                    }
                };
                let Some(traced) = finished else {
                    if job.view != view || job.generation != generation {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                    return;
                };
                let job = self.job.take().expect("checked above");
                if let Some(traced) = traced.filter(|_| !job.cancel.load(Ordering::Relaxed)) {
                    let rgba = compose(&traced, job.divisor, job.size);
                    self.picture = Some(Picture { size: job.size, rgba, view: job.view, generation: job.generation, full: job.full });
                }
            }
            let current = self.picture.as_ref().filter(|picture| picture.view == view && picture.generation == generation);
            let full = match current {
                Some(picture) if picture.full => return,
                Some(_) => true,
                None => false,
            };
            if self.failed {
                return;
            }
            self.start(input, camera, size, generation, full, waker.clone());
            if !headless {
                return;
            }
        }
    }

    fn start(&mut self, input: &TraceInput, camera: &TrackBall, size: [u32; 2], generation: u64, full: bool, waker: Option<Waker>) {
        let divisor = if full { 1 } else { PREVIEW_DIVISOR };
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, result) = channel();
        let (scene, settings, background) = (input.scene.clone(), input.settings.clone(), input.background);
        let mut job_camera = camera.clone();
        job_camera.set_cur_window_size([(size[0] / divisor) as i32, (size[1] / divisor) as i32]);
        let flag = cancel.clone();
        match kelvin_engine::threads::spawn_or_give_back("kelvin-3d-trace", move || {
            let threads = std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(1).max(1));
            let traced = render_picture(&scene, &job_camera, &settings, background[0], background[1], [size[0] / divisor, size[1] / divisor], threads, &flag);
            let _ = send.send(traced);
            if let Some(waker) = waker {
                waker();
            }
        }) {
            Ok(_) => {
                self.job = Some(Job { view: View::of(camera, size), generation, full, size, divisor, cancel, result });
            }
            Err(_) => {
                self.failed = true;
            }
        }
    }
}
