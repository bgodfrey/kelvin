// Port of KiCad 10.0.8 common/spacenav/spnav_2d_plugin.cpp (OnPan: the pan and the zoom of a 2D editor from the cap of a libspnav device; OnRotate and OnButton are ignored), pcbnew/navlib/nl_pcbnew_plugin_impl.cpp and eeschema/navlib/nl_schematic_plugin_impl.cpp (the properties that the 3Dconnexion library reads and writes for a 2D editor: camera matrix, pointer position, view extents, model extents, and the fixed matrices).

use kelvin_app::canvas::Canvas;
use kelvin_engine::settings::common_settings::CommonSettings;

pub type Matrix = [f64; 16];
pub type Point = [f64; 3];
pub type Box3 = [f64; 6];

const MIN_DEPTH: f64 = -2048.0;
const MAX_DEPTH: f64 = 2047.0;

pub const COORDINATE_SYSTEM: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
pub const FRONT_VIEW: Matrix = COORDINATE_SYSTEM;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    view_position: [f64; 2],
    viewport_width: f64,
    pub moving: bool,
}

fn viewport_world(canvas: &Canvas) -> [f64; 2] {
    let [width, height] = canvas.viewport();
    [width / canvas.points_per_nm, height / canvas.points_per_nm]
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= f64::from(f32::EPSILON)
}

impl Plane {
    pub fn new(canvas: &Canvas) -> Plane {
        Plane { view_position: canvas.center, viewport_width: viewport_world(canvas)[0], moving: false }
    }

    pub fn camera_matrix(&mut self, canvas: &Canvas) -> Matrix {
        self.view_position = canvas.center;
        let [xx, xy] = canvas.world_direction([1.0, 0.0]);
        let [yx, yy] = canvas.world_direction([0.0, -1.0]);
        let z = if canvas.scene.mirror { 1.0 } else { -1.0 };
        [xx, xy, 0.0, 0.0, yx, yy, 0.0, 0.0, 0.0, 0.0, z, 0.0, self.view_position[0], self.view_position[1], 0.0, 1.0]
    }

    pub fn pointer_position(&self, canvas: &Canvas, pointer: Option<[f32; 2]>) -> Point {
        let at = pointer.map_or(canvas.center, |[point_x, point_y]| canvas.world_at([f64::from(point_x), f64::from(point_y)]));
        [at[0], at[1], 0.0]
    }

    pub fn view_extents(&mut self, canvas: &Canvas) -> Box3 {
        let [width, height] = viewport_world(canvas);
        self.viewport_width = width;
        let scale = canvas.points_per_nm;
        [-width / 2.0, -height / 2.0, MIN_DEPTH / scale, width / 2.0, height / 2.0, MAX_DEPTH / scale]
    }

    pub fn set_camera_matrix(&mut self, canvas: &mut Canvas, matrix: &Matrix) -> Result<(), Refused> {
        let moved = [matrix[12], matrix[13]];
        let (center, per_nm) = (canvas.center, canvas.points_per_nm);
        let unchanged = same(center[0], self.view_position[0]) && same(center[1], self.view_position[1]);
        let target = if unchanged { moved } else { [moved[0] + center[0] - self.view_position[0], moved[1] + center[1] - self.view_position[1]] };
        canvas.jump_to((target, per_nm));
        self.view_position = moved;
        if unchanged { Ok(()) } else { Err(Refused::Error) }
    }

    pub fn set_view_extents(&mut self, canvas: &mut Canvas, extents: &Box3) -> Result<(), Refused> {
        let mut refused = !same(self.viewport_width, viewport_world(canvas)[0]);
        let width = self.viewport_width;
        self.viewport_width = extents[3] - extents[0];
        let scale = width / self.viewport_width * canvas.points_per_nm;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(Refused::Error);
        }
        canvas.jump_to((canvas.center, scale));
        refused |= !same(canvas.points_per_nm, scale);
        if refused { Err(Refused::Error) } else { Ok(()) }
    }

    pub fn model_extents(canvas: &Canvas, extent: Option<(kelvin_engine::geom::V2, kelvin_engine::geom::V2)>) -> Option<Box3> {
        let (a, b) = extent?;
        let (min, max) = ([f64::from(a.x.min(b.x)), f64::from(a.y.min(b.y))], [f64::from(a.x.max(b.x)), f64::from(a.y.max(b.y))]);
        let half_depth = if max[0] == min[0] && max[1] == min[1] { 0.0 } else { 0.1 / canvas.points_per_nm };
        Some([min[0], min[1], -half_depth, max[0], max[1], half_depth])
    }
}

pub fn on_pan(canvas: &mut Canvas, common: &CommonSettings, x: f64, y: f64, z: f64) {
    if [x, y, z].iter().all(|value| value.abs() <= f64::EPSILON) {
        return;
    }
    let pan_factor = f64::from(common.spacemouse_pan_speed) / 5.0;
    let mut tx = x * pan_factor;
    let mut tz = z * pan_factor;
    if common.spacemouse_reverse_pan_x {
        tx = -tx;
    }
    if common.spacemouse_reverse_pan_y {
        tz = -tz;
    }
    let [off_x, off_y] = canvas.offset_to_world([tx / 40.0, -tz / 40.0]);
    let center = [canvas.center[0] + off_x, canvas.center[1] + off_y];
    let mut zoom = y * pan_factor;
    if common.spacemouse_reverse_zoom {
        zoom = -zoom;
    }
    let current_pixels = canvas.viewport()[0];
    let desired_pixels = (current_pixels + zoom / 10.0).max(1.0);
    let scale = canvas.points_per_nm * (current_pixels / desired_pixels);
    canvas.jump_to((center, if scale.is_finite() && scale > 0.0 { scale } else { canvas.points_per_nm }));
}

#[cfg(test)]
mod tests {
    use kelvin_render::Scene;

    use super::*;

    fn canvas() -> Canvas {
        let mut canvas = Canvas::new(Scene::new([0.0; 3]), [1_000_000.0, 2_000_000.0], 1e-5);
        canvas.set_viewport([800.0, 600.0]);
        canvas
    }

    #[test]
    fn a_pan_of_the_cap_moves_the_view_and_another_move_in_between_makes_the_plugin_apply_only_the_delta() {
        let mut canvas = canvas();
        let mut plane = Plane::new(&canvas);
        canvas.rotate_to(90.0, [400.0, 300.0]);
        let mut matrix = plane.camera_matrix(&canvas);
        assert_eq!([matrix[0], matrix[1], matrix[4], matrix[5]], [0.0, -1.0, -1.0, 0.0], "screen right points up the board and screen up points left");
        assert_eq!(plane.pointer_position(&canvas, Some([410.0, 305.0])).map(f64::round), [1_500_000.0, 1_000_000.0, 0.0]);
        matrix[12] += 5000.0;
        assert_eq!(plane.set_camera_matrix(&mut canvas, &matrix), Ok(()));
        assert_eq!(canvas.center, [1_005_000.0, 2_000_000.0]);
        let mut again = plane.camera_matrix(&canvas);
        canvas.jump_to(([canvas.center[0] + 700.0, canvas.center[1]], canvas.points_per_nm));
        again[13] += 300.0;
        assert_eq!(plane.set_camera_matrix(&mut canvas, &again), Err(Refused::Error), "the mouse moved the view since the last read");
        assert_eq!(canvas.center, [1_005_700.0, 2_000_300.0], "the delta of the cap came on top of the move of the mouse");
    }

}
