// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (draw PAD, drawPostMachiningIndicator) and pcbnew/pad.cpp (buildEffectiveShape,
// GetEffectiveShape, TransformShapeToPolygon, MergePrimitivesAsPolygon, IsBackdrilledOrPostMachined, GetPostMachiningKnockout,
// ViewGetLayers, ViewGetLOD).

use kelvin_engine::geom::convert_basic_shapes_to_polygon::{
    transform_circle_to_polygon, transform_circle_to_polygon_min_segs, transform_oval_to_polygon, transform_round_chamfered_rect_to_polygon,
    transform_trapezoid_to_polygon,
};
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::eda_angle::EdaAngle as GeomAngle;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::{PcbLayerId, B_CU, B_MASK, B_PASTE, F_CU, F_MASK, F_PASTE};
use kelvin_engine::pcb::pad::{Pad, PadAttrib};
use kelvin_engine::pcb::padstack::PadShape;
use kelvin_engine::pcb::post_machining::post_machining_knockout;
use kelvin_engine::pcb::shape::ShapeType;
use kelvin_engine::settings::layer_ids::*;

use super::geometry::*;
use super::shape::{effective_parts, Part};
use super::{deps, lod_scale_for_threshold, Painter, LOD_HIDE, LOD_SHOW};
use crate::pcb::color::ItemClass;
use crate::pcb::layers::*;

fn geom_angle(pad: &Pad) -> GeomAngle {
    GeomAngle::degrees(pad.padstack.orientation.0)
}

pub fn pad_effective_parts(pad: &Pad, layer: PcbLayerId, max_error: i32) -> Vec<Part> {
    let ps = &pad.padstack;
    let props = &ps.copper_layer(layer).shape;
    let pos = pad_shape_pos(pad, layer);
    let size = props.size;
    let mut shape = props.shape;
    if shape == PadShape::Custom {
        shape = props.anchor_shape;
    }
    let mut out = Vec::new();
    match shape {
        PadShape::Circle => out.push(Part::Circle { c: pos, r: size.x / 2 }),
        PadShape::Oval => {
            if size.x == size.y {
                out.push(Part::Circle { c: pos, r: size.x / 2 });
            } else {
                let half = V2::new(size.x / 2, size.y / 2);
                let w = half.x.min(half.y);
                let half_len = rot(V2::new(half.x - w, half.y - w), ps.orientation);
                out.push(Part::Segment { a: pos - half_len, b: pos + half_len, w: w * 2 });
            }
        }
        PadShape::Rectangle | PadShape::Trapezoid | PadShape::RoundRect => {
            let r = if shape == PadShape::RoundRect { round_rect_radius(ps, layer) } else { 0 };
            let mut half = V2::new(size.x / 2, size.y / 2);
            let mut trap = V2::ZERO;
            if r != 0 {
                half = half - V2::new(r, r);
                let min_len = mm(0.0001);
                if half.x < min_len && half.y < min_len {
                    out.push(Part::Circle { c: pos, r });
                    return with_primitives(pad, layer, pos, max_error, out);
                }
            } else if shape == PadShape::Trapezoid {
                trap = V2::new(props.trapezoid_delta_size.x / 2, props.trapezoid_delta_size.y / 2);
            }
            let corners: Vec<V2> = [
                V2::new(-half.x - trap.y, half.y + trap.x),
                V2::new(half.x + trap.y, half.y - trap.x),
                V2::new(half.x - trap.y, -half.y + trap.x),
                V2::new(-half.x + trap.y, -half.y - trap.x),
            ]
            .iter()
            .map(|&p| rot(p, ps.orientation) + pos)
            .collect();
            let c = &corners;
            let axis_aligned = (c[0].y == c[1].y && c[1].x == c[2].x && c[2].y == c[3].y && c[3].x == c[0].x)
                || (c[0].x == c[1].x && c[1].y == c[2].y && c[2].x == c[3].x && c[3].y == c[0].y);
            if axis_aligned {
                let p = V2::new(c[2].x.min(c[0].x), c[2].y.min(c[0].y));
                out.push(Part::Rect { pos: p, size: V2::new(c[2].x.wrapping_sub(c[0].x).wrapping_abs(), c[2].y.wrapping_sub(c[0].y).wrapping_abs()) });
            } else {
                out.push(Part::Simple(corners.clone()));
            }
            if r != 0 {
                for i in 0..4 {
                    out.push(Part::Segment { a: c[i], b: c[(i + 1) % 4], w: r * 2 });
                }
            }
        }
        PadShape::ChamferedRect => {
            let mut set = ShapePolySet::new();
            transform_round_chamfered_rect_to_polygon(
                &mut set,
                pos,
                size,
                geom_angle(pad),
                round_rect_radius(ps, layer),
                props.chamfered_rect_ratio,
                props.chamfered_rect_positions,
                0,
                max_error,
                ErrorLoc::Inside,
            );
            if set.outline_count() > 0 {
                out.push(Part::Simple(set.coutline(0).cpoints().to_vec()));
            }
        }
        PadShape::Custom => {}
    }
    with_primitives(pad, layer, pos, max_error, out)
}

