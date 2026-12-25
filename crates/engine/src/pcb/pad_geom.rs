// Port of KiCad 10.0.8 pcbnew/pad.cpp (BuildEffectiveShapes, buildEffectiveShape, GetEffectiveShape, GetEffectiveHoleShape, TransformShapeToPolygon, MergePrimitivesAsPolygon, GetBoundingRadius, HitTest, GetBoundingBox, ShapePos, IsOnCopperLayer, IsBackdrilledOrPostMachined, IsFreePad), pcbnew/pad.h (ConditionallyFlashed, IsOnLayer) and pcbnew/padstack.cpp (EffectiveLayerFor, RoundRectRadius, ForEachUniqueLayer).

use std::collections::BTreeMap;

use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::{
    transform_circle_to_polygon, transform_circle_to_polygon_min_segs, transform_oval_to_polygon,
    transform_round_chamfered_rect_to_polygon, transform_trapezoid_to_polygon,
};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, Shape as GeomShape};
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2L};

use super::board::Board;
use super::post_machining::post_machining_knockout;
use super::layer::*;
use super::pad::{Pad, PadAttrib, ZoneLayerOverride};
use super::padstack::{DrillShape, PadShape, Padstack, PadstackMode, UnconnectedLayerMode, INNER_LAYERS};
use super::shape_geom::geom_angle;

#[derive(Debug, Clone)]
pub struct PadShapes {
    pub layers: BTreeMap<PcbLayerId, ShapeCompound>,
    pub hole: ShapeSegment,
    pub bbox: Box2I,
}

impl Padstack {
    pub fn conditionally_flashed(&self, layer: PcbLayerId) -> bool {
        match self.unconnected_layer_mode {
            UnconnectedLayerMode::KeepAll => false,
            UnconnectedLayerMode::RemoveAll => true,
            UnconnectedLayerMode::RemoveExceptStartAndEnd | UnconnectedLayerMode::StartEndOnly => {
                layer != self.drill.start && layer != self.drill.end
            }
        }
    }

    pub fn for_each_unique_layer(&self) -> Vec<PcbLayerId> {
        self.unique_layers()
    }

    pub fn effective_layer_for(&self, layer: PcbLayerId) -> PcbLayerId {
        match self.mode {
            PadstackMode::Normal => return F_CU,
            PadstackMode::FrontInnerBack => return side_of(layer),
            PadstackMode::Custom if !layer.is_copper() => {
                let candidate = side_of(layer);
                if self.copper_props.contains_key(&candidate) {
                    return candidate;
                }
            }
            PadstackMode::Custom => {}
        }
        if self.copper_props.contains_key(&layer) {
            return layer;
        }
        if self.copper_props.contains_key(&F_CU) {
            return F_CU;
        }
        *self.copper_props.keys().next().expect("a padstack has a copper layer")
    }

    pub fn round_rect_radius(&self, layer: PcbLayerId) -> i32 {
        let shape = &self.copper_layer(layer).shape;
        ki_round(f64::from(shape.size.x.min(shape.size.y)) * shape.round_rect_radius_ratio)
    }
}

fn side_of(layer: PcbLayerId) -> PcbLayerId {
    if super::padstack::is_front_layer(layer) {
        F_CU
    } else if layer.is_back() {
        B_CU
    } else {
        INNER_LAYERS
    }
}

impl Pad {
    pub fn is_on_layer(&self, layer: PcbLayerId) -> bool {
        self.padstack.layer_set.contains(layer)
    }

    pub fn conditionally_flashed(&self, layer: PcbLayerId) -> bool {
        self.padstack.conditionally_flashed(layer)
    }

    pub fn zone_layer_override(&self, layer: PcbLayerId) -> ZoneLayerOverride {
        self.zone_layer_overrides.get(layer).unwrap_or(ZoneLayerOverride::None)
    }

    pub fn is_free_pad(&self, net_name: &str) -> bool {
        let short = net_name.rsplit('/').next().unwrap_or(net_name);
        short.starts_with("unconnected-(") && self.pin_type == "free"
    }

