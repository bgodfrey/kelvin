// Port of KiCad 10.0.8 pcbnew/footprint.cpp (Flip), pcbnew/pad.cpp (Flip, FlipPrimitives), pcbnew/padstack.cpp
// (FlipLayers), pcbnew/pcb_shape.cpp (Flip), common/eda_shape.cpp (flip), pcbnew/pcb_text.cpp (Flip) and
// pcbnew/pcb_textbox.cpp (Flip), for FLIP_DIRECTION::TOP_BOTTOM.

use crate::geom::V2;
use crate::settings::layer_id;

use super::extruded::ExtrusionLayer;
use super::board::Board;
use super::footprint::Footprint;
use super::item::Drawing;
use super::layer::*;
use super::pad::Pad;
use super::padstack::{Padstack, PadstackMode, INNER_LAYERS};
use super::shape::{EdaShape, ShapeType};
use super::text::Text;
use super::textbox::TextBox;
use super::zone::Zone;
use super::polyline::{LineChain, ShapeArc};
use super::trigo::{ANGLE_0, ANGLE_180};

const RECT_CHAMFER_TOP_LEFT: i32 = 1;
const RECT_CHAMFER_TOP_RIGHT: i32 = 2;
const RECT_CHAMFER_BOTTOM_LEFT: i32 = 4;
const RECT_CHAMFER_BOTTOM_RIGHT: i32 = 8;

pub fn flip_layer(board: &Board, layer: PcbLayerId) -> PcbLayerId {
    PcbLayerId(layer_id::flip_layer(layer.0, board.copper_layer_count))
}

fn mirror_y(point: V2, centre_y: i32) -> V2 {
    V2::new(point.x, -(point.y - centre_y) + centre_y)
}

pub(crate) fn side_specific_mask() -> Lset {
    Lset::of(&[B_SILKS, B_MASK, B_ADHES, B_PASTE, B_CRTYD, B_FAB, F_SILKS, F_MASK, F_ADHES, F_PASTE, F_CRTYD, F_FAB])
        .or(Lset::all_cu())
}

pub fn flip_eda_shape(shape: &mut EdaShape, centre: V2) {
    match shape.shape {
        ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => {
            shape.start = mirror_y(shape.start, centre.y);
            shape.end = mirror_y(shape.end, centre.y);
        }
        ShapeType::Arc => {
            shape.start = mirror_y(shape.start, centre.y);
            shape.end = mirror_y(shape.end, centre.y);
            shape.arc_center = mirror_y(shape.arc_center, centre.y);
            std::mem::swap(&mut shape.start, &mut shape.end);
            if shape.has_line_endings() {
                shape.endings.swap(0, 1);
            }
        }
        ShapeType::Poly => {
            for chain in shape.poly.iter_mut().flatten() {
                for point in &mut chain.points {
                    *point = mirror_y(*point, centre.y);
                }
            }
        }
        ShapeType::Bezier => {
            shape.start = mirror_y(shape.start, centre.y);
            shape.end = mirror_y(shape.end, centre.y);
            shape.bezier_c1 = mirror_y(shape.bezier_c1, centre.y);
            shape.bezier_c2 = mirror_y(shape.bezier_c2, centre.y);
        }
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            shape.ellipse.mirror(centre, false);
            shape.update_ellipse_ends();
        }
    }
}

pub fn flip_text(board: &Board, text: &mut Text, centre: V2) {
    text.base.pos = mirror_y(text.base.pos, centre.y);
    text.base.set_text_angle(ANGLE_180 - text.base.angle);
    text.layer = flip_layer(board, text.layer);
    if side_specific_mask().contains(text.layer) {
        text.base.mirrored = !text.base.mirrored;
    }
}

fn flip_textbox(board: &Board, textbox: &mut TextBox, centre: V2) {
    flip_eda_shape(&mut textbox.shape, centre);
    textbox.layer = flip_layer(board, textbox.layer);
    textbox.text.set_text_angle(ANGLE_180 - textbox.text.angle);
    if side_specific_mask().contains(textbox.layer) {
        textbox.text.mirrored = !textbox.text.mirrored;
    }
}

fn mirror_bit_flags(bitfield: &mut i32, a: i32, b: i32) {
    let temp = *bitfield & a != 0;
    if *bitfield & b != 0 {
        *bitfield |= a;
    } else {
        *bitfield &= !a;
    }
    if temp {
        *bitfield |= b;
    } else {
        *bitfield &= !b;
    }
}

