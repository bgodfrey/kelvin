// Port of KiCad 10.0.8 the Rotate, Flip, Mirror and Normalize methods of pcbnew/footprint.cpp, pcbnew/pad.cpp,
// pcbnew/pcb_text.cpp, pcbnew/pcb_textbox.cpp, pcbnew/pcb_shape.cpp, pcbnew/pcb_dimension.cpp, pcbnew/pcb_target.cpp,
// pcbnew/pcb_barcode.cpp, pcbnew/pcb_point.cpp, pcbnew/pcb_track.cpp, pcbnew/zone.cpp, pcbnew/pcb_generator.cpp and
// pcbnew/generators/pcb_tuning_pattern.h, with EDA_SHAPE::rotate, flip and GetCornersInSequence of
// common/eda_shape.cpp, PADSTACK::FlipLayers of pcbnew/padstack.cpp, PCB_VIA::SanitizeLayers, BOARD::FlipLayer and
// BOARD::recalcOpposites of pcbnew/board.cpp, BOARD_ITEM::IsSideSpecific of pcbnew/board_item.cpp, and the Mirror
// methods of libs/kimath/src/geometry/shape_line_chain.cpp and shape_arc.cpp.

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::geom::shape::FlipDirection;
use crate::pcb::board::Board;
use crate::pcb::dimension::{Dimension, DimensionKind};
use crate::pcb::footprint::Footprint;
use crate::pcb::generator::Generator;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_TOP_RIGHT};
use crate::pcb::padstack::{DrillProps, INNER_LAYERS, Padstack, PadstackMode};
use crate::pcb::polyline::{LineChain, ShapeArc};
use crate::pcb::shape::{EdaShape, PolySet, Shape, ShapeType};
use crate::pcb::text::{EdaText, Text};
use crate::pcb::textbox::TextBox;
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::{ANGLE_0, ANGLE_45, ANGLE_90, ANGLE_180, ANGLE_270, EdaAngle, rotate_point_about};
use crate::pcb::zone::{Zone, ZoneFill};
use crate::settings::layer_id::flip_layer;

use super::pcb_item::{BoardItem, BoardRef, move_footprint, offset};

pub struct Opposites(Vec<PcbLayerId>);

impl Opposites {
    pub fn new(board: &Board) -> Opposites {
        let count = PCB_LAYER_ID_COUNT;
        let mut opposite: Vec<PcbLayerId> = (0..count).map(|layer| PcbLayerId(flip_layer(layer, board.copper_layer_count))).collect();
        let descr = |layer: i32| board.layers.get(layer as usize);
        let sided = |layer: i32| descr(layer).is_some_and(|d| matches!(d.layer_type, LayerType::Front | LayerType::Back));
        let after_dot = |layer: i32| descr(layer).and_then(|d| d.user_name.split_once('.')).map_or("", |(_, rest)| rest);
        let unpaired = |opposite: &[PcbLayerId], layer: i32| opposite.get(layer as usize).is_none_or(|o| o.0 == layer);
        for layer in (USER_1.0..count).step_by(2) {
            if !unpaired(&opposite, layer) || !sided(layer) {
                continue;
            }
            let principal = after_dot(layer);
            for other in (layer + 2..count).step_by(2) {
                if !unpaired(&opposite, other) || !sided(other) || descr(layer).map(|d| d.layer_type) == descr(other).map(|d| d.layer_type) {
                    continue;
                }
                let candidate = after_dot(other);
                if !candidate.is_empty() && candidate == principal {
                    opposite[layer as usize] = PcbLayerId(other);
                    opposite[other as usize] = PcbLayerId(layer);
                    break;
                }
            }
        }
        for layer in (USER_1.0..count - 2).step_by(2) {
            let next = layer + 2;
            if !unpaired(&opposite, layer) || !unpaired(&opposite, next) {
                continue;
            }
            let (Some(a), Some(b)) = (descr(layer), descr(next)) else { continue };
            if a.layer_type != LayerType::Front || b.layer_type != LayerType::Back {
                continue;
            }
            if a.user_name != a.name && b.user_name != b.name {
                opposite[layer as usize] = PcbLayerId(next);
                opposite[next as usize] = PcbLayerId(layer);
            }
        }
        Opposites(opposite)
    }

    pub fn flip(&self, layer: PcbLayerId) -> PcbLayerId {
        usize::try_from(layer.0).ok().and_then(|index| self.0.get(index)).copied().unwrap_or(layer)
    }

