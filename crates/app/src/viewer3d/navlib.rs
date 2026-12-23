// Port of KiCad 10.0.8 3d-viewer/3d_navlib/nl_3d_viewer_plugin_impl.cpp (the properties that the 3Dconnexion library reads and writes: camera matrix, view extents, pivot, hit test, fixed matrices, and SetActiveCommand).

use kelvin_render::model3d::camera::{ProjectionType, TrackBall};
use kelvin_render::model3d::glm::{self, Mat4, Vec3};

pub type Matrix = [f64; 16];
pub type Point = [f64; 3];
pub type Box3 = [f64; 6];
pub type Frustum = [f64; 6];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavError {
    InvalidOperation,
    NoDataAvailable,
    Error,
}

const EPSILON: f32 = f32::EPSILON * 10.0;

pub const FRONT_VIEW: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];
pub const COORDINATE_SYSTEM: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];

#[derive(Debug, Clone, PartialEq)]
pub struct NavlibPlugin {
    camera_matrix: Mat4,
    ray_origin: Vec3,
    ray_direction: Vec3,
    pub pivot_position: Vec3,
    pub pivot_visible: bool,
    pub moving: bool,
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= EPSILON
}

fn matrices_close(a: &Mat4, b: &Mat4) -> bool {
    a.iter().flatten().zip(b.iter().flatten()).all(|(x, y)| close(*x, *y))
}

fn to_matrix(m: &Mat4) -> Matrix {
    let mut out = [0.0; 16];
    for (i, value) in m.iter().flatten().enumerate() {
        out[i] = f64::from(*value);
    }
    out
}

fn from_matrix(m: &Matrix) -> Mat4 {
    let mut out = glm::IDENTITY;
    for (i, value) in m.iter().enumerate() {
        out[i / 4][i % 4] = *value as f32;
    }
    out
}

fn point(v: Vec3) -> Point {
    v.map(f64::from)
}

impl NavlibPlugin {
    pub fn new(camera: &TrackBall) -> NavlibPlugin {
        NavlibPlugin { camera_matrix: camera.view_matrix, ray_origin: [0.0; 3], ray_direction: [0.0; 3], pivot_position: [0.0; 3], pivot_visible: false, moving: false }
    }

    pub fn get_camera_matrix(&mut self, camera: &TrackBall) -> Matrix {
        self.camera_matrix = camera.view_matrix;
        to_matrix(&glm::inverse(&self.camera_matrix))
    }

    pub fn get_pointer_position(&self, camera: &TrackBall) -> Option<Point> {
        camera.make_ray_at_current_mouse_position().map(|(origin, _)| point(origin))
    }

    pub fn get_view_extents(&self, camera: &TrackBall) -> Result<Box3, NavError> {
        if camera.projection_type == ProjectionType::Perspective {
            return Err(NavError::InvalidOperation);
        }
        let f = &camera.frustum;
        let (half_width, half_height) = (f64::from(f.fw) / 2.0, f64::from(f.fh) / 2.0);
        Ok([-half_width, -half_height, f64::from(f.near_d), half_width, half_height, f64::from(f.far_d)])
    }

    pub fn get_view_fov(&self, camera: &TrackBall) -> f64 {
        f64::from(camera.frustum.angle).to_radians()
    }

    pub fn get_view_frustum(&self, camera: &TrackBall) -> Result<Frustum, NavError> {
        if camera.projection_type != ProjectionType::Perspective {
            return Err(NavError::InvalidOperation);
        }
        let f = &camera.frustum;
        let (half_width, half_height) = (f64::from(f.nw) / 2.0, f64::from(f.nh) / 2.0);
        Ok([-half_width, half_width, -half_height, half_height, f64::from(f.near_d), f64::from(f.far_d)])
    }

    pub fn is_view_perspective(&self, camera: &TrackBall) -> bool {
        camera.projection_type == ProjectionType::Perspective
    }

    pub fn set_camera_matrix(&mut self, camera: &mut TrackBall, camera_matrix: &Matrix) -> Result<(), NavError> {
        let mut view_matrix = glm::inverse(&from_matrix(camera_matrix));
        let current = camera.view_matrix;
        if camera.projection_type == ProjectionType::Ortho {
            let lookat = [camera.lookat_pos[0], camera.lookat_pos[1], camera.lookat_pos[2], 1.0];
            let lookat_new = glm::mul_vec4(&view_matrix, lookat);
            let lookat_old = glm::mul_vec4(&current, lookat);
            view_matrix[3][2] += lookat_old[2] - lookat_new[2];
        }
        if !matrices_close(&current, &self.camera_matrix) {
            camera.set_view_matrix(glm::mul(&glm::mul(&view_matrix, &glm::inverse(&self.camera_matrix)), &current));
            self.camera_matrix = view_matrix;
            return Err(NavError::Error);
        }
        camera.set_view_matrix(view_matrix);
        self.camera_matrix = camera.view_matrix;
        if !close(self.camera_matrix[3][2], view_matrix[3][2]) {
            return Err(NavError::Error);
        }
        Ok(())
    }

    pub fn set_view_extents(&mut self, camera: &mut TrackBall, extents: &Box3) -> Result<(), NavError> {
        let factor = camera.frustum.nw / (extents[3] - extents[0]) as f32;
        let zoom = camera.zoom / factor;
        camera.zoom(factor);
        self.camera_matrix[3][2] = camera.view_matrix[3][2];
        if zoom != camera.zoom {
            return Err(NavError::Error);
        }
        Ok(())
    }

    pub fn get_model_extents(&self, bounding_box: (Vec3, Vec3)) -> Box3 {
        let (min, max) = bounding_box;
        [min[0], min[1], min[2], max[0], max[1], max[2]].map(f64::from)
    }

    pub fn get_pivot_position(&self, camera: &TrackBall) -> Point {
        point(camera.lookat_pos)
    }

    pub fn set_pivot_position(&mut self, camera: &mut TrackBall, position: &Point) {
        let pivot = position.map(|v| v as f32);
        self.pivot_position = pivot;
        camera.set_look_at_pos_t1(pivot);
    }

    pub fn set_hit_direction(&mut self, direction: &Point) {
        self.ray_direction = direction.map(|v| v as f32);
    }

    pub fn set_hit_look_from(&mut self, eye: &Point) {
        self.ray_origin = eye.map(|v| v as f32);
    }

    pub fn get_hit_look_at(&self, bounding_box: (Vec3, Vec3)) -> Result<Point, NavError> {
        let (min, max) = bounding_box;
        let hit = super::intersect(min, max, self.ray_origin, self.ray_direction).ok_or(NavError::NoDataAvailable)?;
        Ok(point(glm::add(self.ray_origin, glm::scale(self.ray_direction, hit))))
    }
}

pub fn set_active_command(state: &mut crate::shell::State, command_id: &str) -> Result<(), NavError> {
    state.run_named_action(command_id).map_err(|()| NavError::InvalidOperation)
}
