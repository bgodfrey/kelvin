use std::path::Path;

use super::easyeda::{ModelRef, Sheet, UNIT_MM};
use super::klc::Motion;
use crate::pcb::model3d::step::load_step;

const FAR_FROM_PADS_MM: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub offset: [f64; 3],
    pub rotation: [f64; 3],
}

impl Placement {
    pub fn moved(self, motion: Motion) -> Placement {
        let [x, y, z] = self.offset;
        let (x, y) = match motion.quarters % 4 {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        let (shift_x, shift_y) = (f64::from(motion.shift.x) / 1e6, -f64::from(motion.shift.y) / 1e6);
        let [rx, ry, rz] = self.rotation;
        let rz = (rz - motion.degrees()).rem_euclid(360.0);
        Placement { offset: [rounded(x + shift_x), rounded(y + shift_y), z], rotation: [rx, ry, rounded(if rz > 180.0 { rz - 360.0 } else { rz })] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub low: [f64; 3],
    pub high: [f64; 3],
}

impl Extent {
    fn of(point: [f64; 3]) -> Extent {
        Extent { low: point, high: point }
    }

    fn include(&mut self, point: [f64; 3]) {
        for ((low, high), value) in self.low.iter_mut().zip(&mut self.high).zip(point) {
            *low = low.min(value);
            *high = high.max(value);
        }
    }
}

pub fn extent_of(step: &Path) -> Option<Extent> {
    let model = load_step(step).ok()?.get_model()?;
    let mut found: Option<Extent> = None;
    for mesh in &model.meshes {
        for position in &mesh.positions {
            let point = position.map(f64::from);
            found.get_or_insert(Extent::of(point)).include(point);
        }
    }
    found
}

fn turn(point: [f64; 3], degrees: [f64; 3]) -> [f64; 3] {
    let mut p = point;
    for (axis, angle) in degrees.into_iter().enumerate() {
        let (sin, cos) = angle.to_radians().sin_cos();
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (a, b) = (p[u], p[v]);
        p[u] = a * cos - b * sin;
        p[v] = a * sin + b * cos;
    }
    p
}

fn turned(extent: Extent, degrees: [f64; 3]) -> Extent {
    let corner = |index: usize| {
        let pick = |axis: usize| if index & (1 << axis) == 0 { extent.low[axis] } else { extent.high[axis] };
        turn([pick(0), pick(1), pick(2)], degrees)
    };
    (1..8).map(corner).fold(Extent::of(corner(0)), |mut found, point| {
        found.include(point);
        found
    })
}

fn rounded(value: f64) -> f64 {
    let value = (value * 1000.0).round() / 1000.0;
    if value == 0.0 { 0.0 } else { value }
}

pub fn place(model: &ModelRef, sheet: &Sheet, extent: Extent, ([left, top], [right, bottom]): ([f64; 2], [f64; 2]), notes: &mut Vec<String>) -> Placement {
    let turned = turned(extent, model.rotation);
    let [pads_x, pads_y] = [(left + right) / 2.0, (top + bottom) / 2.0];
    let reach = ((right - left).powi(2) + (bottom - top).powi(2)).sqrt() / 2.0 + FAR_FROM_PADS_MM;
    let named = model.origin.map(|origin| [(origin.x - sheet.origin.x) * UNIT_MM, -(origin.y - sheet.origin.y) * UNIT_MM]);
    let [x, y] = match named {
        Some([x, y]) if ((x - pads_x).powi(2) + (y - pads_y).powi(2)).sqrt() <= reach => [x, y],
        _ => {
            notes.push("the source places the 3D model far from the pads; it is centred on the pads instead".to_string());
            [pads_x, pads_y]
        }
    };
    let centre = |axis: usize| (turned.low[axis] + turned.high[axis]) / 2.0;
    Placement {
        offset: [rounded(x - centre(0)), rounded(y - centre(1)), rounded(model.z * UNIT_MM - turned.low[2])],
        rotation: model.rotation.map(|angle| rounded(-angle)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::vector2d::V2D;

    #[test]
    fn the_turned_model_box_lands_on_the_source_origin() {
        let model = ModelRef { uuid: "a".into(), title: "usb".into(), origin: Some(V2D::new(0.0, 1.1 / UNIT_MM)), rotation: [0.0, 0.0, 180.0], z: -0.85 / UNIT_MM };
        let sheet = Sheet { origin: V2D::new(0.0, 0.0), shapes: Vec::new() };
        let extent = Extent { low: [-4.47, -5.3, -0.85], high: [4.47, 2.6, 3.251] };
        let mut notes = Vec::new();
        let placed = place(&model, &sheet, extent, ([-5.0, -3.0], [5.0, 3.0]), &mut notes);
        assert_eq!(placed.offset, [0.0, -2.45, 0.0]);
        assert_eq!(placed.rotation, [0.0, 0.0, -180.0]);
        assert!(notes.is_empty());
    }
}