    fn flip_set(&self, layers: Lset) -> Lset {
        let mut flipped = Lset::EMPTY;
        for layer in layers.seq() {
            flipped.set(self.flip(layer));
        }
        flipped
    }
}

pub struct FlipContext {
    pub opposites: Opposites,
    pub max_error: i32,
    copper_layer_count: i32,
    layer_types: Vec<LayerType>,
}

impl FlipContext {
    pub fn new(board: &Board) -> FlipContext {
        FlipContext {
            opposites: Opposites::new(board),
            max_error: board.design.max_error,
            copper_layer_count: board.copper_layer_count,
            layer_types: (0..PCB_LAYER_ID_COUNT).map(|layer| board.layer_type(PcbLayerId(layer))).collect(),
        }
    }

    fn is_side_specific(&self, layer: PcbLayerId) -> bool {
        let tech = [F_SILKS, F_MASK, F_ADHES, F_PASTE, F_CRTYD, F_FAB, B_SILKS, B_MASK, B_ADHES, B_PASTE, B_CRTYD, B_FAB];
        let sided = usize::try_from(layer.0)
            .ok()
            .and_then(|index| self.layer_types.get(index))
            .is_some_and(|kind| matches!(kind, LayerType::Front | LayerType::Back));
        layer.is_copper() || tech.contains(&layer) || sided
    }
}

fn mirror_val(a: i32, centre: i32) -> i32 {
    -a + 2 * centre
}

fn mirror(point: &mut V2, centre: V2, direction: FlipDirection) {
    match direction {
        FlipDirection::LeftRight => point.x = mirror_val(point.x, centre.x),
        FlipDirection::TopBottom => point.y = mirror_val(point.y, centre.y),
    }
}

fn mirror_arc(arc: &mut ShapeArc, centre: V2, direction: FlipDirection) {
    let (mut start, mut mid, mut end) = (arc.start, arc.mid, arc.end);
    for point in [&mut start, &mut mid, &mut end] {
        mirror(point, centre, direction);
    }
    *arc = ShapeArc::new(start, mid, end);
}

fn mirror_chain(chain: &mut LineChain, centre: V2, direction: FlipDirection) {
    for point in &mut chain.points {
        mirror(point, centre, direction);
    }
    for arc in &mut chain.arcs {
        mirror_arc(arc, centre, direction);
    }
}

fn mirror_poly_set(poly: &mut PolySet, centre: V2, direction: FlipDirection) {
    for chain in poly.iter_mut().flatten() {
        mirror_chain(chain, centre, direction);
    }
}

fn set_angle(text: &mut EdaText, angle: EdaAngle) {
    if text.angle != angle {
        text.set_text_angle(angle);
    }
}

fn toggle_mirrored(text: &mut EdaText) {
    text.mirrored = !text.mirrored;
    text.render_cache = None;
}

fn negate_h_align(text: &mut EdaText) {
    text.h_align = text.h_align.flipped();
    text.render_cache = None;
}

fn negate_v_align(text: &mut EdaText) {
    text.v_align = text.v_align.flipped();
    text.render_cache = None;
}

fn set_text_pos(text: &mut EdaText, pos: V2) {
    offset(text, pos - text.pos);
}

pub(super) fn rotate_text(text: &mut Text, centre: V2, angle: EdaAngle) {
    let text = &mut text.base;
    let (pos, turned) = (rotate_point_about(text.pos, centre, angle), (text.angle + angle).normalized());
    set_text_pos(text, pos);
    set_angle(text, turned);
}

pub(super) fn keep_upright(text: &mut Text) {
    let text = &mut text.base;
    if !text.keep_upright {
        return;
    }
    let angle = text.angle.normalized();
    if angle >= ANGLE_180 {
        negate_h_align(text);
        negate_v_align(text);
        set_angle(text, (angle + ANGLE_180).normalized());
    }
}

pub(super) fn flip_text(text: &mut Text, centre: V2, direction: FlipDirection, context: &FlipContext) {
    let base = &mut text.base;
    let (pos, angle) = (base.pos, base.angle);
    match direction {
        FlipDirection::LeftRight => {
            set_text_pos(base, V2::new(mirror_val(pos.x, centre.x), pos.y));
            set_angle(base, -angle);
        }
        FlipDirection::TopBottom => {
            set_text_pos(base, V2::new(pos.x, mirror_val(pos.y, centre.y)));
            set_angle(base, ANGLE_180 - angle);
        }
    }
    text.layer = context.opposites.flip(text.layer);
    if context.is_side_specific(text.layer) {
        toggle_mirrored(&mut text.base);
    }
}