fn with_primitives(pad: &Pad, layer: PcbLayerId, pos: V2, max_error: i32, mut out: Vec<Part>) -> Vec<Part> {
    let props = pad.padstack.copper_layer(layer);
    if props.shape.shape == PadShape::Custom {
        for prim in props.custom_shapes.iter().filter(|p| !p.proxy) {
            for mut part in effective_parts(&prim.shape.base, max_error) {
                part.transform(pad.padstack.orientation, pos);
                out.push(part);
            }
        }
    }
    out
}

pub fn part_bbox(part: &Part, max_error: i32) -> (V2, V2) {
    let mut lo = V2::new(i32::MAX, i32::MAX);
    let mut hi = V2::new(i32::MIN, i32::MIN);
    let mut add = |p: V2, r: i32| {
        lo = V2::new(lo.x.min(p.x - r), lo.y.min(p.y - r));
        hi = V2::new(hi.x.max(p.x + r), hi.y.max(p.y + r));
    };
    match part {
        Part::Circle { c, r } => add(*c, *r),
        Part::Segment { a, b, w } => {
            add(*a, w / 2);
            add(*b, w / 2);
        }
        Part::Rect { pos, size } => {
            add(*pos, 0);
            add(*pos + *size, 0);
        }
        Part::Simple(points) => points.iter().for_each(|&p| add(p, 0)),
        Part::Arc { .. } => {
            let mut set = ShapePolySet::new();
            part.to_polygon(&mut set, 0, max_error);
            for i in 0..set.outline_count() {
                set.coutline(i).cpoints().iter().for_each(|&p| add(p, 0));
            }
        }
    }
    (lo, hi)
}

pub fn pad_bbox(pad: &Pad, max_error: i32) -> (V2, V2) {
    let (a, b, w) = pad_hole(pad);
    let mut boxes = vec![part_bbox(&Part::Segment { a, b, w }, max_error)];
    for layer in pad.padstack.unique_layers() {
        boxes.extend(pad_effective_parts(pad, layer, max_error).iter().map(|p| part_bbox(p, max_error)));
    }
    let lo = boxes.iter().fold(V2::new(i32::MAX, i32::MAX), |m, b| V2::new(m.x.min(b.0.x), m.y.min(b.0.y)));
    let hi = boxes.iter().fold(V2::new(i32::MIN, i32::MIN), |m, b| V2::new(m.x.max(b.1.x), m.y.max(b.1.y)));
    (lo, hi)
}

fn copper_ordinal(board: &Board, layer: PcbLayerId) -> i32 {
    if !board.enabled_layers.contains(layer) {
        return -1;
    }
    if !board.enabled_layers.contains(F_CU) {
        return layer.0 / 2;
    }
    match layer {
        F_CU => 0,
        B_CU => board.copper_layer_count - 1,
        l => l.0 / 2 + 1,
    }
}

