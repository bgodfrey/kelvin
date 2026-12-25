// Port of KiCad 10.0.8 pcbnew/python/plugins/PadArray.py: the pad makers and the pad arrays of the footprint wizards.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::{F_CU, F_MASK, F_PASTE, Lset};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::trigo::EdaAngle;

use super::draw::Draw;

pub(super) fn new_pad() -> Pad {
    Pad::new(V2::new(0, 0), 2)
}

fn size_of(width: f64, height: f64) -> V2 {
    V2::new(width as i32, height as i32)
}

pub(super) fn th_pad(v_size: f64, h_size: f64, drill: f64, shape: PadShape, rot_degree: f64) -> Pad {
    let mut pad = new_pad();
    pad.padstack.set_size(size_of(h_size, v_size), F_CU);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = shape;
    pad.set_attribute(PadAttrib::Pth);
    pad.padstack.layer_set = Pad::pth_mask();
    pad.padstack.drill.size = size_of(drill, drill);
    pad.set_orientation(EdaAngle(rot_degree));
    pad
}

pub(super) fn th_round_pad(size: f64, drill: f64) -> Pad {
    th_pad(size, size, drill, PadShape::Circle, 0.0)
}

pub(super) fn smd_pad(v_size: f64, h_size: f64, shape: PadShape, rot_degree: f64) -> Pad {
    let mut pad = new_pad();
    pad.padstack.set_size(size_of(h_size, v_size), F_CU);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = shape;
    pad.set_attribute(PadAttrib::Smd);
    pad.padstack.layer_set = Lset::of(&[F_CU, F_PASTE, F_MASK]);
    pad.set_orientation(EdaAngle(rot_degree));
    pad
}

pub(super) fn aperture_pad(v_size: f64, h_size: f64, shape: PadShape, rot_degree: f64) -> Pad {
    let mut pad = smd_pad(v_size, h_size, shape, rot_degree);
    pad.padstack.layer_set = Lset::of(&[F_PASTE]);
    pad
}

pub(super) fn smt_round_pad(size: f64) -> Pad {
    smd_pad(size, size, PadShape::Circle, 0.0)
}

pub(super) struct PadArray {
    pad: Pad,
    first_pad: Option<Pad>,
    pub(super) first_pad_num: i64,
    pin_names: Option<String>,
}

impl PadArray {
    pub(super) fn new(pad: Pad) -> PadArray {
        PadArray { pad, first_pad: None, first_pad_num: 1, pin_names: None }
    }

    pub(super) fn set_first_pad_type(&mut self, first_pad: Pad) {
        self.first_pad = Some(first_pad);
    }

    pub(super) fn set_first_pad_in_array(&mut self, number: i64) {
        self.first_pad_num = number;
    }

    fn pad_at(&self, is_first_pad: bool, pos: V2) -> Pad {
        let source = match &self.first_pad {
            Some(first) if is_first_pad => first,
            _ => &self.pad,
        };
        let mut pad = source.clone();
        pad.uuid = Kiid::random();
        pad.pos = pos;
        pad
    }

    fn named(&self, mut pad: Pad, name: impl FnOnce() -> String) -> Pad {
        pad.number = self.pin_names.clone().unwrap_or_else(name);
        pad
    }

    pub(super) fn grid(&self, dc: &mut Draw, nx: i64, ny: i64, px: f64, py: f64, centre: (f64, f64), naming: &dyn Fn(&PadArray, i64, i64) -> String) {
        let pin1_pos_x = centre.0 - px * (nx - 1) as f64 / 2.0;
        let pin1_pos_y = centre.1 - py * (ny - 1) as f64 / 2.0;
        for x in 0..nx {
            let pos_x = pin1_pos_x + (x as f64 * px);
            for y in 0..ny {
                let pos_y = pin1_pos_y + (py * y as f64);
                let pos = dc.transform_point(pos_x, pos_y);
                let pad = self.pad_at(x == 0 && y == 0, pos);
                dc.footprint.pads.push(self.named(pad, || naming(self, x, y)));
            }
        }
    }

    pub(super) fn line(&self, dc: &mut Draw, n: i64, pitch: f64, is_vertical: bool, centre: (f64, f64)) {
        if is_vertical {
            self.grid_numbered(dc, 1, n, 0.0, pitch, centre);
        } else {
            self.grid_numbered(dc, n, 1, pitch, 0.0, centre);
        }
    }