pub(super) fn mirror_text(text: &mut Text, centre: V2, direction: FlipDirection) {
    let text = &mut text.base;
    let pos = text.pos;
    match direction {
        FlipDirection::TopBottom => {
            if text.angle == ANGLE_90 {
                negate_h_align(text);
            }
            set_text_pos(text, V2::new(pos.x, mirror_val(pos.y, centre.y)));
        }
        FlipDirection::LeftRight => {
            if text.angle == ANGLE_0 {
                negate_h_align(text);
            }
            set_text_pos(text, V2::new(mirror_val(pos.x, centre.x), pos.y));
        }
    }
}

pub(super) fn flip_eda_shape(shape: &mut EdaShape, centre: V2, direction: FlipDirection) {
    match shape.shape {
        ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => {
            mirror(&mut shape.start, centre, direction);
            mirror(&mut shape.end, centre, direction);
        }
        ShapeType::Arc => {
            mirror(&mut shape.start, centre, direction);
            mirror(&mut shape.end, centre, direction);
            mirror(&mut shape.arc_center, centre, direction);
            std::mem::swap(&mut shape.start, &mut shape.end);
        }
        ShapeType::Poly => mirror_poly_set(&mut shape.poly, centre, direction),
        ShapeType::Bezier => {
            mirror(&mut shape.start, centre, direction);
            mirror(&mut shape.end, centre, direction);
            mirror(&mut shape.bezier_c1, centre, direction);
            mirror(&mut shape.bezier_c2, centre, direction);
        }
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            shape.ellipse.mirror(centre, direction == FlipDirection::LeftRight);
            shape.update_ellipse_ends();
        }
    }
}

fn flip_shape(shape: &mut Shape, centre: V2, direction: FlipDirection, context: &FlipContext) {
    flip_eda_shape(&mut shape.base, centre, direction);
    shape.set_layer(context.opposites.flip(shape.layer));
}

pub(super) fn corners_in_sequence(shape: &EdaShape, angle: EdaAngle) -> [V2; 4] {
    let angle = angle.normalized();
    let bbox = shape.bounding_box(0);
    let (left, top, right, bottom) = (bbox.left(), bbox.top(), bbox.right(), bbox.bottom());
    let (lt, rt, rb, lb) = (V2::new(left, top), V2::new(right, top), V2::new(right, bottom), V2::new(left, bottom));
    if angle == ANGLE_90 {
        [lb, lt, rt, rb]
    } else if angle == ANGLE_180 {
        [rb, lb, lt, rt]
    } else if angle == ANGLE_270 {
        [rt, rb, lb, lt]
    } else {
        [lt, rt, rb, lb]
    }
}

pub(crate) fn rotate_text_box(text_box: &mut TextBox, centre: V2, angle: EdaAngle, max_error: i32) {
    text_box.shape.rotate(centre, angle, max_error);
    let angle = (text_box.text.angle + angle).normalized();
    set_angle(&mut text_box.text, angle);
    if angle.is_cardinal() && text_box.shape.shape != ShapeType::Rectangle {
        let mut probe = text_box.shape.clone();
        probe.stroke.width = 0;
        let corners = corners_in_sequence(&probe, angle);
        let diag = corners[2] - corners[0];
        let (dx, dy) = (diag.x.abs(), diag.y.abs());
        let start = corners[0];
        text_box.shape.shape = ShapeType::Rectangle;
        text_box.shape.start = start;
        text_box.shape.end = if angle == ANGLE_90 {
            V2::new(start.x + dx, start.y - dy)
        } else if angle == ANGLE_180 {
            V2::new(start.x - dx, start.y - dy)
        } else if angle == ANGLE_270 {
            V2::new(start.x - dx, start.y + dy)
        } else {
            V2::new(start.x + dx, start.y + dy)
        };
    }
}