    pub fn is_on_copper_layer(&self) -> bool {
        let ps = &self.padstack;
        if self.attribute == PadAttrib::Npth {
            let mut has_annular_ring = true;
            for layer in ps.unique_layers() {
                let shape = &ps.copper_layer(layer).shape;
                match shape.shape {
                    PadShape::Circle => {
                        if shape.offset == V2::default() && shape.size.x <= ps.drill.size.x {
                            has_annular_ring = false;
                        }
                    }
                    PadShape::Oval => {
                        if shape.offset == V2::default()
                            && shape.size.x <= ps.drill.size.x
                            && shape.size.y <= ps.drill.size.y
                        {
                            has_annular_ring = false;
                        }
                    }
                    _ => {}
                }
            }
            if !has_annular_ring {
                return false;
            }
        }
        ps.layer_set.and(Lset::all_cu()).any()
    }

    pub fn shape_pos(&self, layer: PcbLayerId) -> V2 {
        let mut offset = self.padstack.copper_layer(layer).shape.offset;
        if offset == V2::default() {
            return self.pos;
        }
        rotate_point(&mut offset, geom_angle(self.padstack.orientation));
        self.pos + offset
    }

    pub fn build_effective_shapes(&self, max_error: i32) -> PadShapes {
        let mut bbox = Box2I::default();
        let mut layers = BTreeMap::new();
        for layer in self.padstack.unique_layers() {
            let shape = self.build_effective_shape(layer, max_error);
            bbox.merge(&shape.bbox(0));
            layers.insert(layer, shape);
        }
        let hole = self.effective_hole_shape();
        bbox.merge(&hole.bbox(0));
        PadShapes { layers, hole, bbox }
    }

    pub fn effective_hole_shape(&self) -> ShapeSegment {
        let drill = &self.padstack.drill;
        let half_size = drill.size / 2.0;
        let (half_width, mut half_len) = if drill.shape == DrillShape::Circle {
            (half_size.x, V2::default())
        } else {
            let w = half_size.x.min(half_size.y);
            (w, V2::new(half_size.x - w, half_size.y - w))
        };
        rotate_point(&mut half_len, geom_angle(self.padstack.orientation));
        ShapeSegment::new(self.pos - half_len, self.pos + half_len, half_width * 2)
    }

    pub fn transform_shape_to_polygon(
        &self,
        buffer: &mut ShapePolySet,
        layer: PcbLayerId,
        mut clearance: i32,
        max_error: i32,
        error_loc: ErrorLoc,
        board_max_error: i32,
    ) {
        const PAD_MIN_SEG_PER_CIRCLE_COUNT: i32 = 16;
        let props = &self.padstack.copper_layer(layer).shape;
        let (dx, dy) = (props.size.x / 2, props.size.y / 2);
        let pos = self.shape_pos(layer);
        let orientation = geom_angle(self.padstack.orientation);
        match props.shape {
            PadShape::Circle | PadShape::Oval => {
                if dx == dy || props.shape == PadShape::Circle {
                    transform_circle_to_polygon_min_segs(buffer, pos, dx + clearance, max_error, error_loc, PAD_MIN_SEG_PER_CIRCLE_COUNT);
                } else {
                    let half_width = dx.min(dy);
                    let mut delta = V2::new(dx - half_width, dy - half_width);
                    rotate_point(&mut delta, orientation);
                    let width = (half_width + clearance) * 2;
                    transform_oval_to_polygon(buffer, pos - delta, pos + delta, width, max_error, error_loc, PAD_MIN_SEG_PER_CIRCLE_COUNT);
                }
            }
            PadShape::Trapezoid | PadShape::Rectangle => {
                let (ddx, ddy) = if props.shape == PadShape::Trapezoid {
                    (props.trapezoid_delta_size.x / 2, props.trapezoid_delta_size.y / 2)
                } else {
                    (0, 0)
                };
                let mut outline = ShapePolySet::new();
                transform_trapezoid_to_polygon(&mut outline, pos, props.size, orientation, ddx, ddy, clearance, max_error, error_loc);
                buffer.append_set(&outline);
            }
            PadShape::ChamferedRect | PadShape::RoundRect => {
                let do_chamfer = props.shape == PadShape::ChamferedRect;
                let mut outline = ShapePolySet::new();
                transform_round_chamfered_rect_to_polygon(
                    &mut outline,
                    pos,
                    props.size,
                    orientation,
                    self.padstack.round_rect_radius(layer),
                    if do_chamfer { props.chamfered_rect_ratio } else { 0.0 },
                    if do_chamfer { props.chamfered_rect_positions } else { 0 },
                    clearance,
                    max_error,
                    error_loc,
                );
                buffer.append_set(&outline);
            }
            PadShape::Custom => {
                let mut outline = self.merge_primitives_as_polygon(layer, board_max_error, error_loc);
                outline.rotate(orientation, V2::default());
                outline.move_by(pos);
                if clearance > 0 || error_loc == ErrorLoc::Outside {
                    if error_loc == ErrorLoc::Outside {
                        clearance += max_error;
                    }
                    outline.inflate(clearance, CornerStrategy::RoundAllCorners, max_error, false);
                    outline.fracture(true);
                } else if clearance < 0 {
                    outline.inflate(clearance, CornerStrategy::AllowAcuteCorners, max_error, false);
                    outline.fracture(true);
                }
                buffer.append_set(&outline);
            }
        }
    }