    pub(super) fn grid_numbered(&self, dc: &mut Draw, nx: i64, ny: i64, px: f64, py: f64, centre: (f64, f64)) {
        self.grid(dc, nx, ny, px, py, centre, &|array, x, y| (array.first_pad_num + (nx * y + x)).to_string());
    }

    pub(super) fn epad_grid(&self, dc: &mut Draw, nx: i64, ny: i64, px: f64, py: f64, centre: (f64, f64)) {
        self.grid(dc, nx, ny, px, py, centre, &|array, _, _| array.first_pad_num.to_string());
    }

    pub(super) fn circle(&self, dc: &mut Draw, n: i64, r: f64, angle_offset: f64, clockwise: bool, pad_rotation_enable: bool, pad_rotation_offset: f64) {
        for pin in 0..n {
            let mut angle = angle_offset + (360.0 / n as f64) * pin as f64;
            if !clockwise {
                angle = -angle;
            }
            let pos_x = (angle * std::f64::consts::PI / 180.0).sin() * r;
            let pos_y = -(angle * std::f64::consts::PI / 180.0).cos() * r;
            let pos = dc.transform_point(pos_x, pos_y);
            let mut pad = self.pad_at(pin == 0, pos);
            let mut pad_angle = pad_rotation_offset;
            if pad_rotation_enable {
                pad_angle -= angle;
            }
            pad.set_orientation(EdaAngle(pad_angle));
            dc.footprint.pads.push(self.named(pad, || (self.first_pad_num + pin).to_string()));
        }
    }

    pub(super) fn z_grid(&self, dc: &mut Draw, pad_count: i64, line_count: i64, line_pitch: f64, pad_pitch: f64, centre: (f64, f64)) {
        let pin1_pos_x = centre.0 - pad_pitch * (pad_count - 1) as f64 / 2.0;
        let pin1_pos_y = centre.1 + line_pitch * (line_count - 1) as f64 / 2.0;
        let mut line = 0;
        for padnum in 0..pad_count {
            let pos_x = pin1_pos_x + (padnum as f64 * pad_pitch);
            let pos_y = pin1_pos_y - (line_pitch * line as f64);
            let pos = dc.transform_point(pos_x, pos_y);
            let pad = self.pad_at(padnum == 0, pos);
            dc.footprint.pads.push(self.named(pad, || (self.first_pad_num + padnum).to_string()));
            line += 1;
            if line >= line_count {
                line = 0;
            }
        }
    }

    pub(super) fn staggered_z_grid(&self, dc: &mut Draw, pad_count: i64, line_count: i64, line_pitch: f64, pad_pitch: f64, stagger: f64) {
        let pin1_pos_x = 0.0 - ((pad_pitch * (pad_count.div_euclid(2) - 1) as f64) + stagger) / 2.0;
        let pin1_pos_y = 0.0 - line_pitch * (line_count - 1) as f64 / 2.0;
        let mut line = 0;
        for padnum in 0..pad_count {
            let pos_x = if line % 2 == 0 { pin1_pos_x + (padnum.div_euclid(2) as f64 * pad_pitch) } else { pin1_pos_x + stagger + (padnum.div_euclid(2) as f64 * pad_pitch) };
            let pos_y = pin1_pos_y + (line_pitch * line as f64);
            let pos = dc.transform_point(pos_x, pos_y);
            let pad = self.pad_at(padnum == 0, pos);
            dc.footprint.pads.push(self.named(pad, || (self.first_pad_num + padnum).to_string()));
            line += 1;
            if line >= line_count {
                line = 0;
            }
        }
    }
}

pub(super) fn alpha_name_from_number(n: i64, index: i64, alphabet: &str) -> String {
    let letters: Vec<char> = alphabet.chars().collect();
    let size = letters.len() as i64;
    let (div, modulo) = ((n - index).div_euclid(size), (n - index).rem_euclid(size));
    let alpha = letters[modulo as usize];
    if div > 0 { format!("{}{alpha}", alpha_name_from_number(div, index, alphabet)) } else { alpha.to_string() }
}

pub(super) fn smd_rect_pad_on(size: V2, pos: V2, name: &str, layers: Lset) -> Pad {
    let mut pad = new_pad();
    pad.padstack.set_size(size, F_CU);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
    pad.set_attribute(PadAttrib::Smd);
    pad.padstack.layer_set = layers;
    pad.pos = pos;
    pad.number = name.to_string();
    pad
}