fn flip_text_box(text_box: &mut TextBox, centre: V2, direction: FlipDirection, context: &FlipContext) {
    flip_eda_shape(&mut text_box.shape, centre, direction);
    text_box.layer = context.opposites.flip(text_box.layer);
    let angle = text_box.text.angle;
    set_angle(&mut text_box.text, if direction == FlipDirection::LeftRight { -angle } else { ANGLE_180 - angle });
    if context.is_side_specific(text_box.layer) {
        toggle_mirrored(&mut text_box.text);
    }
}

fn mirror_text_box(text_box: &mut TextBox, centre: V2, direction: FlipDirection) {
    flip_eda_shape(&mut text_box.shape, centre, direction);
    let angle = text_box.text.angle;
    set_angle(&mut text_box.text, if direction == FlipDirection::LeftRight { ANGLE_180 - angle } else { -angle });
}

fn rotate_dimension(dimension: &mut Dimension, centre: V2, angle: EdaAngle) {
    let mut angle = angle;
    if let DimensionKind::Orthogonal { height, vertical, .. } = &mut dimension.kind {
        angle.normalize180();
        if angle > ANGLE_45 && angle <= EdaAngle(135.0) {
            if !*vertical {
                *vertical = true;
            } else {
                *vertical = false;
                *height = -*height;
            }
        } else if angle < -ANGLE_45 && angle >= EdaAngle(-135.0) {
            if !*vertical {
                *vertical = true;
                *height = -*height;
            } else {
                *vertical = false;
            }
        } else if angle > EdaAngle(135.0) || angle < EdaAngle(-135.0) {
            *height = -*height;
        }
    }
    let text = &mut dimension.text.base;
    set_angle(text, (text.angle + angle).normalized());
    set_text_pos(text, rotate_point_about(text.pos, centre, angle));
    dimension.start = rotate_point_about(dimension.start, centre, angle);
    dimension.end = rotate_point_about(dimension.end, centre, angle);
    dimension.update();
}

fn mirror_dimension(dimension: &mut Dimension, centre: V2, direction: FlipDirection, context: &FlipContext) {
    match &mut dimension.kind {
        DimensionKind::Aligned { height, .. } => *height = -*height,
        DimensionKind::Orthogonal { height, vertical, .. } => {
            if (!*vertical && direction == FlipDirection::TopBottom) || (*vertical && direction == FlipDirection::LeftRight) {
                *height = -*height;
            }
        }
        _ => {}
    }
    let text = &mut dimension.text.base;
    let mut pos = text.pos;
    mirror(&mut pos, centre, direction);
    set_text_pos(text, pos);
    set_angle(text, -text.angle);
    mirror(&mut dimension.start, centre, direction);
    mirror(&mut dimension.end, centre, direction);
    if context.is_side_specific(dimension.text.layer) {
        toggle_mirrored(&mut dimension.text.base);
    }
    dimension.update();
}

pub(super) fn flip_pad(pad: &mut Pad, centre: V2, direction: FlipDirection, context: &FlipContext) {
    mirror(&mut pad.pos, centre, direction);
    let padstack = &mut pad.padstack;
    for layer in padstack.for_each_unique_layer() {
        if let Some(props) = padstack.copper_props.get_mut(&layer) {
            mirror(&mut props.shape.offset, V2::ZERO, direction);
            mirror(&mut props.shape.trapezoid_delta_size, V2::ZERO, direction);
        }
    }
    let orientation = padstack.orientation;
    pad.set_orientation(-orientation);
    let padstack = &mut pad.padstack;
    let swap_bits = |bits: &mut i32, a: i32, b: i32| {
        let had_a = *bits & a != 0;
        if *bits & b != 0 { *bits |= a } else { *bits &= !a }
        if had_a { *bits |= b } else { *bits &= !b }
    };
    for layer in padstack.for_each_unique_layer() {
        if let Some(props) = padstack.copper_props.get_mut(&layer) {
            let bits = &mut props.shape.chamfered_rect_positions;
            if direction == FlipDirection::LeftRight {
                swap_bits(bits, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_TOP_RIGHT);
                swap_bits(bits, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_BOTTOM_RIGHT);
            } else {
                swap_bits(bits, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_BOTTOM_LEFT);
                swap_bits(bits, RECT_CHAMFER_TOP_RIGHT, RECT_CHAMFER_BOTTOM_RIGHT);
            }
        }
    }
    flip_padstack_layers(padstack, &context.opposites);
    padstack.layer_set = context.opposites.flip_set(padstack.layer_set);
    for layer in padstack.for_each_unique_layer() {
        if let Some(props) = padstack.copper_props.get_mut(&layer) {
            for primitive in &mut props.custom_shapes {
                flip_shape(&mut primitive.shape, V2::ZERO, direction, context);
            }
        }
    }
}