    pub fn merge_primitives_as_polygon(&self, layer: PcbLayerId, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
        let copper = self.padstack.copper_layer(layer);
        let pad_size = copper.shape.size;
        let mut merged = ShapePolySet::new();
        if copper.shape.anchor_shape == PadShape::Rectangle {
            merged.add_outline(&ShapeRect::new(-pad_size.x / 2, -pad_size.y / 2, pad_size.x, pad_size.y).outline());
        } else {
            transform_circle_to_polygon(&mut merged, V2::default(), pad_size.x / 2, max_error, error_loc);
        }
        let mut polyset = ShapePolySet::new();
        for primitive in copper.custom_shapes.iter().filter(|p| !p.proxy) {
            primitive.shape.base.transform_shape_to_polygon(&mut polyset, 0, max_error, error_loc, false);
        }
        polyset.simplify();
        if polyset.outline_count() > 0 {
            merged.boolean_add(&polyset);
            merged.fracture(true);
        }
        merged
    }

    pub fn bounding_radius(&self, max_error: i32) -> i32 {
        let mut radius = 0;
        for layer in self.padstack.unique_layers() {
            let mut poly = ShapePolySet::new();
            self.transform_shape_to_polygon(&mut poly, layer, 0, max_error, ErrorLoc::Outside, max_error);
            for cnt in 0..poly.outline_count() {
                for &pt in poly.coutline(cnt).cpoints() {
                    radius = radius.max((pt - self.pos).euclidean_norm());
                }
            }
        }
        let drill = self.padstack.drill.size;
        radius.max(ki_round(f64::from(drill.x) / 2.0)).max(ki_round(f64::from(drill.y) / 2.0))
    }

    pub fn hit_test_on_layer(&self, position: V2, accuracy: i32, layer: PcbLayerId, max_error: i32) -> bool {
        if !self.is_on_layer(layer) {
            return false;
        }
        if !self.in_hit_radius(position, self.bounding_radius(max_error) + accuracy) {
            return false;
        }
        let mut poly = ShapePolySet::new();
        self.transform_shape_to_polygon(&mut poly, layer, 0, max_error, ErrorLoc::Inside, max_error);
        poly.contains(position, -1, accuracy, false)
    }

