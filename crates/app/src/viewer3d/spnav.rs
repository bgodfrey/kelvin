// Port of KiCad 10.0.8 3d-viewer/3d_spacenav/spnav_viewer_plugin.cpp (OnPan and OnRotate; OnButton ignores the buttons).

use kelvin_engine::settings::common_settings::CommonSettings;
use kelvin_render::model3d::camera::TrackBall;

pub fn on_pan(camera: &mut TrackBall, common: &CommonSettings, x: f64, y: f64, z: f64) {
    let scale = 0.0005f32 * (common.spacemouse_pan_speed as f32 / 5.0);
    let x = if common.spacemouse_reverse_pan_x { -x } else { x };
    let y = if common.spacemouse_reverse_pan_y { -y } else { y };
    let z = if common.spacemouse_reverse_zoom { -z } else { z };
    let scale = f64::from(scale);
    camera.pan([(x * scale) as f32, (z * scale) as f32, (y * scale) as f32]);
}

pub fn on_rotate(camera: &mut TrackBall, common: &CommonSettings, rx: f64, ry: f64, rz: f64) {
    let mut scale = 0.001f32 * (common.spacemouse_rotate_speed as f32 / 20.0);
    if common.spacemouse_reverse_rotate {
        scale = -scale;
    }
    let scale = f64::from(scale);
    camera.rotate_x((rx * scale) as f32);
    camera.rotate_y((rz * scale) as f32);
    camera.rotate_z((ry * scale) as f32);
}