pub fn reverse_pad_of_back_footprint(board: &Board, footprint: &Footprint, pad: &mut Pad) {
    if footprint.is_flipped() {
        flip_pad(pad, pad.pos, FlipDirection::TopBottom, &FlipContext::new(board));
    }
}

fn flip_padstack_layers(padstack: &mut Padstack, opposites: &Opposites) {
    match padstack.mode {
        PadstackMode::FrontInnerBack => {
            let mut old = std::mem::take(&mut padstack.copper_props);
            let mut take = |layer| old.remove(&layer).unwrap_or_default();
            let (front, inner, back) = (take(F_CU), take(INNER_LAYERS), take(B_CU));
            padstack.copper_props.insert(opposites.flip(F_CU), front);
            padstack.copper_props.insert(INNER_LAYERS, inner);
            padstack.copper_props.insert(opposites.flip(B_CU), back);
        }
        PadstackMode::Custom => {
            let old = std::mem::take(&mut padstack.copper_props);
            padstack.copper_props = old.into_iter().map(|(layer, props)| (opposites.flip(layer), props)).collect();
        }
        PadstackMode::Normal => {}
    }
    std::mem::swap(&mut padstack.front_mask, &mut padstack.back_mask);
    std::mem::swap(&mut padstack.front_covering, &mut padstack.back_covering);
    std::mem::swap(&mut padstack.front_plugging, &mut padstack.back_plugging);
    std::mem::swap(&mut padstack.solder_mask_margin, &mut padstack.back_solder_mask_margin);
    std::mem::swap(&mut padstack.solder_paste_margin, &mut padstack.back_solder_paste_margin);
    std::mem::swap(&mut padstack.solder_paste_margin_ratio, &mut padstack.back_solder_paste_margin_ratio);
    for drill in [&mut padstack.drill, &mut padstack.secondary_drill, &mut padstack.tertiary_drill] {
        drill.start = opposites.flip(drill.start);
        drill.end = opposites.flip(drill.end);
    }
    std::mem::swap(&mut padstack.front_post_machining, &mut padstack.back_post_machining);
}

pub fn set_footprint_orientation(footprint: &mut Footprint, angle: EdaAngle, max_error: i32) {
    let change = angle - footprint.orient;
    footprint.orient = angle;
    footprint.orient.normalize180();
    let centre = footprint.pos;
    for field in &mut footprint.fields {
        rotate_text(&mut field.text, centre, change);
    }
    for pad in &mut footprint.pads {
        pad.rotate(centre, change);
    }
    for zone in &mut footprint.zones {
        rotate_zone(zone, centre, change);
    }
    for drawing in &mut footprint.drawings {
        rotate_drawing(drawing, centre, change, max_error);
    }
    for point in &mut footprint.points {
        point.pos = rotate_point_about(point.pos, centre, change);
    }
}

pub(crate) fn footprint_for_library(footprint: &Footprint, context: &FlipContext) -> Footprint {
    let mut footprint = footprint.clone();
    set_footprint_orientation(&mut footprint, ANGLE_0, context.max_error);
    if footprint.layer != F_CU {
        let centre = footprint.pos;
        flip_footprint(&mut footprint, centre, FlipDirection::TopBottom, context);
    }
    footprint
}

fn rotate_footprint(footprint: &mut Footprint, centre: V2, angle: EdaAngle, max_error: i32) {
    if angle == ANGLE_0 {
        return;
    }
    let orientation = footprint.orient + angle;
    move_footprint(footprint, rotate_point_about(footprint.pos, centre, angle) - footprint.pos);
    set_footprint_orientation(footprint, orientation, max_error);
    for field in &mut footprint.fields {
        keep_upright(&mut field.text);
    }
    for drawing in &mut footprint.drawings {
        if let Drawing::Text(text) = drawing {
            keep_upright(text);
        }
    }
}

