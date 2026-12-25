// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl/render_3d_opengl.cpp (RENDER_3D_OPENGL::generate3dGrid) as
// line segments.

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_engine::pcb::units::mm_to_iu;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct LineSegment {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [f32; 4],
}

const GRID_COLOR: [f32; 3] = [132.0 / 255.0, 132.0 / 255.0, 132.0 / 255.0];

const GRID_COLOR_MARKER: [f32; 3] = [0.0, 0.0, 194.0 / 255.0];

const TRANSPARENCY: f32 = 0.35;

const IU_PER_MM: f64 = 1e6;

pub fn grid_size_mm(grid_type: i32) -> Option<f64> {
    match grid_type {
        1 => Some(1.0),
        2 => Some(2.5),
        3 => Some(5.0),
        4 => Some(10.0),
        _ => None,
    }
}

fn color(ii: i32) -> [f32; 4] {
    let [r, g, b] = if ii % 5 != 0 { GRID_COLOR } else { GRID_COLOR_MARKER };
    [r, g, b, TRANSPARENCY]
}

pub fn generate_3d_grid(adapter: &BoardAdapter, grid_size_mm: f64) -> Vec<LineSegment> {
    let mut lines = Vec::new();
    let mut line = |start: [f64; 3], end: [f64; 3], ii: i32| {
        lines.push(LineSegment { start: start.map(|v| v as f32), end: end.map(|v| v as f32), color: color(ii) });
    };
    let zpos = 0.0;
    let scale = adapter.biu_to_3d_units;
    let brd_size = adapter.board_size;
    let mut brd_center_pos = adapter.board_pos;
    brd_center_pos.y = -brd_center_pos.y;
    let xsize = (f64::from(brd_size.x.max(mm_to_iu(100.0))) * 1.2) as i32;
    let ysize = (f64::from(brd_size.y.max(mm_to_iu(100.0))) * 1.2) as i32;
    let (cx, cy) = (brd_center_pos.x, brd_center_pos.y);
    let mut xmin = f64::from(cx - xsize / 2) * scale;
    let mut xmax = f64::from(cx + xsize / 2) * scale;
    let ymin = f64::from(cy - ysize / 2) * scale;
    let ymax = f64::from(cy + ysize / 2) * scale;
    let zmin = f64::from(mm_to_iu(-50.0)) * scale;
    let zmax = f64::from(mm_to_iu(100.0)) * scale;
    for ii in 0.. {
        let delta = (f64::from(ii) * grid_size_mm * IU_PER_MM).round() as i32;
        if delta <= xsize / 2 {
            line([f64::from(cx + delta) * scale, -ymin, zpos], [f64::from(cx + delta) * scale, -ymax, zpos], ii);
            if ii != 0 {
                line([f64::from(cx - delta) * scale, -ymin, zpos], [f64::from(cx - delta) * scale, -ymax, zpos], ii);
            }
        }
        if delta <= ysize / 2 {
            line([xmin, -f64::from(cy + delta) * scale, zpos], [xmax, -f64::from(cy + delta) * scale, zpos], ii);
            if ii != 0 {
                line([xmin, -f64::from(cy - delta) * scale, zpos], [xmax, -f64::from(cy - delta) * scale, zpos], ii);
            }
        }
        if delta > ysize / 2 && delta > xsize / 2 {
            break;
        }
    }
    let posy = -f64::from(cy) * scale;
    for ii in 0.. {
        let delta = f64::from(ii) * grid_size_mm * IU_PER_MM;
        xmax = (f64::from(cx) + delta) * scale;
        line([xmax, posy, zmin], [xmax, posy, zmax], ii);
        if ii != 0 {
            xmin = (f64::from(cx) - delta) * scale;
            line([xmin, posy, zmin], [xmin, posy, zmax], ii);
        }
        if delta > f64::from(xsize as f32 / 2.0) {
            break;
        }
    }
    for ii in 0.. {
        let delta = f64::from(ii) * grid_size_mm * IU_PER_MM * scale;
        if delta <= zmax {
            line([xmin, posy, delta], [xmax, posy, delta], ii);
        }
        if delta <= -zmin && ii != 0 {
            line([xmin, posy, -delta], [xmax, posy, -delta], ii);
        }
        if delta > zmax && delta > -zmin {
            break;
        }
    }
    lines
}
