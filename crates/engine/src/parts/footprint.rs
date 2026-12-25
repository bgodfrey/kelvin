use std::collections::{BTreeMap, BTreeSet};

use super::easyeda::{Component, Sheet};
use super::klc::{self, Layout, Motion};
use super::{LIBRARY_NICKNAME, PartError, file_safe_name};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::vector2d::V2D;
use crate::import::easyeda::pcb_parser::PcbParser;
use crate::pcb::board::Board;
use crate::pcb::drc::footprint_checks::likely_attribute;
use crate::pcb::footprint::{FP_SMD, FP_THROUGH_HOLE, Footprint, LibId};
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::text_bbox;
use crate::pcb::layer::{
    B_CU, B_MASK, B_PASTE, B_SILKS, F_CRTYD, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, Lset, PcbLayerId, USER_1,
};
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::shape::{FillType, Shape, ShapeType};
use crate::pcb::text::{Field, FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::{ANGLE_0, EdaAngle};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::Zone;

const BODY_LAYER: PcbLayerId = PcbLayerId(USER_1.0 + 4);
const LAND_LAYER: PcbLayerId = PcbLayerId(USER_1.0 + 6);
const POLARITY_LAYER: PcbLayerId = PcbLayerId(USER_1.0 + 8);
pub const MAX_ERROR: i32 = 5000;
const SOURCE_MASK_MARGIN_MM: f64 = 0.06;
pub const COURTYARD_MARGIN_MM: f64 = 0.25;
pub const COURTYARD_WIDTH_MM: f64 = 0.05;
pub const FAB_WIDTH_MM: f64 = 0.1;
const SILK_CLEARANCE_MM: f64 = 0.1;
const SHORTEST_SILK_MM: f64 = 0.2;
const SPECK_RADIUS_MM: f64 = 0.06;
const MARK_REACH_MM: f64 = 1.0;
const MARKED_FROM_PADS: usize = 5;
const PIN_ONE_RADIUS_MM: f64 = 0.1;
const PIN_ONE_WIDTH_MM: f64 = 0.1;

pub struct Drawn {
    pub footprint: Footprint,
    pub motion: Motion,
    pub source_pads_mm: ([f64; 2], [f64; 2]),
}

pub struct Naming<'a> {
    pub number: &'a str,
    pub layout: Layout,
    pub description: &'a str,
    pub keywords: &'a str,
}

pub fn build(component: &Component, naming: &Naming, notes: &mut Vec<String>) -> Result<Drawn, PartError> {
    let mut parser = PcbParser::new();
    let sheet = &component.footprint;
    let mut footprint = parser
        .parse_footprint(sheet.origin, ANGLE_0, 1, None, component.package_params.clone(), &mut BTreeMap::new(), &sheet.shapes)
        .map_err(|error| PartError::BadResponse { what: format!("the footprint {}", component.package), message: error.into() })?;
    let name = file_safe_name(&component.package, naming.number);
    footprint.fpid = LibId { library: LIBRARY_NICKNAME.to_string(), item: name.clone() };
    footprint.models.clear();
    footprint.fields.retain(|field| field.id != FieldId::User);
    footprint.drawings.retain(|drawing| drawing.layer() != F_CRTYD && drawing.layer() != LAND_LAYER && !is_origin_speck(drawing));
    zones_to_drawings(&mut footprint, notes);
    for drawing in &mut footprint.drawings {
        if let Drawing::Shape(shape) = drawing
            && (shape.layer == BODY_LAYER || shape.layer == POLARITY_LAYER)
        {
            shape.layer = F_FAB;
        }
    }
    tidy_pads(&mut footprint);
    klc::snap(&mut footprint);
    let source_pads_mm = pad_extent_mm(&footprint);
    klc::window_exposed_pads(&mut footprint, notes);
    klc::clear_holes(&mut footprint, notes);
    let motion = klc::orient(&mut footprint, naming.layout, notes);
    record_turn(&mut footprint, motion);
    clip_silk(&mut footprint, notes);
    mark_first_pad(&mut footprint, notes);
    mark_mechanical_tabs(&mut footprint, component);
    finish(&mut footprint, &name, naming.description, naming.keywords, COURTYARD_MARGIN_MM, notes);
    Ok(Drawn { footprint, motion, source_pads_mm })
}