fn flip_footprint(footprint: &mut Footprint, centre: V2, direction: FlipDirection, context: &FlipContext) {
    let target = V2::new(footprint.pos.x, mirror_val(footprint.pos.y, centre.y));
    move_footprint(footprint, target - footprint.pos);
    footprint.layer = context.opposites.flip(footprint.layer);
    let mut orientation = -footprint.orient;
    orientation.normalize180();
    footprint.orient = ANGLE_0;
    let pos = footprint.pos;
    let top_bottom = FlipDirection::TopBottom;
    for field in &mut footprint.fields {
        flip_text(&mut field.text, pos, top_bottom, context);
    }
    for pad in &mut footprint.pads {
        flip_pad(pad, pos, top_bottom, context);
    }
    footprint.orient = orientation;
    for zone in &mut footprint.zones {
        flip_zone(zone, pos, top_bottom, context);
    }
    for drawing in &mut footprint.drawings {
        flip_drawing(drawing, pos, top_bottom, context);
    }
    for point in &mut footprint.points {
        mirror(&mut point.pos, pos, top_bottom);
        point.layer = context.opposites.flip(point.layer);
    }
    if direction == FlipDirection::LeftRight {
        rotate_footprint(footprint, centre, ANGLE_180, context.max_error);
    }
}

fn rotate_zone(zone: &mut Zone, centre: V2, angle: EdaAngle) {
    for chain in &mut zone.outline {
        chain.rotate(angle, centre);
    }
    for fill in zone.fills.values_mut() {
        for chain in &mut fill.outlines {
            chain.rotate(angle, centre);
        }
    }
}

fn mirror_zone(zone: &mut Zone, centre: V2, direction: FlipDirection) {
    for chain in &mut zone.outline {
        mirror_chain(chain, centre, direction);
    }
    for fill in zone.fills.values_mut() {
        for chain in &mut fill.outlines {
            mirror_chain(chain, centre, direction);
        }
    }
}

fn flip_zone(zone: &mut Zone, centre: V2, direction: FlipDirection, context: &FlipContext) {
    mirror_zone(zone, centre, direction);
    let fills = zone.fills.clone();
    let properties = zone.layer_properties.clone();
    let flipped = context.opposites.flip_set(zone.layers);
    if flipped.any() {
        if zone.layers != flipped {
            zone.is_filled = false;
            zone.fills = flipped.seq().map(|layer| (layer, ZoneFill { outlines: Vec::new(), islands: BTreeSet::new() })).collect();
            zone.layer_properties.retain(|layer, _| flipped.contains(*layer));
        }
        zone.layers = flipped;
    }
    for (layer, value) in properties {
        zone.layer_properties.insert(context.opposites.flip(layer), value);
    }
    for (layer, fill) in fills {
        zone.fills.entry(context.opposites.flip(layer)).or_default().outlines = fill.outlines;
    }
}

fn rotate_drawing(drawing: &mut Drawing, centre: V2, angle: EdaAngle, max_error: i32) {
    match drawing {
        Drawing::Shape(shape) => shape.base.rotate(centre, angle, max_error),
        Drawing::Text(text) => rotate_text(text, centre, angle),
        Drawing::Dimension(dimension) => rotate_dimension(dimension, centre, angle),
        Drawing::Target(target) => target.pos = rotate_point_about(target.pos, centre, angle),
        Drawing::TextBox(text_box) => rotate_text_box(text_box, centre, angle, max_error),
        Drawing::Barcode(barcode) => {
            barcode.pos = rotate_point_about(barcode.pos, centre, angle);
            barcode.angle = barcode.angle + angle;
        }
        Drawing::ReferenceImage(_) | Drawing::Table(_) => unreachable!("refused before the change"),
    }
}

fn flip_drawing(drawing: &mut Drawing, centre: V2, direction: FlipDirection, context: &FlipContext) {
    match drawing {
        Drawing::Shape(shape) => flip_shape(shape, centre, direction, context),
        Drawing::Text(text) => flip_text(text, centre, direction, context),
        Drawing::Dimension(dimension) => {
            mirror_dimension(dimension, centre, direction, context);
            dimension.text.layer = context.opposites.flip(dimension.text.layer);
        }
        Drawing::Target(target) => {
            mirror(&mut target.pos, centre, direction);
            target.layer = context.opposites.flip(target.layer);
        }
        Drawing::TextBox(text_box) => flip_text_box(text_box, centre, direction, context),
        Drawing::Barcode(barcode) => {
            mirror(&mut barcode.pos, centre, direction);
            if direction == FlipDirection::TopBottom {
                barcode.angle = barcode.angle + ANGLE_180;
            }
            barcode.layer = context.opposites.flip(barcode.layer);
        }
        Drawing::ReferenceImage(_) | Drawing::Table(_) => unreachable!("refused before the change"),
    }
}