pub fn pad_is_backdrilled_or_post_machined(pad: &Pad, board: &Board, layer: PcbLayerId) -> bool {
    if !layer.is_copper() {
        return false;
    }
    let ps = &pad.padstack;
    for d in [&ps.secondary_drill, &ps.tertiary_drill] {
        if d.size.x > 0 && d.start.0 >= 0 && d.end.0 >= 0 {
            let (mut s, mut e) = (copper_ordinal(board, d.start), copper_ordinal(board, d.end));
            let l = copper_ordinal(board, layer);
            if l >= 0 && s >= 0 && e >= 0 {
                if s > e {
                    std::mem::swap(&mut s, &mut e);
                }
                if (s..=e).contains(&l) {
                    return true;
                }
            }
        }
    }
    post_machining_knockout(board, ps, layer) > 0
}

pub fn pad_effective_shape(pad: &Pad, board: &Board, layer: PcbLayerId, max_error: i32) -> Vec<Part> {
    let ps = &pad.padstack;
    if pad_is_backdrilled_or_post_machined(pad, board, layer) {
        let mut hole = 0;
        for pm in [&ps.front_post_machining, &ps.back_post_machining] {
            if pm.mode.is_some() {
                hole = hole.max(pm.size);
            }
        }
        if ps.secondary_drill.start.0 >= 0 && ps.secondary_drill.end.0 >= 0 {
            hole = hole.max(ps.secondary_drill.size.x);
        }
        if hole > 0 {
            return vec![Part::Circle { c: pad.pos, r: hole / 2 }];
        }
        let (a, b, w) = pad_hole(pad);
        return vec![Part::Segment { a, b, w }];
    }
    pad_effective_parts(pad, layer, max_error)
}

pub fn pad_to_polygon(pad: &Pad, layer: PcbLayerId, clearance: i32, max_error: i32) -> ShapePolySet {
    let ps = &pad.padstack;
    let props = &ps.copper_layer(layer).shape;
    let (dx, dy) = (props.size.x / 2, props.size.y / 2);
    let pos = pad_shape_pos(pad, layer);
    let loc = ErrorLoc::Inside;
    let mut buffer = ShapePolySet::new();
    match props.shape {
        PadShape::Circle | PadShape::Oval => {
            if dx == dy || props.shape == PadShape::Circle {
                transform_circle_to_polygon_min_segs(&mut buffer, pos, dx + clearance, max_error, loc, 16);
            } else {
                let w = dx.min(dy);
                let delta = rot(V2::new(dx - w, dy - w), ps.orientation);
                transform_oval_to_polygon(&mut buffer, pos - delta, pos + delta, (w + clearance) * 2, max_error, loc, 16);
            }
        }
        PadShape::Trapezoid | PadShape::Rectangle => {
            let (ddx, ddy) = if props.shape == PadShape::Trapezoid {
                (props.trapezoid_delta_size.x / 2, props.trapezoid_delta_size.y / 2)
            } else {
                (0, 0)
            };
            transform_trapezoid_to_polygon(&mut buffer, pos, props.size, geom_angle(pad), ddx, ddy, clearance, max_error, loc);
        }
        PadShape::ChamferedRect | PadShape::RoundRect => {
            let chamfer = props.shape == PadShape::ChamferedRect;
            transform_round_chamfered_rect_to_polygon(
                &mut buffer,
                pos,
                props.size,
                geom_angle(pad),
                round_rect_radius(ps, layer),
                if chamfer { props.chamfered_rect_ratio } else { 0.0 },
                if chamfer { props.chamfered_rect_positions } else { 0 },
                clearance,
                max_error,
                loc,
            );
        }
        PadShape::Custom => {
            let mut outline = merge_primitives_as_polygon(pad, layer, max_error);
            outline.rotate(geom_angle(pad), V2::ZERO);
            outline.move_by(pos);
            if clearance > 0 {
                outline.inflate(clearance, CornerStrategy::RoundAllCorners, max_error, false);
                outline.fracture(false);
            } else if clearance < 0 {
                outline.inflate(clearance, CornerStrategy::AllowAcuteCorners, max_error, false);
                outline.fracture(false);
            }
            buffer.append_set(&outline);
        }
    }
    buffer
}