fn record_turn(footprint: &mut Footprint, motion: Motion) {
    let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
    text.base.text = format!("{}", motion.degrees());
    text.base.visible = false;
    text.layer = F_FAB;
    let field = Field { text, id: FieldId::User, ordinal: footprint.next_field_ordinal(), name: "ft_rotation_offset".to_string() };
    footprint.fields.push(field);
}

fn pad_extent_mm(footprint: &Footprint) -> ([f64; 2], [f64; 2]) {
    let mut bounds: Option<Box2I> = None;
    for pad in numbered_pads(footprint) {
        merge(&mut bounds, pad_bounds(pad));
    }
    let mm = |value: i32| f64::from(value) / 1e6;
    bounds.map_or(([0.0; 2], [0.0; 2]), |found| ([mm(found.left()), -mm(found.bottom())], [mm(found.right()), -mm(found.top())]))
}

const MOUNT_NAMES: [&str; 8] = ["EH", "SH", "SHIELD", "SHELL", "MP", "MH", "MOUNT", "MECH"];

fn mark_mechanical_tabs(footprint: &mut Footprint, component: &Component) {
    if !klc::mostly_surface(footprint) {
        return;
    }
    let mounts: BTreeSet<String> = component
        .units
        .iter()
        .flat_map(Sheet::pins)
        .filter(|pin| MOUNT_NAMES.contains(&pin.name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_').to_ascii_uppercase().as_str()))
        .map(|pin| pin.number)
        .collect();
    for pad in &mut footprint.pads {
        if pad.attribute == PadAttrib::Pth && (pad.number.is_empty() || mounts.contains(&pad.number)) {
            pad.property = PadProp::Mechanical;
        }
    }
}

pub fn finish(footprint: &mut Footprint, name: &str, description: &str, keywords: &str, courtyard_margin_mm: f64, notes: &mut Vec<String>) {
    if body_box(footprint).is_none() {
        let pads = pad_box(footprint);
        footprint.drawings.push(Drawing::Shape(rectangle(pads.0, pads.1, F_FAB, mm_to_iu(FAB_WIDTH_MM))));
        notes.push("the source has no body outline; the fabrication outline follows the pads".to_string());
    }
    add_courtyard(footprint, courtyard_margin_mm);
    footprint.lib_description = description.to_string();
    footprint.keywords = keywords.to_string();
    place_texts(footprint, name);
    let kind = likely_attribute(footprint) & (FP_SMD | FP_THROUGH_HOLE);
    footprint.attributes = (footprint.attributes & !(FP_SMD | FP_THROUGH_HOLE)) | kind;
    let kept: Vec<crate::kiid::Kiid> = footprint.drawings.iter().map(Drawing::uuid).chain(footprint.pads.iter().map(|pad| pad.uuid)).collect();
    for group in &mut footprint.groups {
        group.members.retain(|member| kept.contains(member));
    }
    footprint.groups.retain(|group| group.members.len() > 1);
}

pub fn shape(kind: ShapeType, layer: PcbLayerId, width: i32) -> Shape {
    let mut shape = Shape::new(kind);
    shape.layer = layer;
    shape.base.stroke.width = width;
    shape
}

pub fn segment(start: V2, end: V2, layer: PcbLayerId, width: i32) -> Shape {
    let mut line = shape(ShapeType::Segment, layer, width);
    line.base.start = start;
    line.base.end = end;
    line
}

pub fn rectangle(low: V2, high: V2, layer: PcbLayerId, width: i32) -> Shape {
    let mut rect = shape(ShapeType::Rectangle, layer, width);
    rect.base.start = low;
    rect.base.end = high;
    rect
}

fn is_origin_speck(drawing: &Drawing) -> bool {
    let Drawing::Shape(shape) = drawing else { return false };
    let delta = shape.base.end - shape.base.start;
    shape.layer == POLARITY_LAYER && shape.base.shape == ShapeType::Circle && delta.x.abs().max(delta.y.abs()) <= mm_to_iu(SPECK_RADIUS_MM)
}

fn zones_to_drawings(footprint: &mut Footprint, notes: &mut Vec<String>) {
    let zones = std::mem::take(&mut footprint.zones);
    let mut kept: Vec<Zone> = Vec::new();
    let mut holes = 0;
    for zone in zones {
        let Some(layer) = zone.layers.seq().next().filter(|layer| !layer.is_copper()) else {
            kept.push(zone);
            continue;
        };
        if zone.is_rule_area {
            continue;
        }
        let (target, filled, width) = match layer {
            layer if layer == LAND_LAYER => continue,
            layer if layer == BODY_LAYER => (F_FAB, false, mm_to_iu(FAB_WIDTH_MM)),
            layer if layer == POLARITY_LAYER => (F_FAB, true, 0),
            layer => (layer, true, 0),
        };
        let Some(outline) = zone.outline.first().cloned() else { continue };
        holes += zone.outline.len() - 1;
        let mut polygon = shape(ShapeType::Poly, target, width);
        polygon.base.fill = if filled { FillType::FilledShape } else { FillType::NoFill };
        polygon.base.poly = vec![vec![outline]];
        footprint.drawings.push(Drawing::Shape(polygon));
    }
    footprint.zones = kept;
    if holes > 0 {
        notes.push(format!("{holes} holes of source regions are filled"));
    }
}

fn tidy_pads(footprint: &mut Footprint) {
    for pad in &mut footprint.pads {
        let size = pad.size(F_CU);
        let smallest = size.x.min(size.y).max(1);
        if pad.padstack.solder_paste_margin.is_some_and(|margin| margin <= -(smallest / 2)) {
            pad.padstack.solder_paste_margin = None;
            pad.padstack.layer_set = pad.padstack.layer_set.without(Lset::of(&[F_PASTE, B_PASTE]));
        }
        if pad.padstack.solder_mask_margin.is_some_and(|margin| (0..=mm_to_iu(SOURCE_MASK_MARGIN_MM)).contains(&margin)) {
            pad.padstack.solder_mask_margin = None;
        }
    }
}

pub fn pad_bounds(pad: &Pad) -> Box2I {
    pad.build_effective_shapes(MAX_ERROR).bbox
}

fn corners(bounds: &Box2I) -> (V2, V2) {
    (V2::new(bounds.left(), bounds.top()), V2::new(bounds.right(), bounds.bottom()))
}

pub(super) fn pad_box(footprint: &Footprint) -> (V2, V2) {
    let mut bounds: Option<Box2I> = None;
    for pad in &footprint.pads {
        merge(&mut bounds, pad_bounds(pad));
    }
    bounds.as_ref().map_or((V2::default(), V2::default()), corners)
}

fn merge(bounds: &mut Option<Box2I>, more: Box2I) {
    match bounds {
        Some(bounds) => {
            bounds.merge(&more);
        }
        None => *bounds = Some(more),
    }
}

fn outline_box(shape: &Shape) -> Box2I {
    let mut bare = shape.base.clone();
    bare.stroke.width = 0;
    bare.bounding_box(MAX_ERROR)
}

pub(super) fn body_box(footprint: &Footprint) -> Option<(V2, V2)> {
    let mut bounds: Option<Box2I> = None;
    for drawing in &footprint.drawings {
        if let Drawing::Shape(shape) = drawing
            && shape.layer == F_FAB
        {
            merge(&mut bounds, outline_box(shape));
        }
    }
    bounds.as_ref().map(corners)
}

fn add_courtyard(footprint: &mut Footprint, margin_mm: f64) {
    let (mut low, mut high) = pad_box(footprint);
    if let Some((body_low, body_high)) = body_box(footprint) {
        low = V2::new(low.x.min(body_low.x), low.y.min(body_low.y));
        high = V2::new(high.x.max(body_high.x), high.y.max(body_high.y));
    }
    let margin = mm_to_iu(margin_mm);
    low = V2::new(low.x - margin, low.y - margin);
    high = V2::new(high.x + margin, high.y + margin);
    let board = Board::default();
    for drawing in &footprint.drawings {
        let ink = match drawing {
            Drawing::Shape(shape) if shape.layer == F_SILKS => shape.base.bounding_box(MAX_ERROR),
            Drawing::Text(text) if text.layer == F_SILKS => text_bbox(&board, Some(footprint), text),
            _ => continue,
        };
        low = V2::new(low.x.min(ink.left()), low.y.min(ink.top()));
        high = V2::new(high.x.max(ink.right()), high.y.max(ink.bottom()));
    }
    let grid = mm_to_iu(0.01);
    let low = V2::new(low.x.div_euclid(grid) * grid, low.y.div_euclid(grid) * grid);
    let high = V2::new((high.x + grid - 1).div_euclid(grid) * grid, (high.y + grid - 1).div_euclid(grid) * grid);
    footprint.drawings.push(Drawing::Shape(rectangle(low, high, F_CRTYD, mm_to_iu(COURTYARD_WIDTH_MM))));
}

pub(super) fn courtyard_box(footprint: &Footprint) -> (V2, V2) {
    let mut bounds: Option<Box2I> = None;
    for drawing in &footprint.drawings {
        if let Drawing::Shape(shape) = drawing
            && shape.layer == F_CRTYD
        {
            merge(&mut bounds, outline_box(shape));
        }
    }
    bounds.as_ref().map_or_else(|| pad_box(footprint), corners)
}

fn place_text(text: &mut Text, at: V2, size: i32, layer: PcbLayerId) {
    text.layer = layer;
    text.base.pos = at;
    text.base.set_text_size(V2::new(size, size));
    text.base.stroke_width = size * 3 / 20;
    text.base.set_text_angle(EdaAngle(0.0));
    text.base.h_align = HAlign::Center;
    text.base.v_align = VAlign::Center;
    text.base.mirrored = false;
    text.base.font_name = String::new();
}

fn place_texts(footprint: &mut Footprint, name: &str) {
    let (low, high) = courtyard_box(footprint);
    let middle = (low.x + high.x) / 2;
    let size = mm_to_iu(1.0);
    for field in &mut footprint.fields {
        match field.id {
            FieldId::Reference => {
                field.text.base.text = "REF**".to_string();
                field.text.base.visible = true;
                place_text(&mut field.text, V2::new(middle, low.y - mm_to_iu(0.8)), size, F_SILKS);
            }
            FieldId::Value => {
                field.text.base.text = name.to_string();
                field.text.base.visible = true;
                place_text(&mut field.text, V2::new(middle, high.y + mm_to_iu(0.8)), size, F_FAB);
            }
            _ => field.text.base.visible = false,
        }
    }
    let (body_low, body_high) = body_box(footprint).unwrap_or((low, high));
    let (across, down) = (body_high.x - body_low.x, body_high.y - body_low.y);
    let fab_size = (across.min(down) * 2 / 5).min(across.max(down) * 2 / 11).clamp(mm_to_iu(0.25), mm_to_iu(1.0));
    let centre = V2::new((body_low.x + body_high.x) / 2, (body_low.y + body_high.y) / 2);
    let reference = |drawing: &Drawing| matches!(drawing, Drawing::Text(text) if text.base.text == "${REFERENCE}");
    footprint.drawings.retain(|drawing| !reference(drawing));
    let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
    text.base.text = "${REFERENCE}".to_string();
    place_text(&mut text, centre, fab_size, F_FAB);
    if down > across {
        text.base.set_text_angle(EdaAngle(90.0));
    }
    footprint.drawings.push(Drawing::Text(Box::new(text)));
}

fn silk_obstacles(footprint: &Footprint, mask: PcbLayerId) -> Vec<Box2I> {
    footprint
        .pads
        .iter()
        .filter(|pad| pad.padstack.layer_set.contains(mask))
        .map(|pad| {
            let margin = pad.padstack.solder_mask_margin.unwrap_or(0).max(0);
            pad_bounds(pad).inflated_by(margin + mm_to_iu(SILK_CLEARANCE_MM))
        })
        .collect()
}

fn inside_interval(start: V2D, end: V2D, low: V2D, high: V2D) -> Option<(f64, f64)> {
    let (mut enter, mut leave) = (0.0f64, 1.0f64);
    for (from, to, low, high) in [(start.x, end.x, low.x, high.x), (start.y, end.y, low.y, high.y)] {
        let delta = to - from;
        if delta.abs() < 1e-9 {
            if from <= low || from >= high {
                return None;
            }
            continue;
        }
        let (a, b) = ((low - from) / delta, (high - from) / delta);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter < leave).then_some((enter, leave))
}

pub fn outside_pieces(start: V2, end: V2, obstacles: &[(V2, V2)], shortest: f64) -> Vec<(V2, V2)> {
    let (a, b) = (V2D::new(f64::from(start.x), f64::from(start.y)), V2D::new(f64::from(end.x), f64::from(end.y)));
    let mut free = vec![(0.0f64, 1.0f64)];
    for (low, high) in obstacles {
        let low = V2D::new(f64::from(low.x), f64::from(low.y));
        let high = V2D::new(f64::from(high.x), f64::from(high.y));
        let Some((enter, leave)) = inside_interval(a, b, low, high) else { continue };
        free = free
            .into_iter()
            .flat_map(|(from, to)| [(from, to.min(enter)), (from.max(leave), to)])
            .filter(|(from, to)| to > from)
            .collect();
    }
    let length = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let at = |t: f64| V2D::new((a.x + (b.x - a.x) * t).round(), (a.y + (b.y - a.y) * t).round()).to_v2();
    free.into_iter().filter(|(from, to)| (to - from) * length >= shortest).map(|(from, to)| (at(from), at(to))).collect()
}

fn ring_touches(centre: V2, radius: f64, half_width: f64, filled: bool, bounds: &Box2I) -> bool {
    let (low, high) = corners(bounds);
    let (cx, cy) = (f64::from(centre.x), f64::from(centre.y));
    let near_x = cx.clamp(f64::from(low.x), f64::from(high.x));
    let near_y = cy.clamp(f64::from(low.y), f64::from(high.y));
    let nearest = ((cx - near_x).powi(2) + (cy - near_y).powi(2)).sqrt();
    let far_x = (cx - f64::from(low.x)).abs().max((cx - f64::from(high.x)).abs());
    let far_y = (cy - f64::from(low.y)).abs().max((cy - f64::from(high.y)).abs());
    let farthest = (far_x.powi(2) + far_y.powi(2)).sqrt();
    nearest <= radius + half_width && (filled || farthest >= radius - half_width)
}

pub fn clip_silk(footprint: &mut Footprint, notes: &mut Vec<String>) {
    let front = silk_obstacles(footprint, F_MASK);
    let back = silk_obstacles(footprint, B_MASK);
    let drawings = std::mem::take(&mut footprint.drawings);
    let mut removed = 0;
    for drawing in drawings {
        let Drawing::Shape(silk) = &drawing else {
            footprint.drawings.push(drawing);
            continue;
        };
        let obstacles = match silk.layer {
            layer if layer == F_SILKS => &front,
            layer if layer == B_SILKS => &back,
            _ => {
                footprint.drawings.push(drawing);
                continue;
            }
        };
        let half = silk.base.stroke.width / 2;
        match silk.base.shape {
            ShapeType::Segment | ShapeType::Rectangle => {
                let grown: Vec<(V2, V2)> = obstacles.iter().map(|bounds| corners(&bounds.inflated_by(half))).collect();
                let (start, end) = (silk.base.start, silk.base.end);
                let edges = if silk.base.shape == ShapeType::Segment {
                    vec![(start, end)]
                } else {
                    let (b, d) = (V2::new(end.x, start.y), V2::new(start.x, end.y));
                    vec![(start, b), (b, end), (end, d), (d, start)]
                };
                for (from, to) in edges {
                    for (a, b) in outside_pieces(from, to, &grown, f64::from(mm_to_iu(SHORTEST_SILK_MM))) {
                        footprint.drawings.push(Drawing::Shape(segment(a, b, silk.layer, silk.base.stroke.width)));
                    }
                }
            }
            ShapeType::Circle => {
                let delta = silk.base.end - silk.base.start;
                let radius = (f64::from(delta.x).powi(2) + f64::from(delta.y).powi(2)).sqrt();
                let filled = silk.base.fill != FillType::NoFill;
                if obstacles.iter().any(|bounds| ring_touches(silk.base.start, radius, f64::from(half), filled, bounds)) {
                    removed += 1;
                } else {
                    footprint.drawings.push(drawing);
                }
            }
            _ => {
                let bounds = silk.base.bounding_box(MAX_ERROR);
                if obstacles.iter().any(|other| other.intersects(&bounds)) {
                    removed += 1;
                } else {
                    footprint.drawings.push(drawing);
                }
            }
        }
    }
    if removed > 0 {
        notes.push(if removed == 1 { "1 silkscreen shape over pads is removed".to_string() } else { format!("{removed} silkscreen shapes over pads are removed") });
    }
}

fn mark_first_pad(footprint: &mut Footprint, notes: &mut Vec<String>) {
    if numbered_pads(footprint).count() < MARKED_FROM_PADS {
        return;
    }
    let Some(first) = numbered_pads(footprint).find(|pad| pad.number == "1" && pad.attribute == PadAttrib::Smd) else { return };
    let pad = pad_bounds(first);
    let Some((body_low, body_high)) = body_box(footprint) else { return };
    let slack = mm_to_iu(0.15);
    let near = pad.inflated_by(mm_to_iu(MARK_REACH_MM));
    let seen = footprint.drawings.iter().any(|drawing| {
        let Drawing::Shape(shape) = drawing else { return false };
        if shape.layer != F_SILKS {
            return false;
        }
        let ink = outline_box(shape);
        let beyond_body = ink.left() < body_low.x - slack || ink.top() < body_low.y - slack || ink.right() > body_high.x + slack || ink.bottom() > body_high.y + slack;
        beyond_body && near.intersects(&shape.base.bounding_box(MAX_ERROR))
    });
    if seen {
        return;
    }
    let Some(dot) = dot_beside(footprint, pad) else { return };
    footprint.drawings.push(Drawing::Shape(dot));
    notes.push("a pin 1 dot is added on the silkscreen; the source marks pin 1 only under the body".to_string());
}

pub fn dot_beside_pin_one(footprint: &Footprint) -> Option<Shape> {
    let several = numbered_pads(footprint).count() >= MARKED_FROM_PADS;
    numbered_pads(footprint).find(|pad| several && pad.number == "1" && pad.attribute == PadAttrib::Smd).and_then(|pad| dot_beside(footprint, pad_bounds(pad)))
}

fn dot_beside(footprint: &Footprint, pad: Box2I) -> Option<Shape> {
    let (low, high) = pad_box(footprint);
    let centre = V2::new((low.x + high.x) / 2, (low.y + high.y) / 2);
    let middle = V2::new((pad.left() + pad.right()) / 2, (pad.top() + pad.bottom()) / 2);
    let reach = mm_to_iu(PIN_ONE_RADIUS_MM) + mm_to_iu(PIN_ONE_WIDTH_MM) / 2 + mm_to_iu(SILK_CLEARANCE_MM + 0.05);
    let at = if pad.bottom() - pad.top() >= pad.right() - pad.left() {
        V2::new(if middle.x <= centre.x { pad.left() - reach } else { pad.right() + reach }, middle.y)
    } else {
        V2::new(middle.x, if middle.y <= centre.y { pad.top() - reach } else { pad.bottom() + reach })
    };
    pin_one_dot(footprint, at)
}

pub fn pin_one_dot(footprint: &Footprint, at: V2) -> Option<Shape> {
    let radius = mm_to_iu(PIN_ONE_RADIUS_MM);
    let width = mm_to_iu(PIN_ONE_WIDTH_MM);
    if silk_obstacles(footprint, F_MASK).iter().any(|other| ring_touches(at, f64::from(radius), f64::from(width / 2), true, other)) {
        return None;
    }
    let mut dot = shape(ShapeType::Circle, F_SILKS, width);
    dot.base.start = at;
    dot.base.end = at + V2::new(radius, 0);
    dot.base.fill = FillType::FilledShape;
    Some(dot)
}

pub fn numbered_pads(footprint: &Footprint) -> impl Iterator<Item = &Pad> {
    footprint.pads.iter().filter(|pad| pad.attribute != PadAttrib::Npth && !pad.number.is_empty() && pad.padstack.layer_set.and(Lset::of(&[F_CU, B_CU])).any())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silk_stops_before_a_pad_and_goes_on_after_it() {
        let pieces = outside_pieces(V2::new(0, 0), V2::new(1000, 0), &[(V2::new(400, -10), V2::new(600, 10))], 50.0);
        assert_eq!(pieces, [(V2::new(0, 0), V2::new(400, 0)), (V2::new(600, 0), V2::new(1000, 0))]);
        assert!(outside_pieces(V2::new(410, 0), V2::new(590, 0), &[(V2::new(400, -10), V2::new(600, 10))], 50.0).is_empty());
    }
}