fn sanitize_via_layers(via: &mut Via, copper_layer_count: i32) {
    let drill = &mut via.padstack.drill;
    if via.via_type == ViaType::Through {
        drill.start = F_CU;
        drill.end = B_CU;
    }
    if !is_copper_layer_lower_than(drill.end, drill.start) {
        std::mem::swap(&mut drill.end, &mut drill.start);
    }
    let sanitize_backdrill = |drill: &mut DrillProps| {
        for layer in [&mut drill.start, &mut drill.end] {
            if *layer != UNDEFINED_LAYER && !layer.is_copper() {
                *layer = UNDEFINED_LAYER;
            }
            if copper_layer_count > 0 && *layer != UNDEFINED_LAYER && !Lset::all_cu_mask(copper_layer_count).contains(*layer) {
                *layer = UNDEFINED_LAYER;
            }
        }
        if drill.end == UNDEFINED_LAYER {
            drill.size = V2::ZERO;
        }
    };
    sanitize_backdrill(&mut via.padstack.secondary_drill);
    sanitize_backdrill(&mut via.padstack.tertiary_drill);
}

fn flip_via(via: &mut Via, centre: V2, direction: FlipDirection, context: &FlipContext) {
    mirror(&mut via.pos, centre, direction);
    if via.via_type != ViaType::Through {
        let drill = &via.padstack.drill;
        let (mut top, mut bottom) = (drill.start, drill.end);
        if !is_copper_layer_lower_than(bottom, top) {
            std::mem::swap(&mut bottom, &mut top);
        }
        via.padstack.drill.start = context.opposites.flip(top);
        via.padstack.drill.end = context.opposites.flip(bottom);
        sanitize_via_layers(via, context.copper_layer_count);
    }
}

fn track_points(track: &mut Track) -> impl Iterator<Item = &mut V2> {
    [&mut track.start, &mut track.end].into_iter().chain(track.mid.as_mut())
}

pub fn rotate_item(item: &mut BoardItem, centre: V2, angle: EdaAngle, max_error: i32) {
    match item {
        BoardItem::Footprint(footprint) => rotate_footprint(footprint, centre, angle, max_error),
        BoardItem::Drawing(drawing) => rotate_drawing(drawing, centre, angle, max_error),
        BoardItem::Track(BoardTrack::Track(track)) => {
            for point in track_points(track) {
                *point = rotate_point_about(*point, centre, angle);
            }
        }
        BoardItem::Track(BoardTrack::Via(via)) => via.pos = rotate_point_about(via.pos, centre, angle),
        BoardItem::Zone(zone) => rotate_zone(zone, centre, angle),
        BoardItem::Point(point) => point.pos = rotate_point_about(point.pos, centre, angle),
        BoardItem::Group(_) => {}
        BoardItem::Generator(generator) => {
            let pattern = &mut generator.pattern;
            pattern.origin = rotate_point_about(pattern.origin, centre, angle);
            pattern.end = rotate_point_about(pattern.end, centre, angle);
            for chain in [&mut pattern.base_line, &mut pattern.base_line_coupled].into_iter().flatten() {
                chain.rotate(angle, centre);
            }
        }
    }
}

pub fn flip_item(item: &mut BoardItem, centre: V2, direction: FlipDirection, context: &FlipContext) {
    match item {
        BoardItem::Footprint(footprint) => flip_footprint(footprint, centre, direction, context),
        BoardItem::Drawing(drawing) => flip_drawing(drawing, centre, direction, context),
        BoardItem::Track(BoardTrack::Track(track)) => {
            for point in track_points(track) {
                mirror(point, centre, direction);
            }
            track.layer = context.opposites.flip(track.layer);
        }
        BoardItem::Track(BoardTrack::Via(via)) => flip_via(via, centre, direction, context),
        BoardItem::Zone(zone) => flip_zone(zone, centre, direction, context),
        BoardItem::Point(point) => {
            mirror(&mut point.pos, centre, direction);
            point.layer = context.opposites.flip(point.layer);
        }
        BoardItem::Group(_) | BoardItem::Generator(_) => {}
    }
}