fn flip_padstack_layers(board: &Board, padstack: &mut Padstack) {
    match padstack.mode {
        PadstackMode::FrontInnerBack => {
            let mut old = std::mem::take(&mut padstack.copper_props);
            let front = old.remove(&F_CU).unwrap_or_default();
            let inner = old.remove(&INNER_LAYERS).unwrap_or_default();
            let back = old.remove(&B_CU).unwrap_or_default();
            padstack.copper_props.insert(flip_layer(board, F_CU), front);
            padstack.copper_props.insert(INNER_LAYERS, inner);
            padstack.copper_props.insert(flip_layer(board, B_CU), back);
        }
        PadstackMode::Custom => {
            let old = std::mem::take(&mut padstack.copper_props);
            padstack.copper_props = old.into_iter().map(|(layer, props)| (flip_layer(board, layer), props)).collect();
        }
        PadstackMode::Normal => {}
    }
    std::mem::swap(&mut padstack.front_mask, &mut padstack.back_mask);
    std::mem::swap(&mut padstack.front_covering, &mut padstack.back_covering);
    std::mem::swap(&mut padstack.front_plugging, &mut padstack.back_plugging);
    for drill in [&mut padstack.drill, &mut padstack.secondary_drill, &mut padstack.tertiary_drill] {
        drill.start = flip_layer(board, drill.start);
        drill.end = flip_layer(board, drill.end);
    }
    std::mem::swap(&mut padstack.front_post_machining, &mut padstack.back_post_machining);
}

pub fn flip_pad(board: &Board, pad: &mut Pad, centre: V2) {
    pad.pos = mirror_y(pad.pos, centre.y);
    let padstack = &mut pad.padstack;
    for layer in padstack.unique_layers() {
        let shape = &mut padstack.copper_layer_mut(layer).shape;
        shape.offset = mirror_y(shape.offset, 0);
        shape.trapezoid_delta_size = mirror_y(shape.trapezoid_delta_size, 0);
    }
    padstack.orientation = (-padstack.orientation + ANGLE_0).normalized();
    for layer in padstack.unique_layers() {
        let positions = &mut padstack.copper_layer_mut(layer).shape.chamfered_rect_positions;
        mirror_bit_flags(positions, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_BOTTOM_LEFT);
        mirror_bit_flags(positions, RECT_CHAMFER_TOP_RIGHT, RECT_CHAMFER_BOTTOM_RIGHT);
    }
    flip_padstack_layers(board, padstack);
    let mut flipped = Lset::EMPTY;
    for layer in 0..PCB_LAYER_ID_COUNT {
        if padstack.layer_set.contains(PcbLayerId(layer)) {
            flipped.set(flip_layer(board, PcbLayerId(layer)));
        }
    }
    padstack.layer_set = flipped;
    for layer in padstack.unique_layers() {
        for primitive in &mut padstack.copper_layer_mut(layer).custom_shapes {
            flip_eda_shape(&mut primitive.shape.base, V2::default());
            primitive.shape.layer = flip_layer(board, primitive.shape.layer);
        }
    }
}

fn flip_zone(board: &Board, zone: &mut Zone, centre: V2) {
    let mirror_chain = |chain: &mut LineChain| {
        for point in &mut chain.points {
            *point = mirror_y(*point, centre.y);
        }
        for arc in &mut chain.arcs {
            let (start, mid, end) = (mirror_y(arc.start, centre.y), mirror_y(arc.mid, centre.y), mirror_y(arc.end, centre.y));
            *arc = ShapeArc::new(start, mid, end);
        }
    };
    zone.outline.iter_mut().for_each(mirror_chain);
    let fills = std::mem::take(&mut zone.fills);
    zone.fills = fills
        .into_iter()
        .map(|(layer, mut fill)| {
            fill.outlines.iter_mut().for_each(mirror_chain);
            (flip_layer(board, layer), fill)
        })
        .collect();
    let mut flipped = Lset::EMPTY;
    for layer in zone.layers.seq() {
        flipped.set(flip_layer(board, layer));
    }
    zone.layers = flipped;
}

pub fn flip_footprint(board: &Board, footprint: &mut Footprint) {
    let centre = footprint.pos;
    footprint.layer = flip_layer(board, footprint.layer);
    let new_orientation = (-footprint.orient).normalize180();
    footprint.orient = ANGLE_0;
    for field in &mut footprint.fields {
        flip_text(board, &mut field.text, centre);
    }
    for pad in &mut footprint.pads {
        flip_pad(board, pad, centre);
    }
    footprint.orient = new_orientation;
    for zone in &mut footprint.zones {
        flip_zone(board, zone, centre);
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) => {
                flip_eda_shape(&mut shape.base, centre);
                shape.layer = flip_layer(board, shape.layer);
            }
            Drawing::Text(text) => flip_text(board, text, centre),
            Drawing::TextBox(textbox) => flip_textbox(board, textbox, centre),
            Drawing::Dimension(dimension) => {
                dimension.mirror_top_bottom(centre, side_specific_mask().contains(dimension.text.layer));
                dimension.text.layer = flip_layer(board, dimension.text.layer);
            }
            _ => {}
        }
    }
    if let Some(body) = &mut footprint.extruded
        && let ExtrusionLayer::Layer(layer) = body.layer
    {
        body.layer = ExtrusionLayer::Layer(flip_layer(board, layer));
    }
    for point in &mut footprint.points {
        point.pos = mirror_y(point.pos, centre.y);
        point.layer = flip_layer(board, point.layer);
    }
}
