// Port of KiCad 10.0.8 pcbnew/python/plugins/FPC_wizard.py.

use crate::geom::V2;
use crate::pcb::layer::{F_CRTYD, F_CU, F_MASK, F_PASTE, Lset};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;

use super::draw::Draw;
use super::pads::new_pad;
use super::{Param, Params, TEXT_SIZE, TEXT_THICKNESS, Units, WizardDef, from_mm, put_on_grid_mm, set_attributes};

pub(super) const FPC: WizardDef = WizardDef {
    name: "FPC (SMT connector)",
    reference_prefix: super::REFERENCE_PREFIX,
    description: "FPC (SMT connector) Footprint Wizard",
    parameters,
    check: |_| {},
    value,
    build,
};

fn parameters() -> Vec<Param> {
    vec![
        Param::new("Pads", "n", Units::Integer, "40"),
        Param::new("Pads", "pitch", Units::Mm, "0.5"),
        Param::new("Pads", "width", Units::Mm, "0.25"),
        Param::new("Pads", "height", Units::Mm, "1.6"),
        Param::new("Shield", "shield_to_pad", Units::Mm, "1.6"),
        Param::new("Shield", "from_top", Units::Mm, "1.3"),
        Param::new("Shield", "width", Units::Mm, "1.5"),
        Param::new("Shield", "height", Units::Mm, "2"),
    ]
}

fn value(params: &Params) -> String {
    format!("FPC_{}", params.num("Pads", "n") as i64)
}

fn smd_rect_pad(size: V2, pos: V2, name: &str) -> Pad {
    let mut pad = new_pad();
    pad.padstack.set_size(size, F_CU);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
    pad.set_attribute(PadAttrib::Smd);
    pad.padstack.layer_set = Lset::of(&[F_CU, F_PASTE, F_MASK]);
    pad.pos = pos;
    pad.number = name.to_string();
    pad
}

fn build(params: &Params, draw: &mut Draw) {
    let pad_count = params.num("Pads", "n") as i64;
    let pad_width = params.num("Pads", "width");
    let pad_height = params.num("Pads", "height");
    let pad_pitch = params.num("Pads", "pitch");
    let shl_width = params.num("Shield", "width");
    let shl_height = params.num("Shield", "height");
    let shl_to_pad = params.num("Shield", "shield_to_pad");
    let shl_from_top = params.num("Shield", "from_top");

    let offset_x = pad_pitch * (pad_count - 1) as f64 / 2.0;
    let size_pad = V2::new(pad_width as i32, pad_height as i32);
    let size_shld = V2::new(shl_width as i32, shl_height as i32);
    let size_text = TEXT_SIZE;

    let mut textposy = pad_height / 2.0 + from_mm(1.0) + TEXT_THICKNESS;
    draw.reference(0.0, textposy, size_text, 0.0);
    textposy = textposy + size_text + TEXT_THICKNESS;
    draw.value(0.0, textposy, size_text, 0.0);

    for n in 0..pad_count {
        let xpos = (pad_pitch * n as f64 - offset_x).trunc();
        draw.footprint.pads.push(smd_rect_pad(size_pad, V2::new(xpos as i32, 0), &(n + 1).to_string()));
    }

    let xpos = -shl_to_pad - offset_x;
    let pad_s0_pos = V2::new(xpos.trunc() as i32, shl_from_top.trunc() as i32);
    let pad_s0 = smd_rect_pad(size_shld, pad_s0_pos, "0");
    let xpos = (pad_count - 1) as f64 * pad_pitch + shl_to_pad - offset_x;
    let pad_s1_pos = V2::new(xpos.trunc() as i32, shl_from_top.trunc() as i32);
    let pad_s1 = smd_rect_pad(size_shld, pad_s1_pos, "0");
    draw.footprint.pads.push(pad_s0);
    draw.footprint.pads.push(pad_s1);

    draw.set_line_thickness(from_mm(0.12));
    let linewidth = draw.line_thickness();
    let margin = linewidth;

    let mut posy = -pad_height / 2.0 - linewidth / 2.0 - margin;
    let mut xstart = -pad_pitch * 0.5 - offset_x;
    let mut xend = pad_pitch * pad_count as f64 + xstart;
    let mut min_y = posy;
    let mut max_y = posy;
    draw.line(xstart, posy, xend, posy);

    posy = pad_height / 2.0 + linewidth / 2.0 + margin;
    max_y = max_y.max(posy);
    draw.line(xstart, posy, xend, posy);

    let mut yend = f64::from(pad_s0_pos.y) + shl_height / 2.0 + margin;
    max_y = max_y.max(yend);
    draw.line(xstart, posy, xstart, yend);
    draw.line(-xstart, posy, -xstart, yend);

    posy = yend;
    xend = f64::from(pad_s0_pos.x) - (shl_width / 2.0 + linewidth + margin * 2.0);
    let mut max_x = -xend;
    draw.line(xstart, posy, xend, posy);
    draw.line(-xstart, posy, -xend, yend);

    set_attributes(draw, true);

    xstart = xend;
    yend = posy - (shl_height + linewidth + margin * 2.0);
    draw.line(xstart, posy, xend, yend);
    draw.line(-xstart, posy, -xend, yend);
    max_y = max_y.max(posy);
    min_y = min_y.min(yend);

    xstart = xend;
    xend = -pad_pitch * 0.5 - offset_x;
    posy = yend;
    draw.line(xstart, posy, xend, yend);
    draw.line(-xstart, posy, -xend, yend);

    xstart = xend;
    yend = -pad_height / 2.0 - linewidth / 2.0 - margin;
    min_y = min_y.min(yend);
    draw.line(xstart, posy, xend, yend);
    draw.line(-xstart, posy, -xend, yend);

    draw.set_layer(F_CRTYD);
    max_x = max_x + linewidth + margin;
    min_y = min_y - linewidth - margin;
    max_y = max_y + linewidth + margin;
    max_x = put_on_grid_mm(max_x, 0.05);
    max_y = put_on_grid_mm(max_y, 0.05);
    min_y = put_on_grid_mm(min_y, 0.05);

    draw.set_line_thickness(from_mm(0.05));
    draw.line(-max_x, min_y, max_x, min_y);
    draw.line(max_x, min_y, max_x, max_y);
    draw.line(-max_x, max_y, max_x, max_y);
    draw.line(-max_x, min_y, -max_x, max_y);
}