pub fn flip_footprint_child(footprint: &mut Footprint, child: Kiid, direction: FlipDirection, context: &FlipContext) -> bool {
    if let Some(pad) = footprint.pads.iter_mut().find(|pad| pad.uuid == child) {
        let centre = pad.pos;
        flip_pad(pad, centre, direction, context);
        return true;
    }
    if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == child) {
        let centre = field.text.base.pos;
        flip_text(&mut field.text, centre, direction, context);
        return true;
    }
    let flip_wrapped = |item: BoardItem| {
        let mut item = item;
        let centre = super::pcb_item::position(item.as_ref()).unwrap_or_default();
        flip_item(&mut item, centre, direction, context);
        normalize_item(&mut item);
        item
    };
    if let Some(at) = footprint.drawings.iter().position(|drawing| drawing.uuid() == child) {
        if let BoardItem::Drawing(drawing) = flip_wrapped(BoardItem::Drawing(footprint.drawings[at].clone())) {
            footprint.drawings[at] = drawing;
        }
        return true;
    }
    if let Some(at) = footprint.zones.iter().position(|zone| zone.uuid == child) {
        if let BoardItem::Zone(zone) = flip_wrapped(BoardItem::Zone(footprint.zones[at].clone())) {
            footprint.zones[at] = zone;
        }
        return true;
    }
    if let Some(at) = footprint.points.iter().position(|point| point.uuid == child) {
        if let BoardItem::Point(point) = flip_wrapped(BoardItem::Point(footprint.points[at].clone())) {
            footprint.points[at] = point;
        }
        return true;
    }
    false
}

pub fn flip_generator(generator: &mut Generator, centre: V2, direction: FlipDirection, context: &FlipContext) {
    mirror(&mut generator.pattern.origin, centre, direction);
    generator.layer = context.opposites.flip(generator.layer);
}

pub fn mirror_item(item: &mut BoardItem, centre: V2, direction: FlipDirection, context: &FlipContext) {
    match item {
        BoardItem::Drawing(drawing) => match drawing {
            Drawing::Shape(shape) => flip_eda_shape(&mut shape.base, centre, direction),
            Drawing::Text(text) => mirror_text(text, centre, direction),
            Drawing::TextBox(text_box) => mirror_text_box(text_box, centre, direction),
            Drawing::Dimension(dimension) => mirror_dimension(dimension, centre, direction, context),
            Drawing::Target(_) | Drawing::Barcode(_) => {}
            Drawing::ReferenceImage(_) | Drawing::Table(_) => unreachable!("refused before the change"),
        },
        BoardItem::Track(BoardTrack::Track(track)) => {
            for point in track_points(track) {
                mirror(point, centre, direction);
            }
        }
        BoardItem::Track(BoardTrack::Via(via)) => mirror(&mut via.pos, centre, direction),
        BoardItem::Zone(zone) => mirror_zone(zone, centre, direction),
        BoardItem::Footprint(_) | BoardItem::Point(_) | BoardItem::Group(_) | BoardItem::Generator(_) => {}
    }
}

pub fn normalize_item(item: &mut BoardItem) {
    let shape = match item {
        BoardItem::Drawing(Drawing::Shape(shape)) => &mut shape.base,
        BoardItem::Drawing(Drawing::TextBox(text_box)) => &mut text_box.shape,
        _ => return,
    };
    shape.normalize();
}

pub fn refusal(item: &BoardItem, angle: Option<EdaAngle>) -> Option<String> {
    refusal_of(item.as_ref(), angle)
}

pub fn refusal_of(item: BoardRef, angle: Option<EdaAngle>) -> Option<String> {
    let drawings: Vec<&Drawing> = match item {
        BoardRef::Drawing(drawing) => vec![drawing],
        BoardRef::Footprint(footprint) => footprint.drawings.iter().collect(),
        _ => Vec::new(),
    };
    let rounded = |shape: &EdaShape| {
        angle.is_some_and(|angle| !angle.is_cardinal()) && shape.shape == ShapeType::Rectangle && shape.corner_radius > 0
    };
    for drawing in drawings {
        match drawing {
            Drawing::ReferenceImage(_) => return Some("turning or flipping a reference image is not ported".to_string()),
            Drawing::Table(_) => return Some("turning or flipping a table is not ported".to_string()),
            Drawing::TextBox(text_box) if rounded(&text_box.shape) => {}
            _ => continue,
        }
        return Some("turning a text box with rounded corners by a non-cardinal angle is not ported".to_string());
    }
    None
}