fn merge_primitives_as_polygon(pad: &Pad, layer: PcbLayerId, max_error: i32) -> ShapePolySet {
    let props = pad.padstack.copper_layer(layer);
    let size = props.shape.size;
    let mut merged = ShapePolySet::new();
    if props.shape.anchor_shape == PadShape::Rectangle {
        let (x, y) = (-size.x / 2, -size.y / 2);
        let pts = [V2::new(x, y), V2::new(x + size.x, y), V2::new(x + size.x, y + size.y), V2::new(x, y + size.y)];
        merged.add_outline(&ShapeLineChain::from_points(&pts, true));
    } else {
        transform_circle_to_polygon(&mut merged, V2::ZERO, size.x / 2, max_error, ErrorLoc::Inside);
    }
    let mut polyset = ShapePolySet::new();
    for prim in props.custom_shapes.iter().filter(|p| !p.proxy) {
        for part in effective_parts(&prim.shape.base, max_error) {
            part.to_polygon(&mut polyset, 0, max_error);
        }
    }
    polyset.simplify();
    if polyset.outline_count() > 0 {
        merged.boolean_add(&polyset);
        merged.fracture(false);
    }
    merged
}

fn is_no_connect_pad(pad: &Pad) -> bool {
    pad.pin_type.contains("no_connect")
}

