// Port of the KiCad 10.0.8 geometry queries that PCB_PAINTER calls: pcbnew/pcb_track.cpp (PCB_VIA layer set, flashing, drill),
// pcbnew/pad.cpp (ShapePos, FlashLayer, GetSolderMaskExpansion, GetSolderPasteMargin, hole shape), include/layer_range.h.

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, B_CU, B_MASK, B_PASTE, F_CU, F_MASK, F_PASTE};
use kelvin_engine::pcb::pad::{Pad, PadAttrib};
use kelvin_engine::pcb::padstack::{DrillShape, PadShape, Padstack, UnconnectedLayerMode};
use kelvin_engine::pcb::track::{Via, ViaType};
use kelvin_engine::pcb::trigo::{rotate_point, EdaAngle};

use super::Inputs;
use crate::pcb::layers::{is_back_layer, is_copper_layer, is_front_layer, BACK_TECH, FRONT_TECH};

pub fn pcb_iu_per_mm() -> f64 {
    1e6
}

pub fn mm(v: f64) -> i32 {
    (v * pcb_iu_per_mm()).round() as i32
}

pub fn ki_round(v: f64) -> i32 {
    v.round() as i32
}

pub fn rot(p: V2, angle: EdaAngle) -> V2 {
    rotate_point(p, angle)
}

pub fn len(v: V2) -> f64 {
    f64::from(v.x).hypot(f64::from(v.y))
}

pub fn arc_sweep(center: V2, start: V2, mid: V2, end: V2) -> (f64, f64) {
    let angle_of = |p: V2| (f64::from(p.y) - f64::from(center.y)).atan2(f64::from(p.x) - f64::from(center.x));
    let a0 = angle_of(start);
    let am = angle_of(mid);
    let a1 = angle_of(end);
    let tau = std::f64::consts::TAU;
    let norm = |a: f64| a.rem_euclid(tau);
    let ccw = norm(a1 - a0);
    if start == end {
        return (a0, tau);
    }
    if norm(am - a0) <= ccw { (a0, ccw) } else { (a0, ccw - tau) }
}

fn stack_index(layer: PcbLayerId) -> i32 {
    match layer {
        F_CU => 0,
        B_CU => i32::MAX,
        l => (l.0 - 4) / 2 + 1,
    }
}

pub fn layer_range(start: PcbLayerId, end: PcbLayerId, copper_count: i32) -> Vec<PcbLayerId> {
    let (lo, hi) = (stack_index(start).min(stack_index(end)), stack_index(start).max(stack_index(end)));
    Lset::all_cu_mask(copper_count).cu_stack().into_iter().filter(|&l| (lo..=hi).contains(&stack_index(l))).collect()
}

pub fn is_copper_layer_lower_than(a: PcbLayerId, b: PcbLayerId) -> bool {
    stack_index(a) > stack_index(b)
}

pub fn via_drill(via: &Via) -> i32 {
    let d = via.padstack.drill.size.x;
    if d > 0 {
        d
    } else if via.via_type == ViaType::Micro {
        mm(0.1)
    } else {
        mm(0.3)
    }
}

pub fn via_width(via: &Via, layer: PcbLayerId) -> i32 {
    via.padstack.copper_layer(layer).shape.size.x
}

fn via_tented(via: &Via, board: &Board, front: bool) -> bool {
    let explicit = if front { via.padstack.front_mask } else { via.padstack.back_mask };
    explicit.unwrap_or(if front { board.design.tent_vias_front } else { board.design.tent_vias_back })
}

pub fn via_layer_set(via: &Via, board: &Board) -> Lset {
    let mut set = Lset::EMPTY;
    let (start, end) = (via.padstack.drill.start, via.padstack.drill.end);
    if start.0 < 0 {
        return set;
    }
    if via.via_type == ViaType::Through {
        set = Lset::all_cu_mask(board.copper_layer_count);
    } else {
        for l in layer_range(start, end, board.copper_layer_count) {
            set.set(l);
        }
    }
    if !via_tented(via, board, true) && set.contains(F_CU) {
        set.set(F_MASK);
    }
    if !via_tented(via, board, false) && set.contains(B_CU) {
        set.set(B_MASK);
    }
    set
}

pub fn via_layer_pair(via: &Via) -> (PcbLayerId, PcbLayerId) {
    let (a, b) = (via.padstack.drill.start, via.padstack.drill.end);
    if stack_index(a) <= stack_index(b) { (a, b) } else { (b, a) }
}

pub fn via_flash_layer(via: &Via, board: &Board, inputs: &Inputs, layer: PcbLayerId) -> bool {
    if layer.0 < 0 {
        return true;
    }
    if !via_layer_set(via, board).contains(layer) {
        return false;
    }
    if !layer.is_copper() {
        return true;
    }
    let ends = layer == via.padstack.drill.start || layer == via.padstack.drill.end;
    match via.padstack.unconnected_layer_mode {
        UnconnectedLayerMode::KeepAll => return true,
        UnconnectedLayerMode::RemoveExceptStartAndEnd if ends => return true,
        UnconnectedLayerMode::StartEndOnly => return ends,
        _ => {}
    }
    !inputs.unconnected.contains(&(via.uuid, layer))
}

