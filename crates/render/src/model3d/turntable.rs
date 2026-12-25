use super::camera::TrackBall;
use super::glm;

const FILL: f32 = 0.9;

pub fn reach(camera: &TrackBall, low: [f32; 3], high: [f32; 3]) -> f32 {
    let view_proj = glm::mul(&camera.projection_matrix, &camera.view_matrix);
    (0..8)
        .map(|corner| {
            let pick = |axis: usize| if corner & (1 << axis) == 0 { low[axis] } else { high[axis] };
            let clip = glm::mul_vec4(&view_proj, [pick(0), pick(1), pick(2), 1.0]);
            if clip[3] > 0.0 { clip[0].abs().max(clip[1].abs()) / clip[3] } else { f32::INFINITY }
        })
        .fold(0.0, f32::max)
}

pub fn widest_turn(camera: &TrackBall, low: [f32; 3], high: [f32; 3], frames: u32) -> f32 {
    let mut turned = camera.clone();
    (0..frames.max(1))
        .map(|_| {
            let reached = reach(&turned, low, high);
            turned.rotate_z(std::f32::consts::TAU / frames.max(1) as f32);
            reached
        })
        .fold(0.0, f32::max)
}

pub fn turntable_camera(mut camera: TrackBall, low: [f32; 3], high: [f32; 3], frames: u32) -> TrackBall {
    let start = reach(&camera, low, high);
    if !(start > 0.0 && start <= 1.0) {
        return camera;
    }
    let target = start.max(FILL);
    for _ in 0..4 {
        let widest = widest_turn(&camera, low, high, frames);
        if widest <= target * 1.01 {
            break;
        }
        let mut out = camera.clone();
        out.zoom(widest / target);
        let mut other = camera.clone();
        other.zoom(target / widest);
        camera = if widest_turn(&out, low, high, frames) <= widest_turn(&other, low, high, frames) { out } else { other };
    }
    camera
}