impl Painter<'_> {
    pub fn paint_pad(&mut self, pad: &Pad, fp: &Footprint) {
        self.class = ItemClass::Pad;
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        let board = self.st.board;
        let mut layers = Vec::new();
        if pad.attribute == PadAttrib::Pth {
            layers.push(LAYER_PAD_PLATEDHOLES);
            layers.push(LAYER_PAD_HOLEWALLS);
        }
        if pad.attribute == PadAttrib::Npth {
            layers.push(LAYER_NON_PLATEDHOLES);
        }
        if fp.locked {
            layers.push(LAYER_LOCKED_ITEM_SHADOW);
        }
        let ls = pad.padstack.layer_set;
        let cu = ls.copper_only().and(board.enabled_layers);
        if cu.count() > 1 {
            for l in cu.seq() {
                layers.push(pad_copper_layer_for(l.0));
                layers.push(clearance_layer_for(l.0));
            }
            layers.push(LAYER_PAD_NETNAMES);
        } else if ls.contains(F_CU) || ls.contains(B_CU) {
            let l = if ls.contains(F_CU) { F_CU } else { B_CU };
            layers.push(pad_copper_layer_for(l.0));
            layers.push(clearance_layer_for(l.0));
            layers.push(if pad.attribute == PadAttrib::Pth {
                LAYER_PAD_NETNAMES
            } else if l == F_CU {
                LAYER_PAD_FR_NETNAMES
            } else {
                LAYER_PAD_BK_NETNAMES
            });
        } else if cu.count() == 1 {
            let l = cu.first();
            layers.push(pad_copper_layer_for(l.0));
            layers.push(clearance_layer_for(l.0));
            layers.push(LAYER_PAD_NETNAMES);
        }
        for l in [F_MASK, B_MASK, F_PASTE, B_PASTE, PcbLayerId(F_ADHES), PcbLayerId(B_ADHES), PcbLayerId(F_SILKS), PcbLayerId(B_SILKS)]
            .into_iter()
            .chain([PcbLayerId(DWGS_USER), PcbLayerId(ECO1_USER), PcbLayerId(ECO2_USER)])
        {
            if ls.contains(l) {
                layers.push(l.0);
            }
        }
        let bbox = pad_bbox(pad, self.max_error);
        for view_layer in layers {
            if self.private_layer_hides(Some(fp), ls, view_layer) {
                continue;
            }
            let lod = self.pad_lod(pad, view_layer, bbox);
            if lod == LOD_HIDE {
                continue;
            }
            self.on(view_layer, view_layer, lod);
            self.gal.paint.inactive = self.pad_inactive(pad);
            self.draw_pad(pad, fp, view_layer, bbox);
        }
    }

    fn pad_inactive(&self, pad: &Pad) -> bool {
        let primary = self.st.active_layer;
        self.high_contrast()
            && is_pcb_layer(primary)
            && pad_is_on_layer(pad, PcbLayerId(primary))
            && !pad_flash_layer(pad, self.st.inputs, primary)
    }

    fn pad_lod(&self, pad: &Pad, layer: i32, bbox: (V2, V2)) -> f64 {
        if !self.is_layer_visible(LAYER_PADS) {
            return LOD_HIDE;
        }
        let ls = pad.padstack.layer_set;
        let on_front = ls.seq().any(|l| is_front_layer(l.0) || l == F_CU);
        let on_back = ls.seq().any(|l| is_back_layer(l.0) || l == B_CU);
        let fr = self.is_layer_visible(LAYER_FOOTPRINTS_FR);
        let bk = self.is_layer_visible(LAYER_FOOTPRINTS_BK);
        if (on_front && !on_back && !fr) || (on_back && !on_front && !bk) || (on_front && on_back && !fr && !bk) {
            return LOD_HIDE;
        }
        let size = bbox.1 - bbox.0;
        let min_side = i64::from(size.x.min(size.y));
        if is_hole_layer(layer) {
            if !self.any_physical_visible() {
                return LOD_HIDE;
            }
        } else if is_netname_layer(layer) {
            let flashed = if self.high_contrast() {
                pad_flash_layer(pad, self.st.inputs, self.st.active_layer)
            } else {
                self.any_flash_visible(pad.padstack.layer_set, |l| pad_flash_layer(pad, self.st.inputs, l.0))
            };
            if !flashed {
                return LOD_HIDE;
            }
            return lod_scale_for_threshold(min_side, i64::from(mm(0.5)));
        }
        if min_side > 0 {
            return lod_scale_for_threshold(min_side, i64::from(mm(0.2))).min(3.5);
        }
        LOD_SHOW
    }

    fn draw_pad(&mut self, pad: &Pad, fp: &Footprint, layer: i32, bbox: (V2, V2)) {
        let board = self.st.board;
        let copper = if is_pad_copper_layer(layer) { layer - LAYER_PAD_COPPER_START } else { layer };
        let pcb_layer = PcbLayerId(copper);
        if is_netname_layer(layer) {
            self.draw_pad_netname(pad, pcb_layer, bbox);
            return;
        }
        if layer == LAYER_PAD_HOLEWALLS {
            self.set_fill(true, false);
            let size = pad.padstack.copper_layer(F_CU).shape.size;
            let line_width = (1.5 * f64::from(self.hole_plating_thickness)).min(f64::from(size.x) / 2.0).min(f64::from(size.y) / 2.0);
            let (a, b, w) = pad_hole(pad);
            if a == b {
                self.set_fill(false, true);
                self.gal.line_width = line_width;
                self.gal.draw_circle(a, f64::from(w) / 2.0 + line_width / 2.0);
            } else {
                self.gal.draw_segment(a, b, f64::from(w) + 2.0 * line_width);
            }
            if pad.padstack.drill.size.x > 0 && !self.st.display.printing {
                for d in [&pad.padstack.secondary_drill, &pad.padstack.tertiary_drill] {
                    if d.size.x > 0 {
                        self.draw_backdrill_indicator(a, d.size.x, d.start.0, d.end.0);
                    }
                }
            }
            return;
        }
        let mut outline_mode = !self.st.display.pad_fill;
        let mut draw_shape = false;
        if (layer < 128 || is_pad_copper_layer(layer)) && pad_flash_layer(pad, self.st.inputs, copper) {
            draw_shape = true;
        } else if layer == LAYER_LOCKED_ITEM_SHADOW {
            draw_shape = true;
            outline_mode = false;
        }
        if outline_mode && layer != LAYER_PAD_PLATEDHOLES {
            self.set_fill(false, true);
            self.gal.line_width = super::gal::OUTLINE_WIDTH;
        } else {
            self.set_fill(true, false);
        }
        if layer == LAYER_PAD_PLATEDHOLES || layer == LAYER_NON_PLATEDHOLES {
            let (a, b, w) = pad_hole(pad);
            if a == b {
                self.gal.draw_circle(a, f64::from(w) / 2.0);
            } else {
                self.gal.draw_segment(a, b, f64::from(w));
            }
        } else if draw_shape {
            self.draw_pad_shape(pad, fp, layer, pcb_layer, outline_mode);
        }
        if !self.st.display.printing && pcb_layer.is_copper() && pad.padstack.drill.size.x > 0 {
            let hole = pad.pos + pad.padstack.copper_layer(pcb_layer).shape.offset;
            let ko = post_machining_knockout(board, &pad.padstack, pcb_layer);
            self.draw_post_machining_indicator(hole, ko, layer);
        }
        if is_clearance_layer(layer) && self.st.display.pad_clearance && !self.st.display.printing {
            self.draw_pad_clearance(pad, fp, layer);
        }
    }

    fn draw_pad_shape(&mut self, pad: &Pad, fp: &Footprint, layer: i32, pcb_layer: PcbLayerId, outline_mode: bool) {
        let board = self.st.board;
        let ps = &pad.padstack;
        let props = &ps.copper_layer(pcb_layer).shape;
        let pad_size = props.size;
        let expansion = |l: i32| -> V2 {
            match layer {
                l2 if l2 == F_MASK.0 || l2 == B_MASK.0 => {
                    let e = pad_mask_expansion(pad, fp, board, l);
                    V2::new(e, e)
                }
                l2 if l2 == F_PASTE.0 || l2 == B_PASTE.0 => pad_paste_margin(pad, fp, board, l),
                _ => V2::ZERO,
            }
        };
        let mut margin = if layer == LAYER_LOCKED_ITEM_SHADOW {
            let mut m = V2::ZERO;
            for l in self.visible_among(ps.layer_set).seq() {
                let e = expansion(l.0);
                if (e.x, e.y) > (m.x, m.y) {
                    m = e;
                }
            }
            m + V2::new(self.locked_shadow_margin / 2, self.locked_shadow_margin / 2)
        } else {
            expansion(pcb_layer.0)
        };
        let mut simple = !outline_mode;
        if pcb_layer.is_copper() && post_machining_knockout(board, ps, pcb_layer) > 0 {
            simple = false;
        }
        let mut parts = Vec::new();
        if simple {
            if (margin.x != margin.y && props.shape != PadShape::Custom) || (props.shape == PadShape::RoundRect && (margin.x < 0 || margin.y < 0)) {
                if pad_size.x + 2 * margin.x <= 0 || pad_size.y + 2 * margin.y <= 0 {
                    return;
                }
                let mut dummy = pad.clone();
                let initial_radius = round_rect_radius(&dummy.padstack, pcb_layer);
                let p = &mut dummy.padstack.copper_layer_mut(pcb_layer).shape;
                p.size = pad_size + margin + margin;
                if p.shape == PadShape::RoundRect {
                    let radius = (initial_radius + margin.x.max(margin.y)).max(0);
                    let min = p.size.x.min(p.size.y);
                    p.round_rect_radius_ratio = if min > 0 { f64::from(radius) / f64::from(min) } else { 0.0 };
                }
                parts = pad_effective_shape(&dummy, board, pcb_layer, self.max_error);
                margin = V2::ZERO;
            } else {
                parts = pad_effective_shape(pad, board, pcb_layer, self.max_error);
            }
            if props.shape == PadShape::Custom && (margin.x != 0 || margin.y != 0) {
                simple = false;
            }
            if parts.iter().any(|p| matches!(p, Part::Arc { .. })) {
                simple = false;
            }
        }
        if simple {
            for part in &parts {
                self.draw_simple_part(part, margin);
            }
        } else {
            let set = pad_to_polygon(pad, pcb_layer, margin.x, self.max_error);
            self.gal.draw_poly_set(&set);
        }
    }

    fn draw_simple_part(&mut self, part: &Part, margin: V2) {
        match part {
            Part::Segment { a, b, w } => {
                let w = w + 2 * margin.x;
                if w > 0 {
                    self.gal.draw_segment(*a, *b, f64::from(w));
                }
            }
            Part::Circle { c, r } => {
                let r = r + margin.x;
                if r > 0 {
                    self.gal.draw_circle(*c, f64::from(r));
                }
            }
            Part::Rect { pos, size } => {
                let pos = *pos;
                if margin.x < 0 {
                    let s = *size + margin;
                    if s.x > 0 && s.y > 0 {
                        self.gal.draw_rectangle(pos - margin, pos + s);
                    }
                } else {
                    self.gal.draw_rectangle(pos, pos + *size);
                    if margin.x > 0 {
                        let w = f64::from(margin.x * 2);
                        let c = [pos, pos + V2::new(size.x, 0), pos + *size, pos + V2::new(0, size.y)];
                        for i in 0..4 {
                            self.gal.draw_segment(c[i], c[(i + 1) % 4], w);
                        }
                    }
                }
            }
            Part::Simple(points) => {
                if points.len() < 2 {
                    return;
                }
                if margin.x < 0 {
                    let mut set = ShapePolySet::from_outline(&ShapeLineChain::from_points(points, true));
                    set.deflate(-margin.x, CornerStrategy::ChamferAllCorners, self.max_error);
                    self.gal.draw_poly_set(&set);
                } else {
                    self.gal.draw_polygon_points(points);
                }
                if margin.x > 0 {
                    let w = f64::from(margin.x * 2);
                    for i in 0..points.len() {
                        self.gal.draw_segment(points[i], points[(i + 1) % points.len()], w);
                    }
                }
            }
            Part::Arc { .. } => {}
        }
    }

    fn draw_pad_clearance(&mut self, pad: &Pad, fp: &Footprint, layer: i32) {
        let cu = PcbLayerId(layer - LAYER_CLEARANCE_START);
        if pad.attribute == PadAttrib::Npth {
            self.gal.paint.layer = LAYER_NON_PLATEDHOLES;
        }
        self.set_fill(false, true);
        self.gal.line_width = super::gal::OUTLINE_WIDTH;
        let clearance = pad_local_clearance(pad, fp, cu, self.st.inputs);
        if clearance <= 0 {
            return;
        }
        if pad_flash_layer(pad, self.st.inputs, cu.0) {
            let parts = pad_effective_shape(pad, self.st.board, cu, self.max_error);
            match parts.as_slice() {
                [Part::Segment { a, b, w }] => self.gal.draw_segment(*a, *b, f64::from(w + 2 * clearance)),
                [Part::Circle { c, r }] => self.gal.draw_circle(*c, f64::from(r + clearance)),
                _ => {
                    let set = pad_to_polygon(pad, cu, clearance, self.max_error);
                    if set.outline_count() > 0 && set.coutline(0).cpoints().len() > 2 {
                        self.gal.draw_poly_set(&set);
                    }
                }
            }
        } else {
            let (a, b, w) = pad_hole(pad);
            self.gal.draw_segment(a, b, f64::from(w + 2 * clearance));
        }
    }

    fn draw_pad_netname(&mut self, pad: &Pad, layer: PcbLayerId, bbox: (V2, V2)) {
        let display = self.st.display;
        let mut netname = String::new();
        let pad_number = if display.pad_numbers { kelvin_engine::font::strings::unescape_string(&pad.number) } else { String::new() };
        if display.net_names == 1 || display.net_names == 3 {
            netname = self.display_netname(pad.net);
        }
        if is_no_connect_pad(pad) {
            netname = "x".into();
        } else if self.net_name(pad.net).starts_with("unconnected-(") && pad.pin_type == "free" {
            netname = "*".into();
        }
        if netname.is_empty() && pad_number.is_empty() {
            return;
        }
        let props = &pad.padstack.copper_layer(layer).shape;
        let spread = (f64::from(bbox.1.x) - f64::from(bbox.0.x), f64::from(bbox.1.y) - f64::from(bbox.0.y));
        let mut position = (f64::from(bbox.0.x) + spread.0 / 2.0, f64::from(bbox.0.y) + spread.1 / 2.0);
        let mut padsize = spread;
        if props.shape == PadShape::Custom {
            let proxy = pad.padstack.copper_layer(layer).custom_shapes.iter().find(|p| p.proxy && p.shape.base.shape == ShapeType::Rectangle);
            if let Some(prim) = proxy {
                let s = &prim.shape.base;
                let c = V2::new((s.start.x + s.end.x) / 2, (s.start.y + s.end.y) / 2);
                let c = rot(c, pad.padstack.orientation) + pad_shape_pos(pad, layer);
                position = (f64::from(c.x), f64::from(c.y));
                padsize = (f64::from((s.end.x - s.start.x).abs()) * 0.9, f64::from((s.end.y - s.start.y).abs()) * 0.9);
            }
        } else {
            let limit = f64::from(props.size.x.min(props.size.y)) * 1.1;
            if padsize.0 > limit && padsize.1 > limit {
                padsize = (limit, limit);
            }
        }
        let mut size = padsize.1;
        let mut vertical = false;
        if padsize.0 < padsize.1 * 0.95 {
            vertical = true;
            size = padsize.0;
            padsize = (padsize.1, padsize.0);
        }
        size = size.min(f64::from(mm(10.0)));
        let (mut y_num, mut y_net) = (0.0, 0.0);
        if !netname.is_empty() && !pad_number.is_empty() {
            size /= 2.5;
            y_net = (size / 1.4).trunc();
            y_num = (size / 1.7).trunc();
        }
        let at = |ty: f64| {
            let (x, y) = if vertical { (ty, 0.0) } else { (0.0, ty) };
            V2::new((position.0 + x).round() as i32, (position.1 + y).round() as i32)
        };
        let angle = if vertical { 90.0 } else { 0.0 };
        self.set_fill(false, true);
        let active = PcbLayerId(self.st.active_layer);
        let under = match layer.0 {
            LAYER_PAD_FR_NETNAMES => F_CU,
            LAYER_PAD_BK_NETNAMES => B_CU,
            _ if is_copper_layer(active.0) && pad_is_on_layer(pad, active) => active,
            _ if pad_is_on_layer(pad, F_CU) => F_CU,
            _ => B_CU,
        };
        if !netname.is_empty() {
            let chars = (super::track::printable_char_count(&netname) + 1).max(5) as f64;
            let mut tsize = (1.5 * padsize.0 / chars).min(size) * 0.85;
            if matches!(props.shape, PadShape::Circle | PadShape::Oval) {
                tsize *= 0.9;
            }
            let y = (tsize * 1.4).min(y_net);
            self.bitmap_text(&netname, at(y), angle, tsize, tsize * 0.9 / 6.0, true, Some(under.0));
        }
        if !pad_number.is_empty() {
            if !self.st.display.plotting && !self.st.display.printing {
                self.gal.paint.layer = netname_layer(under.0);
                self.gal.paint.opaque = true;
            }
            let chars = super::track::printable_char_count(&pad_number).max(3) as f64;
            let tsize = ((1.5 * padsize.0 / chars).min(size) * 0.85).min(size);
            let halo = if self.st.display.pad_keyline { netname_layer(under.0) } else { under.0 };
            self.bitmap_text(&pad_number, at(-y_num), angle, tsize, tsize * 0.9 / 6.0, true, Some(halo));
        }
    }

    pub fn draw_post_machining_indicator(&mut self, center: V2, size: i32, layer: i32) {
        if size <= 0 {
            return;
        }
        let keep = (self.gal.paint, self.gal.fill, self.gal.stroke, self.gal.line_width);
        let radius = f64::from(size) / 2.0;
        self.set_fill(false, true);
        self.gal.line_width = (radius / 8.0).max(super::gal::OUTLINE_WIDTH * 2.0);
        self.gal.paint.layer = layer;
        let dash = std::f64::consts::TAU / 24.0;
        for i in 0..12 {
            self.gal.draw_arc(center, radius, dash * f64::from(i * 2), dash);
        }
        (self.gal.paint, self.gal.fill, self.gal.stroke, self.gal.line_width) = keep;
    }

    pub fn display_netname(&self, net: i32) -> String {
        if let Some(name) = self.st.inputs.net_names.get(&net) {
            return kelvin_engine::font::strings::unescape_string(name);
        }
        let name = self.net_name(net);
        kelvin_engine::font::strings::unescape_string(name.rsplit('/').next().unwrap_or(&name))
    }
}