pub fn pad_shape_pos(pad: &Pad, layer: PcbLayerId) -> V2 {
    let offset = pad.padstack.copper_layer(layer).shape.offset;
    if offset == V2::ZERO {
        return pad.pos;
    }
    pad.pos + rot(offset, pad.padstack.orientation)
}

pub fn pad_is_on_layer(pad: &Pad, layer: PcbLayerId) -> bool {
    pad.padstack.layer_set.contains(layer)
}

pub fn pad_flash_layer(pad: &Pad, inputs: &Inputs, layer: i32) -> bool {
    if layer < 0 || layer > 128 {
        return true;
    }
    let l = PcbLayerId(layer);
    if !pad_is_on_layer(pad, l) {
        return false;
    }
    let ps = &pad.padstack;
    let props = &ps.copper_layer(l).shape;
    if pad.attribute == PadAttrib::Npth && is_copper_layer(layer) {
        if props.shape == PadShape::Circle && ps.drill.shape == DrillShape::Circle {
            if props.offset == V2::ZERO && ps.drill.size.x >= props.size.x {
                return false;
            }
        } else if props.shape == PadShape::Oval && ps.drill.shape == DrillShape::Oblong {
            if props.offset == V2::ZERO && ps.drill.size.x >= props.size.x && ps.drill.size.y >= props.size.y {
                return false;
            }
        }
    }
    if pad.attribute == PadAttrib::Pth && (l == F_MASK || l == B_MASK) {
        return true;
    }
    let mut cu = layer;
    if FRONT_TECH.contains(&layer) {
        cu = F_CU.0;
    } else if BACK_TECH.contains(&layer) {
        cu = B_CU.0;
    }
    if pad.attribute == PadAttrib::Pth && is_copper_layer(cu) {
        let cu = PcbLayerId(cu);
        match ps.unconnected_layer_mode {
            UnconnectedLayerMode::KeepAll => return true,
            UnconnectedLayerMode::StartEndOnly => return cu == ps.drill.start || cu == ps.drill.end,
            UnconnectedLayerMode::RemoveExceptStartAndEnd if cu.is_external_copper() => return true,
            _ => {}
        }
        return !inputs.unconnected.contains(&(pad.uuid, cu));
    }
    true
}

pub fn pad_mask_expansion(pad: &Pad, fp: &Footprint, board: &Board, layer: i32) -> i32 {
    let ps = &pad.padstack;
    if !ps.layer_set.copper_only().any() {
        return 0;
    }
    let cu = if is_front_layer(layer) {
        F_CU
    } else if is_back_layer(layer) {
        B_CU
    } else {
        return 0;
    };
    let margin = ps.solder_mask_margin.or(fp.solder_mask_margin).unwrap_or(board.design.solder_mask_expansion);
    let size = ps.copper_layer(cu).shape.size;
    if margin < 0 {
        let min = -size.x.min(size.y) / 2;
        if margin < min {
            return min;
        }
    }
    margin
}

pub fn pad_paste_margin(pad: &Pad, fp: &Footprint, board: &Board, layer: i32) -> V2 {
    let ps = &pad.padstack;
    if !ps.layer_set.copper_only().any() {
        return V2::ZERO;
    }
    let paste = if is_front_layer(layer) {
        F_PASTE
    } else if is_back_layer(layer) {
        B_PASTE
    } else {
        return V2::ZERO;
    };
    let margin = ps.solder_paste_margin.or(fp.solder_paste_margin).unwrap_or(board.design.solder_paste_margin);
    let ratio = ps.solder_paste_margin_ratio.or(fp.solder_paste_margin_ratio).unwrap_or(board.design.solder_paste_margin_ratio);
    let cu = if paste == B_PASTE { B_CU } else { F_CU };
    let size = ps.copper_layer(cu).shape.size;
    let mut m = V2::new(margin + ki_round(f64::from(size.x) * ratio), margin + ki_round(f64::from(size.y) * ratio));
    if m.x < -size.x / 2 {
        m.x = -size.x / 2;
    }
    if m.y < -size.y / 2 {
        m.y = -size.y / 2;
    }
    m
}

pub fn round_rect_radius(ps: &Padstack, layer: PcbLayerId) -> i32 {
    let s = &ps.copper_layer(layer).shape;
    ki_round(f64::from(s.size.x.min(s.size.y)) * s.round_rect_radius_ratio)
}

pub fn pad_hole(pad: &Pad) -> (V2, V2, i32) {
    let ps = &pad.padstack;
    let half = V2::new(ps.drill.size.x / 2, ps.drill.size.y / 2);
    let (half_width, mut half_len) = if ps.drill.shape == DrillShape::Circle || ps.drill.shape == DrillShape::Undefined {
        (half.x, V2::ZERO)
    } else {
        let w = half.x.min(half.y);
        (w, V2::new(half.x - w, half.y - w))
    };
    half_len = rot(half_len, ps.orientation);
    (pad.pos - half_len, pad.pos + half_len, half_width * 2)
}

pub fn pad_local_clearance(pad: &Pad, fp: &Footprint, layer: PcbLayerId, inputs: &Inputs) -> i32 {
    if let Some(&c) = inputs.clearance.get(&(pad.uuid, layer)) {
        return c;
    }
    pad.padstack.copper_layer(layer).clearance.or(fp.clearance).unwrap_or(0)
}