    fn hit_polygons(&self, max_error: i32) -> impl Iterator<Item = ShapePolySet> + '_ {
        self.padstack.unique_layers().into_iter().map(move |layer| {
            let mut poly = ShapePolySet::new();
            self.transform_shape_to_polygon(&mut poly, layer, 0, max_error, ErrorLoc::Inside, max_error);
            poly
        })
    }

    fn in_hit_radius(&self, position: V2, radius: i32) -> bool {
        V2L::from(position - self.pos).squared_euclidean_norm() <= i64::from(radius).pow(2)
    }

    pub fn hit_test(&self, position: V2, accuracy: i32, max_error: i32) -> bool {
        self.in_hit_radius(position, self.bounding_radius(max_error) + accuracy)
            && (self.hit_polygons(max_error).any(|poly| poly.contains(position, -1, accuracy, false))
                || self.effective_hole_shape().collide_point(position, accuracy, None, None))
    }

    pub(crate) fn hit_tester(&self, max_error: i32) -> impl Fn(V2, i32) -> bool + '_ {
        let radius = self.bounding_radius(max_error);
        let polygons: Vec<_> = self.hit_polygons(max_error).collect();
        let hole = self.effective_hole_shape();
        move |position, accuracy| {
            self.in_hit_radius(position, radius + accuracy)
                && (polygons.iter().any(|poly| poly.contains(position, -1, accuracy, false))
                    || hole.collide_point(position, accuracy, None, None))
        }
    }

    fn build_effective_shape(&self, layer: PcbLayerId, max_error: i32) -> ShapeCompound {
        let mut compound = ShapeCompound::new();
        let shape_pos = self.shape_pos(layer);
        let props = &self.padstack.copper_layer(layer).shape;
        let size = props.size;
        let orientation = geom_angle(self.padstack.orientation);
        let effective = if props.shape == PadShape::Custom { props.anchor_shape } else { props.shape };

        match effective {
            PadShape::Circle => compound.add_shape(GeomShape::Circle(ShapeCircle::new(shape_pos, size.x / 2))),
            PadShape::Oval if size.x == size.y => {
                compound.add_shape(GeomShape::Circle(ShapeCircle::new(shape_pos, size.x / 2)))
            }
            PadShape::Oval => {
                let half_size = size / 2.0;
                let half_width = half_size.x.min(half_size.y);
                let mut half_len = V2::new(half_size.x - half_width, half_size.y - half_width);
                rotate_point(&mut half_len, orientation);
                compound.add_shape(GeomShape::Segment(ShapeSegment::new(
                    shape_pos - half_len,
                    shape_pos + half_len,
                    half_width * 2,
                )));
            }
            PadShape::Rectangle | PadShape::Trapezoid | PadShape::RoundRect => {
                let r = if effective == PadShape::RoundRect { self.padstack.round_rect_radius(layer) } else { 0 };
                let mut half_size = V2::new(size.x / 2, size.y / 2);
                let mut trap_delta = V2::default();
                let mut circle_only = false;
                if r != 0 {
                    half_size = half_size - V2::new(r, r);
                    let min_len = super::units::mm_to_iu(0.0001);
                    if half_size.x < min_len && half_size.y < min_len {
                        compound.add_shape(GeomShape::Circle(ShapeCircle::new(shape_pos, r)));
                        circle_only = true;
                    }
                } else if effective == PadShape::Trapezoid {
                    trap_delta = props.trapezoid_delta_size / 2.0;
                }
                if !circle_only {
                    let mut corners = ShapeLineChain::new();
                    corners.append_xy(-half_size.x - trap_delta.y, half_size.y + trap_delta.x);
                    corners.append_xy(half_size.x + trap_delta.y, half_size.y - trap_delta.x);
                    corners.append_xy(half_size.x - trap_delta.y, -half_size.y + trap_delta.x);
                    corners.append_xy(-half_size.x + trap_delta.y, -half_size.y - trap_delta.x);
                    corners.rotate(orientation, V2::default());
                    corners.move_by(shape_pos);
                    let c = |i: i32| corners.cpoint(i);
                    let is_rect = corners.point_count() == 4
                        && ((c(0).y == c(1).y && c(1).x == c(2).x && c(2).y == c(3).y && c(3).x == c(0).x)
                            || (c(0).x == c(1).x && c(1).y == c(2).y && c(2).x == c(3).x && c(3).y == c(0).y));
                    if is_rect {
                        let width = c(2).x.wrapping_sub(c(0).x).wrapping_abs();
                        let height = c(2).y.wrapping_sub(c(0).y).wrapping_abs();
                        let pos = V2::new(c(2).x.min(c(0).x), c(2).y.min(c(0).y));
                        compound.add_shape(GeomShape::Rect(ShapeRect::from_pos_size(pos, width, height)));
                    } else {
                        compound.add_shape(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&corners))));
                    }
                    if r != 0 {
                        for i in 0..4 {
                            compound.add_shape(GeomShape::Segment(ShapeSegment::new(c(i), c((i + 1) % 4), r * 2)));
                        }
                    }
                }
            }
            PadShape::ChamferedRect => {
                let mut outline = ShapePolySet::new();
                transform_round_chamfered_rect_to_polygon(
                    &mut outline,
                    shape_pos,
                    size,
                    orientation,
                    self.padstack.round_rect_radius(layer),
                    props.chamfered_rect_ratio,
                    props.chamfered_rect_positions,
                    0,
                    max_error,
                    ErrorLoc::Inside,
                );
                compound.add_shape(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(outline.coutline(0)))));
            }
            PadShape::Custom => {}
        }

        if props.shape == PadShape::Custom {
            for primitive in &self.padstack.copper_layer(layer).custom_shapes {
                if primitive.proxy {
                    continue;
                }
                for mut shape in primitive.shape.base.make_effective_shapes(false, false, max_error) {
                    shape.rotate(orientation, V2::default());
                    shape.move_by(shape_pos);
                    compound.add_shape(shape);
                }
            }
        }
        compound
    }

    pub fn effective_shape(&self, shapes: &PadShapes, layer: PcbLayerId, flash: bool, board: &Board) -> PadEffectiveShape {
        if layer == EDGE_CUTS {
            return if matches!(self.attribute, PadAttrib::Pth | PadAttrib::Npth) {
                PadEffectiveShape::Hole(shapes.hole.clone())
            } else {
                PadEffectiveShape::Null
            };
        }
        if self.is_backdrilled_or_post_machined(layer, board) {
            let ps = &self.padstack;
            let mut hole_size = 0;
            if ps.front_post_machining.mode.is_some() {
                hole_size = hole_size.max(ps.front_post_machining.size);
            }
            if ps.back_post_machining.mode.is_some() {
                hole_size = hole_size.max(ps.back_post_machining.size);
            }
            if ps.secondary_drill.start != UNDEFINED_LAYER && ps.secondary_drill.end != UNDEFINED_LAYER {
                hole_size = hole_size.max(ps.secondary_drill.size.x);
            }
            return if hole_size > 0 {
                PadEffectiveShape::Circle(ShapeCircle::new(self.pos, hole_size / 2))
            } else {
                PadEffectiveShape::Hole(shapes.hole.clone())
            };
        }
        if self.attribute == PadAttrib::Pth && !flash {
            return PadEffectiveShape::Hole(shapes.hole.clone());
        }
        PadEffectiveShape::Layer(self.padstack.effective_layer_for(layer))
    }

    pub fn is_backdrilled_or_post_machined(&self, layer: PcbLayerId, board: &Board) -> bool {
        if !layer.is_copper() {
            return false;
        }
        let in_drill = |start: PcbLayerId, end: PcbLayerId, size: i32| -> bool {
            if size <= 0 || start == UNDEFINED_LAYER || end == UNDEFINED_LAYER {
                return false;
            }
            let (mut s, mut e) = (ordinal_start(board, start), ordinal_end(board, end));
            let l = ordinal_layer(board, layer);
            if l < 0 || s < 0 || e < 0 {
                return false;
            }
            if s > e {
                std::mem::swap(&mut s, &mut e);
            }
            l >= s && l <= e
        };
        let ps = &self.padstack;
        in_drill(ps.secondary_drill.start, ps.secondary_drill.end, ps.secondary_drill.size.x)
            || in_drill(ps.tertiary_drill.start, ps.tertiary_drill.end, ps.tertiary_drill.size.x)
            || post_machining_knockout(board, ps, layer) > 0
    }
}

fn ordinal_start(board: &Board, l: PcbLayerId) -> i32 {
    if !board.is_layer_enabled(l) {
        return -1;
    }
    if !board.is_layer_enabled(F_CU) {
        return l.0 / 2;
    }
    if l == F_CU { 0 } else { l.0 / 2 + 1 }
}

fn ordinal_end(board: &Board, l: PcbLayerId) -> i32 {
    if !board.is_layer_enabled(l) {
        return -1;
    }
    if !board.is_layer_enabled(F_CU) {
        return l.0 / 2;
    }
    if l == B_CU { board.copper_layer_count - 1 } else { l.0 / 2 + 1 }
}

fn ordinal_layer(board: &Board, l: PcbLayerId) -> i32 {
    if !board.is_layer_enabled(l) {
        return -1;
    }
    if !board.is_layer_enabled(F_CU) {
        return l.0 / 2;
    }
    if l == F_CU {
        0
    } else if l == B_CU {
        board.copper_layer_count - 1
    } else {
        l.0 / 2 + 1
    }
}

#[derive(Debug, Clone)]
pub enum PadEffectiveShape {
    Null,
    Hole(ShapeSegment),
    Circle(ShapeCircle),
    Layer(PcbLayerId),
}
